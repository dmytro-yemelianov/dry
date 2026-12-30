# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""What import says of a program against the machine model; tools/engine_model_diff.py runs it.

Every value of a segment is a claim, and so is that there is a move, and that the print goes on. COMPARED, NEVER_CLAIMED,
NOT_COMPARED and RESULT list every field that import has, and a test holds them to the source. The interpreter reads the same line as each firmware does, in the normal reading, so what a macro
or the configuration may change is unknown. A claim is

  right     the model has this value, or nobody knows it
  unknown   the engine says that it does not know, and the model does
  reported  not what the model has, but import names the line of the move as one that it did not read in full
  wrong     the model has another value or says unknown, and import does not name the line

A line that import names excuses only its own move, not those after it. A file that import refuses claims nothing. After a
line that ends the print nothing is compared. Not claimed, so not compared: bed, speed factor, modes, offsets.

Two assumptions of ADR 0004 are taken over: a job starts with absolute coordinates and absolute `E`. If the tool is not
known, a value that all tools have is that of the active one.
"""
import math
import re
from functools import lru_cache
from typing import NamedTuple

from interpreter import AXES, NUMBER, Move, Printer, Refuse, Stop, Unknown, known, lift, load
from model_machine import Beside, Machine, Remembered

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
    "F58": {"klipper": Reading("G9[12]|M10[4-9]", rows={**HEAT, **FAN, "G2": ARC, "G3": ARC, "G92": load()[1]["G92"]["marlin"]["do"]}, rule={"e_relative": "e_mode"}),
            "marlin": Reading("G9[01]|M10[4-9]", rows={**HEAT, **FAN, "G90": ["distance = absolute"], "G91": ["distance = relative"]}),
            "rrf": Reading("M10[4-9]", rows={**HEAT, **FAN})},
    "F59": everywhere("G92|M206", rows={"M206": []}, does=("no offsets",)),
    "F73": everywhere(r"\S.*T\d", does=("any T selects",)),
    "F75": everywhere(r"[A-Z](\s|$)", does=("all words or none",)),
    "F77": everywhere("M117", rule={"text_commands": []}),
    "F78": everywhere(r"G9[3-7]|G4[0139]|G64|M[3-9]\b", does=("a mill",)),
    "F81": {"klipper": Reading(r"G0\d|\*", rows={"G01": LINE}, rule={"checksum": "cut the line at it"}),
            "marlin": Reading("[a-z]|G[23]", rows={"G2": ARC, "G3": ARC}, rule={"case": "either"}),
            "rrf": Reading(r"\dE|\*|([A-Z])\S+ .*\1", rule={"e_after_digit": "a word", "repeated": "last", "checksum": "cut the line at it"})},
    "F82": everywhere("M221", rows={"M221": ["when no T: flow = S / 100"]}),
    "F83": {"klipper": Reading("G20", rows={"G20": ["units = 25.4"], **ALL_MOVES}), "marlin": Reading("G20", rows={"G20": ["units = 25.4"]})},
    "F87": {"rrf": Reading("M118", rule={"text_commands": ["M23", "M28", "M30", "M32", "M36", "M37", "M38", "M117", "M118"]})},
    "F89": everywhere("M220", rows={"M220": []}),
    "F90": everywhere(SEVERAL, does=("several commands",)),
    "F91": {"rrf": Reading("M10[49]|M221", does=("tool 0",))},
    "F92": {"klipper": Reading("F0", rows=ALL_MOVES)},
    "F93": {"klipper": Reading("E", does=("relative E first",)), "rrf": Reading("E", does=("relative E first",))},
    "F94": everywhere(r"^X", does=("modal moves",)),
}


class PushOnly(float):
    """A flow factor that withdrawing takes no notice of."""

    def __rmul__(self, filament):
        return filament if filament < 0 else filament * float(self)


def is_mill(program):
    return any(re.search(KNOWN["F78"]["rrf"].needs, line.split(";")[0]) for line in program)


class Import(Machine):
    """A firmware in the normal reading, or as import takes it."""
    kept = (*Machine.kept, "shared", "named")

    def __init__(self, firmware, readings=(), program=()):
        super().__init__(firmware)
        self.set("distance", "absolute")
        self.set("e_mode", "absolute")
        self.does = {name for reading in readings for name in reading.does}
        self.rows, self.rule = dict(self.rows), dict(self.rule)
        for reading in readings:
            self.rule = self.rule | reading.rule
            self.rows |= {name: dict.fromkeys(FIRMWARES, {"do": do}) for name, do in reading.rows.items()}
        self.shared, self.named = Unknown("never stated"), False  # the last target without a tool; whether one was named
        self.mill = is_mill(program)
        self.each = {}  # the commands of a line, whatever the firmware runs
        self.unread = False  # the line has a command that does not count, so no error on it ends the print
        if "relative E first" in self.does:
            self.set("e_mode", "relative")
        self.modal = "modal moves" in self.does
        if "tool 0" in self.does:
            self.set("tool", 0)

    def line(self, text):
        self.text = text
        return super().line(text)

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
        if first[0].name in ("G2", "G3") and {"I", "J"} & {*words}:
            words.pop("R", None)  # import does not look at it
        first = [c if good else c._replace(words={}) for c, good in zip(last if self.mill else first, whole)]
        return self.of_a_mill(first, words) if self.mill else self.of_a_printer(first, words, all(whole))

    def each_command(self, text, repeated):
        if (text, repeated) not in self.each:
            self.each[text, repeated] = self.split_all(text, repeated)
        return self.each[text, repeated]

    def split_all(self, text, repeated):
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
        return self.state, self.moves, self.beside

    def of_a_mill(self, commands, words):
        """RS-274: every mode, and one other command with the words of the line."""
        kinds = ([c for c in commands if c.name in names] for names in (MOVES, {"G92"}, PROCESS))
        one = commands[0] if commands[0].name == "T" else next((kind[-1] for kind in kinds if kind), None)
        modes = [c for c in commands if c.name in MODES and c is not one]
        self.run_commands([*modes, *([one._replace(words=words)] if one else [])])

    def of_a_printer(self, commands, words, readable):
        """The modes of every command, the larger flow, and the position of a move or G92 that begins the line."""
        head, before = commands[0], (self.state, self.named, self.shared)
        each, moves, beside = self.run_commands(commands)
        (self.state, self.named, self.shared), self.moves, self.beside = before, [], []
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
            self.moves, self.beside = moves, beside


def no_circle(arc, words, units):
    """Whether an arc with the words I and J does not end on the circle it begins on."""
    if not {"I", "J"} & {*words} or not all(map(known, (units, *arc.start[:2], *arc.end[:2]))):
        return False
    centre = [at + float(words.get(letter, 0)) * units for at, letter in zip(arc.start, "IJ")]
    begins, ends = math.dist(arc.start[:2], centre), math.dist(arc.end[:2], centre)
    return begins == 0 or abs(begins - ends) > 1e-6 * max(begins, ends, 1)


def length(move, beside):
    """Of the path. With an end that is not known import writes a part of it, which is taken for no claim."""
    arc = [beside.clockwise, beside.centre, *(beside.centre if known(beside.centre) else ())] if move.kind == "arc" else []
    unknown = next((v for v in [*move.start, *move.end, *arc] if not known(v)), None)
    if unknown or not arc:
        return unknown or math.dist(move.start, move.end)
    (sx, sy), (ex, ey) = ((p[0] - beside.centre[0], p[1] - beside.centre[1]) for p in (move.start, move.end))
    turn = (math.atan2(ey, ex) - math.atan2(sy, sx)) * (-1 if beside.clockwise else 1) % math.tau
    # A circle that ends where it began, but for the last digits.
    turn = math.tau if min(turn, math.tau - turn) < 1e-9 else turn
    return math.hypot(turn * math.hypot(sx, sy), move.end[2] - move.start[2])


AREA = math.pi * (1.75 / 2) ** 2  # mm2, of the filament that import assumes without a profile that says it

# Every field of `Segment` in crates/core/src/ir.rs. A field that import may not claim is None or absent in every segment.
COMPARED = {
    "start": lambda s, m, b: [*zip(AXES, s["start"], m.start)],
    "end": lambda s, m, b: [*zip(AXES, s["end"], m.end)],
    "speed": lambda s, m, b: [("feedrate", s["speed"] or None, m.feedrate)],  # 0: never stated
    "filament": lambda s, m, b: [("filament", s["filament"], m.filament)],
    "volume": lambda s, m, b: [("volume", s["volume"], lift(lambda f: AREA * max(0, f), m.filament))],
    "length": lambda s, m, b: [("length", s["length"] if None not in (*s["start"], *s["end"]) else None, length(m, b))],
    "travel": lambda s, m, b: [("travel", s["travel"], b.rapid or not b.extrudes)],
    "at_feed": lambda s, m, b: [("travel", s.get("at_feed", False), not b.rapid and not b.extrudes)],
    "centre": lambda s, m, b: [("centre", *pair) for pair in zip(s["centre"], b.centre if known(b.centre) else (b.centre,) * 2)]
    if m.kind == s["kind"] == "arc" else [("centre", s["centre"], None)],
    "clockwise": lambda s, m, b: [("clockwise", s["clockwise"], bool(b.clockwise) if known(b.clockwise) else b.clockwise)],
    "temperature": lambda s, m, b: [("temperature", s.get("temperature"), m.temperature)],
    "fan": lambda s, m, b: [("fan", s.get("fan"), b.fan)],
    "flow": lambda s, m, b: [("flow", s.get("flow", 1), b.flow)] if b.extrudes else [],
    "tool": lambda s, m, b: [("tool", s.get("tool"), None if m.tool == "none" else m.tool)],
}
COMPARED_ELSEWHERE = {"kind": "`compare`, with the number of the moves of a line"}
NEVER_CLAIMED = ("width", "height", "power", "manual_gcode", "orientation", "control_points")
NOT_COMPARED = {"dwell_s": "the table has no time"}
# Every field of `ImportedGcode` in crates/core/src/gcode/lift.rs.
RESULT = {
    "toolpath": "`compare` for the segments, `result` for the rest",
    "source_lines": "`result`", "segment_source_lines": "`compare`", "source_line_segments": "`result`",
    "unmodeled_commands": "`unreported` for what is missing, `result` for the text",
    "two_amounts": "not public: by the filament, once each firmware is named",
    "unclear_lines": "not public: by the lines reported, once each firmware is named",
    "context": "not public: by the rewrite",
}


def result(program, imported):
    """[(line, field, claim, truth)] of what is wrong in the parts of an import that the firmware has no say in."""
    path = imported["toolpath"]
    first = [None] * len(program)
    for n, line in reversed([*enumerate(imported["segment_source_lines"])]):
        first[line - 1] = n
    meta = {"generator": "dry gcode importer", "units": "mm", "invariants": ["imported-from-gcode"]}
    yield from ((0, field, claim, truth) for field, claim, truth in (
        ("version", path["version"], 0), ("meta", path["meta"], meta), ("source_lines", imported["source_lines"], program),
        ("source_line_segments", imported["source_line_segments"], first)) if claim != truth)
    for left in imported["unmodeled_commands"]:
        text = program[left["source_line"] - 1]
        bare = re.sub(r"([GMT])0+(?=\d)", r"\1", text.upper().replace(" ", ""))
        if left["raw"] != text or any(word.upper() not in bare for word in left["command"].split()):
            yield left["source_line"], "unmodeled_commands", (left["command"], left["raw"]), text
    for segment, line in zip(path["segments"], imported["segment_source_lines"]):
        yield from ((line, field, segment[field], None) for field in NEVER_CLAIMED if segment.get(field) is not None)


# The commands that import applies, with the words that it may leave without a report, because `compare` holds what they
# do. A line with anything else must be reported, so a command that is new to the programs must be too.
NUMBER_WORD = r"\s*[-+]?(\d+\.?\d*|\.\d+)\s*"
APPLIED = {"G0*[01]": "XYZEF", "G0*[23]": "XYZEFIJR", "G20|G21|G90|G91|M82|M83": "", "G92": "XYZE", "M106": "SPTR", "M107": "P",
           "M10[49](?=.*[SR])": "SRTF", "M221(?=.*S)": "S", r"T-?\d+": ""}
APPLIED_LINE = re.compile(r"\s*(N\d+\s*)?((%s)\s*)+(\*\d+\s*)?" % "|".join(
    rf"({name})(?!\d)\s*" + (f"([{words}]{NUMBER_WORD})*" if words else "") for name, words in APPLIED.items()), re.I)
# The open findings by which import neither applies a line nor reports it, the first that fits: {finding: which lines}
SILENT = {
    "F81": lambda line, mill: re.search(r"\*\d+\s*\S", line),
    "F82": lambda line, mill: re.search(r"M221.*D\d", line, re.I),
    "F94": lambda line, mill: re.match(r"\s*X", line),
    "F78": lambda line, mill: mill and len(re.findall(r"[GMT]\d+", line, re.I)) > 1,
    "F75": lambda line, mill: re.search(r"[A-Z](?![-+.\d])", line, re.I) and re.match(r"\s*(N\d+\s*)?[GMT]\d", line, re.I) and all(
        re.fullmatch(r"G0*[0-3]|G2[01]|G9[0-2]|M8[23]|M10[4679]|M221|T\d+", name) for name in re.findall(r"[GMT]\d+", line.upper())),
}


@lru_cache(None)
def silent(text, mill):
    """None if import may take this line without a report, else the findings by which it does, which may be none."""
    line = text.split(";")[0]
    if not line.strip() or APPLIED_LINE.fullmatch(line):
        return None
    return next(((finding,) for finding, fits in SILENT.items() if fits(line, mill)), ())


def unreported(program, imported):
    """(line, its text, findings) of every line that import neither applies nor reports."""
    mill, reported = is_mill(program), {left["source_line"] for left in imported["unmodeled_commands"]}
    for number, text in enumerate(program, 1):
        if number not in reported and (why := silent(text, mill)) is not None:
            yield number, text, why


def judge(claim, value):
    if claim == value:
        return "right"
    if claim is None:
        return "unknown" if known(value) and value is not None else "right"
    return "right" if known(value) and value is not None and abs(claim - value) <= CLOSE * max(1, abs(value)) else "wrong"


def is_move(segment):
    return segment["start"] != segment["end"] or segment["filament"] != 0 or segment["kind"] == "arc"


def compare(program, imported, machine):
    """(line, field, how, claim, value of the model) of a program that import does not refuse, one after the other."""
    of_line, reported = {}, {left["source_line"] for left in imported["unmodeled_commands"]}
    for segment, line in zip(imported["toolpath"]["segments"], imported["segment_source_lines"]):
        of_line.setdefault(line, []).append(segment)

    def said(number, field, how, claim, value):
        return number, field, "reported" if how == "wrong" and number in reported else how, claim, value

    for number, (line, beside, after, *_) in enumerate(machine.run(program), 1):
        if line.stopped:
            if any(later > number for later in of_line):
                yield said(number, "the end", "wrong", "goes on", line.stopped)
            break
        segments, moves = of_line.get(number, []), [*zip(line.moves, beside)]
        if not segments and not moves:
            continue
        moving = [*filter(is_move, segments)]
        if len(moves) != len(segments) and len(moves) == len(moving):
            segments = moving
        fields = COMPARED
        if not moves:  # a line with a feedrate only still says where the machine stands
            here = machine.go_to(after)
            tool, place = here.state["tool"], here.machine()
            moves = [(Move("line", place, place, 0, here.state["feedrate"], tool, here.of_tool("nozzle", tool)),
                      Beside(here.state["fan"], None))]
            fields = [f for f in COMPARED if f not in ("travel", "at_feed", "flow")]
            if moving:
                yield said(number, "motion", "wrong", "a move", "none")
        else:
            same = [s["kind"] == "arc" for s in segments] == [m.kind == "arc" for m, _ in moves]
            yield said(number, "motion", "right" if same else "wrong", f"{len(segments)} moves", f"{len(moves)} moves")
        if len(segments) == len(moves):
            for segment, (move, more) in zip(segments, moves):
                for field in fields:
                    for name, claim, value in COMPARED[field](segment, move, more):
                        yield said(number, name, judge(claim, value), claim, value)


def wrong(found):
    return next((one for one in found if one[2] == "wrong"), None)


machines = {}


def machine_for(firmware, some=(), program=()):
    """The firmware as these findings of KNOWN take it, for this program."""
    key = firmware, some, bool(some) and is_mill(program)
    if key not in machines:
        machines[key] = Remembered(Import(firmware, [KNOWN[f][firmware] for f in some], program))
    return machines[key]


def findings(program, imported, firmware, named=True):
    """The entries of KNOWN that together explain what is wrong, none of them needless, or None."""
    needed = [f for f, on in KNOWN.items() if firmware in on and (named or f != "F93")
              and any(re.search(on[firmware].needs, line) for line in program)]

    def explain(some):
        return not wrong(compare(program, imported, machine_for(firmware, tuple(some), program)))

    if not explain(needed):
        return None
    for finding in [*needed]:
        fewer = [f for f in needed if f != finding]
        if explain(fewer):
            needed = fewer
    return tuple(needed)


BASE = ["G21", "G90", "M83", "T0", "M104 S200", "M106 S51", "G1 X10 Y10 Z0.3 F1200", "G92 X4", "G1 X20 E1", "G28", "G1 E1",
        "M220 S50", "G1 X3 X5 Y5 Z5 E1", "G2 X15 Y5 I5 J0 E1"]


def change(line, field, value):
    """An import that says something else of one line."""
    def changed(imported):
        segments = [dict(segment) for segment in imported["toolpath"]["segments"]]
        segments[imported["segment_source_lines"].index(line)][field] = value
        return {**imported, "toolpath": {**imported["toolpath"], "segments": segments}}
    return changed


def without(n):
    """An import without a segment."""
    def changed(imported):
        segments, lines = [*imported["toolpath"]["segments"]], [*imported["segment_source_lines"]]
        del segments[n], lines[n]
        return {**imported, "toolpath": {**imported["toolpath"], "segments": segments}, "segment_source_lines": lines}
    return changed


# name: what a wrong engine would say of BASE
CONTROLS = {
    "a filament is scaled": change(9, "filament", 1.01),
    "a volume is doubled": change(9, "volume", 2 * AREA),
    "a length is another one": change(9, "length", 11.0),
    "an extrusion is a travel": change(9, "travel", True),
    "a move at a feedrate is a rapid": change(7, "at_feed", False),
    "a flow is another one": change(9, "flow", 0.9),
    "the first letter counts and not the last": change(13, "end", [3.0, 5.0, 5.0]),
    "a tool is another one": change(9, "tool", 1),
    "a temperature is another one": change(9, "temperature", 180.0),
    "a fan is read as a share of 100": change(9, "fan", 0.51),
    "a feedrate is in mm/s": change(9, "speed", 20.0),
    "the offset of G92 has the other sign": change(9, "end", [14.0, 10.0, 0.3]),
    "the place after homing is not unknown": change(11, "end", [20.0, 10.0, 0.3]),
    "a move is left out": without(1),
    "a move is an arc": change(9, "kind", "arc"),
    "an arc turns the other way": change(14, "clockwise", False),
    "the centre of an arc is 50 mm off": change(14, "centre", [60.0, 5.0]),
    "a move has a width that nobody said": change(9, "width", 0.4),
    "a source line is another one": lambda i: {**i, "source_lines": [*i["source_lines"][:-1], "M400"]},
    "a report is missing": lambda i: {**i, "unmodeled_commands": i["unmodeled_commands"][1:]},
    "a line leads to another segment": lambda i: {**i, "source_line_segments": [0, *i["source_line_segments"][1:]]},
}


def missed_controls(imported):
    """The controls that are not noticed; `imported` is what the engine says of BASE. The truth is written by hand."""
    def truth(line, **values):
        right["toolpath"]["segments"][right["segment_source_lines"].index(line)] |= values
    right = {**imported, "toolpath": {**imported["toolpath"], "segments": [dict(s) for s in imported["toolpath"]["segments"]]},
             "unmodeled_commands": [{"source_line": n, "command": BASE[n - 1].split()[0], "raw": BASE[n - 1]} for n in (10, 12)]}
    truth(9, start=[10.0, 10.0, 0.3], end=[26.0, 10.0, 0.3], length=16.0)
    truth(11, start=[None] * 3, end=[None] * 3, length=0.0)
    truth(13, start=[None] * 3, end=[5.0, 5.0, 5.0], speed=600.0, length=0.0)
    truth(14, speed=600.0)

    def noticed(said):
        return wrong(compare(BASE, said, machine_for("marlin"))) or next(result(BASE, said), None) or next(unreported(BASE, said), None)
    if noticed(right):
        yield f"the truth is not right: {noticed(right)}"
    for what, control in CONTROLS.items():
        if not noticed(control(right)):
            yield what
