#!/usr/bin/env python3
"""Refuse a commit that weakens a test without saying so.

  check_test_weakening.py --base REV [--head REV]
  check_test_weakening.py --base REV --since-file tools/test_weakening_since   (what CI runs)
  check_test_weakening.py --staged --message-file PATH      (what the commit-msg hook runs)

For each commit in base..head (head defaults to HEAD), in `*.rs` files, it finds:
  - a `#[test]` function that is gone (by name, per file; a test that appears in another
    file of the same commit is moved, not gone),
  - a new `#[ignore` (also `cfg_attr(.., ignore)`), a new `#[should_panic` or `#[cfg(..)]` on a test,
  - an assert removed from a helper fn of a test file,
  - the same, when a test is moved to another file and emptied (asserts count across files),
  - (a test that loses its `#[test]` is gone, whatever now has its name; a removed assert is
    excused only by the same assert in a test or in a helper a test calls, not in dead code)
  - an `assert*!` / `prop_assert*!` of a test function that is removed or turned into a comment,
  - an `assert_eq!` / `assert_ne!` of a test function whose expected side (second argument)
    changed.
Each must be named in a trailer of the commit that made it, one per test:
    Test-change: <test name>: <reason>
Exit 1 and `<commit> <file>:<line> <test>: <what>` for each one not named; 0 otherwise.
A merge commit is reported for what the merge itself weakens, such as a test lost in a conflict:
what a side changed before the merge is judged in that side's own commits. With --since-file,
commits made before its date are not checked; a rebase or an amend renews that date. Exit 2 on a
fault of the script. Standard library and `git` only.

Not seen: a `#![cfg(..)]` on a file, a `#[cfg(..)]` on a module, an early `return` in a test.
"""
import argparse
import re
import subprocess
import sys
from collections import Counter
from datetime import datetime

EMPTY_TREE = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
ASSERT_RE = re.compile(r"\b(?:prop_|debug_)?assert(?:_eq|_ne)?!\s*[(\[{]")
FN_RE = re.compile(r"((?:[ \t\r\n]*#\[[^\]]*\])*)[ \t\r\n]*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)")
TEST_ATTR_RE = re.compile(r"#\[\s*(?:\w+::)*test\b")


def git(*args, check=True):
    p = subprocess.run(["git", *args], capture_output=True, text=True, errors="replace")
    if check and p.returncode:
        raise RuntimeError(f"git {' '.join(args)}: {p.stderr.strip()}")
    return p.stdout


TOKEN_RE = re.compile(
    r"""(?P<lc>//[^\n]*)
      |(?P<bc>/\*)
      |(?P<raw>(?<![A-Za-z0-9_])b?r(?P<h>\#*)")
      |(?P<str>b?"(?:[^"\\]|\\.)*")
      |(?P<chr>'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\n])')""",
    re.X | re.S)


def lex(src):
    """-> (code, shape, comments): `code` has comments blanked, `shape` also string contents."""
    code, shape, comments = list(src), list(src), []

    def blank(arr, a, b):
        for k in range(a, b):
            if arr[k] != "\n":
                arr[k] = " "

    pos = 0
    while True:
        m = TOKEN_RE.search(src, pos)
        if not m:
            break
        a, kind = m.start(), m.lastgroup
        if kind == "h":
            kind = "raw"
        if m.group("lc") is not None:
            b = m.end(); comments.append(m.group()); blank(code, a, b); blank(shape, a, b)
        elif m.group("bc") is not None:
            depth, b = 1, a + 2
            while b < len(src) and depth:
                if src.startswith("/*", b): depth += 1; b += 2
                elif src.startswith("*/", b): depth -= 1; b += 2
                else: b += 1
            comments.append(src[a:b]); blank(code, a, b); blank(shape, a, b)
        elif m.group("raw") is not None:
            h = len(m.group("h"))
            end = src.find('"' + "#" * h, m.end())
            b = len(src) if end < 0 else end + 1 + h
            blank(shape, m.end(), max(m.end(), b - 1 - h))
        elif m.group("str") is not None:
            b = m.end(); blank(shape, a + 1, b - 1)
        else:
            b = m.end(); blank(shape, a + 1, b - 1)
        pos = b
    return "".join(code), "".join(shape), comments


