#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Compare what Klipper makes of a file that `dry compile` wrote with the Dry IR of its design.

Every design of conformance/stage1/cases.json is compiled, and Klipper reads the file. The lines of the design must
become the moves of the IR: the same places, filament and speed, in the same order. At each of them Klipper's nozzle
target and fan are those of the segment, if it states them, so their commands stand between the right moves. Klipper
gets a new target by `M109` until the design has printed, and by `M104` after that. No other line of the file may make
a move, so the start and the end of the profile here have none; homing is no move of Klipper's G-code and is not seen.
Each run also makes two of the files wrong on purpose (CONTROLS, CHANNEL_CONTROLS) and fails if Klipper's reading does not show it.

    tools/klipper_emit_diff.py DRY                     DRY is the dry binary; Klipper as tools/klipper_check.sh
                                                       runs it, Linux only
    tools/klipper_emit_diff.py DRY --local SOURCE      Klipper's own files with stand-ins for the machine
                                                       (tools/klipper/local.py); SOURCE is a Klipper source tree

Not compared: what else the start and the end of the profile do, and whether Klipper waits at `M109`; it reads them, no
more.
Exit: 0 same motion, 1 a difference, a control not noticed or a file Klipper refuses, 2 a fault of the setup.
"""
import json
import math
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
from klipper_motion_diff import (DRIFT_TOLERANCE, FILAMENT_TOLERANCE, SPEED_TOLERANCE, TOLERANCE,  # noqa: E402
                                 events)

STAGE1 = ROOT / "conformance/stage1"
VASE = "conformance/stage1/vase.py"  # the design that states a temperature and a fan


class Move(tuple):
    """(end x, y, z), filament in mm, speed in mm/s, with the nozzle target in °C and the fan, 0 to 1, during it. None:
    the IR does not state it, or no line of the file has set it."""
    nozzle = fan = None


class Arc(Move):
    """A move of the IR, as the others, that goes round `centre`."""
    centre, clockwise = (0.0, 0.0), False


def ir_moves(ir):
    """A Move for every segment that moves or pushes filament."""
    moves, at = [], (None,) * 3
    for n, segment in enumerate(ir["segments"]):
        if segment["kind"] in ("dwell", "manual_gcode"):
            continue
        if segment["kind"] == "spline":
            raise ValueError(f"segment {n} of the IR is a spline, which this comparison does not know")
        end = tuple(old if new is None else new for old, new in zip(at, segment["end"]))
        if None in end:
            raise ValueError(f"the IR does not say where segment {n} ends")
        # The file has six decimals, so what is less is no move.
        goes = None in at or any(round(a, 6) != round(b, 6) for a, b in zip(at, end))
        move = Move((end, segment["filament"], segment["speed"] / 60))
        if segment["kind"] == "arc":
            if None in at:
                raise ValueError(f"the IR does not say where the arc of segment {n} starts")
            move = Arc(move)
            move.centre, move.clockwise = tuple(segment["centre"]), segment["clockwise"]
        move.nozzle, move.fan = segment.get("temperature"), segment.get("fan")
        if goes or segment["kind"] == "arc" or round(segment["filament"], 6):
            moves.append(move)
        at = end
    return moves


def chords(arc, start, klipper, made):
    """How many of Klipper's moves from `made` on are the arc, or what is wrong with them."""
    (end, filament, _), (x, y) = arc, arc.centre
    radius = math.dist(start[:2], arc.centre)

    def turn(a, b):
        by = math.atan2(b[1] - y, b[0] - x) - math.atan2(a[1] - y, a[0] - x)
        return (-by if arc.clockwise else by) % math.tau

    whole = math.tau if math.dist(start[:2], end[:2]) < 1e-6 else turn(start, end)
    gone, pushed, last = 0.0, 0.0, start
    for n in range(made, len(klipper)):
        place, more, _ = klipper[n]
        step = turn(last, place)
        gone, pushed, last = gone + step, pushed + more, place
        part = gone / whole
        # The middle of a chord is the farthest from the arc.
        if (abs(math.dist(place[:2], arc.centre) - radius) > TOLERANCE or radius * (1 - math.cos(step / 2)) > TOLERANCE
                or abs(place[2] - start[2] - part * (end[2] - start[2])) > TOLERANCE):
            return f"{place} leaves the arc round {arc.centre}"
        if abs(pushed - part * filament) > FILAMENT_TOLERANCE:
            return f"{pushed:.6f} mm of filament at {place} of an arc, not {part * filament:.6f}"
        if gone >= whole - TOLERANCE / radius:
            return n + 1 - made
    return f"the arc to {end} is not finished"


