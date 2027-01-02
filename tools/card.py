#!/usr/bin/env python3
"""One card from the board to the merge, with the same conditions every time (docs/workflow.md).

  tools/card.py start ISSUE SLUG                    worktree and branch from origin/main; ISSUE '-': no issue yet
  tools/card.py check [--wait MINUTES | --anyway]   every CI step that runs here; short result, full log on disk.
                                                    It does not start on a machine that is not ready
  tools/card.py open --title T --body-file F        push and open the pull request
  tools/card.py wait PR                             wait for CI; exit 1 on the first failed check
  tools/card.py merge PR --accepted SHA --rounds N  merge the commit the review accepted, after N review rounds

A step whose condition is not met says why, changes nothing and exits 1. 2 is a usage or tool error.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import metrics  # noqa: E402

ROOT = Path(__file__).resolve().parents[1]
# Ignored files the clean-up may delete with a worktree: build outputs, which can be made again.
BUILD_OUTPUT = {"target", "node_modules", "dist", "dist-ci", "dist-gallery", "build", "pkg", "pkg-node", "pkg-web",
                "__pycache__", ".venv", ".lake", ".pytest_cache", ".vite", ".wrangler", "cache", "test-results",
                "playwright-report", ".DS_Store", "worker-configuration.d.ts", "fullcontrol-gallery.generated.js"}
BUILD_PATHS = {"sdk/ts/wasm", "docs/site/book", "docs/site/.public-docs"}
PASSED = ("SUCCESS", "SKIPPED", "NEUTRAL")
CHECKS = "card-checks.jsonl"   # in the git directory of a worktree: one line a run of `check`
# A definite answer of GitHub. Every other failure of gh may pass, so `wait` asks again until its time is up.
DEFINITE = re.compile(r"HTTP 4\d\d|Could not resolve to a|no pull requests found|gh auth login|not logged in")
GH_TIMEOUT, GH_LAST = 60, 5   # seconds for one gh call; what the last call of `wait` still gets
# What `check` needs to start: free GiB for the tree and for temporary files, a load below this many times the processors.
FREE_GIB, LOAD_PER_CPU, ASK_AGAIN = 20, 2, 30   # the last: seconds between two looks of `--wait`
CLOSES = r"(?im)^\s*(?:closes|fixes) #(\d+)"   # in the description of a pull request


class Refused(Exception):
    pass


def out(*cmd, cwd=ROOT, timeout=None):
    try:
        r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True,
                           timeout=timeout or (GH_TIMEOUT if cmd[0] == "gh" else None))
    except subprocess.TimeoutExpired as e:
        raise RuntimeError(f"{' '.join(cmd[:4])}: no answer in {e.timeout:.0f} s")
    if r.returncode:
        raise RuntimeError(f"{' '.join(cmd[:4])}: {(r.stderr or r.stdout).strip()}")
    return r.stdout.rstrip("\n")


def may_start(cards, issue):
    """Why this card may not start, or None. No issue is the one card the board names before its issue exists."""
    if issue is None:
        rows = [c for c in cards if c["issue"] is None]
        ready = [c for c in rows if c["state"] == "next"]
        if not ready:
            return "no card without an issue is on the board" if not rows else \
                f"the card without an issue is '{rows[0]['state']}' on the board, not next"
        row = ready[0]
    else:
        row = next((c for c in cards if c["issue"] == issue), None)
        if row is None:
            return f"#{issue} is not on the board"
        if row["state"] not in ("next", "running"):
            return f"#{issue} is '{row['state']}' on the board, not next or running"
    for c in cards:
        if c is not row and c["state"] in ("next", "running"):
            name = f"#{c['issue']}" if c["issue"] else "a card without an issue"
            return f"{name} is {c['state']}; one card at a time"
    return None


def body_problems(body):
    want = {"an issue it closes (`Closes #N`)": CLOSES, "a `## Test output` section": r"(?m)^## Test output"}
    return [f"the description lacks {what}" for what, pattern in want.items() if not re.search(pattern, body)]


def check_state(rollup):
    """-> ('failed' | 'pending' | 'passed', names). An empty list is pending: CI has not started."""
    bad, waiting = [], []
    for c in rollup:   # every entry counts, also two of one name: push and pull request run the same jobs
        name, result = c.get("name") or c.get("context"), c.get("conclusion") or c.get("state") or ""
        if c.get("status", "COMPLETED") != "COMPLETED" or result in ("", "PENDING", "EXPECTED"):
            waiting.append(name)
        elif result not in PASSED:
            bad.append(name)
    if bad:
        return "failed", sorted(bad)
    return ("pending", sorted(waiting)) if waiting or not rollup else ("passed", [])


def cannot_pass(pr):
    """Why waiting for this pull request is pointless, or None."""
    if pr["state"] != "OPEN":
        return f"it is {pr['state'].lower()}"
    return "it conflicts with its base branch, so CI does not start" if pr["mergeStateStatus"] == "DIRTY" else None


def to_keep(ignored):
    """Of the ignored paths in a worktree, those that are not build outputs."""
    return [p for p in ignored if Path(p).name not in BUILD_OUTPUT and p.rstrip("/") not in BUILD_PATHS
            and not p.endswith((".pyc", ".tsbuildinfo", ".abi3.so"))]


def may_merge(pr, accepted, recorded):
    """Why this pull request may not be merged, as a list."""
    why = []
    head = pr["headRefOid"]
    if pr["state"] != "OPEN":
        why.append(f"it is {pr['state'].lower()}")
    if pr["baseRefName"] != "main":
        why.append(f"it goes into {pr['baseRefName']}, not main")
    if not re.fullmatch(r"[0-9a-f]{7,40}", accepted) or not head.startswith(accepted):
        why.append(f"the review accepted {accepted}, but its head is {head[:12]}")
    state, names = check_state(pr["statusCheckRollup"])
    if state != "passed":
        why.append(f"checks {state}: {', '.join(names) or 'none started'}")
    if pr["mergeStateStatus"] != "CLEAN":
        why.append(f"GitHub says {pr['mergeStateStatus']}, not CLEAN")
    if not recorded:
        why.append(f"it has no entry in {metrics.RECORDS}")
    return why


def has_record(cards, main, n, body):
    """A record of `cards` names this pull request, or names no number and is of an issue that the description closes.
    One that main holds without a number is of a pull request merged before, and does not count."""
    closed = {int(i) for i in re.findall(CLOSES, body)} - {c["issue"] for c in main if c["pr"] is None}
    return any(c["pr"] == n or (c["pr"] is None and c["issue"] in closed) for c in cards)


def pull_request(n, timeout=None):
    return json.loads(out("gh", "pr", "view", str(n), "--json",
                          "state,headRefOid,headRefName,baseRefName,mergeStateStatus,statusCheckRollup,body", timeout=timeout))


def start(a):
    if not re.fullmatch(r"[a-z0-9]+(-[a-z0-9]+)*", a.slug):
        raise Refused("SLUG is lower-case words joined by '-'")
    out("git", "fetch", "-q", "origin")
    why = may_start(metrics.board(out("git", "show", f"origin/main:{metrics.STATUS}")), a.issue)
    if why:
        raise Refused(why)
    main = Path(out("git", "rev-parse", "--path-format=absolute", "--git-common-dir")).parent
    tree = main.parent / f"{main.name}-wt-{a.slug}"
    if tree.exists():
        raise Refused(f"{tree} exists")
    branch = f"card/{a.slug}" if a.issue is None else f"card/{a.issue}-{a.slug}"
    if out("git", "branch", "--list", branch):
        raise Refused(f"branch {branch} exists")
    if out("git", "ls-remote", "origin", f"refs/heads/{branch}"):
        raise Refused(f"branch {branch} exists on origin")
    out("git", "worktree", "add", "-q", "-b", branch, str(tree), "origin/main")
    print(tree)


def git_dir(tree):
    return Path(out("git", "rev-parse", "--path-format=absolute", "--git-dir", cwd=tree))


def free_bytes(path):
    return shutil.disk_usage(path).free


def load_now():
    """-> (load average of the last minute, or None where the system gives none; processors)"""
    try:
        load = os.getloadavg()[0]
    except (AttributeError, OSError):
        load = None
    return load, os.cpu_count()


def machine():
    """-> (what the log of the checks keeps of the machine, why it is not ready)"""
    free = {folder: free_bytes(folder) >> 30 for folder in (ROOT, Path(tempfile.gettempdir()))}
    load, cpus = load_now()
    why = [f"{gib} GiB free in {folder}, at least {FREE_GIB} are needed" for folder, gib in free.items() if gib < FREE_GIB]
    if load is not None and cpus and load >= LOAD_PER_CPU * cpus:
        why.append(f"load of the last minute {load:.1f} on {cpus} processors, it must be under {LOAD_PER_CPU * cpus}")
    return {"free_gib": min(free.values()), "load": None if load is None else round(load, 1)}, why


def ready_machine(minutes, anyway):
    """The machine as a run starts on it. Waits up to `minutes` for a ready one; refuses another unless `anyway`."""
    end, said = time.monotonic() + minutes * 60, False
    while True:
        figures, why = machine()
        if not why or anyway:
            return figures | {"anyway": bool(why)}
        left = end - time.monotonic()
        if left <= 0:
            raise Refused(f"the machine is not ready: {'; '.join(why)} (--wait MINUTES waits, --anyway starts)")
        if not said:
            print(f"card: the machine is not ready: {'; '.join(why)}; asking again every {ASK_AGAIN} s for {minutes} min",
                  file=sys.stderr, flush=True)
            said = True
        time.sleep(min(ASK_AGAIN, left))


def disk_was_full(lines):
    """Whether what `check_all.py` printed, or the full log of a step it names as failed, says so. It prints only the
    end of such a log."""
    said = "No space left on device"
    if any(said in x for x in lines):
        return True
    for name in (m[1] for x in lines if (m := re.fullmatch(r"FAIL  .*  \((.+\.log)\)", x))):
        try:
            if said in Path(name).read_text(encoding="utf-8", errors="replace"):
                return True
        except OSError:   # the log is gone
            pass
    return False


def check(a):
    figures = ready_machine(a.wait, a.anyway)   # a refused start is no run: nothing is written
    gitdir = git_dir(ROOT)
    log, part = gitdir / "card-check.log", gitdir / f"card-check.{os.getpid()}.log"   # a refused run leaves a running one alone
    line = {"commit": out("git", "rev-parse", "HEAD"), "branch": out("git", "branch", "--show-current"),
            "start": datetime.now(timezone.utc).isoformat(timespec="seconds"), "machine": figures}
    clock, code = time.monotonic(), None
    try:
        with open(part, "w") as f:
            code = subprocess.run([sys.executable, "tools/check_all.py"], cwd=ROOT, stdout=f, stderr=subprocess.STDOUT).returncode
    finally:
        lines = part.read_text(encoding="utf-8", errors="replace").splitlines()
        if code is None or code < 0:
            result = "stopped"
        elif code:
            result = "error" if code == 2 else "failed"   # 2: no step was run
        else:
            result = "passed" if any(x.startswith("check_all: stamp written") for x in lines) else "no-stamp"
        first = next((re.sub(r"^FAIL\s+(\d+s\s+)?", "", x) for x in lines if x.startswith("FAIL")), None)
        if result != "passed" and disk_was_full(lines):
            line["disk_full"] = True
        with open(gitdir / CHECKS, "a+b") as f:
            if f.seek(0, os.SEEK_END):
                f.seek(-1, os.SEEK_END)
                if f.read(1) != b"\n":   # a half-written line stays alone
                    f.write(b"\n")
            line |= {"seconds": int(time.monotonic() - clock), "result": result, "first_failed": first}
            f.write(json.dumps(line).encode() + b"\n")
        os.replace(part, log)
    print("\n".join([x for x in lines if x.startswith("FAIL")] + lines[-2:] + [f"log: {log}"]))
    return code


def open_pr(a):
    body = Path(a.body_file).read_text(encoding="utf-8")
    why = body_problems(body)
    head, branch = out("git", "rev-parse", "HEAD"), out("git", "branch", "--show-current")
    if branch in ("", "main"):
        why.append("this is not a card's branch")
    if out("git", "status", "--porcelain"):
        why.append("the tree has uncommitted changes")
    common = Path(out("git", "rev-parse", "--path-format=absolute", "--git-common-dir"))
    if not (common / "dry-checked" / head).is_file():
        why.append(f"{head[:12]} has no stamp of a passed check: run tools/card.py check")
    if why:
        raise Refused("; ".join(why))
    out("git", "push", "-q", "-u", "origin", branch)
    print(out("gh", "pr", "create", "--base", "main", "--head", branch, "--title", a.title, "--body-file",
              str(Path(a.body_file).resolve())).splitlines()[-1])


def wait(a):
    end = time.monotonic() + a.minutes * 60
    while True:
        try:
            pr = pull_request(a.pr, timeout=min(GH_TIMEOUT, max(GH_LAST, end - time.monotonic())))
        except (RuntimeError, ValueError) as e:
            if DEFINITE.search(str(e)):
                raise
            if time.monotonic() > end:
                raise RuntimeError(f"#{a.pr}: GitHub could not be reached in {a.minutes} min: {e}")
            time.sleep(max(1, min(20, end - time.monotonic())))
            continue
        if cannot_pass(pr):
            raise Refused(f"#{a.pr}: {cannot_pass(pr)}")
        state, names = check_state(pr["statusCheckRollup"])
        if state == "passed":
            blocked = ", but GitHub still blocks the merge (BLOCKED)" if pr["mergeStateStatus"] == "BLOCKED" else ""
            print(f"#{a.pr}: every check passed{blocked}")
            return 0
        if state == "failed" or time.monotonic() > end:
            raise Refused(f"#{a.pr} checks {state}: {', '.join(names) or 'none started'}")
        time.sleep(20)


def worktree_of(branch):
    tree = None
    for line in out("git", "worktree", "list", "--porcelain").splitlines():
        if line.startswith("worktree "):
            tree = line[9:]
        elif line == f"branch refs/heads/{branch}":
            return tree
    return None


def full_checks(branch):
    """The line of the pull request body on the runs of `check` for this branch, or None when there is no log."""
    tree = worktree_of(branch)
    log = git_dir(tree) / CHECKS if tree and Path(tree).is_dir() else None
    if not log or not log.is_file():
        return None
    runs, busy = [], 0
    for n, text in enumerate(log.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
        try:
            run = json.loads(text)
            mine, result = run["branch"] == branch, run["result"]
            not_ready = bool(run.get("disk_full") or run.get("machine", {}).get("anyway"))
        except (ValueError, KeyError, TypeError, AttributeError):   # half written: whose it was is not known, so it is counted
            print(f"card: {log} line {n} cannot be read; counted as a run without a pass", file=sys.stderr)
            mine, result, not_ready = True, "unreadable", False
        if mine and result != "error":
            runs.append(result)
            busy += not_ready and result != "passed"
    return (f"Full-checks: {len(runs)}, {runs.count('passed')} passed"
            + (f", {busy} on a machine that was not ready" if busy else ""))


def merge(a):
    try:
        pr = pull_request(a.pr)
        out("git", "fetch", "-q", "origin", "main", pr["headRefName"])
        cards, main_cards = (json.loads(out("git", "show", f"{at}:{metrics.RECORDS}"))["cards"]
                             for at in (pr["headRefOid"], "origin/main"))
        counted = full_checks(pr["headRefName"])
    except RuntimeError as e:
        raise RuntimeError(f"#{a.pr}: nothing was changed: {e}")
    why = may_merge(pr, a.accepted, has_record(cards, main_cards, a.pr, pr["body"]))
    if a.rounds < 1:
        why.append("--rounds counts the accepting review too, so it is at least 1")
    if why:
        raise Refused(f"#{a.pr} is not merged: " + "; ".join(why))
    body = re.sub(r"(?m)^(Review-rounds|Full-checks):.*\n?", "", pr["body"]).rstrip()
    said = "\n".join(x for x in (f"Review-rounds: {a.rounds}", counted) if x)
    failure = None
    try:
        out("gh", "pr", "edit", str(a.pr), "--body", f"{body}\n\n{said}\n")
        out("gh", "pr", "merge", str(a.pr), "--merge", "--match-head-commit", pr["headRefOid"])
    except RuntimeError as e:
        failure = e
    try:   # a command that failed may still have reached GitHub, so ask
        now = pull_request(a.pr)
    except RuntimeError as e:
        raise RuntimeError(f"#{a.pr}: {failure or e}; whether it is merged is not known: see `gh pr view {a.pr}` before repeating")
    if now["state"] != "MERGED":
        raise RuntimeError(f"#{a.pr} is not merged, it is {now['state'].lower()}; its description may be changed already"
                           + (f": {failure}" if failure else ""))
    if now["headRefOid"] != pr["headRefOid"]:
        raise RuntimeError(f"#{a.pr} is merged at {now['headRefOid'][:12]}, not the accepted commit; nothing was removed")
    if failure:
        print(f"card: {failure}; GitHub says it is merged", file=sys.stderr)
    print(f"#{a.pr} merged")
    clean_up(pr)


def env_files(tree, ignored):
    """The `.env` files inside ignored folders, which `git status` names only as a whole."""
    found = []
    for folder in (p for p in ignored if p.endswith("/")):
        for at, folders, files in os.walk(Path(tree) / folder):
            found += [str((Path(at) / n).relative_to(tree)) for n in folders + files
                      if (n == ".env" or n.startswith(".env.")) and not n.endswith((".example", ".sample", ".template"))]
    return sorted(found)


def hidden_edits(tree):
    """Edited files that `git status` does not show: marked skip-worktree or assume-unchanged."""
    found = []
    for entry in out("git", "ls-files", "-v", "-s", "-z", cwd=tree).split("\0"):
        if not entry:
            continue
        info, path = entry.split("\t", 1)
        tag, mode, sha, _ = info.split()
        if (tag == "S" or tag.islower()) and os.path.lexists(Path(tree) / path):
            if not mode.startswith("100") or out("git", "hash-object", "--", path, cwd=tree) != sha:
                found.append(path)
    return found


def clean_up(pr):
    """Remove the card's worktree and branch, unless something in them exists nowhere else."""
    main = Path(out("git", "rev-parse", "--path-format=absolute", "--git-common-dir")).parent
    tree = worktree_of(pr["headRefName"])
    if tree is None:
        return
    if Path(tree) == main or out("git", "rev-parse", f"refs/heads/{pr['headRefName']}", cwd=main) != pr["headRefOid"]:
        print(f"kept {tree}: it is the main checkout or has other commits")
        return
    status = out("git", "status", "--porcelain", "-z", "--ignored", "--untracked-files=normal", cwd=tree).split("\0")
    ignored = [s[3:] for s in status if s.startswith("!!")]
    left = [s[3:] for s in status if s and not s.startswith("!!")] + to_keep(ignored) + env_files(tree, ignored) + hidden_edits(tree)
    if left:
        print(f"kept {tree}: it holds {', '.join(left[:5])}")
        return
    out("git", "worktree", "remove", tree, cwd=main)
    out("git", "branch", "-D", pr["headRefName"], cwd=main)
    print(f"removed {tree}")


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    s = p.add_subparsers(required=True)
    c = s.add_parser("start"); c.add_argument("issue", type=lambda s: None if s == "-" else int(s)); c.add_argument("slug"); c.set_defaults(run=start)
    c = s.add_parser("check"); c.set_defaults(run=check)
    how = c.add_mutually_exclusive_group()
    how.add_argument("--wait", type=int, default=0, metavar="MINUTES", help="ask every 30 s until the machine is ready")
    how.add_argument("--anyway", action="store_true", help="start at once, also on a machine that is not ready")
    c = s.add_parser("open"); c.add_argument("--title", required=True); c.add_argument("--body-file", required=True); c.set_defaults(run=open_pr)
    c = s.add_parser("wait"); c.add_argument("pr", type=int); c.add_argument("--minutes", type=int, default=60); c.set_defaults(run=wait)
    c = s.add_parser("merge"); c.add_argument("pr", type=int); c.add_argument("--accepted", required=True, metavar="SHA"); c.add_argument("--rounds", type=int, required=True); c.set_defaults(run=merge)
    a = p.parse_args(argv)
    try:
        return a.run(a) or 0
    except Refused as e:
        print(f"card: {e}", file=sys.stderr)
        return 1
    except (OSError, ValueError, KeyError, RuntimeError) as e:
        print(f"card: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
