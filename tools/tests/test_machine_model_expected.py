# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""effects.toml against expected.toml, which was written by hand from the sources of Marlin and RepRapFirmware.

Every statement of their columns must matter to one of those lines: it is taken away or changed here, and a line must
notice. The same for what Klipper's column says only for the normal reading or for commands that its harness lacks."""
import re
import sys
import tomllib
import unittest
from pathlib import Path

MODEL = Path(__file__).resolve().parents[2] / "conformance/machine-model"
sys.path.insert(0, str(MODEL))
import check  # noqa: E402
import interpreter  # noqa: E402
from interpreter import Printer, known  # noqa: E402

EXPECTED = tomllib.loads((MODEL / "expected.toml").read_text(encoding="utf-8"))
UNKNOWN = "unknown"
# Changes of a rule or a statement that no line can show, with the reason. One that a line does show may not stand here.
EQUIVALENT = {
    ("rrf", "length", 95): "test_a_long_line in test_machine_model.py",
    ("marlin", "length", 0): "test_a_long_line in test_machine_model.py",
    ("marlin", "text_commands", ()): "only the first command of a line runs",
    ("marlin", "moves", ()): "a letter without a number is absent in every command",
    ("marlin", "no_tool", "no filament"): "Marlin always has a tool",
    ("rrf", "G17", "`do` always: when NAME = G17: plane = xy"): "the next statements set it again",
    ("rrf", "T", "`do` always: when # < 0: tool = none"): "the next statements set it again",
    ("rrf", "G93", "`do` always: when NAME = G93: f_mode = time"): "the next statement sets it again",
}


def flat(state):
    """The state with one field for each tool, and unknown without its reason."""
    result = {}
    for field, value in state.items():
        values = {f"{field}{n}": value.get(n, value["*"]) for n in range(3)} if isinstance(value, dict) else {field: value}
        result |= {f: v if known(v) else UNKNOWN for f, v in values.items()}
    return result


def program(line):
    """The tool that a program starts with, and its lines."""
    first, *rest = line.split(" / ")
    tool = first.removeprefix("tool=")
    return (EXPECTED["start"]["tool"], [first, *rest]) if tool == first else (tool if tool == "none" else int(tool), rest)


def printer(firmware, bare, tool=0, rows=None):
    result, start = Printer(firmware, bare), {**EXPECTED["start"], "tool": tool}
    for field, value in start.items():
        if isinstance(value, dict):
            start = {**start, field: {"*": value["2"], 0: value["0"], 1: value["1"]}}
    if {*start} != {*result.state}:
        raise ValueError("expected.toml does not start with every field")
    result.state = dict(start)
    if rows:
        result.rows = rows
    return result


def wanted(text, before):
    """The state in expected.toml's notation."""
    after = dict(before)
    for token in text.split():
        name, _, value = token.partition("=")
        for field in EXPECTED["groups"].get(name, name).split():
            fields = [field] if field in before else [f"{field}{n}" for n in range(3)]
            for f in fields:
                if not value:
                    after[f] = UNKNOWN
                elif isinstance(EXPECTED["start"].get(f), str) or value == "none":
                    after[f] = value
                else:
                    above, _, below = value.partition("/")
                    after[f] = float(above) / float(below or 1)
    return after


def difference(line, firmware, text, bare, rows=None, rule=None):
    """What the interpreter says otherwise than `text`, or None."""
    tool, parts = program(line)
    machine = printer(firmware, bare, tool, rows)
    if rule:
        machine.rule = {**machine.rule, **rule}
    before, stopped = flat(machine.state), None
    for part in parts:
        result = machine.line(part)
        stopped = result.stopped
    if (text == "stop") != bool(stopped):
        return f"stopped: {stopped}"
    if stopped:
        return None
    do, _, may = text.partition("|")
    want, have = wanted(do if bare else f"{do} {may}", before), flat(machine.state)
    wrong = {f: (have[f], want[f]) for f in want if have[f] != want[f] and not (
        isinstance(have[f], (int, float)) and isinstance(want[f], (int, float)) and abs(have[f] - want[f]) < 1e-9)}
    return wrong or None


def lines(firmware):
    return {line: texts[firmware] for line, texts in EXPECTED["lines"].items() if firmware in texts}


def commands(machine, line):
    try:
        yield from machine.commands(line)
    except interpreter.Stop:
        return


def without_condition(text):
    return re.sub(r"^when .*?: ", "", text)


