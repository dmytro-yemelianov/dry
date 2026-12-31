# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""What a printer's state is after each line of G-code, as effects.toml says.

    python3 conformance/machine-model/interpreter.py klipper FILE.gcode     prints every line that changes the state

This file knows how to read the table. What a command does, how a firmware splits a line and what is known at
the start stands in effects.toml, with the place in the firmware's source; README.md explains the notation.
It shares no code with the engine. Values are plain numbers and words, or Unknown with a reason.

run(program, firmware) judges a file whose printer nobody asked: what a macro, an option or the configuration may
change is unknown after the line. run(..., bare=True) is the firmware alone from power-on, without any of that.
"""
import re
import shlex
import sys
import tomllib
from functools import lru_cache, reduce
from operator import xor
from pathlib import Path
from typing import NamedTuple

TABLE = Path(__file__).with_name("effects.toml")
AXES = "xyz"
CENTRE = {"xy": "IJ", "xz": "IK", "yz": "JK"}  # the words of an arc in each plane
NUMBER = r"[+-]?(?:\d+\.?\d*|\.\d+)"
LINE_NUMBER = {"N and all to the next letter": r"N(?![A-Z_])[^A-Z_*]*", "N and a number": r"N[\d+-]\d*\s*", "N and digits": r"N\d*\s*"}
BLOCKS = ("if", "elif", "else", "while")  # what is indented below them may not run
TOOLS = 99  # Klipper reads this many extruders (kinematics/extruder.py:312), RepRapFirmware has 50 tools
TOO_MANY_TOOLS = "the file names more tools than a printer can have"
IN_BLOCK = "nobody can say whether a line below `if` or `while` runs"


class Unknown(NamedTuple):
    reason: str


class Move(NamedTuple):
    """Positions are the machine's, in mm; the feedrate is in mm/min with the speed factor in it."""
    kind: str
    start: tuple
    end: tuple
    filament: object
    feedrate: object
    tool: object
    temperature: object


class Line(NamedTuple):
    text: str
    before: dict
    after: dict
    moves: list
    stopped: str | None  # why the firmware ends the print here


class Command(NamedTuple):
    name: str
    number: int | None  # of a T command
    words: dict
    extended: bool = False  # NAME KEY=VALUE


class Stop(Exception):
    """The firmware ends the print."""


class Refuse(Exception):
    """The firmware reports an error, does no more of this command, and goes on."""


def known(value):
    return not isinstance(value, Unknown)


def lift(function, *values):
    """The function of the values, or the first of them that is unknown."""
    for value in values:
        if isinstance(value, Unknown):
            return value
    return function(*values)


@lru_cache
def load(path=TABLE):
    table = tomllib.loads(Path(path).read_text(encoding="utf-8"))
    rows = {}
    for row in table["row"]:
        for name in row["commands"]:
            if name in rows:
                raise ValueError(f"{name} stands in two rows")
            rows[name] = row
    for group in table["left_out"]:
        for name in group["commands"] if "row" in group else ():
            rows[name] = rows[group["row"]]
    return table, rows


@lru_cache
def lines_read(rule, names):
    """What `commands` found in each line, because the same lines come again and again."""
    return {}


