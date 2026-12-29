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
from interpreter import COMPARE, FUNCTIONS, NUMBER, load

FIRMWARES = ("klipper", "marlin", "rrf")
STATES = {f"ST-{n:02}" for n in range(1, 17)}
SOURCE = r"[\w./-]+\.(?:py|cpp|h):\d+"
SPECIAL = {"unknown command", "macro", "control flow"}
FIELD = r"[a-z_]+"
WORD = r"[A-Z][A-Z_]*"
ATOM = rf"(?:#|{WORD}|{FIELD}|{NUMBER})"
EXPRESSION = rf"(?:\w+\({ATOM}\)|{ATOM})(?: [*/-] {ATOM})*"
VALUE = rf"{EXPRESSION}(?: \| {EXPRESSION})*"
TEST = rf"(?:no words|no centre|(?:no )?axis|tool changes|letter [A-Z]|no (?:{WORD}|#)|{WORD}|(?:#|{WORD}|{FIELD}) (?:<=|>=|!=|=|<|>) [\w-]+)"
CONDITION = rf"{TEST}(?: and {TEST})*"
FORGET = rf"(?P<forgotten>{FIELD}(?: {FIELD})*): .+"
ACTION = (rf"(?:ignore|stop|move|arc|home|firmware retraction|forget {FORGET}|(?:place|shift) [xyz] (?:=|to|by) {VALUE}"
          rf"|(?P<field>{FIELD})(?:\[(?:{VALUE}|every)\])? = {VALUE})")


def cell_errors(cell, names):
    """What is wrong with one cell of a [[row]]."""
    for key, pattern in (("do", rf"(?:when {CONDITION}: )?{ACTION}"), ("may", rf"(?:when {CONDITION}: )?{FORGET}")):
        for text in cell.get(key, []):
            match = re.fullmatch(pattern, text)
            if not match:
                yield f"cannot be read: {text}"
                continue
            parts = match.groupdict()
            used = (parts["forgotten"] or "").split() + ([parts["field"]] if parts.get("field") else [])
            yield from (f"no such field: {f}" for f in used if f not in names)
            if not parts["forgotten"]:
                yield from (f"no such function: {f}" for f in re.findall(r"(\w+)\(", text) if f not in FUNCTIONS)
    if "do" not in cell:
        yield "has no `do`"
    yield from source_errors(cell)


def source_errors(cell):
    if not re.fullmatch(rf"{SOURCE}(?:, {SOURCE})*", cell.get("src", "")) and not cell.get("unconfirmed"):
        yield "has no source and is not marked unconfirmed"


def errors(table, commands, corpus):
    names = {f["name"] for f in table["field"]} | set(table["groups"])
    for group, fields in table["groups"].items():
        yield from (f"group {group}: no such field: {f}" for f in fields if f not in names - set(table["groups"]))
    if set(table["groups"]["everything"]) != names - set(table["groups"]):
        yield "group everything does not have every field"
    stated = {f["state"] for f in table["field"]} | set(re.findall(r"ST-\d\d", " ".join(r["what"] for r in table["rule"])))
    yield from (f"{s} of docs/system.md is in no field and no rule" for s in sorted(STATES - stated))
    for kind, key, entries in (("field", "start", table["field"]), ("rule", "is", table["rule"])):
        for entry in entries:
            for firmware in FIRMWARES:
                where = f"{kind} {entry.get('name') or entry.get('id')}, {firmware}"
                if key not in entry.get(firmware, {}):
                    yield f"{where}: no `{key}`"
                else:
                    yield from (f"{where}: {e}" for e in source_errors(entry[firmware]))
    places = {}
    for row in table["row"]:
        for firmware in FIRMWARES:
            cell = row.get(firmware)
            if cell is None:
                yield f"row {row['commands'][0]}: no cell for {firmware}"
            elif cell != "unknown":
                yield from (f"row {row['commands'][0]}, {firmware}: {e}" for e in cell_errors(cell, names))
        for command in row["commands"]:
            places.setdefault(command, []).append({f: row.get(f) != "unknown" for f in FIRMWARES})
    for command, cell in table["neutral"].items():
        places.setdefault(command, []).append({f: cell.get(f) != "unknown" for f in FIRMWARES})
        yield from (f"neutral {command}, {f}: no source" for f in FIRMWARES
                    if cell.get(f) != "unknown" and not re.fullmatch(SOURCE, cell.get(f, "")))
    for group in table["left_out"]:
        for command in group["commands"]:
            places.setdefault(command, []).append(None)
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


# A macro of the firmware's own configuration files is no `case` in its source.
EXCEPTIONS = {"rrf": {"G34"}, "klipper": {"T"}}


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
    commands, corpus = read_commands(), command_list.corpus_names()
    wrong = list(errors(table, commands, corpus))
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