def match_close(shape, i, o, c):
    depth = 0
    for j in range(i, len(shape)):
        if shape[j] == o: depth += 1
        elif shape[j] == c:
            depth -= 1
            if depth == 0: return j
    return len(shape) - 1


def norm(s):
    s = re.sub(r"\s+", "", s)
    return re.sub(r",([)\]}])", r"\1", s)


def split_args(inner):
    args, depth, cur = [], 0, []
    for ch in inner:
        if ch in "([{": depth += 1
        elif ch in ")]}": depth -= 1
        if ch == "," and depth == 0:
            args.append("".join(cur)); cur = []
        else:
            cur.append(ch)
    args.append("".join(cur))
    return [a for a in args if a.strip()]


def attr_list(attrs):
    return [norm(x) for x in re.findall(r"#\[[^\]]*\]", attrs)]


def is_ignore(a):
    return a.startswith("#[ignore") or (a.startswith("#[cfg_attr(") and re.search(r"\bignore\b", a))


def parse(src):
    """-> ({name: [ {line, test, attrs, asserts:[(norm, line, macro, args)], span} ]}, comments, code).
    Every fn of the file is listed, `test` tells a `#[test]` from a helper."""
    code, shape, comments = lex(src)
    out = {}
    for m in FN_RE.finditer(shape):
        attrs = m.group(1) or ""
        name = m.group(2)
        open_ = shape.find("{", m.end())
        semi = shape.find(";", m.end())
        if open_ < 0 or (0 <= semi < open_):
            continue
        close = match_close(shape, open_, "{", "}")
        body_code = code[open_:close + 1]
        asserts = []
        for a in ASSERT_RE.finditer(body_code):
            o = a.end() - 1
            pair = {"(": ")", "[": "]", "{": "}"}[body_code[o]]
            e = match_close(body_code, o, body_code[o], pair)
            stmt = body_code[a.start():e + 1]
            macro = body_code[a.start():o].strip().rstrip("!").strip()
            args = [norm(x) for x in split_args(body_code[o + 1:e])]
            line = src.count("\n", 0, open_ + a.start()) + 1
            asserts.append((norm(stmt), line, macro, args))
        out.setdefault(name, []).append({
            "line": src.count("\n", 0, m.start(2)) + 1,
            "test": bool(TEST_ATTR_RE.search(attrs)),
            "attrs": attr_list(code[m.start(1):m.end(1)]),
            "asserts": asserts,
            "span": (open_, close),
            "idents": set(re.findall(r"\w+", body_code)),
        })
    return out, comments, code


def comment_text_in(src, span):
    """Normalised text of the comments inside src[span]."""
    code, _, _ = lex(src)
    a, b = span
    return norm("".join(ch if code[k] == " " and src[k] != " " else " " for k, ch in enumerate(src[a:b + 1], a)))


def attr_findings(o, n, name):
    """New ignore, cfg, cfg_attr or should_panic attributes of a test that was already there
    (o is None for a test that is new: only ignore and should_panic count)."""
    out, old = [], list(o["attrs"]) if o else []
    for a in n["attrs"]:
        if a in old:
            old.remove(a)
            continue
        if is_ignore(a):
            out.append((n["line"], name, "new #[ignore"))
        elif o and (a.startswith(("#[cfg(", "#[cfg_attr(")) and not a.startswith("#[cfg(test)")):
            out.append((n["line"], name, f"new {a} may compile the test out"))
        elif a.startswith("#[should_panic"):
            out.append((n["line"], name, "new #[should_panic"))
    return out


def compare_asserts(o, n, name, new_src):
    """-> (findings, surplus asserts of n). A plain removal has kind 'removed': a later pass
    excuses it when the same assert shows up elsewhere in the diff (a move)."""
    out = []
    pool = list(n["asserts"])
    removed = []
    for a in o["asserts"]:
        hit = next((p for p in pool if p[0] == a[0]), None)
        if hit:
            pool.remove(hit)
        else:
            removed.append(a)
    commented = comment_text_in(new_src, n["span"]) if removed and new_src else ""
    for a in removed:
        twin = next((p for p in pool if p[2] == a[2] and a[2].endswith(("_eq", "_ne")) and len(p[3]) >= 2
                     and len(a[3]) >= 2 and p[3][0] == a[3][0] and p[3][1] != a[3][1]), None)
        if twin:
            pool.remove(twin)
            out.append((a[1], name, f"the expected side of {a[2]}! changed", None))
        elif a[0] in commented:
            out.append((a[1], name, f"{a[2]}! turned into a comment", None))
        else:
            out.append((a[1], name, f"{a[2]}! removed", a[0]))
    return out, pool


