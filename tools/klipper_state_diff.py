#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Compare the reference interpreter of conformance/machine-model with the real Klipper, after every line.

    tools/klipper_state_diff.py                       Klipper as tools/klipper_check.sh runs it; Linux only
    tools/klipper_state_diff.py --local SOURCE        Klipper's own files with stand-ins for the machine
                                                      (tools/klipper/local.py); SOURCE is a Klipper source tree

Klipper reads the slicer corpus and every program of cases.py. The interpreter runs twice. `bare` must know every
value and it must be Klipper's. The normal reading may say "unknown", but what it knows must be Klipper's too,
also after DRY_MACRO, a macro of printer.cfg that changes everything. Each run also makes the table wrong on
purpose (CONTROLS) and fails if Klipper does not show it.
Not observed: waiting, temperatures as measured, and limits that Klipper checks when it plans a move (cold or
too long extrusion, the size of the machine, homing before a move), because the trace takes the moves before that.
Exit: 0 they agree, 1 a difference, 2 a fault of the setup.
"""
import json
import math
import os
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "conformance/machine-model"), str(ROOT / "tools")]
from cases import PROBE, STARTS, cases  # noqa: E402
from interpreter import TABLE, Printer, known, load  # noqa: E402
from klipper_motion_diff import BAMBU_ONLY, CORPUS  # noqa: E402

FILES = 8  # that the programs are spread over, none bigger than those of the corpus; Klipper reads them side by side
TOLERANCE = 1e-6
PLANES = ("xy", "xz", "yz")
PLACE = {"x", "y", "z", "ox", "oy", "oz"}
# What the interpreter may not know in `bare` either: the reason, the command that must stand before it, and the fields.
# After G28 X the reason is good for X only.
ALLOWED = {
    "homing": ("G28", PLACE),
    "the length is configured in the firmware": ("G10 G11", {"retracted"}),
    "an offset of E is not modelled": ("SET_GCODE_OFFSET", {"e", "retracted"}),
    "the head moves by the offset, which is not modelled": ("SET_GCODE_OFFSET", PLACE),
}
# How often each field is known at least, of all lines. Less means that the table forgets more than it did: if that is
# right, change the number with the reason. In #421 x, distance and retracted went down by one: the lines `X12 Y3 E1.5`
# and `T2` are new, and for a file whose printer nobody asked both may be macros.
KNOWN = {
    "bare": dict.fromkeys(("y", "z", "ox", "oy", "oz", "hx", "hy", "hz", "units", "distance", "e_mode", "e", "feedrate", "f_mode",
                           "plane", "bed", "fan", "flow", "speed", "tool", "nozzle 0", "nozzle 1"), 98) | {"x": 97, "retracted": 97},
    "normal": {"x": 26, "y": 26, "z": 26, "ox": 54, "oy": 55, "oz": 55, "hx": 55, "hy": 55, "hz": 55, "units": 97, "distance": 45,
               "e_mode": 45, "e": 49, "feedrate": 69, "f_mode": 98, "plane": 55, "bed": 4, "fan": 7, "flow": 55, "speed": 55,
               "tool": 55, "retracted": 47, "nozzle 0": 5, "nozzle 1": 1},
}
MACRO = "macro: "
# What is wrong: a text in effects.toml and what stands there instead.
CONTROLS = {
    "a fan speed on the wrong scale": ('["when S < 0: stop", "fan = share_of_255(S) | 1"]', '["when S < 0: stop", "fan = S / 100 | 1"]'),
    "a flow on the wrong scale": ('"flow = S / 100 | 1"', '"flow = S / 1000 | 1"'),
    "a default is forgotten": ('"bed = S | 0"]\nsrc = "extras/heater_bed.py:18', '"bed = S"]\nsrc = "extras/heater_bed.py:18'),
    "the first of two equal letters counts": ('klipper = { is = "last"', 'klipper = { is = "first"'),
    "G91 leaves the filament mode": ('klipper = { is = "M83 or G91"', 'klipper = { is = "e_mode"'),
    "G92 alone does nothing": ('"when no words: place x = 0", ', ""),
    "a relative E leaves the coordinate": ('klipper = { is = true', 'klipper = { is = false'),
    "another extruder keeps the flow": ('"when tool changes: flow = 1", ', ""),
    "what a macro does is forgotten": ('may = ["macro_klipper: a macro may do anything"]\n', ""),
    "a macro leaves the feedrate": ('"e", "feedrate", "plane", "nozzle", "bed", "fan", "flow", "speed", "tool", "retracted"]\n# What a macro file',
                                    '"e", "plane", "nozzle", "bed", "fan", "flow", "speed", "tool", "retracted"]\n# What a macro file'),
}


def close(a, b):
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return math.isclose(a, b, rel_tol=TOLERANCE, abs_tol=TOLERANCE)
    return a == b


def klipper_state(raw):
    """Klipper's variables as the fields of effects.toml."""
    last, base, homing, flow = raw["last_position"], raw["base_position"], raw["homing_position"], raw["extrude_factor"]
    state = {"units": 1, "f_mode": "rate", "e": (last[3] - base[3]) / flow, "feedrate": raw["speed"] / raw["speed_factor"],
             "distance": "absolute" if raw["absolute_coord"] else "relative",
             "e_mode": "absolute" if raw["absolute_extrude"] else "relative",
             "plane": PLANES[raw["plane"]], "bed": raw["bed"], "fan": min(raw["fan"], 1), "flow": flow,
             "speed": raw["speed_factor"] * 60, "tool": int(raw["tool"][len("extruder"):] or 0)}
    for i, axis in enumerate("xyz"):
        state |= {axis: last[i] - base[i], "o" + axis: base[i], "h" + axis: homing[i]}
    return state | {f"nozzle {tool}": value for tool, value in enumerate(raw["nozzle"])}


