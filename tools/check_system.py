#!/usr/bin/env python3
"""Check that docs/system.md names only what exists (runs in CI).

  tools/check_system.py [--listed FILE]    FILE: the output of `cargo test ... -- --list 2>&1`

Every row must be readable and complete ("-" is none), its ID unique, the numbering without a gap. A part names
source files that exist. A requirement names Rust tests that exist, are not switched off and assert something,
or open findings, or both. With --listed, cargo has to know each test too, so a file or module that is not built
is noticed. A finding that is fixed must leave the row, so whoever fixes it has to say which test holds the rule
from then on.
Whether a named test really covers the rule is for the reviewer: this tool cannot tell.
Exit: 0 ok, 1 a check failed, 2 usage or environment error.
"""
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import metrics  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
STATUSES = ("supported", "frozen", "deferred")
PARTS = ("import", "resolve", "simulate", "verify", "optimise", "emit", "rewrite", "CLI", "SDK")
SKIP = re.compile(r"""//[^\n]*|(?<![\w])b?r(\#*)".*?"\1|"(?:\\.|[^"\\])*"|'(?:\\.[^']*|[^'\\])'|/\*""", re.S)
HARMLESS = ("test", "allow(", "expect(", "should_panic")   # any other attribute may switch the test off


def code(source):
    """`source` without comments and without the contents of its strings."""
    out, at = [], 0
    while m := SKIP.search(source, at):
        out.append(source[at:m.start()])
        at = m.end()
        if m[0] == "/*":
            depth = 1
            while depth and (n := re.compile(r"/\*|\*/").search(source, at)):
                depth += 1 if n[0] == "/*" else -1
                at = n.end()
            if depth:
                at = len(source)
        out.append('""' if '"' in m[0] else " ")
    return "".join(out) + source[at:]


def runs(source, name):
    """Whether `source` has a `#[test]` function `name` that nothing switches off and that asserts something."""
    source = code(source)
    m = re.search(rf"((?:#\s*\[[^\[\]]*\]\s*)+)(?:pub(?:\([^)]*\))?\s+)?fn\s+{re.escape(name)}\s*\(\s*\)[^{{;]*\{{", source)
    if not m:
        return False
    attributes = ["".join(a.split()) for a in re.findall(r"#\s*\[([^\[\]]*)\]", m[1])]
    if "test" not in attributes or not all(a.startswith(HARMLESS) for a in attributes):
        return False
    depth, end = 1, m.end()
    while depth and end < len(source):
        depth += {"{": 1, "}": -1}.get(source[end], 0)
        end += 1
    return re.search(r"assert|panic|refuses|unwrap_err|expect_err", source[m.end():end]) is not None


def listed(text):
    """-> {file as cargo names it: test names}; unit tests of every crate are together under `src`"""
    out, file = {}, None
    for line in re.sub(r"\x1b\[[0-9;]*m", "", text).splitlines():   # cargo colours its output in CI
        if m := re.match(r"\s*Running (unittests )?(\S+) \(", line):
            file = "src" if m[1] else m[2]
        elif (m := re.fullmatch(r"(\S+): test", line)) and file:
            out.setdefault(file, set()).add(m[1])
    return out


def is_listed(built, file, name):
    inside = file.split("/", 1)[1]   # without the crate
    if not inside.startswith("src/"):
        return name in built.get(inside, ())
    module = re.sub(r"(^|/)(lib|main|mod)$", "", inside[4:-3]).replace("/", "::")
    return any(t.startswith(module) and t.split("::")[-1] == name for t in built.get("src", ()))


def names(cell, pattern):
    """-> (the comma-separated names that match, what is in the cell besides)"""
    parts = [p.strip() for p in cell.split(",")] if cell != "-" else []
    return [p for p in parts if re.fullmatch(pattern, p)], [p for p in parts if not re.fullmatch(pattern, p)]


def mixed(text):
    """Rows that stand in the table of another kind: a table is of the kind of its first row."""
    out, kind = [], None
    for _, cells in metrics.split(text):
        if not cells:
            kind = None
        elif metrics.is_row(cells, metrics.ITEM):
            kind = kind or cells[0].split("-")[0]
            if not cells[0].startswith(kind + "-"):
                out.append(f"{cells[0]} stands in the table of {kind}")
    return out


