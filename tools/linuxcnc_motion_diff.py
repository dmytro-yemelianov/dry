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
FEED_TOLERANCE_PER_REV = 0.0001  # mm/rev
MM = {"CANON_UNITS_MM": 1.0, "CANON_UNITS_INCHES": 25.4, "CANON_UNITS_CM": 10.0}
IGNORED = {"COMMENT", "MESSAGE", "ON_RESET"}
# Operations whose numbers do not depend on the unit, compared as printed. One that is not handled
# below and not listed here is an error: probing, threading and splines carry lengths, and compared
# as text a wrong unit would pass.
PLAIN = set("""
    SET_FEED_REFERENCE SET_FEED_MODE SELECT_PLANE SET_XY_ROTATION SET_SPINDLE_MODE SET_SPINDLE_SPEED
    START_SPINDLE_CLOCKWISE START_SPINDLE_COUNTERCLOCKWISE STOP_SPINDLE_TURNING ORIENT_SPINDLE
    FLOOD_ON FLOOD_OFF MIST_ON MIST_OFF SELECT_TOOL START_CHANGE CHANGE_TOOL CHANGE_TOOL_NUMBER DWELL
    ENABLE_FEED_OVERRIDE DISABLE_FEED_OVERRIDE ENABLE_SPEED_OVERRIDE DISABLE_SPEED_OVERRIDE
    ENABLE_ADAPTIVE_FEED DISABLE_ADAPTIVE_FEED ENABLE_FEED_HOLD DISABLE_FEED_HOLD
    PALLET_SHUTTLE PROGRAM_STOP OPTIONAL_PROGRAM_STOP PROGRAM_END
""".split())
SCALED = {"SET_MOTION_CONTROL_MODE", "SET_NAIVECAM_TOLERANCE", "SET_G5X_OFFSET", "SET_G92_OFFSET",
          "USE_TOOL_LENGTH_OFFSET"}
OP = re.compile(r"^\s*\d+ N\S*\s+([A-Z][A-Z0-9_]*)\((.*)\)\s*$")


def close(a, b, tolerance=TOLERANCE):
    return len(a) == len(b) and all(abs(x - y) <= tolerance for x, y in zip(a, b))


def one_line(points):
    """Whether the points lie on the straight way from the first to the last, in that order."""
    start, end = points[0], points[-1]
    way = [z - x for x, z in zip(start, end)]
    length = sum(d * d for d in way)
    if length == 0:
        return False
    before = 0.0
    for point in points[1:-1]:
        step = [y - x for x, y in zip(start, point)]
        t = sum(p * q for p, q in zip(step, way)) / length
        if not (before <= t <= 1 and close(step, [t * d for d in way])):
            return False
        before = t
    return True


def same_feed(a, b, per_rev):
    if a is None or b is None:
        return a is b
    return abs(a - b) <= (FEED_TOLERANCE_PER_REV if per_rev else FEED_TOLERANCE)


def operations(text):
    """The canonical output as comparable events: a move ("G0"|"G1"|"ARC", (feed, per_rev), numbers)
    or another operation (name, args)."""
    events, state = [], {"SELECT_PLANE": "CANON_PLANE_XY"}  # rs274 does not print the default plane
    unit, feed, per_rev, at = 1.0, None, False, None
    offsets = {}
    line = None  # every point of the straight move being joined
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
            feed = numbers[0] * unit  # for G93, rs274 has worked out the feed of each move
            continue  # reported with the moves that use it
        if name in ("STRAIGHT_FEED", "STRAIGHT_TRAVERSE"):
            to = [n * unit for n in numbers[:3]] + numbers[3:]
            kind, rate = ("G1", (feed, per_rev)) if name == "STRAIGHT_FEED" else ("G0", (None, False))
            if at is not None and close(at, to):
                continue
            last = events[-1] if events else None
            if (line and last[0] == kind and last[1][1] == rate[1] and same_feed(last[1][0], rate[0], per_rev)
                    and one_line([*line, to])):
                events[-1] = (kind, last[1], to)
                line.append(to)
            else:
                events.append((kind, rate, to))
                line = [at, to] if at is not None else None
            at = to
            continue
        if name == "ARC_FEED":
            # first end, second end, first centre, second centre, turns, end along the axis, rotary
            scaled = [n * unit for n in numbers[:4]] + numbers[4:5] + [numbers[5] * unit] + numbers[6:]
            events.append(("ARC", (feed, per_rev), scaled, state.get("SELECT_PLANE")))
            first, second, along, rotary = scaled[0], scaled[1], scaled[5], scaled[6:]
            at = {"CANON_PLANE_XY": [first, second, along], "CANON_PLANE_XZ": [second, along, first],
                  "CANON_PLANE_YZ": [along, first, second]}[state["SELECT_PLANE"]] + rotary
            line = None
            continue
        if name not in PLAIN | SCALED:
            raise ValueError(f"cannot compare {name}")
        if name == "SET_SPINDLE_MODE" and any(numbers[1:]):
            raise ValueError("cannot compare a constant surface speed")
        if name == "SET_FEED_MODE":
            per_rev = numbers[-1] != 0  # G95; rs274 prints the same for G93 as for G94
        if name in ("SET_MOTION_CONTROL_MODE", "SET_NAIVECAM_TOLERANCE"):
            args = (args.split(",")[0] if "CANON" in args else "", *(round(n * unit, 4) for n in numbers))
        if name in ("SET_G5X_OFFSET", "SET_G92_OFFSET"):
            first = 1 if name == "SET_G5X_OFFSET" else 0
            new = [n * (unit if i < 3 else 1) for i, n in enumerate(numbers[first:])]
            old = offsets.get(name, [0.0] * len(new))
            offsets[name] = new
            if float(state.get("SET_XY_ROTATION", "0")):
                at = None  # the shift is along the turned axes; not worth computing
            if at is not None:  # the same place has other coordinates now
                at = [a + o - n for a, o, n in zip(at, old, new)]
            args = (*numbers[:first], *(round(n, 3) for n in new))
        if name == "USE_TOOL_LENGTH_OFFSET":  # X Y Z, A B C, U V W
            args = tuple(round(n * (1 if 3 <= i < 6 else unit), 3) for i, n in enumerate(numbers))
        if name.startswith(("SET_", "SELECT_PLANE", "USE_")):
            if state.get(name) == args:
                continue
            state[name] = args
            if name == "SELECT_PLANE":
                continue  # reported with the arcs that use it
            if name in ("SET_XY_ROTATION", "USE_TOOL_LENGTH_OFFSET"):
                at = None  # as for an offset, but not worth computing
        events.append((name, args))
        line = None
    return events


def same(a, b):
    if a[0] != b[0] or len(a) != len(b):
        return False
    if a[0] not in ("G0", "G1", "ARC"):
        return a == b
    (feed_a, per_rev), (feed_b, per_rev_b) = a[1], b[1]
    return per_rev == per_rev_b and same_feed(feed_a, feed_b, per_rev) and close(a[2], b[2]) and a[3:] == b[3:]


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