def held(move, part):
    """What is wrong with the nozzle target or the fan during a part of a move, or None."""
    # As the file has them: six decimals, and 255 parts with the half rounded up.
    for name, unit in (("nozzle", lambda value: round(value, 6)), ("fan", lambda value: math.floor(value * 255 + 0.5) / 255)):
        stated, found = getattr(move, name, None), getattr(part, name, None)
        if stated is not None and (found is None or abs(found - unit(stated)) > 1e-6):
            return f"the {name} is {'not set' if found is None else f'{found:g}'}, not {unit(stated):g}"
    return None


def difference(wanted, klipper):
    """The first difference between the IR's moves and Klipper's, or None. A Klipper arc is its chords."""
    if not wanted:
        return "the IR has no move"
    made, drift, at = 0, 0.0, None
    for n, move in enumerate(wanted, 1):
        where, (end, filament, speed) = f"move {n} of {len(wanted)}", move
        if made == len(klipper):
            return f"{where}: Klipper makes no such move"
        count = chords(move, at, klipper, made) if isinstance(move, Arc) else 1
        if isinstance(count, str):
            return f"{where}: {count}"
        parts = klipper[made:made + count]
        made, at = made + count, end
        if math.dist(parts[-1][0], end) > TOLERANCE:
            return f"{where}: ends at {parts[-1][0]}, not {end}"
        pushed = sum(part[1] for part in parts)
        drift += pushed - filament
        if abs(pushed - filament) > FILAMENT_TOLERANCE:
            return f"{where}: {pushed:.6f} mm of filament, not {filament:.6f}"
        if abs(drift) > DRIFT_TOLERANCE:
            return f"{where}: {drift:.6f} mm more filament than in the IR since the start of the design"
        for part in parts:
            if abs(part[2] - speed) > SPEED_TOLERANCE:
                return f"{where}: {part[2]:.3f} mm/s, not {speed:.3f}"
            if held(move, part):
                return f"{where}: {held(move, part)}"
    if made < len(klipper):
        return f"Klipper makes {len(klipper) - made} moves more than the IR has"
    return None


def entries_by_line(source, trace):
    """(number of its line, entry) for every entry of a trace. In a trace with the state an empty line has one too."""
    numbers = (n for n, line in enumerate(source.split("\n"), 1) if line.strip())
    number = 0
    for entry in map(json.loads, trace.splitlines()):
        if isinstance(entry, str) and entry:
            number = next(numbers)
        if entry != "":
            yield number, entry


def states(source, trace, design):
    """The nozzle target and the fan during each move that Klipper made of the lines of the design, and what is wrong with
    the command that gave it a target, or None."""
    found, wrong, line, nozzle, fan, fan_set, printed = [], None, "", None, None, False, False
    for number, entry in entries_by_line(source, trace):
        inside = design[0] <= number <= design[1]
        if isinstance(entry, str):
            line = entry
            # Klipper starts with the fan off, which is no proof that the file says so.
            fan_set = fan_set or line.startswith(("M106", "M107"))
        elif isinstance(entry, dict):
            if "error" in entry:
                return [], f"Klipper ends the print at line {number}, {line!r}: {entry['error']}"
            if "nozzle" in entry:
                nozzle, command = entry["nozzle"][0], "M104" if printed else "M109"
                if inside and not line.startswith(command) and not wrong:
                    wrong = f"line {number} of the file is {line!r}, where the design needs {command}"
            fan = entry.get("fan", fan)
        elif inside and math.dist(entry[0], entry[1]) > 1e-7:  # as in `events`
            found.append((nozzle, fan if fan_set else None))
            printed = printed or entry[1][3] > entry[0][3] and math.dist(entry[0][:3], entry[1][:3]) > 1e-7
    return found, wrong


