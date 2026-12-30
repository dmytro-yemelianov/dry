# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Does a rewritten program do what its source does, on Klipper, Marlin and RepRapFirmware? tools/engine_model_diff.py runs it.

The programs KINDS of conformance/machine-model/cases.py are rewritten in each of MODES, with relative and with absolute
E. The interpreter of the machine model, which shares no code with the engine, runs the source and the result on each
firmware. A command that may change the E coordinate or the feedrate there (`may` in the table, for instance as a macro)
does, so that a rewrite which relies on them is seen.

Every source line has a mark in a comment, and a line that rewrite copies keeps it. Two things are compared:

- `difference`, the filament. A copied line must push what it pushes in the source. Between two of them, every move that
  pushes must end where the source stood with as much filament pushed.
- `other_difference`, the rest. At each copied line and at the end the fields of STATE are those of the source. The moves
  are the same, one after the other, with the same feedrate, temperature, fan and tool; one move may stand for several
  on one line. `E` is compared by what it pushes only, and a value that the source's firmware does not know not at all.

What a mode changes on purpose: `balanced` and `max` may be slower, not faster. `max` puts moves in another order, lifts
travels and coasts, so there every bead of the source is printed and no other, and only the filament pushed and withdrawn
counts, less at most what coasting may leave out.