def model_state(printer):
    state = {k: v for k, v in printer.state.items() if not isinstance(v, dict)}
    return state | {"flow": printer.of_tool("flow", 0), "nozzle 0": printer.of_tool("nozzle", 0),
                    "nozzle 1": printer.of_tool("nozzle", 1)}


def klipper_move(moves):
    """The moves of one line as one: start, end, filament, speeds in mm/min. An arc is many of them."""
    moves = [m for m in moves if math.dist(m[0], m[1]) > 1e-9]
    if not moves:
        return None
    return moves[0][0][:3], moves[-1][1][:3], sum(m[1][3] - m[0][3] for m in moves), {m[2] * 60 for m in moves}


def read(trace):
    """(line, changed state, moves, error) for each line in a trace."""
    line, changed, moves, error = None, {}, [], None
    for value in map(json.loads, trace):
        if isinstance(value, list):
            moves.append(value)
        elif isinstance(value, dict):
            error = value.pop("error", error)
            changed |= value
        else:
            if line is not None:
                yield line, changed, moves, error
            line, changed, moves, error = value, {}, [], None
    if line is not None:
        yield line, changed, moves, error


def explained(field, reason, above, printer):
    """Whether a line of the program so far gives the reason why `bare` does not know a field."""
    names, fields = ALLOWED.get(reason, ("", ()))
    if field not in fields:
        return False
    found = [c.words for line in above for c in printer.commands(line) if c.name in names.split()]
    if reason == "homing":  # G28 without an axis homes them all
        found = [words for words in found if field[-1].upper() in words or not words.keys() & set("XYZ")]
    return bool(found)


def compare(lines, printer, seen, count, program=None):
    """The first difference between Klipper and the interpreter in one program, or None. With `program`, the lines
    of the file, Klipper must have read them all, up to one that ends the print."""
    read_lines = [text for text, *_ in lines[1:]]
    if program is not None and read_lines != program[:len(read_lines)]:
        return "Klipper read other lines than the file has"
    if program is not None and len(read_lines) < len(program) and not lines[-1][3]:
        return f"Klipper read {len(read_lines)} lines of {len(program)}"
    raw, withdrawn = dict(lines[0][1]), 0.0
    for n, (text, changed, moves, error) in enumerate(lines[1:], 1):
        raw |= changed
        result = printer.line(text)
        count["lines"] += 1
        if bool(error) != bool(result.stopped):
            return f"{text!r}: Klipper {error or 'goes on'}, the interpreter {result.stopped or 'goes on'}"
        if error:
            return None
        move = klipper_move(moves)
        withdrawn = max(0.0, withdrawn - move[2]) if move else withdrawn
        klipper = klipper_state(raw) | {"retracted": withdrawn}
        for field, value in model_state(printer).items():
            if known(value):
                seen[field] += 1
                if not close(value, klipper[field]):
                    return f"{text!r}: {field} is {klipper[field]} in Klipper, {value} in the interpreter"
            elif printer.bare and not explained(field, value.reason, read_lines[:n], printer):
                return f"{text!r}: {field} is {klipper[field]} in Klipper, {value} in the interpreter"
        if bool(move) != bool(result.moves):
            # A move from an unknown place may be none, and where the table forgets the place it may have moved.
            sure = [result.after[a] for a in "xyz"] if move else [v for m in result.moves for v in (*m.start, *m.end, m.filament)]
            if all(map(known, sure)):
                return f"{text!r}: Klipper moves {move}, the interpreter {result.moves}"
        elif move:
            for m in result.moves:
                pairs = [*zip(m.start, move[0]), *zip(m.end, move[1]), (m.filament, move[2])]
                pairs += [(m.feedrate, speed) for speed in move[3]]
                pairs += [(m.tool, klipper["tool"]), (m.temperature, raw["nozzle"][klipper["tool"]])]
                wrong = [p for p in pairs if known(p[0]) and not close(*p)]
                count["moves"] += 1
                if wrong:
                    return f"{text!r}: Klipper moves {move}, the interpreter {m}"
    return None


def too_little(reading, seen, lines):
    """The fields that are known after fewer lines than KNOWN says."""
    return [f"{field} is known after {seen[field] / lines:.1%} of the lines, and {least} % is the least"
            for field, least in KNOWN[reading].items() if seen[field] * 100 < least * lines]