def motion(trace):
    """A trace without the state, as `events` knows it."""
    return "\n".join(entry for entry in trace.splitlines() if entry != '""' and not entry.startswith("{"))


def design_moves(source, trace, design):
    """What Klipper made of the lines `design` of the file (1-based, both included), as `ir_moves`."""
    during, trace = states(source, trace, design)[0], motion(trace)
    events(source, trace)  # raises if Klipper did not read every line of the file
    lines, entries = source.split("\n"), trace.splitlines()
    starts = [n for n, entry in enumerate(entries) if entry.startswith('"')] + [len(entries)]
    before, until = (sum(bool(line.strip()) for line in lines[:n]) for n in (design[0] - 1, design[1]))
    part = "\n".join(entries[starts[before]:starts[until]])
    moves = [e for e in events("\n".join(lines[design[0] - 1:design[1]]), part) if isinstance(e, tuple)]
    moves = [Move((tuple(end[:3]), end[3] - start[3], speed)) for start, end, speed in moves]
    for move, (move.nozzle, move.fan) in zip(moves, during, strict=True):
        pass
    return moves


def other_move(source, trace, design):
    """The first move that Klipper made of a line outside of `design`, or None."""
    for number, entry in entries_by_line(source, trace):
        if isinstance(entry, list) and not design[0] <= number <= design[1] and math.dist(entry[0], entry[1]) > 1e-7:  # as in `events`
            return f"line {number} of the file is none of the design and moves from {entry[0]} to {entry[1]}"
    return None


def judge(wanted, source, trace, design):
    """What is wrong with Klipper's reading of a file, or None, and how many moves it made of the design."""
    during, wrong = states(source, trace, design)
    if wrong and not during:
        return wrong, 0
    found = design_moves(source, trace, design)
    return difference(wanted, found) or other_move(source, trace, design) or wrong, len(found)


def change(letter, new):
    """Gives the first word with this letter in the design that is not zero another value."""
    def control(lines, design):
        word = re.compile(rf"(?<= {letter})-?[\d.]*[1-9][\d.]*")
        n = [n for n in range(design[0] - 1, design[1]) if word.search(lines[n])][0]
        return [*lines[:n], word.sub(lambda value: f"{new(float(value[0])):.6f}", lines[n], count=1), *lines[n + 1:]]
    return control


def swap(lines, design):
    n = design[0]  # the second and the third line: the first only brings the head to the design
    return [*lines[:n], lines[n + 1], lines[n], *lines[n + 2:]]


def later(lines, design):
    """An `M106` that turns the fan on stands behind the next move."""
    n = [n for n in range(design[0] - 1, design[1]) if re.match(r"M106 S[1-9]", lines[n])][0]
    return [*lines[:n], lines[n + 1], lines[n], *lines[n + 2:]]


# name, a wrong version of the lines of a file. A line that is removed stays as an empty one, which Klipper passes
# over, so that the lines of the design keep their numbers.
CONTROLS = [
    ("the `M83` line is removed", lambda lines, design: ["" if line == "M83" else line for line in lines]),
    ("one `E` word is doubled", change("E", lambda value: value * 2)),
    ("0.01 is added to one `X`", change("X", lambda value: value + 0.01)),
    ("one move is removed", lambda lines, design: [*lines[:design[0]], "", *lines[design[0] + 1:]]),
    ("two neighbouring moves are swapped", swap),
    ("one `F` word is halved", change("F", lambda value: value / 2)),
    ("a move stands behind the design", lambda lines, design: [  # in place of the comment there
        *lines[:design[1]], "G1 X50 Y50 E5 F3000", *lines[design[1] + 1:]]),
]
# The same of the vase's file: the others have no temperature and no fan.
CHANNEL_CONTROLS = [
    ("the `M109` line is removed", lambda lines, design: [
        "" if design[0] <= n <= design[1] and line.startswith("M109") else line for n, line in enumerate(lines, 1)]),
    ("an `M106` is moved one move later", later),
]