KNOWN lists the open findings that show here.
"""
import itertools
import math
import re
from typing import NamedTuple

from interpreter import known, load, may_parts
from model_machine import Machine as AnyMachine, Remembered

FIRMWARES = ("klipper", "marlin", "rrf")
MODES = {"plain": [], "optimize": ["--optimize"], "safe": ["--mode", "safe"], "balanced": ["--mode", "balanced"],
         "max": ["--mode", "max"]}
PLAIN = re.compile(r"\s*(N\d+\s*)?G0*[0-3](\s*[XYZEFIJ]\s*[-+.\d]+)*\s*(\*\d+)?", re.I)  # motion that a rewrite may write otherwise
WRITTEN = re.compile(r"G[0-3]( [XYZEFIJ]-?[\d.]+)*|G2[01]|G9[01]|M8[23]|G92 E-?[\d.]+|M221 S[\d.]+")  # what a rewrite adds
KINDS = ("print: ", "e: ", "beside: ", "hidden: ", "neutral: ")
MARK = re.compile(r" ;@(\d+)$")
FILAMENT = 2e-6  # mm, of one word; rewrite writes six decimals
PLACE = 0.002  # mm
STATE = {"x": PLACE, "y": PLACE, "z": PLACE, "feedrate": 0.01} | dict.fromkeys((
    "ox", "oy", "oz", "hx", "hy", "hz", "units", "distance", "e_mode", "f_mode", "plane", "nozzle", "bed", "fan", "flow",
    "speed", "tool"), 1e-6)  # field: how far a number may be off
MACRO_PUSHES = 7.25  # mm that a macro is taken to move the E coordinate
MACRO_FEEDRATE = 777  # mm/min that a macro is taken to leave


class Reading(NamedTuple):
    """How rewrite takes a firmware, where it is not so: rows of the table with other statements, other rules, whether a
    command changes no E here because it changes none on another firmware that has it, and whether the flow factor scales
    what is pushed and nothing that is withdrawn."""
    rows: dict = {}
    rule: dict = {}
    as_elsewhere: bool = False
    flow_pushes: bool = False
    e_mode: str | None = None  # at the start
    modal: bool = False  # a line without a command is a move
    needs: str = ""  # a line of the program that it takes


# The open findings of docs/findings.md that show here. A difference belongs to one if there is none on a machine that is
# as rewrite takes it. {finding: {firmware: that reading}}
KNOWN = {
    "F6": {"klipper": Reading(flow_pushes=True), "marlin": Reading(flow_pushes=True),
           "rrf": Reading(flow_pushes=True, rule={"factors": "every move"})},
    "F77": dict.fromkeys(FIRMWARES, Reading(needs="M117", rule={"commands": "every one", "text_commands": []})),
    "F79": {"marlin": Reading(needs=r"[GMT]\d.*M8[23]", rows={"G90": ["distance = absolute"]})},
    "F86": dict.fromkeys(("klipper", "marlin"), Reading(needs=r"G9[3-7]|G4[0139]|G64|M[3-9]\b", rule={"commands": "every one"})),
    "F58": {"marlin": Reading(rows={"G90": ["distance = absolute"]})},
    "F63": {"rrf": Reading(rows={"M121": []})},
    "F81": {"klipper": Reading(rows={"G01": ["move"]}), "marlin": Reading(rule={"case": "either"}),
            "rrf": Reading(rule={"e_after_digit": "a word", "checksum": "cut the line at it"})},
    "F82": {"rrf": Reading(rows={"M221": ["flow = S / 100"]})},
    "F83": {"marlin": Reading(rows={"G20": ["units = 25.4"]})},
    "F84": {"klipper": Reading(as_elsewhere=True), "marlin": Reading(as_elsewhere=True),
            "rrf": Reading(as_elsewhere=True)},
    "F92": {"rrf": Reading(rows=dict.fromkeys(("G0", "G1"), ["when F > 0: feedrate = F * units", "move"]))},
    "F93": {"klipper": Reading(e_mode="relative"), "rrf": Reading(e_mode="relative")},
    "F94": dict.fromkeys(FIRMWARES, Reading(modal=True)),
}
ADDED = {"F95": re.compile(r"F[\d.]+")}  # lines that rewrite writes and no firmware reads
LOST = {"F94": re.compile("X.*")}  # lines that rewrite takes for motion, though no firmware does


class Machine(AnyMachine):
    """The firmware alone, with tool 0, where a command that may change E or the feedrate does."""

    def __init__(self, firmware, readings=()):
        super().__init__(firmware, bare=True)
        self.set("tool", 0)
        self.rows, self.rule, self.others = dict(self.rows), dict(self.rule), load()[0]["neutral"]
        self.as_elsewhere = any(reading.as_elsewhere for reading in readings)
        self.flow_pushes = any(reading.flow_pushes for reading in readings)
        for reading in readings:
            self.modal = self.modal or reading.modal
            if reading.e_mode:
                self.set("e_mode", reading.e_mode)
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
        changed = {field for condition, fields in may if not condition or self.test(condition) is not False
                   for field in self.names(fields.split(":")[0])}
        super().obey(row)
        if "e" in changed and not elsewhere:
            self.set("e", self.state["e"] + MACRO_PUSHES)
        # What `G53` may run is the rest of its line, and no program has an F there.
        if "feedrate" in changed and not elsewhere and self.command_now.name != "G53":
            self.set("feedrate", MACRO_FEEDRATE)

    def known_elsewhere(self, row):
        """Whether this firmware does not have the command and another does."""
        name = self.command_now.name
        cells = self.others.get(name) or ({f: row[f] for f in FIRMWARES if f in row} if name in self.rows else {})
        return cells.get(self.firmware) == "unknown" and any(cell != "unknown" for cell in cells.values())


def marked(lines):
    return [f"{line} ;@{number}" for number, line in enumerate(lines)]


class Ran(NamedTuple):
    mark: int | None
    pushes: list
    stopped: bool
    before: dict
    moves: list  # with what is beside each


machines = {}


def machine_for(firmware, some=()):
    """The firmware as these findings of KNOWN take it."""
    if (firmware, some) not in machines:
        machines[firmware, some] = Remembered(Machine(firmware, [KNOWN[f][firmware] for f in some]))
    return machines[firmware, some]


def run(lines, firmware, some=(), machine=None):
    """What each line does, and a last line that does nothing."""
    machine = machine or machine_for(firmware, some)
    marks = [MARK.search(text) for text in lines]
    steps = machine.run([text[:mark.start()] if mark else text for text, mark in zip(lines, marks)])
    out = [Ran(int(mark[1]) if mark else None, step.pushing, bool(step.line.stopped), step.line.before, step.moving)
           for step, mark in zip(steps, marks)]
    return [*out, Ran(None, [], False, (steps[-1].line.after if steps else machine.start.left["state"]), [])]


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
    return not known(place) or not known(other) or all(not known(a) or not known(b) or abs(a - b) <= PLACE for a, b in zip(place, other))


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


def difference(source, rewritten, mode):
    """The first difference in filament between two runs, or None."""
    source, rewritten, reorders = source[:-1], rewritten[:-1], mode == "max"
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


def same(a, b, slack=1e-6):
    """Whether b is a; what is unknown in the source is not compared."""
    if isinstance(a, dict):
        return all(same(a.get(t, a["*"]), b.get(t, b["*"]), slack) for t in {*a, *b} - {"active"})
    if not known(a) or not known(b):
        return not known(a)
    return abs(a - b) <= slack if isinstance(a, (int, float)) and isinstance(b, (int, float)) else a == b


def on_line(point, start, end):
    """Whether a point lies between two others, as far as the coordinates are known."""
    axes = [axis for axis in zip(point, start, end) if all(map(known, axis))]
    length = sum((b - a) ** 2 for _, a, b in axes)
    part = min(1, max(0, sum((p - a) * (b - a) for p, a, b in axes) / length)) if length else 0
    return all(abs(p - (a + part * (b - a))) <= PLACE for p, a, b in axes)


def unlike(old, new, slower):
    """What one move has otherwise than the other, or None."""
    (a, beside_a), (b, beside_b) = old, new
    if a.kind != b.kind:
        return f"{b.kind} instead of {a.kind}"
    if a.kind == "arc" and not (same(beside_a.clockwise, beside_b.clockwise) and at(beside_a.centre, beside_b.centre)):
        return f"an arc {beside_b.clockwise, beside_b.centre} instead of {beside_a.clockwise, beside_a.centre} (clockwise, centre)"
    for what, x, y in (("fan", beside_a.fan, beside_b.fan), ("tool", a.tool, b.tool), ("temperature", a.temperature, b.temperature)):
        if not same(x, y):
            return f"{what} {y} instead of {x}"
    if not same(a.feedrate, b.feedrate, 0.01) and not (slower and known(b.feedrate) and 0 < b.feedrate < a.feedrate):
        return f"feedrate {b.feedrate} instead of {a.feedrate}"
    return None


def other_path(want, got, slower):
    """The first move of `got` that is not the next one of `want`, or several of them on one line."""
    rest = [*want]
    for move in got:
        while True:
            if not rest:
                return f"a move to {move[0].end} that the source does not make"
            one = rest.pop(0)
            wrong = unlike(one, move, slower)
            if wrong:
                return f"to {move[0].end}: {wrong}"
            if at(one[0].end, move[0].end):
                break
            if move[0].kind == "arc" or not on_line(one[0].end, move[0].start, move[0].end):
                return f"{one[0].end} is not on the way to {move[0].end}"
    return f"no move to {rest[0][0].end}" if rest else None


def other_beads(want, got):
    """The first bead of one side that the other does not print, or prints otherwise."""
    want, got = ([(m, b) for m, b in moves if known(m.filament) and m.filament > 0 and (m.kind == "arc" or not at(m.start, m.end))]
                 for moves in (want, got))

    def share(a, b):
        """Whether two beads have more than a point in common. Of an arc the model knows only the ends."""
        a, b = a[0], b[0]
        if "arc" in (a.kind, b.kind):
            return a.kind == b.kind and (at(a.start, b.start) or at(a.end, b.end))
        if a.start == b.start and a.end == b.end:
            return True
        both = [p for p in (a.start, a.end, b.start, b.end) if on_line(p, a.start, a.end) and on_line(p, b.start, b.end)]
        return any(not at(p, q) for p in both for q in both)

    for bead in got:
        olds = [old for old in want if share(old, bead)]
        wrong = [unlike(old, bead, slower=True) for old in olds]
        if not olds or all(wrong):
            return f"to {bead[0].end}: {wrong[0]}" if olds else f"a bead to {bead[0].end} that the source does not print"
    return next((f"no bead to {old[0].end}" for old in want if not any(share(old, bead) for bead in got)), None)


def other_difference(source, rewritten, mode):
    """The first difference between two runs in anything but filament, or None."""
    begin, last = 0, -1
    for n, line in enumerate(rewritten):
        if line.mark is None and n < len(rewritten) - 1:
            continue
        mark = len(source) - 1 if line.mark is None else line.mark
        if mark <= last or any(one.stopped for one in [*source[last + 1:mark], *rewritten[begin:n]]):
            return None  # `difference` says so
        want, got = ([m for one in lines for m in one.moves] for lines in (source[last + 1:mark], rewritten[begin:n]))
        wrong = other_beads(want, got) if mode == "max" else other_path(want, got, mode == "balanced")
        if wrong:
            return f"lines {last + 1} to {mark - 1}: {wrong}"
        old, new = source[mark].before, line.before
        for field, slack in STATE.items():
            if old[field] != new[field] and not same(old[field], new[field], slack):
                return f"line {mark}: {field} is {new[field]} instead of {old[field]}"
        wrong = other_path(source[mark].moves, line.moves, False)
        if wrong:
            return f"line {mark}: {wrong}"
        if source[mark].stopped or line.stopped:
            return None
        begin, last = n + 1, mark
    return None


ASPECTS = {"filament": difference, "other": other_difference}


def other_lines(program, rewritten):
    """[(what, findings or None)] of the first line that is not plain motion and does not stand in the rewrite as it was,
    and of the first that the rewrite adds or copies again or elsewhere."""
    out, last = [], -1
    for line in rewritten:
        mark = MARK.search(line)
        if mark and int(mark[1]) <= last or not mark and not WRITTEN.fullmatch(line):
            why = tuple(finding for finding, added in ADDED.items() if added.fullmatch(line))
            out = [(f"{line} is added", why or None)]
            break
        last = int(mark[1]) if mark else last
    copied = {int(mark[1]): line[:mark.start()] for line in rewritten if (mark := MARK.search(line))}
    for n, line in enumerate(program):
        if copied.get(n, line if PLAIN.fullmatch(line) else None) != line:
            why = tuple(finding for finding, lost in LOST.items() if n not in copied and lost.fullmatch(line))
            return [*out, (f"line {n}: {copied.get(n, 'nothing')} instead of {line}", why or None)]
    return out


def findings(source, rewritten, firmware, mode, compare, named):
    """The entries of KNOWN that together explain a difference, as few as possible, or None."""
    here = [finding for finding, on in KNOWN.items() if firmware in on and (named or finding != "F93")
            and any(re.search(on[firmware].needs, line) for line in source)]
    for number in (1, 2, 3):
        for some in itertools.combinations(here, number):
            if not compare(run(source, firmware, some), run(rewritten, firmware, some), mode):
                return some
    return None


def judge(program, rewrites, firmwares=FIRMWARES, named=False):
    """[(aspect, mode, absolute E, firmware, what, findings or None)] for one program. Whether a line is there has no
    firmware."""
    source = marked(program)
    found, seen = [], {}
    for mode, texts in rewrites.items():
        for absolute_e, text in enumerate(texts):
            key = text, mode if mode in ("balanced", "max") else ""
            if key not in seen:
                lines = text.splitlines()
                seen[key] = [("lines", "any", *lost) for lost in other_lines(program, lines)]
                for (name, compare), f in itertools.product(ASPECTS.items(), firmwares):
                    what = compare(run(source, f), run(lines, f), mode)
                    if what:
                        seen[key].append((name, f, what, findings(source, lines, f, mode, compare, named)))
            found += [(name, mode, bool(absolute_e), *rest) for name, *rest in seen[key]]
    return found


HEAD = ["M83", "M104 S200", "M106 S51", "G1 X10 Y10 Z1 F1200", "G1 X20 E1", "G1 X20 Y20 E1"]


def bad(*lines):
    """A rewrite of HEAD and `M400` that does `lines` in place of its moves."""
    return [*HEAD, "M400"], [f"{line} ;@{n}" for n, line in enumerate(HEAD[:3])] + [*lines, "M400 ;@6"]


# name: (source, a wrong rewrite of it, its mode, the aspect that must notice it), with `@` for a mark
CONTROLS = {
    "F80: the copied E counts from the coordinate before the moves": (
        ["M82", "G1 X10 E1", "G1 X20 E2 S1"], ["M82 ;@0", "M83", "G1 X10 E1", "M82", "G1 X20 E2 S1 ;@2"], "safe", "filament"),
    "a bead gets the filament of the next": (
        ["M83", "G1 X10 E1", "G1 X20 E2"], ["M83 ;@0", "G1 X10 E2", "G1 X20 E1"], "safe", "filament"),
    "a bead is lost": (["M83", "G1 X10 E1", "G1 X20 E1"], ["M83 ;@0", "G1 X10 E1"], "max", "filament"),
    "a retraction is lost": (["M83", "G1 X10 E1", "G1 E-1", "G1 X20", "G1 E1"], ["M83 ;@0", "G1 X10 E1"], "max", "filament"),
    "a prime comes after the copied line": (
        ["M83", "G1 E1", "M106 S9", "G1 X20 E1"], ["M83 ;@0", "M106 S9 ;@2", "G1 E1", "G1 X20 E1"], "safe", "filament"),
    "a corner is cut": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 Y20 E2"), "safe", "other"),
    "a corner is cut in `max`": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 Y20 E2"), "max", "other"),
    "a move is faster": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1 F1300", "G1 Y20 E1", "G1 F1200"), "balanced", "other"),
    "a move is slower in `safe`": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1 F1100", "G1 Y20 E1", "G1 F1200"), "safe", "other"),
    "the feedrate does not come back": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1", "G1 Y20 E1", "G1 F600"), "safe", "other"),
    "a mode does not come back": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1", "G1 Y20 E1", "G91"), "safe", "other"),
    "a move has another fan": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1", "M106 S99", "G1 Y20 E1", "M106 S51"), "safe", "other"),
    "a move has another tool": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1", "T1", "G1 Y20 E1", "T0"), "safe", "other"),
    "an arc turns the other way": (
        [*HEAD, "G2 X30 Y10 I0 J-10 E1", "M400"],
        [*[f"{line} ;@{n}" for n, line in enumerate(HEAD)], "G3 X30 Y10 I0 J-10 E1", "M400 ;@7"], "safe", "other"),
    "an arc has another centre in `max`": (
        [*HEAD, "G2 X30 Y10 I5 J-5 E1", "M400"],
        [*[f"{line} ;@{n}" for n, line in enumerate(HEAD)], "G2 X30 Y10 I10 J0 E1", "M400 ;@7"], "max", "other"),
    "a move is colder": (*bad("G1 X10 Y10 Z1 F1200", "G1 X20 E1", "M104 S180", "G1 Y20 E1", "M104 S200"), "safe", "other"),
}


COPIED = ("M204 S500", "M400", "M73 P5", "M117 hi", "G4 P500", "M105")  # each is lost, copied twice and added


def missed_controls():
    for command in COPIED:
        if not other_lines(["M83", command, "G1 X10 E1"], ["M83 ;@0", "G1 X10 E1"]):
            yield f"{command} is lost"
        if not other_lines(["M83", command, "G1 X10 E1"], ["M83 ;@0", f"{command} ;@1", f"{command} ;@1", "G1 X10 E1"]):
            yield f"{command} is copied twice"
        if not other_lines(["M83", "G1 X10 E1"], ["M83 ;@0", command, "G1 X10 E1"]):
            yield f"{command} is added"
    for what, (lines, wrong, mode, aspect) in CONTROLS.items():
        source = marked(lines)
        if not any(ASPECTS[aspect](run(source, f), run(wrong, f), mode) for f in FIRMWARES):
            yield what
