#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Compare how Klipper understands printer G-code before and after `rewrite-gcode --mode safe`.

Every slicer file in conformance/slicer-corpus is rewritten, and Klipper reads both files. The nozzle must
follow the same path with the same filament and speed, and every other command (homing, heating, fan,
waits, also those Klipper does not know) must stand unchanged at the same place of the path, with the same
modes and feed in force. Only one
difference is allowed: moves split or joined along one line with the same filament per mm. Each run also
rewrites motion wrongly on purpose (CONTROLS) and fails if Klipper's reading does not show it.

    tools/klipper_motion_diff.py DRY      DRY is the dry binary to check; Linux only

What a command does that Klipper does not know, such as Bambu's, is not checked, only that it is kept.
Klipper reads an arc as chords of 0.02 mm or, for the last ones, a little more.
Exit: 0 same motion, 1 a difference or a file Klipper refuses, 2 a fault of the setup.
"""
import json
import math
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CORPUS = ROOT / "conformance/slicer-corpus"
TOLERANCE = 0.002  # mm, of the position at any point; the rewriter writes three decimals
FILAMENT_TOLERANCE = 0.0005  # mm in one line
DRIFT_TOLERANCE = 0.005  # mm of filament since the start of the file
SPEED_TOLERANCE = 0.01  # mm/s
# Bambu's `M221 S;` (save the endstop state) has no value, and Klipper stops at it. It gets a name Klipper
# does not know, so that it is still compared.
BAMBU_ONLY = re.compile(r"^M221 S(?=[ \t]*(;|$))", re.M)
MOVE = re.compile(r"^G0?[0-3](?![\d.])")
MODES = {"G20": {"unit": "inch"}, "G21": {"unit": "mm"}, "M82": {"e": "abs"}, "M83": {"e": "rel"},
         # In Marlin these set the filament mode too; in Klipper they do not.
         "G90": {"xyz": "abs", "marlin_e": "abs"}, "G91": {"xyz": "rel", "marlin_e": "rel"}}
# After any other command (a tool change, or one Klipper does not know) the head may be elsewhere.
HEAD_STAYS = set("""
    G4 G28 G92 M17 M73 M104 M105 M106 M107 M109 M117 M140 M190 M201 M203 M204 M205 M220 M221 M400 M900