def problems(text, log, root, built=None):
    out = [f"a table row is not understood: {x}" for x in metrics.unread(text, metrics.ITEM)] + mixed(text)
    rows = metrics.table(text, metrics.ITEM)
    ids = [r[0] for r in rows]
    out += [f"{i} is used twice" for i in sorted({i for i in ids if ids.count(i) > 1})]
    out += [f"{metrics.SYSTEM} has no {k} row" for k in ("SYS", "ST", "REQ") if not any(i.startswith(k + "-") for i in ids)]
    if "<!--" in text or "```" in text:
        out.append(f"{metrics.SYSTEM} has a comment or a code block, which can hide a row")
    said = re.search(r"(?m)^Rows: (\d+) SYS, (\d+) ST, (\d+) REQ\.$", text)
    if not said:
        out.append(f"{metrics.SYSTEM} does not say how many rows it has")
    if not out:   # a row that was not read would be reported again by everything that refers to it
        out += [f"{i} is not defined" for i in sorted(set(re.findall(r"\b(?:SYS|ST|REQ)-\d+\b", text)) - set(ids))]
        for k, n in zip(("SYS", "ST", "REQ"), said.groups()):
            have = [i for i in ids if i.startswith(k + "-")]
            out += [f"{k}-{n:02} is missing: the numbering has no gaps" for n in range(1, len(have) + 1) if f"{k}-{n:02}" not in have]
            if int(n) != len(have):
                out.append(f"{metrics.SYSTEM} says {n} {k} rows, there are {len(have)}")
    built = None if built is None else listed(built)
    if built == {}:
        return ["the output of cargo lists no test"]
    state = {f["id"]: f["state"] for f in metrics.findings(log)}
    for row in rows:
        i = row[0]
        if "" in row:
            out.append(f"{i} has an empty cell")
            continue
        if i.startswith("SYS-"):
            files = re.findall(r"`([^`]+)`", row[4])
            if row[5] not in STATUSES:
                out.append(f"{i}: unknown status '{row[5]}'")
            if not files:
                out.append(f"{i} names no source file")
            out += [f"{i}: {f} does not exist" for f in files if not ((root / f).exists() or (root / "crates/core/src" / f).exists())]
        if i.startswith("REQ-"):
            if row[1] == "-":
                out.append(f"{i} has no rule")
            parts = names(row[2], "|".join(PARTS))
            out += [f"{i}: '{x}' is not a part, but one of {', '.join(PARTS)}" for x in parts[1]]
            if parts == ([], []):
                out.append(f"{i} names no part")
            out += [f"{i}: '{x}' is not a state" for x in names(row[3], r"ST-\d+")[1]]
            tests, rest = names(row[4], r"`[\w/.-]+\.rs::\w+`")
            out += [f"{i}: '{x}' is not a test, write `core/tests/file.rs::name`" for x in rest]
            for test in tests:
                file, name = test.strip("`").split("::")
                path = root / "crates" / file
                if ".." in file or not path.is_file():
                    out.append(f"{i}: crates/{file} does not exist")
                elif not runs(path.read_text(encoding="utf-8"), name):
                    out.append(f"{i}: {name} is not a test that runs in crates/{file}")
                elif built is not None and not is_listed(built, file, name):
                    out.append(f"{i}: cargo does not list {name} in crates/{file}")
            found, rest = names(row[5], r"F\d+")
            out += [f"{i}: '{x}' is not a finding" for x in rest]
            out += [f"{i}: {f} is not in {metrics.FINDINGS}" if f not in state else f"{i}: {f} is {state[f]}, not open"
                    for f in found if state.get(f) != "open"]
            if row[4] == row[5] == "-":
                out.append(f"{i} names neither a test nor an open finding")
    return out


def main(argv, root=ROOT):
    if argv and (len(argv) != 2 or argv[0] != "--listed"):
        print(__doc__, file=sys.stderr)
        return 2
    try:
        text, log = ((root / name).read_text(encoding="utf-8") for name in (metrics.SYSTEM, metrics.FINDINGS))
        built = Path(argv[1]).read_text(encoding="utf-8") if argv else None
        bad = problems(text, log, root, built)
    except (OSError, ValueError) as e:
        print(f"check_system: {type(e).__name__}: {e}", file=sys.stderr)
        return 2
    for b in bad:
        print(f"check_system: {b}", file=sys.stderr)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
