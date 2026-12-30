#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Does a rewritten program push the filament that its source pushes, on Klipper, Marlin and RepRapFirmware?

    tools/rewrite_filament_diff.py DRY [NAME]       DRY is the dry binary; with NAME one program, printed

The programs KINDS of conformance/machine-model/cases.py go through `dry rewrite-gcode` in each of MODES, with
relative and with absolute E. The interpreter of the machine model, which shares no code with the engine, runs the
source and the result on each firmware. A command that may change the E coordinate there (`may` in the table, for
instance as a macro) does, so that a rewrite which relies on it is seen.

Every source line has a mark in a comment, and a line that rewrite copies keeps it. A copied line must push what it
pushes in the source. Between two of them, every move that pushes must end where the source stood with as much
filament pushed. `max` puts moves in another order and coasts, so there only the filament pushed and
withdrawn counts, less at most what coasting may leave out.

Only filament is compared. KNOWN lists the open findings that show here, each with the number of rewrites that it
explains. Another number is a fault: more may be a new defect under an old name, fewer a finding that is gone.
Each run also changes good rewrites on purpose (CONTROLS) and fails if that is not seen.
Exit: 0 the same filament, 1 a difference, another count of KNOWN or a control not seen, 2 a fault of the setup.
"""
import itertools
import math
import os
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path
from typing import NamedTuple

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "conformance/machine-model"))
from cases import cases  # noqa: E402
from interpreter import Printer, known, load, may_parts  # noqa: E402

FIRMWARES = ("klipper", "marlin", "rrf")
MODES = {"plain": [], "optimize": ["--optimize"], "safe": ["--mode", "safe"], "balanced": ["--mode", "balanced"],
         "max": ["--mode", "max"]}
VARIANTS = {name + e: [*flags, *(["--absolute-e"] if e else [])] for name, flags in MODES.items()
            for e in ("", ", absolute E")}
KINDS = ("print: ", "e: ", "beside: ", "neutral: ")
MARK = re.compile(r" ;@(\d+)$")
FILAMENT = 2e-6  # mm, of one word; rewrite writes six decimals
PLACE = 0.002  # mm
SHOWN = int(os.environ.get("SHOWN", 20))  # differences printed
MACRO_PUSHES = 7.25  # mm that a macro is taken to move the E coordinate


class Reading(NamedTuple):
    """How rewrite takes a firmware, where it is not so: rows of the table with other statements, other rules, whether a
    command changes no E here because it changes none on another firmware that has it, and whether the flow factor scales
    what is pushed and nothing that is withdrawn. `count` rewrites differ from their source because of it."""
    count: int
    rows: dict = {}
    rule: dict = {}
    as_elsewhere: bool = False
    flow_pushes: bool = False


# The open findings of docs/findings.md that show here. A difference belongs to one if there is none on a machine that is
# as rewrite takes it. {finding: {firmware: that reading}}
KNOWN = {
    "F6": {"klipper": Reading(290, flow_pushes=True), "marlin": Reading(290, flow_pushes=True),
           "rrf": Reading(96, flow_pushes=True, rule={"factors": "every move"})},
    "F58": {"marlin": Reading(350, rows={"G90": ["distance = absolute"]})},
    "F63": {"rrf": Reading(100, rows={"M121": []})},
    "F81": {"klipper": Reading(80, rows={"G01": ["move"]}), "marlin": Reading(90, rule={"case": "either"}),
            "rrf": Reading(88, rule={"e_after_digit": "a word"})},
    "F82": {"rrf": Reading(200, rows={"M221": ["flow = S / 100"]})},
    "F83": {"marlin": Reading(1500, rows={"G20": ["units = 25.4"]})},
    "F84": {"klipper": Reading(140, as_elsewhere=True), "marlin": Reading(20, as_elsewhere=True),
            "rrf": Reading(20, as_elsewhere=True)},
}


class Machine(Printer):
    """The firmware alone, with tool 0, where a command that may change E does."""

    def __init__(self, firmware, readings=()):
        super().__init__(firmware, bare=True)
        self.set("tool", 0)
        self.rows, self.rule, self.others = dict(self.rows), dict(self.rule), load()[0]["neutral"]
        self.as_elsewhere = any(reading.as_elsewhere for reading in readings)
        self.flow_pushes = any(reading.flow_pushes for reading in readings)
        for reading in readings:
            self.rule |= reading.rule
            self.rows |= {name: {firmware: {"do": do}} for name, do in reading.rows.items()}

    def record(self, kind, start, filament, feedrate):
        if self.flow_pushes and known(filament) and filament < 0:
            flow = self.of_tool("flow", self.state["tool"])
            filament = filament / flow if known(flow) and flow else filament
        super().record(kind, start, filament, feedrate)

    def obey(self, row):
        if row is self.rows["left out"]:
            # The table says nothing about it. Units and modes stay, as in every part of Dry (F63).
            row = self.rows["unknown command"]
        cell, elsewhere = row[self.firmware], self.as_elsewhere and self.known_elsewhere(row)
        if cell == "unknown":
            cell = self.rows["unknown command"][self.firmware]
        may = [may_parts(text) for text in cell.get("may", [])]
        # The condition is about the state before the command.
        changed = any("e" in self.names(fields.split(":")[0]) and (not condition or self.test(condition) is not False)
                      for condition, fields in may)
        super().obey(row)
        if changed and not elsewhere:
            self.set("e", self.state["e"] + MACRO_PUSHES)

    def known_elsewhere(self, row):
        """Whether this firmware does not have the command and another does."""
        name = self.command_now.name
        cells = self.others.get(name) or ({f: row[f] for f in FIRMWARES if f in row} if name in self.rows else {})
        return cells.get(self.firmware) == "unknown" and any(cell != "unknown" for cell in cells.values())


def marked(lines):
    return [f"{line} ;@{number}" for number, line in enumerate(lines)]


def run(lines, firmware, readings=()):
    """(mark or None, moves that push, stopped, state before) of each line."""
    machine = Machine(firmware, readings)
    out = []
    for text in lines:
        line, mark = machine.line(text), MARK.search(text)
        pushes = [m for m in line.moves if m.filament != 0]
        out.append((int(mark[1]) if mark else None, pushes, bool(line.stopped), line.before))
    return out


def total(moves):
    """Filament pushed, withdrawn, and the number of amounts that the configuration decides."""
    sure = [m.filament for m in moves if known(m.filament)]
    return sum(f for f in sure if f > 0), sum(f for f in sure if f < 0), len(moves) - len(sure)


def text(amount):
    pushed, withdrawn, unknown = amount
    return f"{pushed:.5f} mm{withdrawn:+.5f}" + (f" and {unknown} unknown amounts" if unknown else "")


def near(a, b, slack):
    return a[2] == b[2] and abs(a[0] - b[0]) <= slack and abs(a[1] - b[1]) <= slack


def at(place, other):
    return all(not known(a) or not known(b) or abs(a - b) <= PLACE for a, b in zip(place, other))


def in_order(want, got, slack):
    """The first move of `got` that ends where the source never stood with as much filament pushed."""
    vertices = [(m.end, total(want[:n + 1])) for n, m in enumerate(want)]
    for n, move in enumerate(got):
        pushed = total(got[:n + 1])
        while vertices and not (at(vertices[0][0], move.end) and near(vertices[0][1], pushed, slack)):
            vertices.pop(0)
        if not vertices:
            return f"{text(pushed)} are pushed at {move.end}, not so in the source"
    return None


def coasted(moves):
    """What coasting may leave out: the last 0.3 mm of a run, or half of a shorter one. Any move may end its run."""
    out = 0
    for m in moves:
        length = math.sqrt(sum((b - a) ** 2 for a, b in zip(m.start, m.end) if known(a) and known(b)))
        somewhere = m.kind == "arc" or not all(map(known, (*m.start, *m.end)))
        if known(m.filament) and m.filament > 0 and (length > 0 or somewhere):
            out += m.filament * min(0.5, 0.3 / length if length and not somewhere else 0.5)
    return out


def difference(source, rewritten, reorders):
    """The first difference in filament between two runs, or None."""
    copied = [n for n, line in enumerate(rewritten) if line[0] is not None]
    begin, last = 0, -1
    for n in [*copied, len(rewritten)]:
        mark = rewritten[n][0] if n < len(rewritten) else len(source)
        if mark <= last:
            return "the copied lines come in another order"
        want = [m for line in source[last + 1:mark] for m in line[1]]
        got = [m for line in rewritten[begin:n] for m in line[1]]
        if any(line[2] for line in source[last + 1:mark]):
            return None  # the source ends here, and nobody asks what comes after
        if any(line[2] for line in rewritten[begin:n]):
            return f"lines {last + 1} to {mark - 1}: " + "the rewrite ends the print"
        slack = FILAMENT * (1 + len(want) + len(got))
        a, b = total(want), total(got)
        less = coasted(want) if reorders else 0
        if not near(a, b, slack) and not (near((0, *a[1:]), (0, *b[1:]), slack) and -slack <= a[0] - b[0] <= less + slack):
            return f"lines {last + 1} to {mark - 1}: " + f"{text(b)} instead of {text(a)}"
        wrong = None if reorders else in_order(want, got, slack)
        if wrong:
            return f"lines {last + 1} to {mark - 1}: " + wrong
        if n == len(rewritten):
            return None
        a, b = total(source[mark][1]), total(rewritten[n][1])
        if not near(a, b, 2 * FILAMENT):
            return f"line {mark}: " + f"the copied line pushes {text(b)} instead of {text(a)}"
        if source[mark][2]:
            return None
        if rewritten[n][2]:
            return f"line {mark}: " + "the rewrite ends the print"
        begin, last = n + 1, mark
    return None


def findings(source, rewritten, firmware, reorders):
    """The entries of KNOWN that together explain a difference, as few as possible, or None."""
    here = [finding for finding in KNOWN if firmware in KNOWN[finding]]
    for number in (1, 2):
        for some in itertools.combinations(here, number):
            readings = [KNOWN[finding][firmware] for finding in some]
            if not difference(run(source, firmware, readings), run(rewritten, firmware, readings), reorders):
                return some
    return None


def judge(job):
    """[(variant, firmware, what, findings or None)] for one program."""
    _, lines, results = job
    source = marked(lines)
    runs = {f: run(source, f) for f in FIRMWARES}
    found, seen = [], {}
    for variant, rewritten in results.items():
        if not rewritten:
            continue
        key = rewritten, variant.startswith("max")
        if key not in seen:
            after = rewritten.splitlines()
            wrong = {f: difference(runs[f], run(after, f), key[1]) for f in FIRMWARES}
            seen[key] = [(f, what, findings(source, after, f, key[1])) for f, what in wrong.items() if what]
        found += [(variant, *one) for one in seen[key]]
    return found


def rewrite(dry, lines, flags):
    """The rewritten program, or None if dry refuses to import it. What it can import it must rewrite."""
    done = subprocess.run([dry, "rewrite-gcode", "/dev/stdin", *flags], input="\n".join(marked(lines)) + "\n",
                          capture_output=True, text=True, close_fds=False)
    if done.returncode and "cannot import" not in done.stderr:
        raise RuntimeError(done.stderr)
    return None if done.returncode else done.stdout


# name: (source, a wrong rewrite of it, whether it is one of `max`), with `@` for a mark
CONTROLS = {
    "F80: the copied E counts from the coordinate before the moves": (
        ["M82", "G1 X10 E1", "G1 X20 E2 S1"], ["M82 ;@0", "M83", "G1 X10 E1", "M82", "G1 X20 E2 S1 ;@2"], False),
    "a bead gets the filament of the next": (
        ["M83", "G1 X10 E1", "G1 X20 E2"], ["M83 ;@0", "G1 X10 E2", "G1 X20 E1"], False),
    "a bead is lost": (["M83", "G1 X10 E1", "G1 X20 E1"], ["M83 ;@0", "G1 X10 E1"], True),
    "a retraction is lost": (["M83", "G1 X10 E1", "G1 E-1", "G1 X20", "G1 E1"], ["M83 ;@0", "G1 X10 E1"], True),
    "a prime comes after the copied line": (
        ["M83", "G1 E1", "M106 S9", "G1 X20 E1"], ["M83 ;@0", "M106 S9 ;@2", "G1 E1", "G1 X20 E1"], False),
}


def missed_controls():
    for what, (lines, wrong, reorders) in CONTROLS.items():
        source = marked(lines)
        if not any(difference(run(source, f), run(wrong, f), reorders) for f in FIRMWARES):
            yield what


def main(argv):
    if len(argv) not in (1, 2) or argv[0].startswith("-"):
        print(__doc__, file=sys.stderr)
        return 2
    dry, wanted = argv[0], argv[1:]
    programs = [(name, lines) for name, lines in cases() if name.startswith(KINDS) and (not wanted or name in wanted)]
    if not programs:
        print("no such program", file=sys.stderr)
        return 2
    workers = min(4, os.cpu_count() or 1)
    with ThreadPoolExecutor(workers) as pool:
        texts = [*pool.map(lambda job: rewrite(dry, *job), ((lines, flags) for _, lines in programs
                                                             for flags in VARIANTS.values()), chunksize=1)]
    jobs = [(name, lines, dict(zip(VARIANTS, texts[n * len(VARIANTS):]))) for n, (name, lines) in enumerate(programs)]
    with ProcessPoolExecutor(workers) as pool:
        judged = [*pool.map(judge, jobs, chunksize=16)]

    new, listed, shown = Counter(), Counter(), 0
    for (name, lines, results), found in zip(jobs, judged):
        for variant, firmware, what, why in found:
            if why:
                listed.update((finding, firmware) for finding in why)
            else:
                new[firmware, variant] += 1
            if wanted or (not why and shown < SHOWN):
                shown += 1
                print(f"{' and '.join(why) if why else 'DIFFERENT'}: {name}: {variant}: {firmware}: {what}")
        if wanted:
            print("\n".join(marked(lines)))
            for variant, text in results.items():
                print(f"--- {variant}\n{text}")
    refused = sum(text is None for text in texts)
    print(f"{len(programs)} programs, {len(texts) - refused} rewrites compared, {refused} refused at import")
    for firmware in FIRMWARES:
        print(f"{firmware}: " + ", ".join(f"{variant} {new[firmware, variant]}" for variant in VARIANTS))
    if wanted:
        return int(bool(new))
    expected = {(finding, firmware): reading.count for finding, readings in KNOWN.items() for firmware, reading in readings.items()}
    print("known: " + ", ".join(f"{' '.join(entry)} {listed[entry]}" for entry in expected))
    changed, missed = [entry for entry in expected if listed[entry] != expected[entry]], [*missed_controls()]
    for entry in changed:
        print(f"ANOTHER COUNT: {' on '.join(entry)} explains {listed[entry]} differences, and KNOWN says {expected[entry]}. "
              "Look at each new one before the number is changed; an entry that explains none must go")
    for what in missed:
        print(f"NOT NOTICED: {what}")
    print(f"{len(CONTROLS) - len(missed)} of {len(CONTROLS)} wrong rewrites were noticed")
    return int(bool(new) or bool(changed) or bool(missed))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