def programs(trace):
    """The lines of a trace, one list for each program; the first of each is DRY_RESET, with the whole state."""
    program = []
    for entry in read(trace):
        if entry[0] == "DRY_RESET" and program:
            yield program
            program = []
        program.append(entry)
    yield program


def write_programs(folder):
    """The files Klipper reads, and in each of them the programs: name and lines."""
    made = [*cases(harness=True), *((MACRO + start, [*lines, "DRY_MACRO", *PROBE]) for start, lines in STARTS.items())]
    files = {f"cases{n}": made[n::FILES] for n in range(FILES)}
    for path in sorted(CORPUS.glob("*.gcode")):
        text = BAMBU_ONLY.sub("BAMBU_M221_S", path.read_text(encoding="utf-8")).rstrip("\n")
        files[path.stem] = [(path.stem, text.split("\n"))]
    for name, part in files.items():
        text = "\nDRY_RESET\n".join("\n".join(lines) for _, lines in part)
        (folder / f"{name}.gcode").write_text("DRY_RESET\n" + text + "\n", encoding="utf-8")
    return {name: [(title, [line.strip() for line in lines]) for title, lines in part] for name, part in files.items()}


def run_klipper(folder, files, local):
    os.environ["DRY_STATE"] = "1"
    if not local:
        return subprocess.run([str(ROOT / "tools/klipper_check.sh"), str(folder), *map(str, files)]).returncode
    runner = [sys.executable, "-I", str(ROOT / "tools/klipper/local.py"), local]
    with ThreadPoolExecutor(4) as pool:
        return max(pool.map(lambda f: subprocess.run([*runner, str(f), f"{f}.trace"]).returncode, files))


def differences(found, bare, seen, count, table=None):
    """(title, the first difference or None) of every program; what a macro did is no matter for `bare`."""
    for title, program, lines in found:
        if not (bare and title.startswith(MACRO)):
            yield title, compare(lines, Printer("klipper", bare, table), seen, count, program)


def wrong_tables(folder):
    """A table for each of CONTROLS."""
    text, tables = TABLE.read_text(encoding="utf-8"), {}
    for n, (what, (old, new)) in enumerate(CONTROLS.items()):
        if text.count(old) != 1:
            raise ValueError(f"effects.toml has {text.count(old)} times what the control `{what}` changes")
        tables[what] = folder / f"wrong{n}.toml"
        tables[what].write_text(text.replace(old, new), encoding="utf-8")
    return tables


def judge(trace, wanted, tables):
    """One file: for each reading what differs and what was counted, and the wrong tables that were noticed."""
    with open(trace, encoding="utf-8") as lines:
        found = list(programs(lines))
    if len(found) != len(wanted):
        return f"{trace.name}: Klipper read {len(found)} programs of {len(wanted)}", {}, set()
    found = [(title, program, lines) for (title, program), lines in zip(wanted, found)]
    readings = {}
    for bare in (True, False):
        seen, count = Counter(), Counter()
        results = list(differences(found, bare, seen, count))
        readings[bare] = [f"{title}: {wrong}" for title, wrong in results if wrong], len(results), seen, count
    noticed = {what for what, table in tables.items() if any(
        wrong for bare in (True, False) for _, wrong in differences(found, bare, Counter(), Counter(), table))}
    return None, readings, noticed


def main(argv):
    local = argv[1] if len(argv) == 2 and argv[0] == "--local" else None
    if argv and not local:
        print(__doc__, file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        names = write_programs(folder)
        failed = run_klipper(folder, sorted(folder.glob("*.gcode")), local)
        if failed:
            return failed
        with ProcessPoolExecutor(min(4, os.cpu_count() or 1)) as pool:
            traces = [folder / f"{name}.gcode.trace" for name in names]
            # Every file has programs of all kinds, so one is enough to notice a wrong table.
            judged = list(pool.map(judge, traces, names.values(), [wrong_tables(folder)] + [{}] * len(names)))
    faults = [fault for fault, *_ in judged if fault]
    if faults:
        print("\n".join(faults), file=sys.stderr)
        return 2
    bad = 0
    for bare in (True, False):
        reading = "bare" if bare else "normal"
        parts = [readings[bare] for _, readings, _ in judged]
        seen, count = sum((p[2] for p in parts), Counter()), sum((p[3] for p in parts), Counter())
        wrong = [text for p in parts for text in p[0]]
        wrong = wrong or too_little(reading, seen, count["lines"])
        bad += len(wrong)
        for text in wrong[:20]:
            print(f"DIFFERENT, {reading}: {text}")
        print(f"{reading}: {sum(p[1] for p in parts)} programs, {count['lines']} lines, {count['moves']} moves; known after "
              + ", ".join(f"{field} {seen[field] / count['lines']:.1%}" for field in seen))
    missed = CONTROLS.keys() - set().union(*(noticed for *_, noticed in judged))
    print("Klipper and the interpreter agree" if not bad else f"{bad} differences")
    for what in missed:
        print(f"NOT NOTICED: {what}")
    print(f"{len(CONTROLS) - len(missed)} of {len(CONTROLS)} wrong tables were noticed")
    return int(bad > 0 or bool(missed))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
