# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Is effects.toml well formed and complete? Prints what is in it; exits 1 with a list of what is wrong.

    python3 conformance/machine-model/check.py [SOURCES]

Complete: every command of commands.txt (Klipper, Marlin, RepRapFirmware, slicer profiles) and of the slicer corpus
is in exactly one of [[row]], [neutral] and [[left_out]], and a firmware is "unknown" for exactly the commands that
its source does not have. With SOURCES, a folder with klipper, marlin and rrf, it also looks up every cited line.
"""
import re
import sys
from pathlib import Path

import command_list
from interpreter import COMPARE, FUNCTIONS, LINE_NUMBER, NUMBER, load

FIRMWARES = ("klipper", "marlin", "rrf")
STATES = {f"ST-{n:02}" for n in range(1, 17)}
SOURCE = r"[\w./-]+\.(?:py|cpp|h):\d+"
SPECIAL = {"unknown command", "macro", "control flow", "left out"}

# Every word that effects.toml may use. A misspelt one would be read as something that never happens.
KEYS = {
    "table": ({"schema_version", "name_words", "firmware", "groups", "field", "rule", "row", "neutral", "left_out"}, set()),
    "firmware": ({"name", "root"}, set()),
    "field": ({"name", "state", "what", *FIRMWARES}, {"per_tool", "job"}),
    "cell of field": ({"start", "src"}, {"job", "unconfirmed"}),
    "rule": ({"id", "what", *FIRMWARES}, set()),
    "cell of rule": ({"is", "src"}, {"unconfirmed"}),
    "row": ({"commands", "examples", "what", *FIRMWARES}, {"forms", "not_in_harness"}),
    "cell of row": ({"do", "src"}, {"may", "whole", "note", "unconfirmed"}),
    "neutral": ({"what", *FIRMWARES}, set()),
    "left_out": ({"why", "commands"}, {"row"}),
}
VALUES = {"distance": {"absolute", "relative"}, "e_mode": {"absolute", "relative"}, "f_mode": {"rate", "time"},
          "plane": {"xy", "xz", "yz"}, "tool": {"none"}}
WORDS = {*"ABCDEFGHIJKLMNOPQRSTUVWXYZ", "X_ADJUST", "Y_ADJUST", "Z_ADJUST", "E_ADJUST", "MOVE", "TARGET", "HEATER",
         "EXTRUDER", "WORD", "NAME"}
HEATERS = {"heater_bed", "extruder", "extruder1", "extruder2", "extruder3"}
CONTROL_FLOW = {"if", "elif", "else", "while", "break", "continue", "abort", "skip", "var", "global", "set", "echo"}
COMMANDS = {f"{letter}{n}" for letter in "GM" for n in range(1000)}  # for a rule that lists commands
RULES = {
    "comments": {"from ;"},
    "quotes": {"are words", "hide letters"},
    "case": {"either", "upper only"},
    "checksum": {"a word like any other", "cut the line at it", "verify after N"},
    "line_number": {*LINE_NUMBER},
    "commands": {"the first", "every one"},
    "names": {"as text", "letter, spaces, number", "letter, signed number"},
    "subcode": {"part of the name", "not read, G29 runs"},
    "repeated": {"first", "last"},
    "number": {"whole", "beginning"},
    "e_after_digit": {"a word", "exponent"},
    "no_number": {"stop", "absent", "refuse"},
    "no_number_in_move": {"stop", "absent"},
    "moves": COMMANDS,
    "text_commands": COMMANDS,
    "length": {0, 95},
    "control_flow": CONTROL_FLOW,
    "motion": {"does nothing"},
    "e_relative": {"M83 or G91", "e_mode"},
    "relative_e_counts": {True, False},
    "factors": {"every move", "moves that name an axis"},
    "flow_per_tool": {True, False},
    "no_tool": {"cannot happen", "no filament"},
}

FIELD = r"[a-z_]+"
WORD = r"[A-Z][A-Z_]*"
ATOM = rf"(?:#|{WORD}|{FIELD}|{NUMBER})"
EXPRESSION = rf"(?:\w+\({ATOM}\)|{ATOM})(?: [*/-] {ATOM})*"
VALUE = rf"{EXPRESSION}(?: \| {EXPRESSION})*"
TEST = rf"(?:no words|no centre|(?:no )?axis|tool changes|letter [A-Z]|no (?:{WORD}|#)|{WORD}|(?:#|{WORD}|{FIELD}) (?:<=|>=|!=|=|<|>) [\w-]+)"
CONDITION = rf"{TEST}(?: and {TEST})*"
FORGET = rf"(?P<forgotten>{FIELD}(?: {FIELD})*): .+"
ACTION = (rf"(?:ignore|stop|move|arc|home|firmware retraction|(?:forget|lose) {FORGET}"
          rf"|place [xyz] = (?P<placed>{VALUE})|shift [xyz] (?:to|by) (?P<shifted>{VALUE})"
          rf"|(?P<field>{FIELD})(?:\[(?P<tool>{VALUE})\])? = (?P<value>{VALUE}))")


def key_errors(kind, entry):
    needed, optional = KEYS[kind]
    if not isinstance(entry, dict):
        yield "is no table"
        return
    yield from (f"no `{key}`" for key in sorted(needed - {*entry}))
    yield from (f"no such key: {key}" for key in sorted({*entry} - needed - optional))


def value_errors(text, fields, field=None):
    """What is wrong with an expression, which is meant for `field`."""
    for name in re.findall(r"(\w+)\(", text):
        if name not in FUNCTIONS:
            yield f"no such function: {name}"
    for atom in re.findall(r"[A-Za-z_]+(?![\w(])", text):
        if atom.isupper():
            if atom not in WORDS:
                yield f"no such word: {atom}"
        elif field in VALUES and atom not in VALUES[field] or field not in VALUES and (atom not in fields or atom in VALUES and atom != "tool"):
            yield f"no such value{f' of {field}' if field else ''}: {atom}"


def condition_errors(condition, fields, commands):
    for test in condition.split(" and ") if condition else ():
        left, sign, right = (test.split() + ["", ""])[:3]
        if sign not in COMPARE:
            word = test.split()[-1]
            if word.isupper() and word not in WORDS:
                yield f"no such word: {word}"
            continue
        number = re.fullmatch(NUMBER, right)
        allowed = {"NAME": commands, "WORD": CONTROL_FLOW, "HEATER": HEATERS}.get(left) or VALUES.get(left)
        if not (left in WORDS or left in fields or left == "#"):
            yield f"no such word or field: {left}"
        elif right not in allowed if allowed else not number:
            yield f"{left} is never {right}"


def cell_errors(cell, fields, groups, commands):
    """What is wrong with one cell of a [[row]]."""
    yield from key_errors("cell of row", cell)
    for word in cell.get("whole", []):
        if word not in WORDS:
            yield f"no such word: {word}"
    for key, pattern in (("do", ACTION), ("may", FORGET)):
        for text in cell.get(key, []):
            match = re.fullmatch(rf"(?:when (?P<condition>{CONDITION}): )?{pattern}", text)
            if not match:
                yield f"cannot be read: {text}"
                continue
            parts = {"field": None, **match.groupdict()}
            yield from condition_errors(parts["condition"], fields, commands)
            yield from (f"no such field: {f}" for f in (parts["forgotten"] or "").split() if f not in fields | groups)
            field = parts["field"]
            if field and field not in fields:
                yield f"no such field: {field}"
            for name, meant in (("placed", None), ("shifted", None), ("tool", None), ("value", field)):
                if parts.get(name) and parts[name] != "every":
                    yield from value_errors(parts[name], fields, meant)
    yield from source_errors(cell)


def source_errors(cell):
    if not re.fullmatch(rf"{SOURCE}(?:, {SOURCE})*", cell.get("src", "")) and not cell.get("unconfirmed"):
        yield "has no source and is not marked unconfirmed"


def rule_errors(rule, cell):
    allowed, value = RULES[rule], cell.get("is")
    listed = allowed in (COMMANDS, CONTROL_FLOW)
    if listed != isinstance(value, list):
        yield f"must {'' if listed else 'not '}be a list: {value}"
        return
    values = value if listed else [value]
    # True is 1 in Python, so the type counts too.
    if not all((type(v), v) in {(type(a), a) for a in allowed} for v in values):
        yield f"no such value: {value}"


def errors(table, commands, corpus, unread=()):
    yield from (f"the corpus has a line that is no command: {line}" for line in unread)
    yield from (f"effects.toml: {e}" for e in key_errors("table", table))
    yield from (f"name_words: no such word: {w}" for w in table["name_words"] if w not in WORDS)
    if table["schema_version"] != 1 or set(table["firmware"]) != set(FIRMWARES):
        yield "effects.toml: another version, or other firmwares"
    for firmware, entry in table["firmware"].items():
        yield from (f"firmware {firmware}: {e}" for e in key_errors("firmware", entry))
    fields, groups = {f["name"]: f for f in table["field"]}, set(table["groups"])
    for group, members in table["groups"].items():
        yield from (f"group {group}: no such field: {f}" for f in members if f not in fields)
    for field, values in VALUES.items():  # `f_mode = speed` would take the value of the field `speed`
        yield from (f"a value of {field} is also a field: {value}" for value in sorted(values & {*fields}))
    if set(table["groups"]["everything"]) != set(fields) - {"f_mode"}:
        yield "group everything does not have every field but f_mode"
    stated = {f["state"] for f in table["field"]} | set(re.findall(r"ST-\d\d", " ".join(r["what"] for r in table["rule"])))
    yield from (f"{s} of docs/system.md is in no field and no rule" for s in sorted(STATES - stated))
    yield from (f"no such state: {s}" for s in sorted(stated - STATES))
    ids = [r["id"] for r in table["rule"]]
    if sorted(ids) != sorted(RULES):
        yield f"rules are missing, unknown or there twice: {sorted({*ids} ^ {*RULES}) or 'twice'}"
    for kind, entries in (("field", table["field"]), ("rule", table["rule"])):
        for entry in entries:
            name = entry.get("name") or entry.get("id")
            yield from (f"{kind} {name}: {e}" for e in key_errors(kind, entry))
            for firmware in FIRMWARES:
                cell, where = entry.get(firmware, {}), f"{kind} {name}, {firmware}"
                yield from (f"{where}: {e}" for e in [*key_errors(f"cell of {kind}", cell), *source_errors(cell)])
                if kind == "rule" and name in RULES:
                    yield from (f"{where}: {e}" for e in rule_errors(name, cell))
                elif kind == "field":
                    start = cell.get("start")
                    if start not in VALUES.get(name, ()) and (type(start) not in (int, float) or name in VALUES and name != "tool"):
                        yield f"{where}: no such value: {start}"
    places = {}
    for row in table["row"]:
        yield from (f"row {row['commands'][0]}: {e}" for e in key_errors("row", row))
        for line, reason in row.get("not_in_harness", {}).items():
            if line not in [*row["examples"], *row.get("forms", [])] or not reason:
                yield f"row {row['commands'][0]}: not_in_harness has a line that is no example, or no reason: {line}"
        for firmware in FIRMWARES:
            cell = row.get(firmware, "unknown")
            if cell != "unknown":
                yield from (f"row {row['commands'][0]}, {firmware}: {e}" for e in cell_errors(cell, set(fields), groups, row["commands"]))
        for command in row["commands"]:
            places.setdefault(command, []).append({f: row.get(f) != "unknown" for f in FIRMWARES})
    for command, cell in table["neutral"].items():
        yield from (f"neutral {command}: {e}" for e in key_errors("neutral", cell))
        places.setdefault(command, []).append({f: cell.get(f) != "unknown" for f in FIRMWARES})
        yield from (f"neutral {command}, {f}: no source" for f in FIRMWARES
                    if cell.get(f) != "unknown" and not re.fullmatch(SOURCE, cell.get(f, "")))
    for group in table["left_out"]:
        yield from (f"left out, {group.get('why')}: {e}" for e in key_errors("left_out", group))
        if group.get("row", "left out") != "left out":
            yield f"left out: no such row: {group['row']}"
        for command in group["commands"]:
            places.setdefault(command, []).append(None)
            for firmware in ("marlin", "rrf"):
                if firmware in commands.get(command, ()) and "row" not in group and not command.startswith("M10"):
                    yield f"{command} is left out as unknown, but {firmware} has it"
    for command in sorted(set(commands) | corpus | (set(places) - SPECIAL)):
        found = places.get(command, [])
        if len(found) != 1:
            yield f"{command} is in {len(found)} of table, neutral and left out" + " (it is in the corpus)" * (command in corpus)
        elif command not in commands:
            yield f"{command} is not in commands.txt"
        elif found[0]:
            for firmware, has in found[0].items():
                if has != (firmware in commands[command]) and command not in EXCEPTIONS.get(firmware, ()):
                    yield f"{command}: the table says {firmware} {'has' if has else 'does not have'} it, its source says otherwise"


# Klipper has no T command, but every printer with two extruders has a macro of that name.
EXCEPTIONS = {"klipper": {"T"}}


def cited(table):
    """Every (firmware, file, line) in the table."""
    for entry in [*table["field"], *table["rule"], *table["row"], *table["neutral"].values()]:
        for firmware in FIRMWARES:
            cell = entry[firmware]
            source = cell if isinstance(cell, str) else cell.get("src", "")
            for path, line in re.findall(r"([\w./-]+\.(?:py|cpp|h)):(\d+)", source):
                yield firmware, path, int(line)


def read_commands():
    lines = Path(__file__).with_name("commands.txt").read_text(encoding="utf-8").splitlines()
    return {name: set(sources.split()) for name, sources in (line.split(": ") for line in lines)}


def main():
    table, _ = load()
    commands, (corpus, unread) = read_commands(), command_list.corpus()
    wrong = list(errors(table, commands, corpus, unread))
    for firmware, path, line in cited(table) if sys.argv[1:] else ():
        file = Path(sys.argv[1], firmware, table["firmware"][firmware]["root"], path)
        text = file.read_text(encoding="utf-8", errors="replace").splitlines() if file.exists() else []
        if line > len(text) or not text[line - 1].strip():
            wrong.append(f"{firmware}: nothing at {path}:{line}")
        elif "-v" in sys.argv:
            print(f"{firmware} {path}:{line}: {text[line - 1].strip()[:110]}")
    print("\n".join(wrong) or summary(table, commands, corpus))
    return bool(wrong)


def summary(table, commands, corpus):
    cells = [row[f] for row in table["row"] for f in FIRMWARES]
    own = [c for c in cells if c != "unknown"]
    others = [e[f] for e in [*table["field"], *table["rule"]] for f in FIRMWARES]
    neutral = [c[f] for c in table["neutral"].values() for f in FIRMWARES]
    open_ = sum("unconfirmed" in c for c in own + others)
    named = {c for r in table["row"] for c in r["commands"]} - SPECIAL
    left = {c for g in table["left_out"] for c in g["commands"]}
    return (f"{len(table['row'])} rows for {len(named)} commands: {len(own)} cells of their own, "
            f"{len(cells) - len(own)} where the firmware does not have the command\n"
            f"{len(table['field'])} fields and {len(table['rule'])} rules of lines and moves: {len(others)} cells\n"
            f"{len(table['neutral'])} neutral commands: {sum(c != 'unknown' for c in neutral)} sources\n"
            f"{len(left)} commands left out in {len(table['left_out'])} groups\n"
            f"{open_} cells are marked unconfirmed\n"
            f"{len(commands)} commands known, {len(corpus)} of them in the corpus "
            f"({len(corpus & named)} in the table, {len(corpus & set(table['neutral']))} neutral, {len(corpus & left)} left out)")


if __name__ == "__main__":
    sys.exit(main())