class Printer:
    def __init__(self, firmware, bare=False, table=None):
        table, self.rows = load(table or TABLE)
        self.firmware, self.bare, self.groups, self.name_words = firmware, bare, table["groups"], table["name_words"]
        self.rule = {r["id"]: r[firmware]["is"] for r in table["rule"]}
        self.neutral = {name for name, cell in table["neutral"].items() if cell[firmware] != "unknown"}
        self.moves, self.stopped = [], None
        self.block = None  # the indentation of an `if` or `while`: the lines indented more may not run
        self.lost = []  # what the line leaves unknown whatever its other commands do
        self.state = {}
        for field in table["field"]:
            value = field[firmware]["start"]
            job = field[firmware].get("job", field.get("job"))
            if not bare and job:
                value = Unknown(job)
            self.state[field["name"]] = {"*": value} if field.get("per_tool") else value

    def __setattr__(self, name, value):
        super().__setattr__(name, value)
        if name in ("rule", "rows"):  # both decide how a line is read
            super().__setattr__("read", None)

    # The state. A field of a tool is a dict: tool number, "*" for every other tool, and "active" for the active
    # tool while its number is not known.

    def set(self, field, value):
        if isinstance(value, dict) and len({*value} - {"*", "active"}) > TOOLS:
            value = {"*": Unknown(TOO_MANY_TOOLS)}
        self.state = {**self.state, field: value}

    def key(self, field, tool):
        return "*" if field == "flow" and not self.rule["flow_per_tool"] else tool

    def of_tool(self, field, tool):
        values, key = self.state[field], self.key(field, tool)
        return values.get("active", key) if not known(key) else values.get(key, values["*"])

    def set_of_tool(self, field, tool, value):
        if tool in (None, "none"):
            return None  # no tool, nothing to set
        if tool == "every":
            return self.set(field, {"*": value})
        values, key = dict(self.state[field]), self.key(field, tool)
        if known(key):
            values[key] = value
            if not known(self.state["tool"]):
                values.pop("active", None)  # it may be this one
        else:
            values = {"*": Unknown(key.reason), "active": value}
        return self.set(field, values)

    def forget(self, fields, reason):
        for field in self.names(fields):
            old = self.state[field]
            if isinstance(old, dict):
                self.set(field, {"*": Unknown(reason)})
            elif known(old):  # the first reason stays
                self.set(field, Unknown(reason))

    def names(self, fields):
        return [f for name in fields.split() for f in self.groups.get(name, [name])]

    def join(self, other, reason):
        """Either this state or the other holds: what differs is unknown."""
        for field, value in other.items():
            mine = self.state[field]
            if mine == value:
                continue
            if isinstance(value, dict):
                tools = ({*mine} | {*value}) - {"active"}
                pairs = {tool: (mine.get(tool, mine["*"]), value.get(tool, value["*"])) for tool in tools}
                self.set(field, {tool: a if a == b else Unknown(reason) for tool, (a, b) in pairs.items()})
            else:
                self.set(field, Unknown(reason))

    def perhaps(self, moves, reason):
        """The moves from this number on may not have happened."""
        nothing = Unknown(reason)
        self.moves[moves:] = [Move(m.kind, (nothing,) * 3, (nothing,) * 3, *[nothing] * 4) for m in self.moves[moves:]]

    # Reading a line.

    def commands(self, line):
        """The commands of a line that this firmware runs, in order."""
        if self.read is None:
            self.read = lines_read(repr(self.rule), frozenset(self.rows))
        if line not in self.read:
            found = self.read[line] = []
            try:
                found.extend(self.split(line))
            except Stop as stop:
                found.append(stop)
        for command in self.read[line]:
            if isinstance(command, Stop):
                raise command
            yield command

    def split(self, line):
        rule = self.rule
        raw, line = line.strip(), self.visible(line).strip()
        numbered = re.match(LINE_NUMBER[rule["line_number"]], line)
        if numbered:
            line = line[numbered.end():]
        if rule["checksum"] == "cut the line at it":
            line = line.split("*")[0]
        elif rule["checksum"] == "verify after N" and numbered and "*" in line:
            line = line.split("*")[0]
            told = re.search(r"\*(\d{1,3})\s*(;.*)?$", raw)
            if not told or reduce(xor, raw[:raw.rindex("*", 0, told.end())].encode(), 0) != int(told[1]):
                return
        if rule["length"]:
            line = line[:rule["length"]]
        first = re.match(r"[A-Za-z]*", line)[0].lower()
        if first in rule["control_flow"]:
            yield Command("control flow", None, {"WORD": first})
            return
        while line:
            letter = re.match(r"[GMT]", line)
            if rule["commands"] == "every one" and not letter:
                return
            following = re.search(r"[GM]", line[1:]) if rule["commands"] == "every one" else None
            end = following.start() + 1 if following else len(line)
            one, line = line[:end], line[end:]
            command = self.command(one, raw, numbered)
            yield command
            if command.name in rule["text_commands"]:
                return

    def visible(self, line):
        """The line without its comment; what a firmware does not search for letters is blanked."""
        if self.rule["quotes"] == "hide letters":
            line = re.sub(r'"[^"]*"?', '"', line)
            line = re.sub(r"\{[^}]*\}?", "{", line)
        line = line.split(";")[0]
        return line.upper() if self.rule["case"] == "either" else line

    def command(self, text, raw, numbered):
        rule = self.rule
        if rule["names"] == "as text":
            parts = re.split(r"([A-Z_]+|[A-Z*])", text)
            name = "".join(parts[:3]).strip()
            if name.split()[:1] and name.split()[0] in rule["text_commands"]:
                name = name.split()[0]
            if re.match(r"[A-Z_]{2}", name) and name in self.rows:  # NAME KEY=VALUE
                raw = raw[raw.upper().find(name) + len(name):]
                if numbered:
                    raw = re.sub(r"\*\d+$", "", raw)
                words = shlex.shlex(raw, posix=True)
                words.whitespace_split, words.commenters = True, "#;"
                try:
                    return Command(name, None, {k.upper(): v for k, v in (w.split("=", 1) for w in words)}, True)
                except ValueError:
                    raise Stop("malformed command") from None
            pairs = [(parts[i], parts[i + 1].strip()) for i in range(1, len(parts), 2)]
        else:
            space = " *" if rule["names"] == "letter, spaces, number" else ""
            sign = "-?" if rule["names"] == "letter, signed number" else ""
            head = re.match(rf"([GMT]){space}({sign}\d+)?(?:\.(\d*))?", text)
            if not head or (head[2] is None and head[1] != "T"):
                return Command("macro", None, {})
            name = head[1] + (str(int(head[2])) if head[2] else "")
            if head[3] and int(head[3]) and rule["subcode"] == "part of the name":
                name += "." + head[3]
            letter = r"((?<!\d)E|[A-DF-Z])" if rule["e_after_digit"] == "exponent" else r"([A-Z])"
            parts = re.split(letter, text[head.end():])
            pairs = [(parts[i], parts[i + 1].strip()) for i in range(1, len(parts), 2)]
            if name == "T" and parts[0].strip().startswith("{"):  # T{global.t} is read as T T{global.t}
                pairs.insert(0, ("T", "{"))
        words = {}
        for letter, value in pairs:
            if letter not in words or rule["repeated"] == "last":
                words[letter] = value
        number = re.fullmatch(r"T(-?\d+)", name)
        if number and name not in self.rows:
            return Command("T", int(number[1]), words)
        return Command(name, None, words)

    def word(self, letter):
        """The number behind a letter, None if the command does not have it."""
        text = self.command_now.words.get(letter)
        if text is None:
            return None
        if text.startswith("{") and self.rule["quotes"] == "hide letters":
            return Unknown("the value is an expression")
        value = number(text, self.command_now.extended, self.rule["number"], self.rule["e_after_digit"])
        if value is not None:
            return value
        what = self.rule["no_number_in_move" if self.command_now.name in self.rule["moves"] else "no_number"]
        if what == "stop":
            raise Stop(f"no number behind {letter}")
        if what == "refuse":
            raise Refuse(f"no number behind {letter}")
        return None

    # The notation of the table.

    def value(self, text):
        """An expression, None if it names a word that the command does not have."""
        for alternative in text.split(" | "):
            first, *rest = alternative.split()
            call = re.fullmatch(r"(\w+)\((.+)\)", first)
            result = self.atom(call[2] if call else first)
            if result is None:
                continue
            if call:
                result = lift(FUNCTIONS[call[1]], result)
            for sign, operand in zip(rest[::2], rest[1::2]):
                result = lift(OPERATORS[sign], result, self.atom(operand))
            return result
        return None

    def atom(self, text):
        if text == "#":
            number = self.command_now.number
            return self.word("T") if number is None and self.rule["names"] == "letter, signed number" else number
        if text == "NAME":
            return self.command_now.name
        if text in self.state:
            value = self.state[text]
            return None if value == "none" else value
        if text.isupper():
            return self.command_now.words.get(text) if text in self.name_words else self.word(text)
        return float(text) if re.fullmatch(NUMBER, text) else text

    def test(self, condition):
        """True, False or Unknown."""
        results = [self.test_one(c) for c in condition.split(" and ")]
        return False if False in results else next((r for r in results if not known(r)), True)

    def test_one(self, text):
        words = self.command_now.words
        if text == "no words":
            return not any(self.value(a) is not None for a in "XYZE")
        if text in ("axis", "no axis"):
            return any(a in words for a in "XYZ") == (text == "axis")
        if text.startswith("letter "):  # with or without a number
            return text[7:] in words
        if text == "no centre":
            answers = {plane: not any(self.value(a) for a in letters) for plane, letters in CENTRE.items()}
            plane = self.state["plane"]
            return answers[plane] if known(plane) else plane if len({*answers.values()}) > 1 else answers["xy"]
        if text == "tool changes":
            return lift(lambda new, old: new != old, self.value("# | tool_index(EXTRUDER)"), self.state["tool"])
        if text.startswith("no "):
            return self.atom(text[3:]) is None
        parts = text.split()
        if len(parts) == 1:
            return self.atom(text) is not None
        left = self.state[parts[0]] if parts[0] in self.state else self.value(parts[0])
        if left is None:
            return False
        right = float(parts[2]) if re.fullmatch(NUMBER, parts[2]) else parts[2]
        return lift(lambda v: COMPARE[parts[1]](v, right), left)

    def do(self, statements):
        """Run the statements of a cell; False if it ends with `ignore`."""
        for n, statement in enumerate(statements):
            condition, action = parts_of(statement)
            truth = self.test(condition) if condition else True
            if truth is False:
                continue
            if truth is True:
                if action == "ignore":
                    return False
                if action == "stop":
                    raise Stop(statement)
                self.act(action)
                continue
            # Nobody can say: what is the same with and without the action is known.
            before, moves = self.state, len(self.moves)
            if action in ("ignore", "stop"):
                try:
                    self.do(statements[n + 1:])
                except Refuse:
                    pass
                except Stop:
                    if action == "stop":
                        raise  # either way
                    action = "stop"
                self.perhaps(moves, truth.reason)
                if action == "stop":
                    self.forget("everything", truth.reason)
                else:
                    self.join(before, truth.reason)
                return True
            self.act(action)
            self.perhaps(moves, truth.reason)
            self.join(before, truth.reason)
        return True

    def act(self, action):
        if action in ("move", "arc"):
            self.move(action)
        elif action == "home":
            named = [a for a in AXES if a.upper() in self.command_now.words] or AXES
            for a in named:
                self.set(a, Unknown("homing"))
                self.set("o" + a, self.state["h" + a])
        elif action == "firmware retraction":
            self.set("retracted", Unknown("the length is configured in the firmware"))
            self.record("line", self.machine(), Unknown("the length is configured in the firmware"),
                        Unknown("the speed is configured in the firmware"))
        elif action.startswith("forget "):
            self.forget(*action[7:].split(": ", 1))
        elif action.startswith("lose "):
            self.lost.append(action[5:].split(": ", 1))
            self.forget(*self.lost[-1])
        elif action.startswith("place "):  # a coordinate gets another number, the machine stays
            axis, value = action[6:].split(" = ", 1)
            value = self.value(value)
            if value is not None:
                self.set("o" + axis, lift(lambda at, v: at - v, self.machine()[AXES.index(axis)], value))
                self.set(axis, value)
        elif action.startswith("shift "):  # the offset that homing keeps gets another value, the machine stays
            axis, value = action[6:].split(" by " if " by " in action else " to ", 1)
            old, value = self.state["h" + axis], self.value(value)
            if value is not None:
                new = lift(lambda a, b: a + b, old, value) if " by " in action else value
                change = lift(lambda a, b: a - b, new, old)
                self.set("h" + axis, new)
                self.set("o" + axis, lift(lambda a, b: a + b, self.state["o" + axis], change))
                self.set(axis, lift(lambda a, b: a - b, self.state[axis], change))
        else:
            self.assign(*action.split(" = ", 1))

    def assign(self, field, text):
        value = self.value(text)
        if value is None:
            return
        name, _, tool = field.partition("[")
        if name == "tool" and value != self.state["tool"]:
            for other, values in self.state.items():
                if isinstance(values, dict) and "active" in values:
                    self.set(other, {k: v for k, v in values.items() if k != "active"})
        if isinstance(self.state[name], dict):
            first = tool[:-1].split(" | ")[0]
            tool = self.value(tool[:-1]) if tool else self.state["tool"]
            self.set_of_tool(name, tool, value)
            if first not in ("", "tool") and isinstance(tool, Unknown) and self.value(first) is not None:
                # The command names a tool by an expression, and it may be another than the active one.
                self.set(name, {k: v for k, v in self.state[name].items() if k != "active"})
        else:
            self.set(name, value)

    def machine(self):
        return tuple(lift(lambda a, b: a + b, self.state[a], self.state["o" + a]) for a in AXES)

    def move(self, kind):
        """The words X, Y, Z and E of the command, in the units and modes in force."""
        start, named = self.machine(), []
        relative = lift(lambda mode: mode == "relative", self.state["distance"])
        for axis in AXES:
            value = self.value(axis.upper() + " * units")
            if value is not None:
                named.append(axis)
                self.set(axis, self.step(relative, value, self.state[axis]))
        filament, value = 0, self.value("E * units")
        if value is not None and not (self.state["tool"] == "none" and self.rule["no_tool"] == "no filament"):
            e = self.state["e"]
            relative = either(lift(lambda mode: mode == "relative", self.state["e_mode"]),
                              relative if self.rule["e_relative"] == "M83 or G91" else False)
            filament = value if relative is True else lift(lambda r, v, at: v if r else v - at, relative, value, e)
            if relative is not True or self.rule["relative_e_counts"]:
                self.set("e", self.step(relative, value, e))
        feedrate = self.state["feedrate"]
        if named or self.rule["factors"] == "every move":
            if filament != 0:
                filament = lift(lambda f, flow: f * flow, filament, self.of_tool("flow", self.state["tool"]))
            feedrate = lift(lambda f, speed: f * speed, feedrate, self.state["speed"])
        feedrate = lift(lambda mode, f: f if mode == "rate" else Unknown("F is a time after G93"), self.state["f_mode"], feedrate)
        if named and (start != self.machine() or not all(map(known, start))) or filament != 0 or kind == "arc":
            self.record("line" if kind == "move" else kind, start, filament, feedrate)
        self.set("retracted", lift(lambda r, f: max(0, r - f), self.state["retracted"], filament))

    @staticmethod
    def step(relative, value, at):
        """Where a coordinate stands after a word: for an absolute one the old place does not matter."""
        return value if relative is False else lift(lambda r, v, a: a + v if r else v, relative, value, at)

    def record(self, kind, start, filament, feedrate):
        tool = self.state["tool"]
        self.moves.append(Move(kind, start, self.machine(), filament, feedrate, tool, self.of_tool("nozzle", tool)))

    # Running a program.

    def obey(self, row):
        cell = row[self.firmware]
        if cell == "unknown":
            cell = self.rows["unknown command"][self.firmware]
        for letter in cell.get("whole", ()):
            if not re.fullmatch(r"[+-]?\d+", self.command_now.words.get(letter, "0")):
                raise Stop(f"no whole number behind {letter}")
        # A condition is about the state before the command.
        may = [] if self.bare else [may_parts(m) for m in cell.get("may", [])]
        may = [fields for condition, fields in may if not condition or self.test(condition) is not False]
        if self.do(cell["do"]):
            for fields in may:
                self.act("forget " + fields)

    def row(self, name):
        """The row of a command; a name of letters is a macro, anything else that has no row is unknown."""
        return self.rows.get(name) or self.rows["macro" if re.match(r"[A-Z_]{2}", name) else "unknown command"]

    def run_line(self, text):
        for command in self.commands(text):
            self.command_now = command
            if command.name in self.neutral:
                continue
            try:
                self.obey(self.row(command.name))
            except Refuse:
                pass
            if command.words.get("WORD") in BLOCKS and self.block is None:
                self.block = indentation(text)

    def line(self, text):
        before, self.moves, self.lost = self.state, [], []
        if self.block is not None and self.visible(text).strip() and indentation(text) <= self.block:
            self.block = None
        within = self.block is not None
        if not self.stopped:
            try:
                self.run_line(text)
            except Stop as stop:
                if within:
                    self.forget("everything", IN_BLOCK)
                else:
                    self.stopped = str(stop)
        for fields, reason in self.lost:
            self.forget(fields, reason)
            place = [Unknown(reason) if axis in self.names(fields) else None for axis in AXES]
            self.moves = [m._replace(start=tuple(p or v for p, v in zip(place, m.start)),
                                     end=tuple(p or v for p, v in zip(place, m.end))) for m in self.moves]
        if within:
            self.perhaps(0, IN_BLOCK)
            self.join(before, IN_BLOCK)
        return Line(text, before, self.state, self.moves, self.stopped)