def compile_case(dry, design, out, stderr=None):
    """Writes the file of a design to `out`, and beside it its picture, `.ir.json` and `.facts.json`."""
    path = ROOT / design
    if path.suffix == ".py":
        made = out.with_suffix(".design.json")
        script = subprocess.run([sys.executable, str(path)], check=True, stdout=subprocess.PIPE, stderr=stderr)
        made.write_bytes(script.stdout)
        path = made
    ir, facts = out.with_suffix(".ir.json"), out.with_suffix(".facts.json")
    # What it states about the design is no part of any comparison; what it refuses or warns of goes to stderr.
    subprocess.run([dry, "compile", str(path), "--profile", str(STAGE1 / "klipper.profile.json"), "-o", str(out),
                    "--ir", str(ir), "--facts", str(facts)], check=True, stdout=subprocess.DEVNULL, stderr=stderr)


def compiled(dry, design, out):
    """Writes the file of a design to `out`; its IR's moves and the lines of its motion."""
    compile_case(dry, design, out)
    ir, facts = out.with_suffix(".ir.json"), out.with_suffix(".facts.json")
    return ir_moves(json.loads(ir.read_text())), json.loads(facts.read_text())["design_lines"]


def run_klipper(folder, files, local):
    os.environ["DRY_STATE"] = "1"
    if not local:
        return subprocess.run([str(ROOT / "tools/klipper_check.sh"), str(folder), *map(str, files)]).returncode
    runner = [sys.executable, "-I", str(ROOT / "tools/klipper/local.py"), local]
    return max(subprocess.run([*runner, str(f), f"{f}.trace"]).returncode for f in files)


def compare(dry, local):
    designs = [case["design"] for case in json.loads((STAGE1 / "cases.json").read_text())]
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        files = [folder / f"case{n}.gcode" for n in range(len(designs))]
        wanted = [compiled(dry, design, file) for design, file in zip(designs, files)]
        controls = [(name, control, 0) for name, control in CONTROLS]
        controls += [(name, control, designs.index(VASE)) for name, control in CHANNEL_CONTROLS]
        wrong = [folder / f"control{n}.gcode" for n in range(len(controls))]
        for file, (_, control, of) in zip(wrong, controls):
            file.write_text("\n".join(control(files[of].read_text().split("\n"), wanted[of][1])))
        failed = run_klipper(folder, [*files, *wrong], local)
        if failed:
            return failed

        def read(file, moves, design):
            return judge(moves, file.read_text(), Path(f"{file}.trace").read_text(), design)

        if local:
            print("Klipper's own G-code handling with stand-ins for the machine (tools/klipper/local.py), not the real Klipper")
        bad = 0
        for name, file, (moves, design) in zip(designs, files, wanted):
            found, count = read(file, moves, design)
            stated = sum(move.nozzle is not None for move in moves), sum(move.fan is not None for move in moves)
            print(f"DIFFERENT: {name}: {found}" if found else
                  f"same motion: {name}: {len(moves)} moves of the IR, {count} of Klipper; the nozzle target is compared at "
                  f"{stated[0]} of them, the fan at {stated[1]}")
            bad += found is not None
        for file, (name, _, of) in zip(wrong, controls):
            found, _ = read(file, *wanted[of])
            print(f"noticed: {name}: {found}" if found else f"NOT NOTICED: {name}")
            bad += found is None
    return int(bad > 0)


def main(argv):
    local = argv[2] if len(argv) == 3 and argv[1] == "--local" else None
    if not argv or argv[0].startswith("-") or len(argv) > 1 and not local:
        print(__doc__, file=sys.stderr)
        return 2
    if local and not Path(local, "klippy/gcode.py").is_file():
        print(f"klipper_emit_diff: {local} is no Klipper source tree: it has no klippy/gcode.py", file=sys.stderr)
        return 2
    try:
        return compare(argv[0], local)
    except (OSError, ValueError, LookupError, subprocess.CalledProcessError) as fault:
        print(f"klipper_emit_diff: {type(fault).__name__}: {fault}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
