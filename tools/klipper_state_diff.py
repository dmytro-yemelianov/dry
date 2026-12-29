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
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "conformance/machine-model"), str(ROOT / "tools")]
from cases import PROBE, STARTS, cases  # noqa: E402
from interpreter import TABLE, Printer, known, load  # noqa: E402
from klipper_motion_diff import BAMBU_ONLY, CORPUS  # noqa: E402

FILES = 4  # that the programs are spread over, so that Klipper reads them side by side
TOLERANCE = 1e-6
PLANES = ("xy", "xz", "yz")
# What the interpreter does not know in `bare` either: what printer.cfg says, and what the table does not model.
ALLOWED = ("homing", "the length is configured in the firmware", "not modelled")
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


def compare(lines, printer, seen, count):
    """The first difference between Klipper and the interpreter in one program, or None."""
    raw, withdrawn = dict(lines[0][1]), 0.0
    for text, changed, moves, error in lines[1:]:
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
            elif printer.bare and not value.reason.endswith(ALLOWED):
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
    """The files Klipper reads, and the names of the programs in each."""
    made = [*cases(harness=True), *((MACRO + start, [*lines, "DRY_MACRO", *PROBE]) for start, lines in STARTS.items())]
    names = {}
    for n in range(FILES):
        part = made[n::FILES]
        names[f"cases{n}"] = [name for name, _ in part]
        text = "\nDRY_RESET\n".join("\n".join(lines) for _, lines in part)
        (folder / f"cases{n}.gcode").write_text("DRY_RESET\n" + text + "\n", encoding="utf-8")
    for path in sorted(CORPUS.glob("*.gcode")):
        names[path.stem] = [path.stem]
        text = BAMBU_ONLY.sub("BAMBU_M221_S", path.read_text(encoding="utf-8")).rstrip("\n")
        (folder / path.name).write_text("DRY_RESET\n" + text + "\n", encoding="utf-8")
    return names


def run_klipper(folder, files, local):
    os.environ["DRY_STATE"] = "1"
    if not local:
        return subprocess.run([str(ROOT / "tools/klipper_check.sh"), str(folder), *map(str, files)]).returncode
    runner = [sys.executable, "-I", str(ROOT / "tools/klipper/local.py"), local]
    with ThreadPoolExecutor(4) as pool:
        return max(pool.map(lambda f: subprocess.run([*runner, str(f), f"{f}.trace"]).returncode, files))


def differences(read_programs, bare, seen, count, table=None):
    """(title, the first difference or None) of every program; what a macro did is no matter for `bare`."""
    for title, lines in read_programs:
        if not (bare and title.startswith(MACRO)):
            yield title, compare(lines, Printer("klipper", bare, table), seen, count)


def noticed(what, read_programs, folder):
    old, new = CONTROLS[what]
    text = TABLE.read_text(encoding="utf-8")
    if text.count(old) != 1:
        raise ValueError(f"effects.toml has {text.count(old)} times what the control `{what}` changes")
    table = folder / "wrong.toml"
    table.write_text(text.replace(old, new), encoding="utf-8")
    load.cache_clear()
    return any(wrong for bare in (True, False)
               for _, wrong in differences(read_programs, bare, Counter(), Counter(), table))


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
        read_programs = []
        for file, titles in names.items():
            with open(folder / f"{file}.gcode.trace", encoding="utf-8") as trace:
                found = list(programs(trace))
            if len(found) != len(titles):
                print(f"{file}: Klipper read {len(found)} programs of {len(titles)}", file=sys.stderr)
                return 2
            read_programs += zip(titles, found)
        bad = 0
        for bare in (True, False):
            reading, seen, count, done = "bare" if bare else "normal", Counter(), Counter(), 0
            for title, wrong in differences(read_programs, bare, seen, count):
                done += 1
                bad += wrong is not None
                if wrong and bad <= 20:
                    print(f"DIFFERENT, {reading}: {title}: {wrong}")
            parts = sorted(n / count["lines"] for n in seen.values())
            print(f"{reading}: {done} programs, {count['lines']} lines, {count['moves']} moves; "
                  f"a field is known after {parts[0]:.0%} to {parts[-1]:.0%} of the lines")
        missed = [what for what in CONTROLS if not noticed(what, read_programs, folder)]
    print("Klipper and the interpreter agree" if not bad else f"{bad} programs differ")
    for what in missed:
        print(f"NOT NOTICED: {what}")
    print(f"{len(CONTROLS) - len(missed)} of {len(CONTROLS)} wrong tables were noticed")
    return int(bad > 0 or bool(missed))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