""".split())
AT_START = {"unit": "mm", "xyz": "abs", "e": "abs", "marlin_e": "abs", "feed": None}  # both firmwares
HEAD = "G21\nG90\nM83\nG28\nG1 Z0.2 F600\nG1 X10 Y10 F6000\n"
# name: (source, a wrong rewrite of it); v0.12.0 made the first three
CONTROLS = {
    "a lift after homing is lost": (HEAD + "G28 X\nG1 Z5 F600\nG1 X50 F6000\n", HEAD + "G28 X\nG1 X50 Z5 F6000\n"),
    "a corner becomes an arc": (HEAD + "G1 X30 E1 F1200\nG1 Y30 E1\n", HEAD + "G3 X30 Y30 I0 J20 E2 F1200\n"),
    "part of a retraction is lost": (HEAD + "G1 X30 E1 F1200\nG1 E-.8 F1800\nG1 X50 F6000\nG1 E.8 F1800\n",
                                     HEAD + "G1 X30 E1 F1200\nG1 E-.4 F1800\nG1 X50 F6000\nG1 E.8 F1800\n"),
    "two beads are averaged": (HEAD + "G1 X20 E.2 F1200\nG1 X30 E.6\n", HEAD + "G1 X30 E.8 F1200\n"),
    "a speed changes": (HEAD + "G1 X20 E.2 F1200\n", HEAD + "G1 X20 E.2 F1300\n"),
    "a nozzle target moves": (HEAD + "G1 X20 E.2 F1200\nM104 S200\nG1 X30 E.2\n",
                              HEAD + "M104 S200\nG1 X20 E.2 F1200\nG1 X30 E.2\n"),
    "homing is lost": (HEAD + "G1 X20 E.2 F1200\n", HEAD.replace("G28\n", "") + "G1 X20 E.2 F1200\n"),
    "a relative mode is lost before a command Klipper does not know": (
        HEAD + "G91\nG380 S2 Z30 F300\nG90\nG1 X20 E.2 F1200\n", HEAD + "G380 S2 Z30 F300\nG1 X20 E.2 F1200\n"),
    "a move to zero after homing is lost": (HEAD + "G28 Z\nG1 Z0 F600\n", HEAD + "G28 Z\nG1 F600\n"),
    "a word Klipper ignores is lost": (HEAD + "G1 X20 E.2 F1200 S255\n", HEAD + "G1 X20 E.2 F1200\n"),
    "filament moves under Marlin's absolute mode": (
        HEAD + "G90\nM83\nG1 E5 F200\nM82\n", HEAD + "M83\nG90\nG1 E5 F200\nM82\n"),
    "a return after a tool change is lost": (
        HEAD + "G1 X54 F6000\nT1\nG1 X54\nG1 Y20\n", HEAD + "G1 X54 F6000\nT1\nG1 Y20\n"),
    "a tiny arc becomes a line": (HEAD + "G3 X10.12 Y10 I.06 J0 E.01\n", HEAD + "G1 X10.12 Y10 E.01\n"),
    "a shallow arc becomes a line": (HEAD + "G3 X110 Y10 I50 J2499.5 E4 F1200\n", HEAD + "G1 X110 Y10 E4 F1200\n"),
    "a small rise in every move": (HEAD + "G91\nG1 F1200\n" + "G1 X.1 E.004\n" * 100,
                                   HEAD + "G91\nG1 F1200\n" + "G1 X.1 Z.0019 E.004\n" * 100),
}


def events(source, trace):
    """What Klipper made of the file: (start, end, speed) for a move, a string for another command."""
    lines, out, modes, unsure = [], [], dict(AT_START), set()
    for value in map(json.loads, trace.splitlines()):
        if isinstance(value, list):
            start, end, speed = value
            if math.dist(start, end) > 1e-7:
                out.append((start, end, speed))
            continue
        lines.append(value)
        command = re.sub(r"^N\d+ *", "", " ".join(value.split(";")[0].upper().split()))
        if command in MODES:
            modes.update(MODES[command])
            if "e" in MODES[command]:
                modes["marlin_e"] = modes["e"]
        elif MOVE.match(command):
            stated = {word[0] for word in command.split()[1:]}
            if "E" in stated and modes["e"] != modes["marlin_e"]:
                out.append("filament moves in a mode that Klipper and Marlin understand differently")
            if unsure & stated:
                out.append(f"{sorted(unsure & stated)} is stated again")
                unsure -= stated
            for word in command.split()[1:]:
                if word[0] == "F":
                    modes["feed"] = float(word[1:])
                elif word[0] not in "XYZEIJKR":
                    out.append(f"{word} on a move")  # Klipper takes no notice of it; another firmware may
        elif command:
            out.append(f"{command} {modes}")  # it may depend on them
            if command.split()[0] not in HEAD_STAYS:
                unsure = {"X", "Y", "Z"}
    if lines != [line.strip() for line in source.split("\n") if line.strip()]:
        raise ValueError(f"Klipper read {len(lines)} lines, and they are not those of the file")
    return [*out, f"the end {modes}"]


def on_the_way(line, start, end):
    """The part of the line `line[0]` to `line[1]` at which the move start-end ends, or None if it leaves it."""
    way = [q - p for p, q in zip(line[0], line[1])]
    length = math.hypot(*way[:3])

    def part(point):
        step = [q - p for p, q in zip(line[0], point)]
        if length > TOLERANCE:
            t = sum(p * q for p, q in zip(step[:3], way[:3])) / length**2
        else:
            t = step[3] / way[3] if way[3] else 0.0
        slack = TOLERANCE / length if length > TOLERANCE else FILAMENT_TOLERANCE / abs(way[3]) if way[3] else 0.0
        near = (math.dist(step[:3], [t * w for w in way[:3]]) <= TOLERANCE
                and abs(step[3] - t * way[3]) <= FILAMENT_TOLERANCE + min(slack * abs(way[3]), DRIFT_TOLERANCE))
        return t if near and -slack <= t <= 1 + slack else None

    first, last = part(start), part(end)
    return last if first is not None and last is not None and last > first else None


def same_place(a, b):
    return math.dist(a[:3], b[:3]) <= TOLERANCE and abs(a[3] - b[3]) <= DRIFT_TOLERANCE


def difference(before, after):
    """The first difference between two lists of events, or None."""
    if not any(isinstance(e, tuple) for e in before):
        return "the source has no motion"
    i = j = 0
    while i < len(before) and j < len(after):
        a, b = before[i], after[j]
        where = f"event {i + 1} of the source, {j + 1} of the rewrite"
        if isinstance(a, str) or isinstance(b, str):
            if a != b:
                return f"{a} became {b}: {where}"
            i, j = i + 1, j + 1
            continue
        if not same_place(a[0], b[0]):
            return f"starts at {a[0]}, not {b[0]}: {where}"
        # The longer of the two is the line; the other side must reach its end along it. The filament
        # may already differ by the drift, so each side is measured from its own start.
        a_is_line = (math.dist(a[0][:3], a[1][:3]), abs(a[1][3] - a[0][3])) >= (
            math.dist(b[0][:3], b[1][:3]), abs(b[1][3] - b[0][3]))
        line, others, n = (a, after, j) if a_is_line else (b, before, i)
        offset = others[n][0][3] - line[0][3]
        ends = ([*line[0][:3], line[0][3] + offset], [*line[1][:3], line[1][3] + offset])
        while True:
            move = others[n] if n < len(others) else None
            if not isinstance(move, tuple):
                return f"the line {line[0]} to {line[1]} is not finished before {move}: {where}"
            if abs(move[2] - line[2]) > SPEED_TOLERANCE:
                return f"speed {a[2]:.3f} became {b[2]:.3f} mm/s: {where}" if move in (a, b) else (
                    f"parts at {move[2]:.3f} mm/s and one line at {line[2]:.3f} mm/s: {where}")
            if on_the_way(ends, move[0], move[1]) is None:
                return f"{move[0]} to {move[1]} is not on the line {line[0]} to {line[1]}: {where}"
            n += 1
            if math.dist(move[1][:3], ends[1][:3]) <= TOLERANCE and abs(move[1][3] - ends[1][3]) <= FILAMENT_TOLERANCE:
                break
        i, j = (i + 1, n) if a_is_line else (n, j + 1)
        if not same_place(before[i - 1][1], after[j - 1][1]):
            return f"ends at {before[i - 1][1]}, not {after[j - 1][1]}: {where}"
    if i < len(before) or j < len(after):
        return f"left over: {before[i:i + 1]} of the source, {after[j:j + 1]} of the rewrite"
    return None


def main(argv):
    if len(argv) != 1 or argv[0].startswith("-"):
        print(__doc__, file=sys.stderr)
        return 2
    sources = sorted(CORPUS.glob("*.gcode"))
    if not sources:
        print(f"no files in {CORPUS}", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory() as tmp:
        tmp, names = Path(tmp), [s.stem for s in sources]
        for source in sources:
            rewritten = tmp / f"{source.stem}.after.gcode"
            subprocess.run([argv[0], "rewrite-gcode", str(source), "--mode", "safe", "--out", str(rewritten)],
                           check=True, stdout=subprocess.DEVNULL)
            for side, path in (("before", source), ("after", rewritten)):
                # Klipper drops a last line that has no end.
                text = BAMBU_ONLY.sub("BAMBU_M221_S", path.read_text()).rstrip("\n") + "\n"
                (tmp / f"{source.stem}.{side}.gcode").write_text(text)
        for n, pair in enumerate(CONTROLS.values()):
            for side, text in zip(("before", "after"), pair):
                (tmp / f"control{n}.{side}.gcode").write_text(text)
        run = subprocess.run([str(ROOT / "tools/klipper_check.sh"), str(tmp), *map(str, sorted(tmp.glob("*.gcode")))])
        if run.returncode:
            return run.returncode

        def compare(name):
            files = [tmp / f"{name}.{side}.gcode" for side in ("before", "after")]
            return difference(*(events(f.read_text(), Path(f"{f}.trace").read_text()) for f in files))

        bad = 0
        for name in names:
            found = compare(name)
            print(f"{'DIFFERENT' if found else 'same'}: {name}" + (f": {found}" if found else ""))
            bad += found is not None
        missed = [what for n, what in enumerate(CONTROLS) if compare(f"control{n}") is None]
    print(f"{len(names) - bad} of {len(names)} rewritten files move as their source does")
    for what in missed:
        print(f"NOT NOTICED: {what}")
    print(f"{len(CONTROLS) - len(missed)} of {len(CONTROLS)} wrong rewrites were noticed")
    return int(bad > 0 or bool(missed))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