def entries(src, test_file):
    """[(name, k, entry)] of the fns this file is checked for: tests, and helpers of a test file."""
    if src is None:
        return []
    return [(name, k, e) for name, es in parse(src)[0].items() for k, e in enumerate(es)
            if e["test"] or test_file]


def is_test_file(path, *srcs):
    return "/tests/" in path or any(s and TEST_ATTR_RE.search(s) for s in srcs)


def pair_up(olds, news):
    """Pair (path, name, k) entries: the same place first, then the same name in another file."""
    key = lambda x: (x[0], x[1], x[2])
    pairs, nmap = [], {key(x): x for x in news}
    rest_o = []
    for o in olds:
        n = nmap.get(key(o))
        if n and o[3]["test"] and not n[3]["test"]:
            n = None  # the test lost its `#[test]`: it is gone, whatever now has its name
        if n:
            del nmap[key(o)]; pairs.append((o, n))
        else: rest_o.append(o)
    rest_n = list(nmap.values())
    gone = []
    for o in rest_o:
        n = next((x for x in rest_n if x[1] == o[1] and x[3]["test"] == o[3]["test"]), None)  # a helper of the name does not excuse a test
        if n:
            rest_n.remove(n); pairs.append((o, n))
        else:
            gone.append(o)
    return pairs, gone, rest_n


def live_names(news):
    """Names of the fns a test reaches: the tests' own, and the helpers they call, over any depth."""
    by_name = {}
    for _, nm, _, e in news:
        by_name.setdefault(nm, []).append(e)
    seen, todo = set(), [e for es in by_name.values() for e in es if e["test"]]
    while todo:
        for ident in todo.pop()["idents"]:
            if ident not in seen and ident in by_name:
                seen.add(ident); todo += by_name[ident]
    return seen


def check_files(files, old_of, new_of):
    """Findings [(path, line, test, what)] of the changed files; old_of/new_of give a path's text."""
    olds, news, srcs = [], [], {}
    for path in files:
        o, n = old_of(path), new_of(path)
        tf = is_test_file(path, o, n)
        srcs[path] = n
        olds += [(path, nm, k, e) for nm, k, e in entries(o, tf)]
        news += [(path, nm, k, e) for nm, k, e in entries(n, tf)]
    pairs, gone, added = pair_up(olds, news)
    found, surplus = [], []
    for (op, name, _, o), (np, _, _, n) in pairs:
        if n["test"]:
            found += [(np, *f, None) for f in attr_findings(o, n, name)]
        f, pool = compare_asserts(o, n, name, srcs[np])
        found += [(op, *x) for x in f]
        surplus += [(p, n) for p in pool]
    for path, name, _, e in gone:
        if e["test"]:
            found.append((path, e["line"], name, "test is gone", None))
        else:
            found += [(path, a[1], name, f"{a[2]}! removed", a[0]) for a in e["asserts"]]
    for path, name, _, e in added:
        if e["test"]:
            found += [(path, *f, None) for f in attr_findings(None, e, name)]
        surplus += [(p, e) for p in e["asserts"]]
    live = live_names(news)  # an assert parked in a helper no test calls excuses nothing
    surplus = [p for p, e in surplus if e["test"] or any(x[1] in live and x[3] is e for x in news)]
    out = []
    for path, line, name, what, key in found:
        hit = next((p for p in surplus if key and p[0] == key), None)
        if hit:
            surplus.remove(hit)
        else:
            out.append((path, line, name, what))
    return list(dict.fromkeys(out))


def trailers(message):
    names = set()
    for line in message.splitlines():
        m = re.match(r"^Test-change:\s*(.+?):\s+(\S.*)$", line)
        if m:
            names.add(m.group(1).strip())
    return names


def named(test, names):
    return test in names or any(x.endswith("::" + test) for x in names)


_BATCH = []


