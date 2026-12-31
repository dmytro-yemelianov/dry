#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""effects.toml as tables for the engine: crates/core/src/machine/table.rs.

    python3 conformance/machine-model/rust_table.py --write     writes it
    python3 conformance/machine-model/rust_table.py             fails if it is not what the table says

Every row, rule, start value and name goes over, and the notation is translated here, so the engine parses none of it. What
is not understood is an error and not left out. tools/tests/test_machine_model_state.py compares the file in CI, byte for byte: an
entry too many or changed by hand fails like one that is missing.
"""
import re
import sys
from pathlib import Path

from check import key_errors
from interpreter import AXES, NUMBER, load, may_parts, parts_of

FILE = Path(__file__).resolve().parents[2] / "crates/core/src/machine/table.rs"
FIRMWARES = ("klipper", "marlin", "rrf")
# The fields that hold one number, in the order of `Field`, and the others.
NUMBERS = ("x", "y", "z", "ox", "oy", "oz", "hx", "hy", "hz", "units", "e", "feedrate", "bed", "fan", "speed", "retracted")
OTHERS = ("distance", "e_mode", "f_mode", "plane", "tool", "nozzle", "flow")
WORDS = {
    "distance": {"absolute": "Distance::Absolute", "relative": "Distance::Relative"},
    "f_mode": {"rate": "Feed::Rate", "time": "Feed::Time"},
    "plane": {"xy": "Plane::Xy", "xz": "Plane::Xz", "yz": "Plane::Yz"},
}
WORDS["e_mode"] = WORDS["distance"]
MODES = {"distance": "Distance", "e_mode": "Extrusion", "f_mode": "Feed", "plane": "Plane"}
FUNCTIONS = {None: "Same", "int": "Int", "byte": "Byte", "share_of_255": "ShareOf255", "int_share_of_255": "IntShareOf255",
             "share_or_255": "ShareOr255"}
OPERATORS = {"*": "Times", "/": "Over", "-": "Minus"}
COMPARE = {"=": "Is", "!=": "IsNot", "<": "Below", "<=": "AtMost", ">": "Above", ">=": "AtLeast"}
YES = {True: "true", False: "false"}
# How the engine calls each rule and its values. None: all three firmwares have the one value, and the engine has no other.
RULES = {
    "comments": (None, "from ;"),
    "motion": (None, "does nothing"),
    "quotes": ("quotes_hide", {"are words": "false", "hide letters": "true"}),
    "case": ("either_case", {"either": "true", "upper only": "false"}),
    "checksum": ("checksum", {"a word like any other": "Checksum::Word", "cut the line at it": "Checksum::Cut",
                              "verify after N": "Checksum::Verify"}),
    "line_number": ("line_number", {"N and all to the next letter": "LineNumber::ToTheNextLetter",
                                    "N and a number": "LineNumber::Number", "N and digits": "LineNumber::Digits"}),
    "commands": ("every_command", {"the first": "false", "every one": "true"}),
    "names": ("names", {"as text": "Names::Text", "letter, spaces, number": "Names::Spaced", "letter, signed number": "Names::Signed"}),
    "subcode": ("subcode_counts", {"part of the name": "true", "not read, G29 runs": "false"}),
    "repeated": ("first_counts", {"last": "false", "first": "true"}),
    "number": ("whole_number", {"whole": "true", "beginning": "false"}),
    "e_after_digit": ("exponents", {"a word": "false", "exponent": "true"}),
    "no_number": ("no_number", {"stop": "NoNumber::Stops", "absent": "NoNumber::Absent", "refuse": "NoNumber::Refused"}),
    "no_number_in_move": ("no_number_in_move", {"stop": "NoNumber::Stops", "absent": "NoNumber::Absent", "refuse": "NoNumber::Refused"}),
    "moves": ("moves", list),
    "text_commands": ("text_commands", list),
    "length": ("length", int),
    "control_flow": ("control_flow", list),
    "e_relative": ("distance_governs_e", {"M83 or G91": "true", "e_mode": "false"}),
    "relative_e_counts": ("relative_e_counts", YES),
    "factors": ("every_move_scaled", {"every move": "true", "moves that name an axis": "false"}),
    "flow_per_tool": ("flow_per_tool", YES),
    "no_tool": ("no_tool_no_filament", {"cannot happen": "false", "no filament": "true"}),
}


def text(value):
    if not value.isascii() or not value.isprintable():
        raise ValueError(f"not plain text: {value!r}")
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def number(value):
    return repr(float(value))


def camel(name):
    return "".join(part.capitalize() for part in name.split("_"))


def listed(items):
    return "&[" + ", ".join(items) + "]"


class Translator:
    def __init__(self, table):
        self.groups, self.name_words = table["groups"], table["name_words"]
        names = [field["name"] for field in table["field"]]
        if sorted(names) != sorted(NUMBERS + OTHERS):
            raise ValueError("the fields of the table are not those of the engine")

    def fields(self, names):
        found = [f for name in names.split() for f in self.groups.get(name, [name])]
        if not {*found} <= {*NUMBERS, *OTHERS}:
            raise ValueError(f"no such fields: {names}")
        return listed(f"Field::{camel(f)}" for f in found)

    def word(self, name):
        """A word whose value is a number, or the number of a T."""
        if name != "#" and (not re.fullmatch(r"[A-Z_]+", name) or name in ("NAME", *self.name_words)):
            raise ValueError(f"no word with a number: {name}")
        return text(name)

    def test(self, condition):
        if condition in ("no words", "no centre", "tool changes"):
            return f"Test::{camel(condition.replace(' ', '_'))}"
        if condition in ("axis", "no axis"):
            return f"Test::Axis({YES[condition == 'axis']})"
        if condition.startswith("letter "):
            return f"Test::Letter({self.word(condition[7:])}, true)"
        name = condition.removeprefix("no ")
        if " " not in name:
            there = YES[name == condition]
            return f"Test::Letter({text(name)}, {there})" if name in self.name_words else f"Test::Word({self.word(name)}, {there})"
        left, sign, right = condition.split()
        if (left, sign) in (("distance", "="), ("f_mode", "=")):
            return f"Test::{MODES[left]}({WORDS[left][right]})"
        if (left, sign, right) == ("tool", "=", "none"):
            return "Test::NoTool"
        if left == "NAME" or left in self.name_words:
            if sign != "=":
                raise ValueError(f"not understood: {condition}")
            return f"Test::Text({text(left)}, {text(right)})"
        if not re.fullmatch(NUMBER, right):
            raise ValueError(f"not understood: {condition}")
        return f"Test::Number({self.word(left)}, Compare::{COMPARE[sign]}, {number(right)})"

    def tests(self, condition):
        return listed(self.test(one) for one in condition.split(" and ")) if condition else "&[]"

    def source(self, name):
        """The start of an expression."""
        if re.fullmatch(NUMBER, name):
            return f"Source::Number({number(name)})"
        call = re.fullmatch(r"(\w+)\((.+)\)", name)
        if call and call[1] == "tool_index" and call[2] in self.name_words:
            return f"Source::ToolIndex({text(call[2])})"
        function, word = call.groups() if call else (None, name)
        return f"Source::Word(Function::{FUNCTIONS[function]}, {self.word(word)})"

    def operand(self, name):
        if re.fullmatch(NUMBER, name):
            return f"Operand::Number({number(name)})"
        if name not in NUMBERS:
            raise ValueError(f"not a field with a number: {name}")
        return f"Operand::Of(Field::{camel(name)})"

    def value(self, expression):
        terms = []
        for alternative in expression.split(" | "):
            first, *rest = alternative.split()
            if len(rest) % 2:
                raise ValueError(f"not understood: {expression}")
            then = listed(f"(Operator::{OPERATORS[sign]}, {self.operand(name)})" for sign, name in zip(rest[::2], rest[1::2]))
            terms.append(f"Term {{ of: {self.source(first)}, then: {then} }}")
        return listed(terms)

    def tools(self, index):
        """Whose value of a field with one for each tool."""
        if index == "every":
            return "Tools::Every"
        *words, last = index.split(" | ")
        sources, active, otherwise = [], "false", "None"
        for name in (*words, last):
            if active == "true" and re.fullmatch(NUMBER, name):
                otherwise = f"Some({number(name)})"
            elif name == "tool" and active == "false":
                active = "true"
            elif active == "false" and not sources:
                sources.append(self.source(name))
            else:
                raise ValueError(f"not understood: [{index}]")
        named = f"Some({sources[0]})" if sources else "None"
        return f"Tools::One {{ named: {named}, active: {active}, otherwise: {otherwise} }}"

    def action(self, statement, action):
        if action in ("move", "arc", "home", "firmware retraction", "ignore"):
            return {"move": "Do::Move(Kind::Line)", "arc": "Do::Move(Kind::Arc)", "home": "Do::Home", "ignore": "Do::Ignore"}.get(action, "Do::Retract")
        if action == "stop":
            return f"Do::Stop({text(statement)})"
        verb, _, rest = action.partition(" ")
        if verb in ("forget", "lose"):
            names, reason = rest.split(": ", 1)
            return f"Do::{verb.capitalize()}({self.fields(names)}, {text(reason)})"
        if verb == "place":
            axis, value = rest.split(" = ", 1)
            return f"Do::Place({AXES.index(axis)}, {self.value(value)})"
        if verb == "shift":
            axis, how, value = rest.split(" ", 2)
            return f"Do::{ {'to': 'ShiftTo', 'by': 'ShiftBy'}[how]}({AXES.index(axis)}, {self.value(value)})"
        target, value = action.split(" = ", 1)
        field, _, index = target.partition("[")
        if field in MODES:
            return f"Do::Mode(Mode::{MODES[field]}({WORDS[field][value]}))"
        if field == "units":
            return f"Do::Mode(Mode::Units({number(value)}))"
        if (field, value) == ("tool", "none"):
            return "Do::NoTool"
        if field in ("nozzle", "flow"):
            return f"Do::{camel(field)}({self.tools(index[:-1] if index else 'tool')}, {self.value(value)})"
        if field == "tool" and any(f" {sign} " in value for sign in OPERATORS):
            raise ValueError(f"nothing is worked out for a tool: {action}")
        if index or field not in ("tool", "e", "feedrate", "bed", "fan", "speed"):
            raise ValueError(f"not understood: {action}")
        return f"Do::{camel(field)}({self.value(value)})"

    def cell(self, cell):
        lines = [f"        whole: {listed(map(text, cell.get('whole', ())))},", "        may: &["]
        for one in cell.get("may", ()):
            condition, rest = may_parts(one)
            names, reason = rest.split(": ", 1)
            lines.append(f"            ({self.tests(condition)}, {self.fields(names)}, {text(reason)}),")
        lines += ["        ],", "        run: &["]
        for statement in cell["do"]:
            condition, action = parts_of(statement)
            lines.append(f"            ({self.tests(condition)}, {self.action(statement, action)}),")
        return "\n".join(["Some(Cell {", *lines, "        ],", "    })"])


def rule(name, value):
    called, values = RULES[name]
    if called is None:
        if value != values:
            raise ValueError(f"the engine does not know {name} = {value}")
        return None
    said = listed(map(text, value)) if values is list else str(value) if values is int else values[value]
    return f"        {called}: {said},"


def start(table, firmware):
    """The state at the start of a job, in the normal reading."""
    said = {}
    for field in table["field"]:
        name, cell = field["name"], field[firmware]
        job = cell.get("job", field.get("job"))
        value = WORDS[name][cell["start"]] if name in WORDS else (
            "Tool::None" if cell["start"] == "none" else f"Tool::Number({number(cell['start'])})") if name == "tool" else number(cell["start"])
        said[name] = f"Unknown({text(job)})" if job else f"Known({value})"
    lines = ["        numbers: [", *(f"            {said[name]}, // {name}" for name in NUMBERS), "        ],"]
    lines += [f"        {name}: {said[name]}," for name in OTHERS if name not in ("nozzle", "flow")]
    lines += [f"        {name}: PerTool::all({said[name]})," for name in ("nozzle", "flow")]
    return "\n".join(["    State {", *lines, "        block: None,", "        stopped: Known(None),", "    }"])


def misspelt(table):
    """The keys that nothing reads, and those that are missing."""
    yield from key_errors("table", table)
    for kind, entries in (("field", table["field"]), ("rule", table["rule"]), ("row", table["row"]),
                          ("neutral", table["neutral"].values()), ("left_out", table["left_out"])):
        for entry in entries:
            yield from key_errors(kind, entry)
            if kind in ("field", "rule", "row"):
                yield from (e for f in FIRMWARES if entry.get(f) != "unknown" for e in key_errors(f"cell of {kind}", entry.get(f)))


def rust():
    table, rows = load()
    if wrong := [*misspelt(table)]:
        raise ValueError(f"effects.toml: {', '.join(wrong)}")
    translate, ids = Translator(table), {row["commands"][0]: n for n, row in enumerate(table["row"])}
    if {r["id"] for r in table["rule"]} != {*RULES}:
        raise ValueError("the rules of the table are not those of the engine")
    out = ["// Generated from conformance/machine-model/effects.toml by rust_table.py --write; do not edit.",
           "//! What every command does on Klipper, Marlin and RepRapFirmware, in this order.", "",
           "use super::cell::*;", "use super::state::{Distance, Feed, Field, Kind, Mode, PerTool, Plane, State, Tool};",
           "use super::Value::{Known, Unknown};", "",
           f"pub const EVERYTHING: &[Field] = {translate.fields('everything')};", "",
           "pub static RULES: [Rules; 3] = ["]
    for firmware in FIRMWARES:
        out += ["    Rules {", *filter(None, (rule(r["id"], r[firmware]["is"]) for r in table["rule"])), "    },"]
    out += ["];", "", "/// The state at the start of a job, when nobody asked the printer.", "pub const START: [State; 3] = [",
            *(f"{start(table, firmware)}," for firmware in FIRMWARES), "];", ""]
    for special in ("unknown command", "macro"):
        out.append(f"pub const {special.upper().replace(' ', '_')}: usize = {ids[special]};")
    out += ["", "/// What a command does on each firmware; `None`: the firmware does not have it.", f"pub static ROWS: [Row; {len(ids)}] = ["]
    for n, row in enumerate(table["row"]):
        out.append(f"    // {n}: {', '.join(row['commands'])}")
        cells = ("None" if row[f] == "unknown" else translate.cell(row[f]) for f in FIRMWARES)
        out += ["    [", *(f"    {cell}," for cell in cells), "    ],"]
    names = {name: f"Entry::Row({ids[row['commands'][0]]})" for name, row in rows.items()}
    for name, cell in table["neutral"].items():
        if name in names:
            raise ValueError(f"{name} is neutral and has a row")
        names[name] = f"Entry::Neutral([{', '.join(YES[cell[f] != 'unknown'] for f in FIRMWARES)}])"
    out += ["];", "", "/// Every command of the table by name, sorted.", f"pub static NAMES: [(&str, Entry); {len(names)}] = [",
            *(f"    ({text(name)}, {names[name]})," for name in sorted(names)), "];"]
    return "\n".join(out) + "\n"


if __name__ == "__main__":
    if sys.argv[1:] == ["--write"]:
        FILE.write_text(rust(), encoding="utf-8")
    elif sys.argv[1:]:
        sys.exit(__doc__)
    elif FILE.read_text(encoding="utf-8") != rust():
        sys.exit(f"{FILE} is not what effects.toml says: run rust_table.py --write")
