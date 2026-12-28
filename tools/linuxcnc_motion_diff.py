#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Compare what LinuxCNC does with a CNC program before and after `rewrite-gcode`.

For each `NAME.ngc` in conformance/cnc-rewrite, LinuxCNC interprets it and its rewrite
`NAME.safe.ngc`. Both must give the same machine operations: the same path at the same feed, rapid
where it was rapid, with spindle, coolant, tool changes and offsets at the same places. Only these
differences are allowed: straight moves split or joined along one line, moves of no length, a mode
set to the value it already has, and rounding up to TOLERANCE.

    tools/linuxcnc_motion_diff.py            all pairs, through tools/linuxcnc_check.sh
    tools/linuxcnc_motion_diff.py A B        two files of canonical output (rs274's third argument)

Exit: 0 same motion, 1 a difference or a program LinuxCNC refuses, 2 a fault of the setup.
"""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PAIRS = ROOT / "conformance/cnc-rewrite"
TOLERANCE = 0.002  # mm: rs274 prints four decimals and the rewriter rounds to three or four
FEED_TOLERANCE = 0.01  # mm/min
MM = {"CANON_UNITS_MM": 1.0, "CANON_UNITS_INCHES": 25.4, "CANON_UNITS_CM": 10.0}
IGNORED = {"COMMENT", "MESSAGE", "ON_RESET"}
OP = re.compile(r"^\s*\d+ N\S* ([A-Z][A-Z0-9_]*)\((.*)\)\s*$")


def close(a, b, tolerance=TOLERANCE):
    return len(a) == len(b) and all(abs(x - y) <= tolerance for x, y in zip(a, b))


def on_segment(a, b, c):
    """Whether b lies on the straight way from a to c, so that a-b-c and a-c are one path."""
    ac = [z - x for x, z in zip(a, c)]
    ab = [y - x for x, y in zip(a, b)]
    length = sum(d * d for d in ac)
    if length == 0:
        return False
    t = sum(p * q for p, q in zip(ab, ac)) / length
    return 0 <= t <= 1 and close(ab, [t * d for d in ac])


def operations(text):
    """The canonical output as comparable events: ("G0"|"G1"|"ARC", feed, numbers) or (name, args)."""
    events, state = [], {}
    unit, feed, inverse, at = 1.0, None, False, None
    offsets = {}
    line = None  # the points of the straight move being joined: its start and its end
    for raw in text.splitlines():
        if not raw.strip():
            continue
        match = OP.match(raw)
        if not match:
            raise ValueError(f"not canonical output: {raw!r}")
        name, args = match.group(1), match.group(2)
        if name in IGNORED:
            continue
        if name == "USE_LENGTH_UNITS":
            unit = MM[args]
            continue  # a unit only scales the numbers that follow
        numbers = [float(n) for n in re.findall(r"-?\d+(?:\.\d+)?", args)]
        if name == "SET_FEED_RATE":
            feed = numbers[0] * (1 if inverse else unit)
            continue  # reported with the moves that use it
        if name in ("STRAIGHT_FEED", "STRAIGHT_TRAVERSE"):
            to = [n * unit for n in numbers[:3]] + numbers[3:]
            kind, rate = ("G1", feed) if name == "STRAIGHT_FEED" else ("G0", None)
            if at is not None and close(at, to):
                continue
            last = events[-1] if events else None
            if line and last[:2] == (kind, rate) and not inverse and on_segment(line[0], line[1], to):
                events[-1], line = (kind, rate, to), (line[0], to)
            else:
                events.append((kind, rate, to))
                line = (at, to) if at is not None else None
            at = to
            continue
        if name == "ARC_FEED":
            # first end, second end, first centre, second centre, turns, end along the axis, rotary
            scaled = [n * unit for n in numbers[:4]] + numbers[4:5] + [numbers[5] * unit] + numbers[6:]
            events.append(("ARC", feed, scaled, state.get("SELECT_PLANE")))
            first, second, along, rotary = scaled[0], scaled[1], scaled[5], scaled[6:]
            at = {"CANON_PLANE_XY": [first, second, along], "CANON_PLANE_XZ": [second, along, first],
                  "CANON_PLANE_YZ": [along, first, second]}[state["SELECT_PLANE"]] + rotary
            line = None
            continue
        if name == "SET_FEED_MODE":
            inverse = numbers[-1] != 0
        if name in ("SET_G5X_OFFSET", "SET_G92_OFFSET"):
            first = 1 if name == "SET_G5X_OFFSET" else 0
            new = [n * (unit if i < 3 else 1) for i, n in enumerate(numbers[first:])]
            old = offsets.get(name, [0.0] * len(new))
            offsets[name] = new
            if at is not None:  # the same place has other coordinates now
                at = [a + o - n for a, o, n in zip(at, old, new)]
            args = (*numbers[:first], *(round(n, 3) for n in new))
        if name.startswith(("SET_", "SELECT_PLANE", "USE_")):
            if state.get(name) == args:
                continue
            state[name] = args
            if name == "SELECT_PLANE":
                continue  # reported with the arcs that use it
            if name == "SET_XY_ROTATION":
                at = None  # as for an offset, but not worth computing
        events.append((name, args))
        line = None
    return events


def same(a, b):
    if a[0] != b[0] or len(a) != len(b):
        return False
    if a[0] not in ("G0", "G1", "ARC"):
        return a == b
    feeds = (a[1] is None and b[1] is None) or (
        a[1] is not None and b[1] is not None and abs(a[1] - b[1]) <= FEED_TOLERANCE)
    return feeds and close(a[2], b[2]) and a[3:] == b[3:]


def difference(before, after):
    """The first difference between two canonical outputs, or None."""
    a, b = operations(before), operations(after)
    if not any(e[0] in ("G0", "G1", "ARC") for e in a):
        return "the source has no motion"
    for i in range(max(len(a), len(b))):
        x, y = (a[i] if i < len(a) else None), (b[i] if i < len(b) else None)
        if x is None or y is None or not same(x, y):
            return f"operation {i + 1}: source {x}, rewrite {y}"
    return None


def main(argv):
    if len(argv) == 2:
        found = difference(*(Path(p).read_text() for p in argv))
        print(found or "same motion")
        return int(found is not None)
    if argv:
        print(__doc__, file=sys.stderr)
        return 2
    sources = sorted(p for p in PAIRS.glob("*.ngc") if not p.name.endswith(".safe.ngc"))
    if not sources:
        print(f"no programs in {PAIRS}", file=sys.stderr)
        return 2
    rewrites = [p.with_suffix(".safe.ngc") for p in sources]
    # Inside the repository, because on macOS the interpreter's guest sees nothing else.
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / "target") as out:
        run = subprocess.run([str(ROOT / "tools/linuxcnc_check.sh"), "--out", out, *map(str, sources + rewrites)],
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if run.returncode:
            print(run.stdout, end="")
            return run.returncode
        bad = 0
        for source, rewrite in zip(sources, rewrites):
            found = difference(*((Path(out) / f"{p.name}.canon").read_text() for p in (source, rewrite)))
            print(f"{'DIFFERENT' if found else 'same'}: {source.name}" + (f": {found}" if found else ""))
            bad += found is not None
    print(f"{len(sources) - bad} of {len(sources)} rewritten programs move as their source does")
    return int(bad > 0)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
