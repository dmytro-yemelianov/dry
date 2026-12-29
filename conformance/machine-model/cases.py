# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Programs that effects.toml implies, always the same ones in the same order.

    python3 conformance/machine-model/cases.py [NAME]       counts them, or prints the one with that name

alone   every line of `examples` and `forms` in every starting state
apart   every two `examples`, in both orders, on two lines
joined  the same on one line
three   every sequence of three lines from SETTERS, the lines that set a mode, a coordinate, a factor or the tool,
        because what one of them does depends on the ones before it and no pair shows that
line    every three commands from ON_ONE_LINE on one line, where the firmware runs one or all of them
kept    every two lines from SETTERS with ORDINARY between them, because a state must last
A program ends with PROBE, two moves that show the modes, factors and coordinates in force. A new example in the
table, or a new starting state here, makes the programs for it.
"""
import itertools
import sys
from collections import Counter

from interpreter import load

STATED = ["G21", "G90", "M82", "G92 E0", "G1 X10 Y10 Z0.3 F1200", "M104 S200", "M140 S60", "M106 S128"]
# Everything unknown is "nothing stated" for a file, and an unknown command for a state that was known.
STARTS = {
    "nothing stated": [],
    "stated": STATED,
    "relative": [*STATED, "G91"],
    "relative E": [*STATED, "M83"],
    "relative E first": [*STATED, "M83", "G90"],
    "all relative": [*STATED, "G91", "M83"],
    "relative, absolute E": [*STATED, "G91", "M82"],
    "offset": [*STATED, "G92 X5 Y6 Z1 E3"],
    "home offset": [*STATED, "SET_GCODE_OFFSET X=1 Y=0.5 Z=0.2", "M206 X-1 Y-0.5 Z-0.2"],
    "factors": [*STATED, "M221 S50", "M220 S200"],
    "plane": [*STATED, "G18"],
    "F is a time": [*STATED, "G93"],
    "retracted": [*STATED, "G1 E3", "G1 E2.2 F2400"],
    "tool 0": [*STATED, "T0"],
    "tool 1": [*STATED, "T1", "ACTIVATE_EXTRUDER EXTRUDER=extruder1", "M104 S190"],
    "no tool": [*STATED, "T-1"],
    "homed": [*STATED, "G28"],
    "lost": [*STATED, "M9999"],
    "lost in a macro": [*STATED, "START_PRINT"],
}
PAIR_START = ["G90", "M82", "G1 X10 Y10 Z0.3 E1 F1200"]
PROBE = ["G1 X21 Y22 Z0.5 E4 F900", "G1 X23 E5"]
SETTERS = ["G90", "G91", "M82", "M83", "G92 X5 E2", "G92", "M221 S50", "M220 S200", "SET_GCODE_OFFSET X=1", "M206 X-1",
           "G1 X12 E1.5", "G28 X", "T1", "ACTIVATE_EXTRUDER EXTRUDER=extruder1"]
ON_ONE_LINE = ["G1 X12 E1.5", "G91", "M83", "G92 X5 E2", "M106 S51", "T1"]
ORDINARY = ["; a comment", "G1 X11 Y9 E1.2", "G1 X12", "", "M106 S51", "G1 E0.4 F2400", "G1 X14 Y11 F1500", "G1 E1.2",
            "M117 layer 2", "G1 X11 Y9 Z0.5 E1.7", "M400", "G1 X12 Y8"]


def lines(table, key, harness=False):
    """The `examples` or `forms` of the table; with `harness` without those that the Klipper harness cannot read."""
    rows = table["row"]
    return [line for row in rows for line in row.get(key, []) if not (harness and line in row.get("not_in_harness", ()))]


def cases(table=None, harness=False):
    """(name, lines) of every program."""
    table = table or load()[0]
    examples = lines(table, "examples", harness)
    for start, before in STARTS.items():
        for line in examples + lines(table, "forms", harness):
            yield f"alone: {start}: {line}", [*before, line, *PROBE]
    for a, b in itertools.product(examples, repeat=2):
        yield f"apart: {a} | {b}", [*PAIR_START, a, b, *PROBE]
        yield f"joined: {a} | {b}", [*PAIR_START, f"{a} {b}", *PROBE]
    for three in itertools.product(SETTERS, repeat=3):
        yield f"three: {' | '.join(three)}", [*PAIR_START, *three, *PROBE]
    for three in itertools.product(ON_ONE_LINE, repeat=3):
        yield f"line: {' | '.join(three)}", [*PAIR_START, " ".join(three), *PROBE]
    for a, b in itertools.product(SETTERS, repeat=2):
        yield f"kept: {a} | {b}", [*PAIR_START, a, *ORDINARY, b, *ORDINARY, *PROBE]


def count(harness=False):
    """How many programs of each kind the table implies, and how many there are."""
    table = load()[0]
    n, forms = (len(lines(table, key, harness)) for key in ("examples", "forms"))
    implied = {"alone": len(STARTS) * (n + forms), "apart": n * n, "joined": n * n, "three": len(SETTERS) ** 3,
               "line": len(ON_ONE_LINE) ** 3, "kept": len(SETTERS) ** 2}
    return implied, Counter(name.split(":")[0] for name, _ in cases(table, harness))


def main():
    if sys.argv[1:]:
        print("\n".join(next(lines for name, lines in cases() if name == sys.argv[1])))
        return
    for harness in (False, True):
        implied, made = count(harness)
        print("read by the real Klipper too:" if harness else "all:")
        for kind, number in implied.items():
            print(f"  {kind}: {number} implied, {made[kind]} made")
        print(f"  {made.total()} programs")
    for row in load()[0]["row"]:
        for line, reason in row.get("not_in_harness", {}).items():
            print(f"not read by Klipper: {line}: {reason}")


if __name__ == "__main__":
    main()