def indentation(line):
    line = line.expandtabs(4)
    return len(line) - len(line.lstrip(" "))


def either(a, b):
    """a or b, where each may be unknown."""
    return True if a is True or b is True else a if not known(a) else b


@lru_cache(None)
def parts_of(statement):
    """The condition of a statement, "" for none, and the action."""
    return statement[5:].split(": ", 1) if statement.startswith("when ") else ("", statement)


@lru_cache(None)
def may_parts(text):
    """The condition of a `may`, None for none, and the rest."""
    return re.fullmatch(r"(?:when (.*?): )?(.*?: .*)", text).groups()


@lru_cache(None)
def number(text, extended, much, e_after_digit):
    """The number that a text stands for or begins with, or None."""
    if extended:  # float() of Python reads it
        try:
            return float(text)
        except ValueError:
            return None
    pattern = NUMBER + (r"(?:E[+-]?\d+)?" if e_after_digit == "exponent" else "")
    match = (re.fullmatch if much == "whole" else re.match)(pattern, text)
    return float(match[0]) if match else None


def tool_index(name):
    match = re.fullmatch(r"extruder(\d*)", name)
    if not match:
        raise Stop("no extruder of this name")
    return int(match[1] or 0)


FUNCTIONS = {
    "int": int,
    "byte": lambda v: min(max(int(v), 0), 255),
    "share_of_255": lambda v: min(v / 255, 1),
    "int_share_of_255": lambda v: min(int(v) / 255, 1),
    "share_or_255": lambda v: min(max(v / 255 if v > 1 else v, 0), 1),
    "tool_index": tool_index,
}
OPERATORS = {"*": lambda a, b: a * b, "/": lambda a, b: a / b, "-": lambda a, b: a - b}
COMPARE = {"=": lambda a, b: a == b, "<": lambda a, b: a < b, "<=": lambda a, b: a <= b, ">": lambda a, b: a > b,
           ">=": lambda a, b: a >= b, "!=": lambda a, b: a != b}


def run(program, firmware, bare=False, table=None):
    """A Line for each line of the program: the state before and after it, and its moves."""
    printer = Printer(firmware, bare, table)
    return [printer.line(line) for line in program.splitlines()]


def main():
    for number, line in enumerate(run(Path(sys.argv[2]).read_text(encoding="utf-8"), sys.argv[1]), 1):
        changed = {f: v for f, v in line.after.items() if v != line.before[f]}
        if changed or line.stopped:
            print(f"{number}: {line.text}\n    " + (line.stopped or "; ".join(f"{f} = {v}" for f, v in changed.items())))


if __name__ == "__main__":
    main()
