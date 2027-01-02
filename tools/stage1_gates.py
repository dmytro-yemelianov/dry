#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Say which of the six gates of stage 1 (docs/00-vision-and-scope.md) hold.

Every design of conformance/stage1/cases.json is compiled with the profile there. One line for each gate says
`holds`, `fails`, `not built` or `not run here`, and what was checked.

    tools/stage1_gates.py DRY                             DRY is the dry binary; gate 2 is not run
    tools/stage1_gates.py DRY --klipper                   gate 2 too, by tools/klipper_emit_diff.py; Linux only
    tools/stage1_gates.py DRY --klipper --local SOURCE    with that tool's stand-ins for the machine

Gate 1: the file begins with the start of the profile and the three mode lines and ends with its end.
Gate 3: the filament, printed length and extents that `compile` read back are those of the IR.
Gate 5: each view of the picture has one printing element for each printing segment of the IR.
Exit: 0 no built gate fails, 1 one does, 2 a fault of the setup.
"""
import json
import math
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ElementTree
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
from klipper_emit_diff import STAGE1, compile_case  # noqa: E402

KLIPPER = ROOT / "tools/klipper_emit_diff.py"
PROFILE = STAGE1 / "klipper.profile.json"
MODES = ["G90", "G21", "M83"]  # what the numbers of the file are written in
# mm. The file has six decimals. The filament and the printed length are sums over the segments, so what they may be off
# grows with their number. An extent is one place, made of at most four written numbers: for an arc its start, the offset
# of the centre, and the two that give the radius.
TOLERANCE = 0.0000005  # for each segment of the IR
EXTENT_TOLERANCE = 0.000002
VIEWS = ("above", "side")
# number, what, whether it is built
GATES = (
    (1, "complete file", True),
    (2, "program judge", True),
    (3, "read-back", True),
    (4, "vendor sequences are reproduced", False),
    (5, "picture", True),
    (6, "machine judge", False),
)
CHECKED = {
    1: "the start and end of the profile and G90, G21, M83 are in the files",
    3: "the filament, printed length and extents read from the files are those of the IR",
    5: "each view of the pictures has one print element for each printing segment",
}


def prints(segment, start):
    """Whether a segment that begins at `start` pushes filament while the head moves."""
    if segment["filament"] <= 0:
        return False
    # The file has six decimals, so what is less is no move. An arc may end where it starts.
    return segment["kind"] == "arc" or any(a is None or round(a, 6) != round(b, 6)
                                           for a, b in zip(start, segment["end"]) if b is not None)


def printing(segments):
    """(segment, start, end) for every segment that prints. A value that an end does not state stays as it was."""
    found, at = [], [None] * 3
    for segment in segments:
        if segment["kind"] in ("dwell", "manual_gcode"):
            continue
        if segment["kind"] == "spline":
            raise ValueError("the IR has a spline, whose curve this tool does not work out")
        start = [old if new is None else new for old, new in zip(at, segment["start"])]
        at = [old if new is None else new for old, new in zip(start, segment["end"])]
        if prints(segment, start):
            if None in start or None in at:
                raise ValueError("the IR does not say where a printing segment starts or ends")
            found.append((segment, start, at))
    return found


def arc_points(segment, start, end):
    """The places of an arc that can be its extents: its ends, and where it passes an axis direction of its circle."""
    (x, y), way = segment["centre"], -1 if segment["clockwise"] else 1
    radius, first = math.dist(start[:2], (x, y)), math.atan2(start[1] - y, start[0] - x)

    def turned(angle):
        return (way * (angle - first)) % math.tau

    whole = math.dist(start[:2], end[:2]) < 1e-6
    sweep = math.tau if whole else turned(math.atan2(end[1] - y, end[0] - x))
    quarters = [quarter * math.pi / 2 for quarter in range(4)]
    return [start, end, *([x + radius * math.cos(a), y + radius * math.sin(a), start[2]]
                          for a in quarters if turned(a) <= sweep)]


def extents(segments):
    """[[lo, hi] of X, Y, Z] of the segments that print; an arc counts with its curve, not only its ends."""
    points = [point for segment, start, end in printing(segments)
              for point in (arc_points(segment, start, end) if segment["kind"] == "arc" else (start, end))]
    if not points:
        raise ValueError("the IR has no segment that prints")
    return [[min(values), max(values)] for values in zip(*points)]


def read_json(out, suffix):
    return json.loads(out.with_suffix(suffix).read_text())


def gate1(dry, out):
    profile = json.loads(PROFILE.read_text())
    start, end = ("\n".join(profile[name]).split("\n") for name in ("start_gcode", "end_gcode"))
    lines = out.read_text().splitlines()
    first, last = read_json(out, ".facts.json")["design_lines"]
    tail = len(lines) - len(end) + 1  # the line where the end has to begin
    for whose, at, wanted in (("the start of the profile", 1, start), ("the mode lines", len(start) + 1, MODES),
                              ("the end of the profile", tail, end)):
        for number, want in enumerate(wanted, at):
            found = lines[number - 1] if 0 < number <= len(lines) else None
            if found != want:
                return f"line {number} of the file is {found!r}, not the {want!r} of {whose}"
    if not len(start) + len(MODES) < first <= last < tail:
        return (f"the design is lines {first} to {last}, not between the mode lines and the end of the profile, which "
                f"begins at line {tail}")
    return None


def gate3(dry, out):
    facts, ir = read_json(out, ".facts.json"), out.with_suffix(".ir.json")
    segments = json.loads(ir.read_text())["segments"]
    run = subprocess.run([dry, "simulate", "--json", str(ir)], check=True, capture_output=True, text=True)
    metrics, allowed = json.loads(run.stdout), TOLERANCE * len(segments)
    for name, metric in (("filament_mm", "filament_length"), ("printed_length_mm", "extruding_distance")):
        if not abs(facts[name] - metrics[metric]) <= allowed:
            return f"{name} is {facts[name]:.6f}, and simulate says {metrics[metric]:.6f} (allowed {allowed:.7f})"
    for axis, wanted in zip("xyz", extents(segments)):
        found = facts["extents"][axis]
        if not all(abs(a - b) <= EXTENT_TOLERANCE for a, b in zip(found, wanted, strict=True)):
            return (f"the extents in {axis} are {found[0]:.6f} to {found[1]:.6f}, and the IR prints from "
                    f"{wanted[0]:.6f} to {wanted[1]:.6f} (allowed {EXTENT_TOLERANCE:.6f})")
    return None


def gate5(dry, out):
    picture = out.with_suffix(".svg")
    if not picture.is_file():
        return "there is no picture next to the file"
    root = ElementTree.parse(picture).getroot()
    wanted = len(printing(read_json(out, ".ir.json")["segments"]))
    if not wanted:
        return "nothing prints: the IR has no segment that pushes filament while the head moves"
    for view in VIEWS:
        group = next((element for element in root.iter() if element.get("id") == view), None)
        if group is None:
            return f"the picture has no view {view}"
        found = sum("print" in element.get("class", "").split() for element in group.iter())
        if found != wanted:
            return f"the view {view} has {found} print elements, and the IR has {wanted} printing segments"
    return None


CHECKS = {1: gate1, 3: gate3, 5: gate5}


def said(fault):
    """One line for a fault: of a command the last line it wrote to stderr."""
    if isinstance(fault, subprocess.CalledProcessError):
        text = fault.stderr or ""
        lines = (text if isinstance(text, str) else text.decode(errors="replace")).strip().splitlines()
        return lines[-1] if lines else f"exit {fault.returncode}"
    return f"{type(fault).__name__}: {fault}"


def case(dry, design, out):
    """{gate: what is wrong with this design, or None}."""
    faults = (OSError, ValueError, LookupError, TypeError, ElementTree.ParseError, subprocess.CalledProcessError)
    try:
        compile_case(dry, design, out, stderr=subprocess.PIPE)
    except faults as fault:
        return dict.fromkeys(CHECKS, said(fault))
    found = {}
    for number, check in CHECKS.items():
        try:
            found[number] = check(dry, out)
        except faults as fault:
            found[number] = said(fault)
    return found


def klipper(dry, local):
    """(state, what was checked) of gate 2. The lines of the tool are passed on, they are the evidence."""
    command = [sys.executable, str(KLIPPER), dry, *(["--local", local] if local else [])]
    first = None
    sys.stdout.flush()
    with subprocess.Popen(command, stdout=subprocess.PIPE, text=True) as run:
        for line in run.stdout:
            print(line, end="", flush=True)
            if not first and line.startswith(("DIFFERENT:", "NOT NOTICED:")):
                first = line.strip()
    if run.returncode:
        return "fails", f"tools/klipper_emit_diff.py exits {run.returncode}" + (f": {first}" if first else "")
    return "holds", "Klipper makes the moves of the IR of each design, by tools/klipper_emit_diff.py"


def judge(dry, run_klipper, local):
    designs = [entry["design"] for entry in json.loads((STAGE1 / "cases.json").read_text())]
    if not designs:
        raise ValueError("cases.json has no design")
    with tempfile.TemporaryDirectory() as folder, ThreadPoolExecutor(4) as pool:
        found = list(pool.map(lambda n: case(dry, designs[n], Path(folder, f"case{n}.gcode")), range(len(designs))))
    second = klipper(dry, local) if run_klipper else ("not run here", "Klipper needs --klipper")
    failed = False
    for number, what, built in GATES:
        if not built:
            state, detail = "not built", "nothing is checked"
        elif number == 2:
            state, detail = second
        else:
            wrong = [f"{design}: {one[number]}" for design, one in zip(designs, found) if one[number]]
            state = "fails" if wrong else "holds"
            detail = wrong[0] if wrong else f"{CHECKED[number]} of {len(designs)} designs"
        print(f"gate {number}: {state} ({what}: {detail})")
        failed = failed or state == "fails"
    return int(failed)


def main(argv):
    dry, options = (argv[0], argv[1:]) if argv else ("", [])
    local = options[2] if len(options) == 3 and options[:2] == ["--klipper", "--local"] else None
    if not dry or dry.startswith("-") or not (options in ([], ["--klipper"]) or local):
        print(__doc__, file=sys.stderr)
        return 2
    if not shutil.which(dry):
        print(f"stage1_gates: there is no program {dry}", file=sys.stderr)
        return 2
    try:
        return judge(dry, bool(options), local)
    except (OSError, ValueError, LookupError, TypeError) as fault:
        print(f"stage1_gates: {type(fault).__name__}: {fault}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
