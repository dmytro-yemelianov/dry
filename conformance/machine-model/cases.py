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
print   every line of `examples` and `forms` in the middle of each of PRINTS
e       every sequence of three lines from E_LINES in the middle of a print with absolute E
beside  every move of PUSHES with every command of BESIDE before it, behind it, and behind it with a third command
        before it on one line, and with `G28 X` before it without a space, in the middle of a print, and what
        comes AFTER it: the print, `G92 E0`, or nothing
hidden  every mode of MODES behind every start of a line in FRONT, as a second command or as text behind M117, in a
        print with either mode of E, with each of BETWEEN before the print goes on
limits  the few programs of LIMITS, by hand: what a limit judges and no other program has
neutral every G and M command that does not touch the state, in the middle of a print; not for the Klipper harness
A program ends with PROBE, two moves that show the modes, factors and coordinates in force; from `print` on the
print goes on instead, partly with a line that rewrite has to copy (`S1`). A new example in the table, or a new
starting state here, makes the programs for it.

odd() has more: lines that are hard to split into words, and blocks, for whoever reads them by the rules of a firmware. Only
tools/state_model_diff.py runs them; they are not in cases(), so that they change no figure of import, rewrite and verify.
"""
import itertools
import re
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

HEAD = ["G1 X10 Y10 Z0.3 F1200", "G1 X20 E1", "G1 X30 E2.5"]
BACK = "G1 X40 Y10 Z0.3 F6000"  # after a command that may have moved the head
TAIL = ["G1 X50 E4 F1200", "G1 X60 E4.5", "G1 X70 E6 S1", "G1 X80 E7"]
# A print before the line in question, and how it goes on.
PRINTS = {
    "absolute E": (["M82", *HEAD], [BACK, *TAIL]),
    "absolute E, still at the bead": (["M82", *HEAD], TAIL),
    "absolute E, withdrawn": (["M82", *HEAD, "G1 E1.7 F2400"], [BACK, "G1 E2.5 F2400", *TAIL]),
    "absolute E, G92 E0": (["M82", *HEAD, "G92 E0"], [BACK, "G1 X50 E1.5 F1200", "G1 X55 E2 S1", "G92 E0", "G1 X60 E1",
                                                    "G1 X70 E2 S1"]),
    "absolute E, long": (["M82", "G92 E98765.43211", "G1 X10 Y10 Z0.3 F1200", "G1 X10.5 E98765.44874", "G1 X11 Y11 E98765.47199"],
                         [BACK, "G1 X50 E98765.80459 F1200", "G1 X51 Y11 E98765.83785 S1", "G1 X52 E98765.87111"]),
    "absolute E, flow": (["M82", "M221 S90", *HEAD], [BACK, *TAIL]),
    "absolute E, inches": (["G20", "M82", "G1 X1 Y1 Z0.01 F50", "G1 X2 E0.1", "G1 X3 E0.2"],
                           ["G1 X1 Y1 Z0.01", "G1 X2 E0.3", "G1 X3 E0.4 S1", "G1 X4 E0.5"]),
    "absolute E, relative X": (["M82", *HEAD, "G91", "M82", "G1 X10", "G90", "M82"], [BACK, *TAIL]),
    "relative E": (["M83", *HEAD], [BACK, *TAIL]),
    "relative E to withdraw": (["M82", *HEAD, "M83", "G1 E-0.8 F2400"], [BACK, "G1 E0.8 F2400", "M82", *TAIL]),
    "no mode of E": (HEAD, [BACK, *TAIL]),
    "arcs": (["M82", "G1 X10 Y10 Z0.3 F1200", "G2 X20 Y20 I10 J0 E1", "G3 X30 Y10 I0 J-10 E4 F1260"],
             [BACK, "G3 X50 Y20 I0 J10 E5 F1200", "G2 X60 Y10 I0 J-10 E6", "G1 X70 E7 S1", "G2 X80 Y0 I0 J-10 E8"]),
}
E_LINES = ["M82", "M83", "G90", "G91", "G92 E0", "G92 X5", "M221 S50", "G1 X32 E3", "G1 E2", "G1 X34 E3.5 S1", "G1 X33",
           "M9999"]
PUSHES = ["G1 X33 E1001", "G1 E3", "G0 X33 E3"]
BESIDE = ["M82", "M83", "G90", "G91", "G92 E0", "M106 S5", "M107", "M104 S200", "M204 S500", "M73 P5", "M221 S95", "M400", "T1",
          "G28 X", "M117 hi", 'M118 S"hi"', "M9999"]
MODES = ["G20", "G21", "G90", "G91", "M82", "M83"]
FRONT = ["G1 X33 E3", "M104 S200", "G90 M117", "G21 M117"]
BETWEEN = {"print": [], "travel": ["G0 X23 Y50"], "G94": ["G94"]}
PLAIN = ["G21", "G90", "M83", "M104 S200"]
# Arcs whose ends lie within the build volume of tools/verify_model_diff.py, and not the way between them, on each side.
LIMITS = {
    "a fast arc without E": [*PLAIN, "G1 X10 Y10 Z0.3 F1200", "G1 X20 E1", "G2 X21 Y10 I0.5 J0 F6000", "G3 X22 Y10 I0.5 J0"],
    "G0 withdraws": [*PLAIN, "G1 X10 Y10 Z0.3 F1200", "G1 X20 E1", "G0 E-0.8 F2400", "G0 X30", "G0 E0.8", "G1 X40 E1 F1200"],
    "no F": [*PLAIN, "G1 X10 Y10 Z0.3", "G1 X20 E1", "G1 E-0.8", "G1 E0.8", "G2 X30 Y10 I5 J0 E1", "G2 X40 Y10 I5 J0"],
    "from an unknown place": [*PLAIN, "G1 X10 E1 F2400", "G1 X20 E1", "G1 Y10", "G1 Z0.3 E-0.8", "G1 Z0.4 E0.8", "G1 X30 E1"],
    "arcs clockwise": [*PLAIN, "G1 X70 Y22 Z0.3 F1200", "G2 X70 Y10 I0 J-6", "G1 X20 Y26", "G2 X30 Y26 I5 J0 E1.5",
                       "G1 X30 Y10", "G2 X20 Y10 I-5 J0 E1.5", "G1 X8 Y10", "G2 X8 Y18 I0 J4 E1.2"],
}
# In a state of ODD_STARTS each, and PROBE after it.
ODD = [
    # comments, quotes, braces
    'G1 X5 S"Y6;" E1', "G1 X5 {Y6;} E1", 'G1 X5 S"Y6', "G1 X5 {Y6", 'G1 X5 {"}"} E1', 'M104 S"200"', " G1 X5;Y6", ";G1 X5",
    # line numbers and checksums
    "N5G1 X5", "N5 G1 X5*0", "N G1 X5", "N-5 G1 X5", "N 5G1 X5", "NM104 S200", "N5", "N5*3 G1 X5", "N1 G1 X5*100", "N1 G1 X5*100 ; a", "N1 G1 X5*100 ; a*b",
    "N1 G1 X5*0100", "N1 G1 X5*10", "N1 G1 X5*100 a", "N1 G1 X5*", "G1 X5*100", "G1 X5*100 Y6", "n1 g1 x5*68", "n1 g1 x5*100", 'N1 G1 X5 S"a*b" Y6',
    # names
    "G001 X5", "G1.0 X5", "G29.0", "G29.01", "G92.1 X5", "G 92 X5", "G", "G.1", "T01", "T 1", "T-01", "T.5", "T1.5", "T T1", "TT1", "T{a}",
    "T1T0", "M", "M-104 S200", "m104 s200", "G1X5Y6", "G1  X 5 Y6", "X5 G1 X6", "?G1 X5", "_G1 X5", "GG1 X5", "M1040 S5", "M117G1 X5", "M23 G1 X5",
    "M117 100% done", "M32 a G1 X5", "M118 G1 X5", "M117 G91 M83", "g91 m83",
    # numbers
    "G1 X.5 Y5. Z+3", "G1 X-.5 Y--1 Z1", "G1 X1.2.3", "G1 X.", "G1 X+", "G1 X5a", "G1 X1E1", "G1 X1E", "G1 X1E+1", "G1 X1E-1 E1", "G1 X1 E1 E2",
    "G1 X1e1", "G1 Y5 X", "G1 X5 Ya Z6", "G1 X5 E", "G1 F", "G1 X{a} Y5", "G1 E{a}", "G1 F{a}", "G92 X{a} Y", "G92 E{a}", "M206 X{a}",
    # what no number behind a word, or an expression, does to a condition
    "M104 S{a}", "M104 T{a} S200", "M104 T S200", "M104 T1.0 S200", "M104 T+1 S200", "M104 S200 T1 T0", "M104 S200 F", "M104 I1 S200", "M109 T{a} S200",
    "M109 T-1 S", "M109 T1", "M109 S", "M109 R{a}", "M140 P{a} S60", "M140 P{a} S", "M140 S", "M140 I1 S60", "M190 P{a} S60", "M190 S{a}",
    "M106 P{a} S255", "M106 P{a} S", "M106 S{a}", "M106 S.5", "M106 S1.5", "M106 S51.7", "M107 P{a}", "M220 S{a}", "M220 S80.7", "M220 S99999",
    "M221 S{a}", "M221 S-5", "M221 S95.5", "M221 T300 S90", "M221 T-1 S90", "M221 D{a} S95", "M200 S{a} D1", "M200 D{a}", "G10 L{a} P1 S200",
    "G10 L1 P{a} S200", "G10 P0 S{a}", "G10 S200", "G29 S{a}", "G29 S", "G28 X{a}", "G28 XY", "G28 Y5", "G1 X5 H{a}", "G1 X5 R{a}", "G1 X5 H-1",
    "M290 Z", "M290 S{a}", "M568 P1 S", "M568 S5 A", "M42 S", "M42 S5", "M600 R", "M600 R{a}",
    # small numbers, next to a limit
    "M220 S5", "M220 S1", "M220 S0.5", "M221 S5", "M221 S1", "M221 S0.5", "G1 X5 F5", "G1 X5 F0.5", "G2 X15 Y10 I2.5 J0 F5", "G2 X15 Y10 I2.5 J0 F0.5",
    "M109 T1.5 S200", "M104 T1.5 S200", "M140 S-100", "SET_HEATER_TEMPERATURE HEATER=heater_bed", "SET_HEATER_TEMPERATURE HEATER=extruder",
    # arcs without or with half a centre
    "G2 X5 I0 J0", "G2 X5 I1", "G2 X5 J1", "G2 X5 K1", "G2 X5 I", "G2 X5 I1 J", "G2 X5 J K1", "G2 X5 K", "G2 X5 I{a}", "G2 X5 R", "G2 X5 R{a}",
    "G3 X5 Y I1", "G2 X5 J1 F", "G2 X5 J1 F{a}",
    # NAME KEY=VALUE of Klipper
    "set_gcode_offset x=1", "n5 set_gcode_offset x=1", "SET_GCODE_OFFSET X=' 1'", "SET_GCODE_OFFSET X='1'", 'SET_GCODE_OFFSET X="1" Y=2', "SET_GCODE_OFFSET X='1", "SET_GCODE_OFFSET X=\\1",
    "SET_GCODE_OFFSET X=1\\", 'SET_GCODE_OFFSET X="\\"1"', 'SET_GCODE_OFFSET X="\\1"', "SET_GCODE_OFFSET X=1;Y=2", "SET_GCODE_OFFSET X=1#Y=2",
    "SET_GCODE_OFFSET X", "SET_GCODE_OFFSET X = 1", "SET_GCODE_OFFSET X=' 1' MOVE=' 1'", "SET_GCODE_OFFSET X=1 X=2", "SET_GCODE_OFFSET X==1",
    "SET_GCODE_OFFSET ''", "SET_GCODE_OFFSET X=", "SET_GCODE_OFFSET X=1 MOVE=0", "SET_GCODE_OFFSET X=1 MOVE=+1", "SET_GCODE_OFFSET X=1 MOVE=",
    "SET_GCODE_OFFSET X=1 X_ADJUST=2", "N5 SET_GCODE_OFFSET X=1 *", "SET_GCODE_OFFSET\tX=1", "SET_GCODE_OFFSETX=1", "XSET_GCODE_OFFSET X=1",
    "ACTIVATE_EXTRUDER EXTRUDER=extruder0", "ACTIVATE_EXTRUDER EXTRUDER=extruder01", "ACTIVATE_EXTRUDER EXTRUDER=extruder1a",
    "ACTIVATE_EXTRUDER EXTRUDER=EXTRUDER1", "ACTIVATE_EXTRUDER EXTRUDER=' extruder1'", "SET_HEATER_TEMPERATURE HEATER=extruder TARGET=a",
    # the 95 characters of Marlin
    "G1 X5 " + " " * 87 + "Y67", "G1 X5 " + " " * 88 + "Y6", "G1 X5 " + " " * 89 + "Y6", "N1 G1 X5 " + " " * 87 + "Y67",
    # control flow
    "IF {a}", "iffy", "if", "echo G1 X5", "set x = 1", "abort", "skip", "break",
]
ODD_STARTS = ("nothing stated", "stated", "all relative", "plane", "F is a time", "tool 1", "no tool", "lost")
# Blocks, and what several lines do to the tool whose number nobody knows. After STATED and T1.
ODD_PROGRAMS = {
    "a block": ["if {a}", "  G1 X20 E1", "  G91", "G1 X30 E1"],
    "a block ends": ["if {a}", "  G91", "M83", "  G1 X20 E1"],
    "a block within": ["if {a}", "  if {b}", "    G1 X20", "  M106 S255", "G1 X30 E1"],
    "tabs": ["if {a}", "\tG91", "  \tM83", "G1 X30"],
    "tabs and spaces": ["  if {a}", "\tG1 X20", "  G1 X30", " \t G1 X31"],
    "a tab goes to the next stop": ["    if {a}", " \tG91", "G1 X30"],
    "every mode in a block": ["if {a}", "  G18", "  G93", "  G20", "  G91", "  M82", "  G1 F5", "G1 X30 E1"],
    "a comment does not end a block": ["if {a}", "; no", "  G91", "", "  M83"],
    "a block that stops": ["if {a}", "  M0", "G1 X20 E1"],
    "a block that aborts": ["if {a}", "  abort", "  G1 X20", "G1 X20 E1"],
    "a block in which nothing changes": ["if {a}", "  G90", "  M104 T1 S0", "  M104 T1 S0", "G1 X20 E1"],
    "heaters in a block": ["if {a}", "  M104 T2 S50", "  M104 T1 S60", "  M221 S50", "  M82", "G1 X20 E1", "T2", "G1 X30 E2"],
    "a tool in a block": ["if {a}", "  T2", "M104 S50", "M221 S50", "G1 X20 E1", "T1", "G1 X30 E2"],
    "a loop": ["while true", "  G91", "  G1 X20", "G1 X30"],
    "else": ["if {a}", "  G91", "else", "  M83", "G1 X30 E1"],
    "a block after the end": ["M0", "if {a}", "  G91", "G90"],
    "a line behind if": ["if {a} G91", "G1 X5"],
    "moves that lose": ["G1 H1 X5 G1 X6 G1 H2 Y7 G1 X8 E1", "G1 X9"],
    "moves that lose for two reasons": ["G1 H2 X5 G1 R1 X6 G1 X7", "G90", "G1 R1 X5 G1 H2 X6 G1 X7"],
    "move in a block that loses": ["if {a}", "  G53 G1 X5", "G1 X20 E1"],
    "the active tool": ["M98 Pa", "M104 S50", "G1 X20 E1", "M104 T1 S70", "G1 X30 E2", "T1", "G1 X40 E3"],
    "the active tool, then every tool": ["M98 Pa", "M104 S50", "M221 S50", "G1 X20 E1", "START_PRINT", "G1 X30 E2"],
    "a tool by an expression": ["T{a}", "M221 S50", "M104 S50", "G1 X20 E1", "T{a}", "G1 X30 E1", "M104 T{b} S60", "G1 X40 E1"],
    "an expression may name another tool": ["M104 T{a} S200", "G1 X20 E1"],
    "an expression after the active tool": ["M98 Pa", "M104 S50", "M221 S50", "M104 T{a} S200", "M221 T{a} S70", "G1 X20 E1", "M104 S60", "G1 X30 E1"],
    "as many tools as there can be": [*(f"M104 T{n} S{n}" for n in range(99)), "M104 T5 S50", "T5", "G1 X20 E1", "M104 T99 S200", "G1 X30 E1", "M104 T5 S50"],
    "too many tools in a block": [*(f"M104 T{n} S200" for n in range(60)), "if {a}", *(f"  M104 T{n} S100" for n in range(50, 110)), "G1 X20 E1"],
    "too many tools in one of two states": [*(f"M104 T{n} S200" for n in range(99)), "if {a}", '  M98 P"a" M104 T200 S1', "G1 X20 E1"],
    "a tool by its number": ["M104 T0 S50", "M104 T2 S60", "T2", "G1 X20 E1", "T0", "G1 X30 E1", "T5", "G1 X40 E1"],
    "inches and offsets": ["G20", "M206 X1", "G92 X1 Y1", "G1 X2 Y2 E1 F10", "G21", "G1 X3 E1"],
    "an offset twice": ["SET_GCODE_OFFSET X=1", "SET_GCODE_OFFSET X=3 X_ADJUST=2", "G28 X", "G1 X5", "G92 X0", "G28", "G1 X5 Y5 Z5"],
    "withdrawn": ["G1 E-5", "G1 E2", "G10", "G1 E5", "G11", "M221 S50", "G1 E-5"],
    "a time": ["G93", "G1 X5 F2", "M120", "M121", "G1 X6 F2", "G94", "G1 X7 F200"],
    "a time, unknown": ["G93", "M121", "G1 X5 F{a}", "G1 X6"],
    "a time, unknown, and a rate": ["G93", "M121", "G1 X6 F2", "G1 X7", "G1 X8 F0"],
    "a plane nobody knows": ["M121", "G2 X5 I1", "G2 X6 K1", "G2 X7 I1 J1", "G2 X8", "G17", "G2 X9 I1"],
    "an arc, relative": ["G91", "G2 X5 I1", "G90", "G2 X6 I1"],
    "an arc where nobody knows the mode": ["START_PRINT", "G2 X5 I1", "G1 X6"],
    "the end": ["M112", "G1 X5", "M104 S0"],
}
AFTER = {"print": TAIL, "G92 E0": ["G92 E0", "G1 X40 E1"], "end": []}


def lines(table, key, harness=False):
    """The `examples` or `forms` of the table; with `harness` without those that the Klipper harness cannot read."""
    rows = table["row"]
    return [line for row in rows for line in row.get(key, []) if not (harness and line in row.get("not_in_harness", ()))]


def neutral(table):
    return [name for name in table["neutral"] if re.match(r"[GM]\d", name)]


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
    for start, (before, after) in PRINTS.items():
        for line in examples + lines(table, "forms", harness):
            yield f"print: {start}: {line}", [*before, line, *after]
    for three in itertools.product(E_LINES, repeat=3):
        yield f"e: {' | '.join(three)}", ["M82", *HEAD, *three, *TAIL]
    for start, before in {"M82": ["M82", *HEAD], "M83": ["M82", *HEAD, "M83"]}.items():
        for move, command, (how, after) in itertools.product(PUSHES, BESIDE, AFTER.items()):
            for text in (f"{move} {command}", f"{command} {move}", f"M106 S5 {move} {command}"):
                yield f"beside: {start}: {text}: {how}", [*before, text, *after]
        for move, (how, after) in itertools.product(PUSHES, AFTER.items()):
            yield f"beside: {start}: G28 X{move}: {how}", [*before, f"G28 X{move}", *after]
    for e_mode, front, mode, (how, between) in itertools.product(("M82", "M83"), FRONT, MODES, BETWEEN.items()):
        yield f"hidden: {e_mode}: {front} {mode}: {how}", [e_mode, *HEAD, f"{front} {mode}", *between, *TAIL]
    for name, program in LIMITS.items():
        yield f"limits: {name}", program
    for name in neutral(table) if not harness else ():
        for text in (name, f"{name} E50"):
            yield f"neutral: {text}", ["M82", *HEAD, text, *TAIL]


# From the start. Before the last line the firmwares differ in one thing that its filament comes from: no new difference.
ODD_DIFFERENCES = {
    "only the flow differs": ["G92 E0", "G93.1", "if {a}", "M18", "  M83", "G21", "M221 S50 T0", "G1 X8 E3 F900"],
    "only the tool differs": ["T1", "T{a}", "M405", "  M83", "G1 E2"],
    "only the distance differs": ["M420 S1", "M93", "G90", "G91", "M601", 'M98 P"wipe.g"', "G21", "G1 X10E2"],
    "only the mode of E differs": ["M83", "G93.1", "G92 E1", "G21", "G1 F600", "T{a}", "if {a}", "G1 E2"],
}


def odd():
    """(name, lines) of the programs of ODD, ODD_PROGRAMS and ODD_DIFFERENCES, and of each command of the table by its name alone."""
    for start, line in itertools.product(ODD_STARTS, ODD):
        yield f"odd: {start}: {line}", [*STARTS[start], line, *PROBE]
    for name, program in ODD_PROGRAMS.items():
        yield f"odd: {name}", [*STATED, "M83", "T1", *program]
    for name, program in ODD_DIFFERENCES.items():
        yield f"odd: {name}", program
    table = load()[0]
    for group in (*table["row"], *table["left_out"]):
        for command in group["commands"]:
            if command.isupper():  # the others are the names of rows for lines without a name
                yield f"odd: by its name: {command}", [*STATED, command, *PROBE]


def count(harness=False):
    """How many programs of each kind the table implies, and how many there are."""
    table = load()[0]
    n, forms = (len(lines(table, key, harness)) for key in ("examples", "forms"))
    implied = {"alone": len(STARTS) * (n + forms), "apart": n * n, "joined": n * n, "three": len(SETTERS) ** 3,
               "line": len(ON_ONE_LINE) ** 3, "kept": len(SETTERS) ** 2, "print": len(PRINTS) * (n + forms),
               "e": len(E_LINES) ** 3, "beside": 2 * len(PUSHES) * len(AFTER) * (3 * len(BESIDE) + 1),
               "hidden": 2 * len(FRONT) * len(MODES) * len(BETWEEN), "limits": len(LIMITS)}
    if not harness:
        implied["neutral"] = 2 * len(neutral(table))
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
