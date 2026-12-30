# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""What import says of a program against the machine model; tools/engine_model_diff.py runs it.

Every value of a segment is a claim: where the move starts and ends, its feedrate, filament, tool, temperature and fan,
and that there is a move. The interpreter reads the same line as each firmware does, in the normal reading, so what a macro
or the configuration may change is unknown. A claim is

  right     the model has this value, or nobody knows it
  unknown   the engine says that it does not know, and the model does
  reported  not what the model has, but import names the line of the move as one that it did not read in full
  wrong     the model has another value or says unknown, and import does not name the line

A line that import names excuses only its own move, not those after it. A file that import refuses claims nothing. After a
line that ends the print nothing is compared. Not claimed, so not compared: bed, speed factor, modes, the path of an arc.

Two assumptions of ADR 0004 are taken over: a job starts with absolute coordinates and absolute `E`. If the tool is not
known, a value that all tools have is that of the active one.
"""
import math
import re
from typing import NamedTuple

from interpreter import AXES, NUMBER, Move, Printer, Refuse, Stop, Unknown, known, load

FIRMWARES = ("klipper", "marlin", "rrf")
CLOSE = 2e-6  # of a value above 1 this share, else mm, mm/min or degrees
MOVES = {"G0", "G1", "G2", "G3"}
MODES = {"G20", "G21", "G90", "G91", "M82", "M83"}
PROCESS = {"M104", "M106", "M107", "M109", "M221", "T"}
OWN_TOOL = PROCESS | {"G29", "G34", "M42", "M140", "M190", "M200", "M420", "M600", "M701"}  # import: `T` is their word


class Reading(NamedTuple):
    """How import takes a firmware, where it is not so. It can explain a difference only in a program with a line that
    `needs` finds. Rows of the table with other statements, other rules, and names of what Import does below."""
    needs: str
    rows: dict = {}
    rule: dict = {}
    does: tuple = ()


def everywhere(*args, **kwargs):
    return dict.fromkeys(FIRMWARES, Reading(*args, **kwargs))


LINE, ARC = ["feedrate = F * units", "move"], ["feedrate = F * units", "arc"]
ALL_MOVES = {"G0": LINE, "G1": LINE, "G2": ARC, "G3": ARC}
HEAT = {name: ["nozzle[T | tool] = S | R"] for name in ("M104", "M109")}
FAN = {"M106": ["fan = share_or_255(S) | 1"], "M107": ["fan = 0"]}
IGNORED = {name: [] for name in load()[1] if name not in MOVES | MODES | PROCESS | {"G28", "G92", "M206", "M220", "control flow"}}
SEVERAL = r"(?i)[GMT] ?\d.*[GMT] ?\d"

# The open findings of docs/findings.md that show here. A difference belongs to those without which the model, as these
# readings change it, does not say what import says.
KNOWN = {
    "F6": {"klipper": Reading("M221", does=("push only",)), "marlin": Reading("M221", does=("push only",)),
           "rrf": Reading("M221", rule={"factors": "every move"}, does=("push only",))},
    "F32": everywhere("(?i)G28", rows={"G28": []}),
    "F56": everywhere("G91", does=("from zero",)),
    "F57": everywhere(r"[GMT]", rows={**IGNORED, "T": ["when # >= 0: tool = #"]}, rule={"flow_per_tool": False},
                      does=("one nozzle",)) | {"rrf": Reading("[GMT]", rows={
                          **IGNORED, **ALL_MOVES, "T": ["when # >= 0: tool = #"]}, rule={"flow_per_tool": False}, does=("one nozzle",))},
    "F58": {"klipper": Reading("G9[12]|M10[4-9]", rows={**HEAT, **FAN, "G92": load()[1]["G92"]["marlin"]["do"]}, rule={"e_relative": "e_mode"}),
            "marlin": Reading("G9[01]|M10[4-9]", rows={**HEAT, **FAN, "G90": ["distance = absolute"], "G91": ["distance = relative"]}),
            "rrf": Reading("M10[4-9]", rows={**HEAT, **FAN})},
    "F59": everywhere("G92|M206", rows={"M206": []}, does=("no offsets",)),
    "F73": everywhere(r"\S.*T\d", does=("any T selects",)),
    "F75": everywhere(r"[A-Z](\s|$)", does=("all words or none",)),
    "F78": everywhere(r"G9[3-7]|G4[0139]|G64|M[3-9]\b", does=("a mill",)),
    "F81": {"klipper": Reading(r"G0\d|\*", rows={"G01": LINE}, rule={"checksum": "cut the line at it"}),
            "marlin": Reading("[a-z]|G[23]", rows={"G2": ARC, "G3": ARC}, rule={"case": "either"}),
            "rrf": Reading(r"\dE|\*|([A-Z])\S+ .*\1", rule={"e_after_digit": "a word", "repeated": "last", "checksum": "cut the line at it"})},
    "F82": everywhere("M221", rows={"M221": ["when no T: flow = S / 100"]}),
    "F83": {"marlin": Reading("G20", rows={"G20": ["units = 25.4"]})},
    "F87": {"rrf": Reading("M118", rule={"text_commands": ["M23", "M28", "M30", "M32", "M36", "M37", "M38", "M117", "M118"]})},
    "F89": everywhere("M220", rows={"M220": []}),
    "F90": everywhere(SEVERAL, does=("several commands",)) | {
        "klipper": Reading(SEVERAL, rows={"G20": ["units = 25.4"], **ALL_MOVES}, does=("several commands",))},
    "F91": {"rrf": Reading("M10[49]|M221", does=("tool 0",))},
    "F93": {"klipper": Reading("E", does=("relative E first",)), "rrf": Reading("E", does=("relative E first",))},
}


class PushOnly(float):
    """A flow factor that withdrawing takes no notice of."""

    def __rmul__(self, filament):
        return filament if filament < 0 else filament * float(self)


class Import(Printer):
    """A firmware in the normal reading, or as import takes it."""

    def __init__(self, firmware, readings=(), program=()):
        super().__init__(firmware)
        self.set("distance", "absolute")
        self.set("e_mode", "absolute")
        self.fans = []  # of each move of the line
        self.does = {name for reading in readings for name in reading.does}
        self.rows, self.rule = dict(self.rows), dict(self.rule)
        for reading in readings:
            self.rule = self.rule | reading.rule
            self.rows |= {name: dict.fromkeys(FIRMWARES, {"do": do}) for name, do in reading.rows.items()}
        self.shared, self.named = Unknown("never stated"), False  # the last target without a tool; whether one was named
        self.mill = any(re.search(KNOWN["F78"][firmware].needs, line.split(";")[0]) for line in program)
        self.unread = False  # the line has a command that does not count, so no error on it ends the print
        if "relative E first" in self.does:
            self.set("e_mode", "relative")
        if "tool 0" in self.does:
            self.set("tool", 0)

    def line(self, text):
        self.fans = []
        self.text = text
        return super().line(text)

    def record(self, *move):
        super().record(*move)
        self.fans.append(self.state["fan"])

    def perhaps(self, moves, reason):
        super().perhaps(moves, reason)
        self.fans[moves:] = [Unknown(reason)] * len(self.fans[moves:])

    def of_tool(self, field, tool):
        if field == "nozzle" and "one nozzle" in self.does and not self.named:
            return self.shared
        value = super().of_tool(field, "*" if {*self.state[field]} == {"*"} else tool)
        return PushOnly(value) if field == "flow" and "push only" in self.does and known(value) else value

    # From here on only what the readings change.

    def set_of_tool(self, field, tool, value):
        if field == "nozzle" and "T" in self.command_now.words:
            self.named = True
        elif field == "nozzle":
            self.shared = value
        super().set_of_tool(field, tool, value)

    def machine(self):
        return tuple(self.state[a] for a in AXES) if "no offsets" in self.does else super().machine()

    def step(self, relative, value, at):
        return Printer.step(relative, value, 0 if "from zero" in self.does and relative is True and not known(at) else at)

    def word(self, letter):
        command = self.command_now
        if "all words or none" in self.does and command.name not in MOVES and "" in command.words.values():
            return None
        return super().word(letter)

    def do(self, statements):
        return super().do([s for s in statements if not (self.unread and s.endswith("stop"))])

    def obey(self, row):
        super().obey(row)
        name, tool = self.command_now.name, self.command_now.words.get("T", "")
        if "any T selects" in self.does and tool.isdigit() and (name not in OWN_TOOL or "." in self.text.split()[0]):
            self.set("tool", int(tool))

    def run_line(self, text):
        self.unread = False
        first, last = self.each_command(text, "first"), self.each_command(text, "last")
        if len(first) < 2 or ("a mill" if self.mill else "several commands") not in self.does:
            return super().run_line(text)
        self.unread = True
        # Of a command with a word that is no number import reads the name only, and those behind it after a space only.
        whole = [all(re.match(NUMBER, value) for value in command.words.values()) for command in first]
        if not all(whole):
            seen = [n for n, c in enumerate(first) if not n or re.search(rf"\s{c.name[0]}0*{c.name[1:]}(?!\d)", text.upper())]
            first, last, whole = ([these[n] for n in seen] for these in (first, last, whole))
        words = {letter: value for command, good in zip(last, whole) if good for letter, value in command.words.items()}
        first = [c if good else c._replace(words={}) for c, good in zip(last if self.mill else first, whole)]
        return self.of_a_mill(first, words) if self.mill else self.of_a_printer(first, words, all(whole))

    def each_command(self, text, repeated):
        rule = self.rule
        self.rule = {**rule, "commands": "every one", "repeated": repeated}
        try:
            commands = [*self.commands(text)] if self.does else []
        except Stop:
            commands = []
        self.rule = rule
        return [c._replace(name=re.sub(r"^([GMT])0+(?=\d)", r"\1", c.name)) for c in commands]

    def run_commands(self, commands):
        for self.command_now in commands:
            try:
                if self.command_now.name not in self.neutral:
                    self.obey(self.row(self.command_now.name))
            except (Stop, Refuse):
                pass
        return self.state, self.moves, self.fans

    def of_a_mill(self, commands, words):
        """RS-274: every mode, and one other command with the words of the line."""
        kinds = ([c for c in commands if c.name in names] for names in (MOVES, {"G92"}, PROCESS))
        one = commands[0] if commands[0].name == "T" else next((kind[-1] for kind in kinds if kind), None)
        self.run_commands([c._replace(words=words) if c is one else c for c in commands if c is one or c.name in MODES])

    def of_a_printer(self, commands, words, readable):
        """The modes of every command, the larger flow, and the position of a move or G92 that begins the line."""
        head, before = commands[0], (self.state, self.named, self.shared)
        each, moves, fans = self.run_commands(commands)
        (self.state, self.named, self.shared), self.moves, self.fans = before, [], []
        takes_all = head.name in MOVES | {"G92"} | PROCESS - {"T", "M107"}
        one, own, _ = self.run_commands([head._replace(words=words) if takes_all else head])
        flows = [{tool: state["flow"].get(tool, state["flow"]["*"]) for tool in {*each["flow"], *one["flow"]}}
                 for state in (each, one)]
        self.state = {**each, "flow": {tool: max(a, flows[1][tool], key=lambda v: v if known(v) else float("inf"))
                                       for tool, a in flows[0].items()}}
        # Fan, tool and temperature stay known only where both agree.
        differs = Unknown("firmwares read the line differently")
        self.state |= {field: each[field] if each[field] == one[field] else differs for field in ("fan", "tool")}
        a, b = each["nozzle"], one["nozzle"]
        self.state["nozzle"] = {tool: a.get(tool, a["*"]) if a.get(tool, a["*"]) == b.get(tool, b["*"]) else differs
                                for tool in {*a, *b}}
        if not readable:
            self.state |= {field: (one if head.name in MODES else before[0])[field] for field in ("units", "distance", "e_mode")}
        # The words of the other commands may make the move one that import cannot read.
        spoilt = {"A", "W"} & {*words} or own and own[0].kind == "arc" and no_circle(own[0], words, self.state["units"])
        if head.name in MOVES and not spoilt or head.name == "G92" and not moves:
            self.state |= {field: one[field] for field in ("x", "y", "z", "ox", "oy", "oz", "e", "feedrate")}
        if head.name not in MOVES or spoilt:
            self.moves, self.fans = moves, fans


def no_circle(arc, words, units):
    """Whether an arc with the words I and J does not end on the circle it begins on."""
    if not {"I", "J"} & {*words} or not all(map(known, (units, *arc.start[:2], *arc.end[:2]))):
        return False
    centre = [at + float(words.get(letter, 0)) * units for at, letter in zip(arc.start, "IJ")]
    begins, ends = math.dist(arc.start[:2], centre), math.dist(arc.end[:2], centre)
    return begins == 0 or abs(begins - ends) > 1e-6 * max(begins, ends, 1)


def claims(segment, move, fan):
    """(field, what the segment says, what the model has)"""
    for n, axis in enumerate(AXES):
        yield axis, segment["start"][n], move.start[n]
        yield axis, segment["end"][n], move.end[n]
    yield "filament", segment["filament"], move.filament
    yield "feedrate", segment["speed"] or None, move.feedrate  # 0: never stated
    yield "temperature", segment.get("temperature"), move.temperature
    yield "fan", segment.get("fan"), fan
    yield "tool", segment.get("tool"), None if move.tool == "none" else move.tool


def judge(claim, value):
    if claim is None:
        return "unknown" if known(value) else "right"
    return "right" if known(value) and value is not None and abs(claim - value) <= CLOSE * max(1, abs(value)) else "wrong"


def is_move(segment):
    return segment["start"] != segment["end"] or segment["filament"] != 0 or segment["kind"] == "arc"


def compare(program, imported, machine):
    """[(line, field, how, claim, value of the model)] of a program that import does not refuse."""
    of_line, reported, out = {}, {*imported["reported"]}, []
    for segment, line in zip(imported["segments"], imported["lines"]):
        of_line.setdefault(line, []).append(segment)
    for number, text in enumerate(program, 1):
        line = machine.line(text)
        if line.stopped:
            break
        segments, moves = of_line.get(number, []), [*zip(line.moves, machine.fans)]

        def add(field, how, claim, value):
            out.append((number, field, "reported" if how == "wrong" and number in reported else how, claim, value))

        moving = [*filter(is_move, segments)]
        if len(moves) != len(segments) and len(moves) == len(moving):
            segments = moving
        if segments and not moves:  # a line with a feedrate only still says where the machine stands
            tool, place = machine.state["tool"], machine.machine()
            moves = [(Move("line", place, place, 0, machine.state["feedrate"], tool, machine.of_tool("nozzle", tool)),
                      machine.state["fan"])]
            if moving:
                add("motion", "wrong", "a move", "none")
        elif segments or moves:
            same = [s["kind"] == "arc" for s in segments] == [m.kind == "arc" for m, _ in moves]
            add("motion", "right" if same else "wrong", f"{len(segments)} moves", f"{len(moves)} moves")
        if len(segments) == len(moves):
            for segment, (move, fan) in zip(segments, moves):
                for field, claim, value in claims(segment, move, fan):
                    add(field, judge(claim, value), claim, value)
    return out


def wrong(found):
    return next((one for one in found if one[2] == "wrong"), None)


def findings(program, imported, firmware, named=True):
    """The entries of KNOWN that together explain what is wrong, none of them needless, or None."""
    needed = [f for f, on in KNOWN.items() if firmware in on and (named or f != "F93")
              and any(re.search(on[firmware].needs, line) for line in program)]

    def explain(some):
        machine = Import(firmware, [KNOWN[f][firmware] for f in some], program)
        return not wrong(compare(program, imported, machine))

    if not explain(needed):
        return None
    for finding in [*needed]:
        fewer = [f for f in needed if f != finding]
        if explain(fewer):
            needed = fewer
    return tuple(needed)


BASE = ["G21", "G90", "M83", "T0", "M104 S200", "M106 S51", "G1 X10 Y10 Z0.3 F1200", "G92 X4", "G1 X20 E1", "G28", "G1 E1",
        "M220 S50", "G1 X3 X5 Y5 Z5 E1"]


def change(line, field, value):
    """An import that says something else of one line."""
    def changed(imported):
        segments = [dict(segment) for segment in imported["segments"]]
        segments[imported["lines"].index(line)][field] = value
        return {**imported, "segments": segments}
    return changed


# name: what a wrong engine would say of BASE
CONTROLS = {
    "a filament is scaled": change(9, "filament", 1.01),
    "the first letter counts and not the last": change(13, "end", [3.0, 5.0, 5.0]),
    "a tool is another one": change(9, "tool", 1),
    "a temperature is another one": change(9, "temperature", 180.0),
    "a fan is read as a share of 100": change(9, "fan", 0.51),
    "a feedrate is in mm/s": change(9, "speed", 20.0),
    "the offset of G92 has the other sign": change(9, "end", [14.0, 10.0, 0.3]),
    "the place after homing is not unknown": change(11, "end", [20.0, 10.0, 0.3]),
    "a move is left out": lambda i: {**i, "segments": i["segments"][:1] + i["segments"][2:], "lines": i["lines"][:1] + i["lines"][2:]},
    "a move is an arc": change(9, "kind", "arc"),
}


def missed_controls(imported):
    """The controls that are not noticed; `imported` is what the engine says of BASE. The truth is written by hand."""
    def truth(line, **values):
        for segment, number in zip(right["segments"], right["lines"]):
            if number == line:
                segment |= values
    right = {**imported, "segments": [dict(s) for s in imported["segments"]], "reported": []}
    truth(9, start=[10.0, 10.0, 0.3], end=[26.0, 10.0, 0.3])
    truth(11, start=[None] * 3, end=[None] * 3)
    truth(13, start=[None] * 3, end=[5.0, 5.0, 5.0], speed=600.0)
    machine = lambda: Import("marlin")  # noqa: E731
    if wrong(compare(BASE, right, machine())):
        yield f"the truth is not right: {wrong(compare(BASE, right, machine()))}"
    for what, control in CONTROLS.items():
        if not wrong(compare(BASE, control(right), machine())):
            yield what
