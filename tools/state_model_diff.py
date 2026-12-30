#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The one machine state of the engine (crates/core/src/machine, ADR 0004) against the machine model, after every line.

    tools/state_model_diff.py RUNNER           only this comparison, on all programs of cases.py, also those of odd()
    tools/state_model_diff.py RUNNER NAME      one program, printed

RUNNER is target/release/examples/run_programs. tools/engine_model_diff.py runs the same as one of its parts, and writes the
figures into docs/metrics/engine_model.json.

After every line of every program, on each firmware, these must be equal to those of the interpreter in its normal reading,
exactly (-0 is 0) and with the same reason if they are unknown: every field of the state, the moves (kind, ends, filament,
feedrate, tool, temperature of the nozzle), why the print has ended, and which words made the firmware refuse a command.

If nobody named the firmware (`unnamed`), the three interpreters together are the measure: a value that all three have, and
where nobody knows it the reason of the first; else it is unknown because the firmwares differ. A move that not all three
make has no known value. A line is to be reported if a difference begins with it: a field, or whether the print goes on, that
did not differ before; a move that not all make, unless the print has ended on one; a filament or feedrate of a move that all
make, though none of FROM differed. After the print has ended on one firmware its state stands still and is still compared.

EXCEPTIONS names what is not compared, and why. Exit: 0 no difference, 1 a difference or a control not seen, 2 usage.
"""
import json
import os
import subprocess
import sys
import time
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "conformance/machine-model"), str(ROOT / "tools")]
from cases import cases, odd  # noqa: E402
from interpreter import Printer, Refuse, Unknown, known  # noqa: E402
from model_machine import Remembered  # noqa: E402
from rust_table import NUMBERS, OTHERS  # noqa: E402

FIRMWARES = ("klipper", "marlin", "rrf")
UNNAMED = "unnamed"
DIFFER = Unknown("firmwares differ")
MOVE = ("kind", "start", "end", "filament", "feedrate", "tool", "temperature")
FROM = {"filament": {"units", "distance", "e_mode", "e", "flow", "tool"}, "feedrate": {"feedrate", "speed", "f_mode"}}
FIELDS = (*NUMBERS, *OTHERS)
COMPARED = (*FIELDS, "moves", "stopped", "refused", "reported")
EXCEPTIONS = {
    "refused, unnamed": "the engine does not say it if nobody named the firmware, because it is another word on each",
    "reported, on a named firmware": "there is nothing to differ",
}


class Left(NamedTuple):
    """What a line leaves behind."""
    state: dict
    moves: list
    stopped: object
    refused: list
    reported: bool


# What the model says.

class Model(Printer):
    kept = ("state", "stopped", "block")
    beside = ()

    def line(self, text):
        self.refused = []
        return Ran(*super().line(text), self.refused)

    def obey(self, row):
        try:
            super().obey(row)
        except Refuse as refuse:
            self.refused.append(str(refuse).split()[-1])
            raise


class Ran(NamedTuple):
    text: str
    before: dict
    after: dict
    moves: list
    stopped: object
    refused: list


machines = {}


def machine_for(firmware):
    if firmware not in machines:
        machines[firmware] = Remembered(Model(firmware))
    return machines[firmware]


def agreed(values):
    first = values[0]
    return first if all(v == first for v in values) or not any(map(known, values)) else DIFFER


def of_the_tool(firmware, state, field):
    printer = Printer(firmware)
    printer.state = state
    return printer.of_tool(field, state["tool"])


def one_state(states, stopped):
    """What holds whichever firmware it is."""
    out = {}
    for field in FIELDS:
        values = [state[field] for state in states]
        if not isinstance(values[0], dict):
            out[field] = agreed(values)
            continue
        tools = {tool for value in values for tool in value} - {"active"}
        out[field] = {tool: agreed([value.get(tool, value["*"]) for value in values]) for tool in tools}
    if not known(out["tool"]):
        for field in ("nozzle", "flow"):
            out[field]["active"] = agreed([of_the_tool(f, state, field) for f, state in zip(FIRMWARES, states)])
    return out, agreed(stopped)


def one_move(moves):
    """The move with this number of each firmware, None where there is none."""
    there = [m for m in moves if m]
    if len(there) < len(moves) or len({m[0] for m in there}) > 1:
        return (there[0][0], (DIFFER,) * 3, (DIFFER,) * 3, *[DIFFER] * 4)
    kind, starts, ends, *others = zip(*there)
    return (kind[0], *(tuple(agreed(axis) for axis in zip(*places)) for places in (starts, ends)), *map(agreed, others))


def differing(state, stopped):
    return {field for field, value in (*state.items(), ("stopped", stopped))
            if DIFFER in (value.values() if isinstance(value, dict) else [value])}


def together(lines, stopped_before):
    """The Left of the same line on the three firmwares."""
    state, stopped = one_state([line.after for line in lines], [line.stopped for line in lines])
    count = max(len(line.moves) for line in lines)
    moves = [one_move([line.moves[n] if n < len(line.moves) else None for line in lines]) for n in range(count)]
    before = differing(*one_state([line.before for line in lines], stopped_before))
    all_make_them = len({len(line.moves) for line in lines}) == 1
    begins = any(move[MOVE.index(part)] == DIFFER and not sources & before for move in moves for part, sources in FROM.items())
    reported = bool(differing(state, stopped) - before) or (begins if all_make_them else "stopped" not in before)
    return Left(state, moves, stopped, [], reported)


# What the engine says.

def value(said):
    return Unknown(said["unknown"]) if isinstance(said, dict) else said


def decoded(said):
    state = dict(zip(NUMBERS, map(value, said["numbers"]), strict=True))
    state |= {field: {tool: value(v) for tool, v in said[field]} if field in ("nozzle", "flow") else value(said[field]) for field in OTHERS}
    moves = [(kind, tuple(map(value, start)), tuple(map(value, end)), *map(value, others)) for kind, start, end, *others in said["moves"]]
    return Left(state, moves, value(said["stopped"]), said["refused"], said["differs"])


# The comparison.

def differences(want, said):
    """The names of COMPARED that differ."""
    found = [field for field in FIELDS if want.state[field] != said.state[field]]
    found += [f"moves: {'number' if len(want.moves) != len(said.moves) else part}" for n, part in enumerate(MOVE)
              if [m[n] for m in want.moves] != [m[n] for m in said.moves]]
    return found + [name for name in COMPARED[-3:] if getattr(want, name) != getattr(said, name)]


def compare(program, lines, left):
    """(firmware, number of the line, what differs, Left of the model, Left of the engine) for each difference. `lines` is what the
    runner says of the program: for each firmware the numbers of what is in `left`."""
    ran = [machine_for(firmware).run(program) for firmware in FIRMWARES]
    if any(len(one) != len(program) for one in lines) or len(lines) != 4:
        raise ValueError("the runner did not answer for every line")
    for firmware, steps, numbers in zip(FIRMWARES, ran, lines):
        for at, (step, number) in enumerate(zip(steps, numbers), 1):
            seen = step.notes.setdefault("states", {})  # the same lines from the same state come again and again
            if number not in seen:
                line = step.line
                want = Left(line.after, [tuple(m) for m in line.moves], line.stopped, line.refused, False)
                seen[number] = [(what, want, left[number]) for what in differences(want, left[number])]
            yield from ((firmware, at, *one) for one in seen[number])
    before = (None,) * 3
    for at, (*steps, number) in enumerate(zip(*ran, lines[3]), 1):
        # The steps stand in the key by their number in memory, so they are kept, too.
        seen = steps[0].notes.setdefault("together", {})
        key = id(steps[1]), id(steps[2]), before
        if key not in seen:
            seen[key] = steps, together([step.line for step in steps], before), {}
        _, want, answers = seen[key]
        if number not in answers:
            answers[number] = [(what, want, left[number]) for what in differences(want, left[number])]
        yield from ((UNNAMED, at, *one) for one in answers[number])
        before = tuple(step.line.stopped for step in steps)


def shown(what, left):
    if what in FIELDS:
        return left.state[what]
    name, _, part = what.partition(": ")
    if part in MOVE:
        return [one[MOVE.index(part)] for one in left.moves]
    return len(left.moves) if part else getattr(left, name)


def judge(program, lines, left):
    """({(firmware, what): number}, [text])"""
    counts, texts = Counter(), []
    for firmware, at, what, want, said in compare(program, lines, left):
        counts[firmware, what] += 1
        texts.append((firmware, f"line {at}: {what} is {shown(what, said)}, the model has {shown(what, want)}"))
    return counts, texts


def figures(counts, programs):
    """For docs/metrics/engine_model.json. `counts` as judge gives them."""
    return {"programs": len(programs), "lines": sum(len(program) for _, program in programs), "fields": len(FIELDS),
            "differences": {f: sum(n for (firmware, _), n in counts.items() if firmware == f) for f in (*FIRMWARES, UNNAMED)},
            "by field": {f"{firmware}: {what}": number for (firmware, what), number in sorted(counts.items())}}


# Wrong answers on purpose.

BASE = ["G21", "G90", "M83", "T0", "M104 S200", "M106 S51", "G1 X10 Y10 Z0.3 E1 F1200", "M999999", "G1 X", "M109 R"]


def changed(this):
    """Another value than this one."""
    if isinstance(this, dict):
        return {**this, "*": changed(this["*"])}
    if isinstance(this, Unknown):
        return Unknown(this.reason + "?")
    return this + 1e-9 if isinstance(this, (int, float)) and not isinstance(this, bool) else f"not {this}"


def wrong_answers(want):
    """(what is wrong, the Left with it) for everything that a line leaves."""
    for field in FIELDS:
        yield field, want._replace(state={**want.state, field: changed(want.state[field])})
    if want.moves:
        for n, part in enumerate(MOVE):
            first = want.moves[0]
            other = (changed(first[n][0]), *first[n][1:]) if part in ("start", "end") else changed(first[n])
            yield f"moves: {part}", want._replace(moves=[(*first[:n], other, *first[n + 1:]), *want.moves[1:]])
        yield "moves: number", want._replace(moves=want.moves[1:])
    yield "stopped", want._replace(stopped=changed(want.stopped))
    yield "refused", want._replace(refused=[*want.refused, "X"])
    yield "reported", want._replace(reported=not want.reported)


def missed_controls():
    """(those that the comparison does not notice, how many there are)"""
    ran = [machine_for(firmware).run(BASE) for firmware in FIRMWARES]
    wants, before = [], (None,) * 3
    for steps in zip(*ran):
        lines = [step.line for step in steps]
        wants += [Left(line.after, [tuple(m) for m in line.moves], line.stopped, line.refused, False) for line in lines]
        wants.append(together(lines, before))
        before = tuple(line.stopped for line in lines)
    tried = [(n, what, want, wrong) for n, want in enumerate(wants) for what, wrong in wrong_answers(want)]
    missed = [f"state: {what} in answer {n}" for n, what, want, wrong in tried if what not in differences(want, wrong)]
    missed += [f"state: answer {n} is not equal to itself" for n, want in enumerate(wants) if differences(want, want)]
    return missed, len(tried) + len(wants)


# Alone.

class Runner:
    def __init__(self, runner):
        self.process = subprocess.Popen([runner], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.process.stdin.write("{}\n")  # no limits
        self.left = []

    def __call__(self, program):
        self.process.stdin.write(json.dumps([False, False, True, "\n".join(program) + "\n"]) + "\n")
        self.process.stdin.flush()
        states = json.loads(self.process.stdout.readline())["states"]
        self.left += map(decoded, states["new"])
        return states["lines"]


def start(runner):
    global ask
    ask = Runner(runner)


def work(job):
    name, program = job
    return name, *judge(program, ask(program), ask.left)


def main(argv):
    if len(argv) not in (1, 2):
        print(__doc__, file=sys.stderr)
        return 2
    programs = [one for one in (*cases(), *odd()) if one[0] in argv[1:] or not argv[1:]]
    if not programs:
        print("no such program", file=sys.stderr)
        return 2
    began, counts, shown_so_far = time.perf_counter(), Counter(), 0
    with ProcessPoolExecutor(min(4, os.cpu_count() or 1), initializer=start, initargs=(argv[0],)) as pool:
        for name, number, texts in pool.map(work, programs, chunksize=256):
            counts.update(number)
            for firmware, what in texts:
                if shown_so_far < int(os.environ.get("SHOWN", 20)):
                    shown_so_far += 1
                    print(f"DIFFERENT: {name}: {firmware}: {what}")
    if argv[1:]:
        print("\n".join(programs[0][1]))
    print(json.dumps(figures(counts, programs), indent=1))
    for what, why in EXCEPTIONS.items():
        print(f"not compared: {what}: {why}")
    missed, tried = missed_controls()
    print("\n".join(f"NOT NOTICED: {what}" for what in missed))
    print(f"{tried - len(missed)} of {tried} wrong answers were noticed; {time.perf_counter() - began:.0f} s")
    return int(bool(counts or missed))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
