#!/usr/bin/env python3
"""Check that docs/system.md names only what exists (runs in CI).

  tools/check_system.py

Every row must be readable and its ID unique. A part names source files that exist. A requirement names Rust
tests that exist and run, or open findings, or both. A finding that is fixed must leave the row, so whoever
fixes it has to say which test holds the rule from then on.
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


def runs(source, name):
    """Whether `source` has a `#[test]` function `name` that is not ignored."""
    lines = source.splitlines()
    for i, line in enumerate(lines):
        if not re.match(rf"\s*(pub )?fn {re.escape(name)}\(", line):
            continue
        above = []
        for before in reversed(lines[:i]):
            if not re.match(r"\s*(#\[|//)", before):
                break
            above.append(before.strip())
        if "#[test]" in above and not any(a.startswith("#[ignore") for a in above):
            return True
    return False


def names(cell, pattern):
    """-> (the comma-separated names that match, what is in the cell besides)"""
    parts = [p.strip() for p in cell.split(",")] if cell else []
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


def problems(text, log, root):
    out = [f"a table row is not understood: {x}" for x in metrics.unread(text, metrics.ITEM)] + mixed(text)
    rows = metrics.table(text, metrics.ITEM)
    ids = [r[0] for r in rows]
    out += [f"{i} is used twice" for i in sorted({i for i in ids if ids.count(i) > 1})]
    out += [f"{metrics.SYSTEM} has no {k} row" for k in ("SYS", "ST", "REQ") if not any(i.startswith(k + "-") for i in ids)]
    if not out:   # a row that was not read would be reported again by everything that refers to it
        out += [f"{i} is not defined" for i in sorted(set(re.findall(r"\b(?:SYS|ST|REQ)-\d+\b", text)) - set(ids))]
    state = {f["id"]: f["state"] for f in metrics.findings(log)}
    for row in rows:
        i = row[0]
        if i.startswith("SYS-"):
            files = re.findall(r"`([^`]+)`", row[4])
            if row[5] not in STATUSES:
                out.append(f"{i}: unknown status '{row[5]}'")
            if not files:
                out.append(f"{i} names no source file")
            out += [f"{i}: {f} does not exist" for f in files if not ((root / f).exists() or (root / "crates/core/src" / f).exists())]
        if i.startswith("REQ-"):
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
            found, rest = names(row[5], r"F\d+")
            out += [f"{i}: '{x}' is not a finding" for x in rest]
            out += [f"{i}: {f} is not in {metrics.FINDINGS}" if f not in state else f"{i}: {f} is {state[f]}, not open"
                    for f in found if state.get(f) != "open"]
            if not row[4] and not row[5]:
                out.append(f"{i} names neither a test nor an open finding")
    return out


def main(argv, root=ROOT):
    if argv:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        text, log = ((root / name).read_text(encoding="utf-8") for name in (metrics.SYSTEM, metrics.FINDINGS))
        bad = problems(text, log, root)
    except (OSError, ValueError) as e:
        print(f"check_system: {type(e).__name__}: {e}", file=sys.stderr)
        return 2
    for b in bad:
        print(f"check_system: {b}", file=sys.stderr)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
