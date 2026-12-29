# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Write commands.txt: every command name we know of, and who has it.

    python3 -I conformance/machine-model/command_list.py KLIPPER MARLIN REPRAPFIRMWARE [PROFILES...]

The first three are source trees at the versions of effects.toml, the others folders with slicer profiles (JSON).
Only names are taken over. Run it by hand when a version changes; check.py reads the result, so CI needs no sources.
"""
import json
import re
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
CORPUS = HERE.parent / "slicer-corpus"
PROFILES = [HERE.parent / "profiles", HERE.parent / "profile-matrix"]
NAME = re.compile(r"(?:N\d+ *)?([GMT]) ?(-?\d+(?:\.\d+)?)(?![A-Z_])|(T)(?![A-Z_a-z])|([A-Za-z][A-Za-z0-9]*_[A-Za-z0-9_]+)")


def names(gcode):
    """The commands at the beginning of lines, written as the table writes them."""
    for line in gcode.splitlines():
        line = re.sub(r"^\s*((\{[^}]*\}|\[[^\]]*\])\s*)+", "", line.split(";")[0]).strip()
        match = NAME.match(line)
        if match:
            yield name(match)


def name(match):
    letter, number, tool, word = match.groups()
    if letter in ("T", None):
        return "T" if letter or tool else word.upper()
    whole, _, part = number.partition(".")
    return letter + str(int(whole)) + ("." + part if part.strip("0") else "")


def profile_names(folder):
    def texts(value, key=""):
        if isinstance(value, dict):
            for k, v in value.items():
                yield from texts(v, key if k == "default_value" else k)
        elif isinstance(value, list):
            for v in value:
                yield from texts(v, key)
        elif isinstance(value, str) and "gcode" in key:
            yield value.replace("\\n", "\n")

    for path in sorted(Path(folder).rglob("*.json")):
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except ValueError:
            continue
        for text in texts(data):
            yield from names(text)


def corpus_names():
    return {n for path in sorted(CORPUS.glob("*.gcode")) for n in names(path.read_text(encoding="utf-8"))}


def klipper(root):
    for path in Path(root, "klippy").rglob("*.py"):
        text = path.read_text(encoding="utf-8")
        yield from re.findall(r"def cmd_([A-Z][A-Z0-9_]+)\(", text)
        yield from re.findall(r"register_(?:mux_)?command\(\s*['\"]([A-Z0-9_]+)['\"]", text)


def marlin(root):
    letter = None
    for line in Path(root, "Marlin/src/gcode/gcode.cpp").read_text(encoding="utf-8").splitlines():
        letter = (re.search(r"case '([GMT])':", line) or [None, letter])[1]
        for number in re.findall(r"case (\d+):", line.split("//")[0]):
            yield letter + number
    yield "T"


def rrf(root):
    letter = None
    for line in Path(root, "src/GCodes/GCodes2.cpp").read_text(encoding="utf-8").splitlines():
        start = re.match(r"\w.* GCodes::Handle([GM])code\(", line)
        letter = start[1] if start else None if re.match(r"\w.* GCodes::", line) else letter
        case = re.match(r"\t{2,3}case (\d+):", line)
        if letter and case and line.startswith("\t" * (3 if letter == "M" else 2) + "case"):
            yield letter + case[1]
    yield "T"


def order(command):
    match = re.fullmatch(r"([GMT])(\d+)(?:\.(\d+))?", command)
    return (0, match[1], int(match[2]), match[3] or "") if match else (1, command, 0, "")


def main():
    found = defaultdict(list)
    roots = sys.argv[1:]
    for source, commands in (("klipper", klipper(roots[0])), ("marlin", marlin(roots[1])), ("rrf", rrf(roots[2])),
                             ("corpus", corpus_names()),
                             ("profiles", (n for p in [*PROFILES, *roots[3:]] for n in profile_names(p)))):
        for command in set(commands):
            found[command].append(source)
    lines = [f"{command}: {' '.join(found[command])}\n" for command in sorted(found, key=order)]
    (HERE / "commands.txt").write_text("".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