def changes(cell, only_may=False):
    """(what, the cell changed) for each statement of a cell: gone, without its condition, with fewer fields, or with its
    alternatives in the other order."""
    for key in ("may",) if only_may else ("do", "may"):
        for n, statement in enumerate(cell.get(key, [])):
            def put(*new):
                return {**cell, key: [*cell[key][:n], *new, *cell[key][n + 1:]]}
            yield f"`{key}` without: {statement}", put()
            if statement.startswith("when "):
                yield f"`{key}` always: {statement}", put(without_condition(statement))
                condition = statement[5:].split(": ", 1)[0]
                parts = condition.split(" and ")
                for part in parts if len(parts) > 1 else ():
                    fewer = " and ".join(p for p in parts if p != part)
                    yield f"`{key}` not asking {part}: {statement}", put(statement.replace(condition, fewer, 1))
            match = re.fullmatch(r"(when .*?: )?((?:forget |lose )?)([a-z_ ]+)(: .*)", statement)
            names = match[3].split() if match and (match[2] or key == "may") else []
            for name in names if len(names) > 1 else ():
                fewer = " ".join(f for f in names if f != name)
                yield f"`{key}` without {name}: {statement}", put(f"{match[1] or ''}{match[2]}{fewer}{match[4]}")
            for choice in re.findall(r"[^\[\]=]+ \| [^\[\]=]+", statement):
                parts = choice.strip().split(" | ")
                for a in range(len(parts) - 1):
                    other = [*parts[:a], parts[a + 1], parts[a], *parts[a + 2:]]
                    yield f"`{key}` with {' | '.join(other)}: {statement}", put(statement.replace(choice.strip(), " | ".join(other)))
                for part in parts:
                    fewer = " | ".join(p for p in parts if p != part)
                    yield f"`{key}` not reading {part}: {statement}", put(statement.replace(choice.strip(), fewer))


class Expected(unittest.TestCase):
    def test_every_line(self):
        for firmware in ("klipper", "marlin", "rrf"):
            for line, text in lines(firmware).items():
                for bare in (True, False):
                    with self.subTest(firmware=firmware, line=line, bare=bare):
                        self.assertIsNone(difference(line, firmware, text, bare))

    def test_the_file_uses_known_names_only(self):
        self.assertEqual(set(EXPECTED), {"schema_version", "start", "power_on", "groups", "lines"})
        for texts in EXPECTED["lines"].values():
            self.assertLessEqual(set(texts), {"klipper", "marlin", "rrf"})

    def test_the_state_at_the_start(self):
        for firmware, start in EXPECTED["power_on"].items():
            blank = flat(printer(firmware, bare=True).state)
            for bare, text in ((True, start["known"]), (False, f"{start['known']} {start['job']}")):
                self.assertEqual(flat(Printer(firmware, bare).state), wanted(text, blank), (firmware, bare))

    def test_every_rule_matters(self):
        survivors = []
        for firmware in ("marlin", "rrf"):
            machine = Printer(firmware)
            for name, value in machine.rule.items():
                others = [()] if isinstance(value, list) else [v for v in check.RULES[name] if v != value]
                if name == "control_flow" and not value:
                    others = [sorted(check.CONTROL_FLOW)]
                for other in others:
                    if not any(
                            difference(line, firmware, text, bare, rule={name: other})
                            for line, text in lines(firmware).items() for bare in (True, False)):
                        survivors.append((firmware, name, tuple(other) if isinstance(other, list) else other))
        self.assertEqual({*survivors}, {key for key in EQUIVALENT if key[1] in check.RULES})

    def test_every_statement_matters(self):
        table, rows = interpreter.load()
        survivors = []
        for firmware in ("klipper", "marlin", "rrf"):
            by_row = {}
            for line, text in lines(firmware).items():
                machine = printer(firmware, bare=True)
                for part in program(line)[1]:
                    for command in commands(machine, part):
                        row = machine.row(command.name)
                        row = rows["unknown command"] if row[firmware] == "unknown" else row
                        by_row.setdefault(row["commands"][0], []).append((line, text))
            for row in table["row"]:
                if row[firmware] == "unknown":
                    continue
                name, seen = row["commands"][0], by_row.get(row["commands"][0], [])
                in_harness = firmware == "klipper" and set(row["examples"]) - set(row.get("not_in_harness", ()))
                if not seen and not (in_harness and "may" not in row[firmware]):
                    survivors.append((firmware, name, "no line in expected.toml"))
                for what, cell in changes(row[firmware], only_may=bool(in_harness)):
                    changed = {**row, firmware: cell}
                    others = {k: changed if v is row else v for k, v in rows.items()}
                    if not any(
                            difference(line, firmware, text, bare, others) for line, text in seen for bare in (True, False)):
                        survivors.append((firmware, name, what))
        self.assertEqual({*survivors}, {key for key in EQUIVALENT if key[1] not in check.RULES})


if __name__ == "__main__":
    unittest.main()