def blob(rev, path):
    """Text of rev:path (rev "" is the index), None if it does not exist. One `git cat-file --batch`."""
    if not _BATCH:
        _BATCH.append(subprocess.Popen(["git", "cat-file", "--batch"], stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE))
    pr = _BATCH[0]
    pr.stdin.write(f"{rev}:{path}\n".encode()); pr.stdin.flush()
    head = pr.stdout.readline().split()
    if len(head) < 3:
        return None
    data = pr.stdout.read(int(head[2]) + 1)[:-1]
    return data.decode(errors="replace")


def check_diff(old_rev, new_rev, names, label, staged=False):
    """Unnamed findings of one diff: [(label, file, line, test, what)]."""
    args = ["diff", "--name-status", "-z", "--no-renames"]
    args += ["--cached", old_rev] if staged else [old_rev, new_rev]
    args += ["--", "*.rs"]
    toks = git(*args).split("\0")
    files, k = [], 0
    while k + 1 < len(toks):
        files.append((toks[k][0], toks[k + 1])); k += 2
    status = {p: st for st, p in files}
    found = check_files(list(status),
                        lambda p: None if status[p] == "A" else blob(old_rev, p),
                        lambda p: None if status[p] == "D" else blob("" if staged else new_rev, p))
    return [(label, p, l, t, w) for p, l, t, w in sorted(found, key=lambda x: (x[0], x[1])) if not named(t, names)]


def parents(rev):
    return git("rev-list", "--parents", "-n", "1", rev).split()[1:]


def merge_findings(sides, new_rev, names, label, staged=False):
    """What a merge of `sides` weakens itself: a change against one side is excused when another
    side made the same change since the two parted; that side's own commits answer for it."""
    out = []
    for side in sides:
        excused = Counter()
        for other in sides:
            if other != side:
                fork = git("merge-base", side, other, check=False).strip() or EMPTY_TREE
                excused.update((t, w) for *_, t, w in check_diff(fork, other, set(), ""))
        for finding in check_diff(side, new_rev, names, label, staged):
            key = finding[3:]
            if excused[key]:
                excused[key] -= 1
            else:
                out.append(finding)
    return list(dict.fromkeys(out))


def check_range(base, head, since=0):
    bad = []
    for c in git("rev-list", "--reverse", f"{base}..{head}").split():
        if int(git("show", "-s", "--format=%ct", c)) < since:
            continue
        names = trailers(git("show", "-s", "--format=%B", c))
        bad += merge_findings(parents(c) or [EMPTY_TREE], c, names, c[:12])
    return bad


def check_staged(message_file):
    sides = [git("rev-parse", "-q", "--verify", "HEAD", check=False).strip() or EMPTY_TREE]
    try:
        sides += open(git("rev-parse", "--git-path", "MERGE_HEAD").strip()).read().split()
    except OSError:
        pass  # not a merge
    names = trailers(open(message_file, errors="replace").read())
    return merge_findings(sides, None, names, "staged", staged=True)


def since_time(path):
    """The Unix time of the first line of the file that is not a comment."""
    for line in open(path):
        line = line.strip()
        if line and not line.startswith("#"):
            return datetime.fromisoformat(line).timestamp()
    raise ValueError(f"{path} names no date")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--base")
    ap.add_argument("--head", default="HEAD")
    ap.add_argument("--since-file", help="a file with one ISO date: commits made before it are not checked")
    ap.add_argument("--staged", action="store_true")
    ap.add_argument("--message-file")
    a = ap.parse_args(argv)
    try:
        if a.staged:
            if not a.message_file:
                ap.error("--staged needs --message-file")
            bad = check_staged(a.message_file)
        elif a.base:
            bad = check_range(a.base, a.head, since_time(a.since_file) if a.since_file else 0)
        else:
            ap.error("--base or --staged is needed")
    except (RuntimeError, OSError, ValueError) as e:
        print(f"check_test_weakening: {e}", file=sys.stderr)
        return 2
    for c, p, l, t, w in bad:
        print(f"{c} {p}:{l} {t}: {w}")
    if bad:
        print("name each test in a trailer of the commit that changed it, one per test:\n"
              "    Test-change: <test name>: <reason>\n"
              "(AGENTS.md, Repository guards)", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
