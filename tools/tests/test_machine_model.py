# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The effects table, its interpreter and its generator (conformance/machine-model).

Klipper itself judges the interpreter in tools/klipper_state_diff.py. For Marlin and RepRapFirmware there is no
program to ask, so the expected values here were worked out from their sources."""
import copy
import sys
import tempfile
import unittest
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

MODEL = Path(__file__).resolve().parents[2] / "conformance/machine-model"
sys.path.insert(0, str(MODEL))
import cases  # noqa: E402
import check  # noqa: E402
import command_list  # noqa: E402
import interpreter  # noqa: E402
from interpreter import Printer, known, run  # noqa: E402

FIRMWARES = ("klipper", "marlin", "rrf")


def end(program, firmware, bare=True):
    return run(program.replace(" / ", "\n"), firmware, bare)[-1]


class Interpreter(unittest.TestCase):
    def each(self, program, field, klipper, marlin, rrf, tool=None):
        """The value of a field after the program, for each firmware from power-on."""
        for firmware, expected in zip(FIRMWARES, (klipper, marlin, rrf)):
            with self.subTest(program=program, firmware=firmware):
                value = end(program, firmware).after[field]
                if isinstance(value, dict):
                    value = value.get(tool, value["*"])
                if isinstance(expected, float):
                    self.assertAlmostEqual(value, expected, places=9)
                else:
                    self.assertEqual(value, expected)

    def pushed(self, program, klipper, marlin, rrf):
        """The filament of the last line."""
        for firmware, expected in zip(FIRMWARES, (klipper, marlin, rrf)):
            with self.subTest(program=program, firmware=firmware):
                self.assertAlmostEqual(sum(m.filament for m in end("T0 / " + program, firmware).moves), expected)

    def test_which_letters_count(self):
        self.each("G1 X1 X2", "x", 2, 2, 1)
        self.each("G1 X5 ; X6", "x", 5, 5, 5)
        self.each("g1 x5", "x", 5, 0, 5)
        self.each("G01 X5", "x", 0, 5, 5)
        self.each("G 1 X5", "x", 0, 5, 0)
        self.each("N5 G1 X5", "x", 5, 5, 5)
        self.assertTrue(end("G1 X5 (Y6)", "klipper").stopped)
        self.assertEqual([end("G1 X5 (Y6)", f).after["y"] for f in ("marlin", "rrf")], [6, 6])
        self.assertTrue(end('G1 X5 S"Y6"', "klipper").stopped)
        self.assertEqual(end('G1 X5 S"Y6"', "rrf").after["y"], 0)

    def test_which_command_of_a_line_runs(self):
        self.each("M106 S0 G1 X5", "x", 0, 0, 5)
        self.each("G1 X7 M83", "e_mode", "absolute", "absolute", "relative")
        self.each("M117 G1 X5", "x", 0, 0, 0)
        self.each("G92.1 X5", "x", 0, 5, 0)

    def test_the_checksum(self):
        good = "N3 G1 X5"
        total = 0
        for byte in good.encode():
            total ^= byte
        self.each(f"{good}*{total}", "x", 5, 5, 5)
        self.each(f"{good}*{total ^ 1}", "x", 5, 5, 0)

    def test_a_number_that_is_none(self):
        self.assertTrue(end("G1 X", "klipper").stopped)
        self.assertEqual(end("G1 X Y5", "marlin").after["y"], 5)
        self.assertTrue(end("G1 X", "rrf").stopped)
        self.assertFalse(end("M104 S", "rrf").stopped)
        self.each("G1 X10E2", "x", 10, 10, 1000)

    def test_a_rule_changed_later_counts_for_a_line_read_before(self):
        printer = Printer("rrf", bare=True)
        self.assertEqual(printer.line("G1 X1E1").after["x"], 10)
        printer.rule |= {"e_after_digit": "a word"}
        self.assertEqual(printer.line("G1 X1E1").after["x"], 1)
        self.assertEqual(Printer("rrf", bare=True).line("G1 X1E1").after["x"], 10)

    def test_a_row_added_later_counts_for_a_line_read_before(self):
        printer = Printer("klipper", bare=True)
        printer.line("MY_ROW X=1")
        printer.rows = {**printer.rows, "MY_ROW": {"klipper": {"do": ["x = X"]}}}
        self.assertEqual(printer.line("MY_ROW X=1").after["x"], 1)

    def test_a_feedrate_that_is_a_time(self):
        lines = run("T0\nG1 X1 F600\nG93\nG1 X2 F9\nG94\nG1 X3", "rrf", bare=True)
        self.assertEqual([lines[1].moves[0].feedrate, lines[5].moves[0].feedrate], [600, 600])
        self.assertFalse(known(lines[3].moves[0].feedrate))

    def test_no_command_but_g93_makes_the_feedrate_a_time(self):
        # The second line of each may also end the print, or not.
        for firmware, lines in {"klipper": "M9999 / G2 X9 I2", "marlin": "M862.3 / M675", "rrf": "while x /   G2 X9 R{r}"}.items():
            move, = end(f"{lines} / G21 / G90 / M220 S100 / G1 X5 F1200", firmware, bare=False).moves
            self.assertEqual(move.feedrate, 1200, firmware)

    def test_a_move_to_a_place_that_nobody_knows(self):
        for line in ("G1 X5 R1", "G53 G1 X5", "G1 X5 H2"):
            printed = run(f"G1 X1 Y2 E1\nG92 X3\n{line}\nG1 X7", "rrf", bare=True)
            self.assertFalse(any(map(known, printed[2].moves[0].end)), line)
            self.assertEqual((printed[3].after["x"], printed[3].after["ox"]), (7, -2), line)
            self.assertEqual(printed[3].moves[0].end[0], 5)

    def test_a_long_line(self):
        self.each("G1 " + " " * 100 + "X5", "x", 5, 0, 5)

    def test_modes(self):
        self.each("T0 / G91 / G1 E2 / G1 E3", "e", 5, 5, 3)
        self.each("M83 / G90 / G1 E2 / G1 E3", "e", 5, 3, 0)
        self.each("G91 / M82 / G1 X2 / G1 X3", "x", 5, 5, 5)
        self.each("G18", "plane", "xz", "xy", "xz")
        self.each("G20 / G1 X1", "x", 0, 1, 25.4)

    def test_relative_filament_and_the_coordinate(self):
        # GCodes.cpp:1877 of RepRapFirmware: a relative E leaves the absolute coordinate alone.
        self.pushed("M83 / G1 X1 E5 / M82 / G1 X2 E6", 1, 1, 6)

    def test_g92(self):
        for word, klipper in (("", 0), (" X3", 3)):
            self.each(f"G1 X5 / G92{word}", "x", klipper, 3 if word else 5, 3 if word else 5)
        self.each("G1 X5 / G92 X3", "ox", 2, 2, 2)
        self.each("G92 X3 / G28 X", "ox", 0, 0, 0)

    def test_where_the_machine_goes(self):
        for firmware in FIRMWARES:
            self.assertEqual(end("G1 X5 / G92 X1 / G1 X3", firmware).moves[0].end, (7, 0, 0))

    def test_an_offset_that_homing_keeps(self):
        self.each("SET_GCODE_OFFSET Z=0.2 / G28", "oz", 0.2, 0, 0)
        self.each("M206 X2 / G28", "ox", 0, -2, -2)

    def test_fan(self):
        self.each("M106 S127.5", "fan", 0.5, 127 / 255, 0.5)
        self.each("M106 S1", "fan", 1 / 255, 1 / 255, 1)
        self.each("M106 S300", "fan", 1, 1, 1)
        self.each("M106", "fan", 1, 1, 0)
        self.each("M106 P1 S255", "fan", 1, 0, 0)
        self.each("M106 S51 / M106 A", "fan", 1, 0.2, 0.2)
        self.each("M106 A S51", "fan", 0.2, 0.2, 0.2)

    def test_temperatures(self):
        self.each("T0 / M109 R200", "nozzle", 0, 200, 200, tool=0)
        self.each("T0 / M104 S200 R150", "nozzle", 200, 200, 150, tool=0)
        self.each("M104 T1 S200", "nozzle", 200, 200, 200, tool=1)
        self.each("M104 S200 / M104", "nozzle", 0, 200, 200, tool=0)
        self.each("M140 S60.5", "bed", 60.5, 60, 60.5)

    def test_factors(self):
        self.pushed("M221 S50 / G1 X5 E4", 2, 2, 2)
        self.pushed("M221 S50 / G1 E4", 2, 2, 4)
        self.each("M220 S50 / M220", "speed", 1, 0.5, 0.5)
        for firmware, axis, alone in (("klipper", 300, 300), ("marlin", 300, 300), ("rrf", 300, 600)):
            self.assertEqual(end("T0 / M220 S50 / G1 X5 F600", firmware).moves[0].feedrate, axis)
            self.assertEqual(end("T0 / M220 S50 / G1 E5 F600", firmware).moves[0].feedrate, alone)

    def test_tools(self):
        self.each("T1", "tool", 0, 1, 1)
        self.each("M400", "tool", 0, 0, "none")
        self.pushed("G1 X1 E1 / T-1 / G1 X2 E3", 2, 2, 0)
        self.each("ACTIVATE_EXTRUDER EXTRUDER=extruder1", "tool", 1, 0, "none")

        for firmware, change in zip(FIRMWARES, ("ACTIVATE_EXTRUDER EXTRUDER=extruder1", "T1", "T1")):
            move = end(f"M104 T0 S200 / M104 T1 S190 / {change} / G1 X5 E1", firmware).moves[0]
            self.assertEqual((move.tool, move.temperature), (1, 190))

    def test_what_ends_the_print(self):
        for line, stops in {"G20": "klipper", "M220 S0": "klipper", "G1 F0": "klipper", "M0": "rrf",
                            "M112": "klipper marlin rrf", "G2 X5": "klipper rrf"}.items():
            for firmware in FIRMWARES:
                with self.subTest(line=line, firmware=firmware):
                    printed = run(f"{line}\nG1 X50", firmware, bare=True)
                    self.assertEqual(bool(printed[0].stopped), firmware in stops.split())
                    self.assertEqual(printed[1].before == printed[1].after, firmware in stops.split())

    def test_filament_withdrawn(self):
        self.each("T0 / M83 / G1 X1 E3 / G1 E-0.8 / G1 E0.3", "retracted", 0.5, 0.5, 0.5)
        self.each("T0 / M83 / G1 X1 E3 / G1 E-0.8 / G1 E2", "retracted", 0, 0, 0)

    def test_a_job_starts_with_what_nobody_stated(self):
        for firmware in FIRMWARES:
            state = run("G1 X5", firmware)[0]
            self.assertEqual(state.before["x"].reason, "never stated")
            # The mode may be that of config.g or of an earlier job.
            self.assertFalse(known(state.after["x"]) or known(state.after["feedrate"]))
            state = run("G21\nG90\nG1 X5", firmware)[-1]
            self.assertEqual(state.after["x"], 5)
            self.assertFalse(known(state.after["y"]) or known(state.moves[0].temperature))

    def test_what_a_macro_may_do(self):
        for line, unknown_after in {"M9999": (True, True, True), "START_PRINT": (True, False, False),
                                    "T1": (True, True, True), "G28 X": (True, True, True), "G28 Y": (True, True, True)}.items():
            program = f"G21 / G90 / G1 X5 / {line}"
            for firmware, unknown in zip(FIRMWARES, unknown_after):
                with self.subTest(program=program, firmware=firmware):
                    self.assertEqual(not known(end(program, firmware, bare=False).after["x"]), unknown)
        # The modes are RepRapFirmware's own for each file; a macro of Klipper changes those of the print.
        self.assertFalse(known(end("G91 / M9999", "klipper", bare=False).after["distance"]))
        self.assertEqual(end("G91 / M9999", "rrf", bare=False).after["distance"], "relative")

    def test_a_condition_that_nobody_can_decide(self):
        # An arc ends the print on Klipper if the mode is relative, and after M9999 it may be.
        # An unknown fan number: this fan or another.
        self.assertFalse(known(end("M106 S51 / M106 P{1} S255", "rrf").after["fan"]))
        self.assertEqual(end("M106 S51 / M106 P{1} S51", "rrf").after["fan"], 0.2)
        self.assertEqual(end("G90 / M106 S51 / G2 X9 I2", "klipper", bare=False).after["fan"], 0.2)
        self.assertFalse(known(end("M9999 / M106 S51 / G2 X9 I2", "klipper", bare=False).after["fan"]))

    def test_a_move_that_nobody_can_decide(self):
        # RepRapFirmware ends the print if the radius is 0.
        after = end("G90 / G1 X5 / G2 X9 R{var.r}", "rrf")
        self.assertFalse(known(after.moves[0].end[0]) or known(after.after["x"]) or after.stopped)
        # No cell has a move behind such a condition, but the notation allows it.
        printer = Printer("klipper")
        for line in ("G90", "G1 X5 Y5 Z5", "G1 X7"):
            printer.line(line)
        printer.moves = []
        printer.set("x", 5)
        printer.do(["when bed = 60: move"])
        self.assertFalse(known(printer.moves[0].end[0]))

    def test_a_value_that_is_an_expression(self):
        self.assertFalse(known(end("G1 X{var.x}", "rrf").after["x"]))
        self.assertFalse(known(end("T0 / T{global.t}", "rrf").after["tool"]))
        self.assertFalse(known(end("M104 S{var.t}", "rrf").after["nozzle"][0]))

    def test_lines_that_may_not_run(self):
        for word in ("if x", "elif x", "else", "while x"):
            after = end(f"M106 S51 / {word} /   M107 /   G1 X5 / M140 S60 / G1 Y5 F600", "rrf").after
            self.assertFalse(known(after["fan"]) or known(after["x"]), word)
            self.assertEqual(after["bed"], 60)
        same = end("M106 S51 / if x /   M106 S51 / ; a comment /     M107", "rrf")
        self.assertFalse(known(same.after["fan"]))
        self.assertEqual(run("M106 S51\nif x\n  M106 S51", "rrf")[-1].after["fan"], 0.2)
        self.assertFalse(known(end("if x /   G1 X5", "rrf").moves[0].end[0]))
        self.assertFalse(known(end("if x /  M0 / M400", "rrf").after["fan"]))
        self.assertFalse(end("if x /  M0 / M400", "rrf").stopped)
        # The block of the outer `if` goes on after the inner one, and a tab is up to four spaces.
        for program in ("M106 S51 / if x /   if y /     M400 /   M107", "M106 S51 / if x / \tif y / \t\tM400 / \tM107",
                        "M106 S51 / if x / \tM400 /     M107", "M106 S51 /   if x / \tM107",
                        "M106 S51 / \tif x /       M107"):
            self.assertFalse(known(end(program, "rrf").after["fan"]), program)
        self.assertEqual(end("M106 S51 / \tif x /     M107", "rrf").after["fan"], 0)
        nozzle = end("M104 T0 S200 / M104 T1 S190 / if x /   M104 T0 S100", "rrf").after["nozzle"]
        self.assertFalse(known(nozzle[0]))
        self.assertEqual(nozzle[1], 190)
        # In a loop the first line comes again after the last one.
        self.assertFalse(known(run("M106 S51\nwhile x\n  M400\n  M107", "rrf")[2].after["fan"]))
        # One indented as `if` runs, and Marlin has none of this.
        self.assertEqual(end("  if x /  M106 S51 /  M107", "rrf").after["fan"], end("M106 S51 / if x /   M107", "marlin").after["fan"])

    def test_homing_one_axis_leaves_the_others(self):
        self.each("G90 / G1 X5 Y6 Z7 / G92 Y1 / G28 X", "y", 1, 1, 1)
        self.each("G90 / G1 X5 Y6 Z7 / G92 Y1 / G28 X", "oy", 5, 5, 5)
        self.each("G90 / G1 X5 Y6 Z7 / G28 X Y", "z", 7, 7, 7)
        self.assertEqual([known(end("G90 / G1 X5 / G28 X", f).after["x"]) for f in FIRMWARES], [False] * 3)

    def test_a_tool_that_nobody_knows(self):
        # The target goes to the active tool, whichever it is, and every other tool may have been that one.
        states = run("M104 T0 S180\nM104 T1 S170\nT{x}\nM104 S200\nG1 X5 E1\nT1\nG1 X6 E1", "rrf", bare=True)
        self.assertEqual(states[4].moves[0].temperature, 200)
        self.assertFalse(any(known(v) for k, v in states[4].after["nozzle"].items() if k != "active"))
        self.assertFalse(known(states[6].moves[0].temperature))
        # Another unknown tool is not the active one of before.
        states = run("T{x}\nM104 S200\nT1\nT{y}\nG1 X5 E1", "rrf", bare=True)
        self.assertFalse(known(states[-1].moves[0].temperature))
        states = run("T{x}\nM104 S200\nM104 T1 S170\nG1 X5 E1", "rrf", bare=True)
        self.assertEqual(states[3].after["nozzle"][1], 170)
        self.assertFalse(known(states[3].moves[0].temperature))

    def test_what_klipper_cannot_read(self):
        for line in ("G1 X{foo}", "ACTIVATE_EXTRUDER", "ACTIVATE_EXTRUDER EXTRUDER=foo", "SET_HEATER_TEMPERATURE TARGET=9",
                     "M104 T-1 S200", "M109 T1.5 S200", "SET_GCODE_OFFSET X=1*33", "SET_GCODE_OFFSET X", "SET_GCODE_OFFSET X=1 MOVE=1.5"):
            self.assertTrue(end(line, "klipper").stopped, line)
        for line, x in {"SET_GCODE_OFFSET X=1 # X=2": 1, "SET_GCODE_OFFSET X=1e1": 10, "N5 SET_GCODE_OFFSET X=1*33": 1,
                        'SET_GCODE_OFFSET X="3"': 3, "SET_GCODE_OFFSET X=1 ; X=2": 1}.items():
            self.assertEqual(end(line, "klipper").after["ox"], x, line)
        self.each("N 5 G1 X5", "x", 5, 0, 0)

    def test_a_reason_is_the_first_one(self):
        self.assertEqual(end("G90 / G1 X5 / G28 / M9999", "klipper", False).after["x"].reason, "homing")

    def test_the_known_mode_after_an_unknown_one(self):
        printed = end("G1 X5 / M9999 / G90 / G1 X7", "klipper", bare=False)
        self.assertEqual(printed.after["x"], 7)
        self.assertFalse(known(printed.moves[0].start[0]))


def close(a, b):
    return isinstance(a, (int, float)) and isinstance(b, (int, float)) and abs(a - b) < 1e-9


class Table(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.table, cls.commands, (cls.corpus, cls.unread) = interpreter.load()[0], check.read_commands(), command_list.corpus()

    def errors(self, change=lambda table: None, corpus=()):
        table = copy.deepcopy(self.table)
        change(table)
        return list(check.errors(table, self.commands, self.corpus | set(corpus), self.unread))

    def rule(self, table, name):
        return next(rule for rule in table["rule"] if rule["id"] == name)

    def row(self, table, name):
        return next(row for row in table["row"] if name in row["commands"])

    def test_it_is_well_formed_and_complete(self):
        self.assertEqual(self.errors(), [])

    def test_a_command_of_the_corpus_that_is_nowhere(self):
        self.assertTrue(any("M9997" in e for e in self.errors(corpus=["M9997"])))
        self.assertTrue(any("M107" in e for e in self.errors(lambda t: self.row(t, "M107")["commands"].remove("M107"))))

    def test_every_command_of_a_line_is_found(self):
        for line, names in {
            "G1 X5 ; M9997": "G1", "PRIMELINE X=1": "PRIMELINE", "m9997 S1": "M9997", "M9997S5": "M9997", "M106 S0 M9997": "M106 M9997",
            "N5 G01 X1*33": "G1", "G29.2 S0": "G29.2", "T1": "T", "T{x} M9997": "T M9997", "M117 M9997": "M117",
            'M98 P"M9997.g"': "M98", "START_PRINT T=5": "START_PRINT", "M900 K0.02 M0.174704": "M900", "  G1X5M9997": "G1 M9997",
        }.items():
            unread = []
            self.assertEqual((list(command_list.names(line, unread)), unread), (names.split(), []), line)
        for line in ("%", "X5 Y5", "#1=5", "(M9997)", "$H"):
            unread = []
            self.assertEqual((list(command_list.names(line, unread)), unread), ([], [line]))
        self.assertTrue(list(check.errors(self.table, self.commands, self.corpus, ["%"])))

    def test_names_that_klipper_registers(self):
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, "klippy").mkdir()
            Path(folder, "klippy/a.py").write_text(
                "gcode.register_command('M1', f)\ngcode.register_command(\n    \"A_B\", f)\n"
                "gcode.register_mux_command('C_D', 'X', n, f)\nhandlers = ['M2']\n    register_command(cmd, f)\n"
                "def cmd_M405(self): pass\n", encoding="utf-8")
            self.assertEqual(sorted(command_list.klipper(folder)), ["A_B", "C_D", "M1", "M2"])
        self.assertNotIn("klipper", self.commands["M405"])
        self.assertIn("klipper", self.commands["G1"] & self.commands["M20"] & self.commands["O32"])

    def test_a_misspelt_word_is_an_error(self):
        """Each of these would be read as something that never happens."""
        def cell(name, firmware, key, old, new):
            def change(table):
                statements = self.row(table, name)[firmware][key]
                changed = [s.replace(old, new) for s in statements]
                self.assertNotEqual(statements, changed)
                statements[:] = changed
            return change
        for n, change in enumerate((
            lambda t: self.row(t, "G20")["marlin"].update(mya=self.row(t, "G20")["marlin"].pop("may")),
            lambda t: self.row(t, "G20").update(exmaples=[]),
            lambda t: t.update(rows=[]),
            lambda t: t["neutral"]["G4"].update(note="x"),
            lambda t: t["left_out"][0].update(rwo="left out"),
            lambda t: t["left_out"][0].update(row="unknown command"),
            lambda t: t["field"][0].update(per_tol=True),
            lambda t: t["field"][0]["marlin"].update(jbo="x"),
            cell("G20", "marlin", "may", "units", "unitz"),
            cell("G20", "rrf", "do", "units =", "unitz ="),
            cell("G90", "marlin", "do", "distance", "distanse"),
            cell("G91", "marlin", "do", "relative", "relativ"),
            cell("G91", "marlin", "do", "relative", "feedrate"),
            cell("G92", "marlin", "do", "* units", "* unitz"),
            cell("G92", "marlin", "do", "place x =", "place x to"),
            cell("M206", "marlin", "do", " to ", " = "),
            cell("M106", "rrf", "do", "when P >", "when PP >"),
            cell("M106", "rrf", "do", "when P >", "when P >>"),
            cell("M106", "rrf", "do", "fan = share_or_255(S)", "fan = share_or_255(Q_Q)"),
            cell("G17", "rrf", "do", "= G18", "= G81"),
            cell("G17", "rrf", "do", "= xz", "= zx"),
            cell("SET_HEATER_TEMPERATURE", "klipper", "do", "= extruder1:", "= extruder_1:"),
            cell("T", "rrf", "do", "ignore", "ignroe"),
            cell("T", "rrf", "do", "tool = none", "tool = nobody"),
            cell("G93", "rrf", "do", "= rate", "= speed"),
            cell("control flow", "rrf", "do", "= while", "= whlie"),
            cell("G1", "rrf", "do", "lose x y z:", "lose x y w:"),
            lambda t: self.row(t, "M104")["klipper"].update(whole=["TT"]),
            lambda t: self.rule(t, "repeated")["rrf"].update({"is": "frist"}),
            lambda t: self.rule(t, "relative_e_counts")["rrf"].update({"is": 0}),
            lambda t: self.rule(t, "moves")["rrf"].update({"is": ["G0", "X1"]}),
            lambda t: self.rule(t, "text_commands")["rrf"].update({"is": "M117"}),
            lambda t: t["rule"].remove(self.rule(t, "case")),
            lambda t: t["rule"].append(self.rule(t, "case")),
            lambda t: t["field"][10]["marlin"].update(start="abs"),
            lambda t: t["field"][0]["marlin"].update(start="0"),
            lambda t: t["groups"]["modes"].append("mode"),
            lambda t: t["groups"]["everything"].remove("fan"),
            lambda t: t["name_words"].append("extruder"),
            lambda t: self.row(t, "G1").update(not_in_harness={"G1 X5": "not one of the examples"}),
            lambda t: self.row(t, "M112").update(not_in_harness={"M112": ""}),
        )):
            with self.subTest(n):
                self.assertTrue(self.errors(change))

    def test_a_fault_in_a_cell(self):
        for change in (
            lambda t: self.row(t, "G90")["marlin"].pop("src"),
            lambda t: self.row(t, "G90")["marlin"]["do"].append("distanse = absolute"),
            lambda t: self.row(t, "G90")["marlin"]["do"].append("when Q ~ 1: move"),
            lambda t: self.row(t, "M106")["marlin"]["do"].append("fan = part_of_255(S)"),
            lambda t: self.row(t, "G90").update(marlin="unknown"),
            lambda t: self.row(t, "G90").pop("marlin"),
            lambda t: self.row(t, "G28")["rrf"]["may"].append("x y w: no such field"),
            lambda t: t["neutral"].update(G90=t["neutral"]["G4"]),
            lambda t: t["left_out"][0]["commands"].append("M9997"),
            lambda t: t["neutral"]["G4"].update(rrf="somewhere"),
            lambda t: t["field"][0].update(state="ST-02") or t["field"][1].update(state="ST-02") or t["field"][2].update(state="ST-02"),
        ):
            self.assertTrue(self.errors(change))


class Generator(unittest.TestCase):
    def test_it_makes_every_program_that_the_table_implies(self):
        for harness in (False, True):
            implied, made = cases.count(harness)
            self.assertEqual(implied, dict(made))
        self.assertEqual(list(cases.cases()), list(cases.cases()))
        names = [name for name, _ in cases.cases()]
        self.assertEqual(len(names), len(set(names)))

    def test_the_starting_states_differ_where_it_counts(self):
        for firmware in FIRMWARES:
            after = {}
            for name, before in cases.STARTS.items():
                printer = Printer(firmware, bare=True)
                printer.set("tool", 0)  # README.md: a job has a tool
                for line in before:
                    printer.line(line)
                after[name] = printer.state
            for field in after["stated"]:
                same = all(state[field] == after["stated"][field] for state in after.values())
                never = {"klipper": {"units", "f_mode"}, "marlin": {"units", "f_mode", "plane"}, "rrf": {"units"}}
                self.assertEqual(same, field in never[firmware], f"{firmware}: {field}")
            self.assertEqual(after["tool 1"]["tool"], 1)

    def test_the_probe_shows_what_a_setter_did(self):
        """Without this a program could end with a wrong state that no move shows."""
        shown = {}
        for firmware in FIRMWARES:
            plain = self.probed(firmware, [])
            for line in cases.SETTERS:
                shown.setdefault(line, set()).update([firmware] if self.probed(firmware, [line]) != plain else [])
        self.assertEqual({line for line, firmwares in shown.items() if not firmwares}, {"G90", "M82"})  # PAIR_START has them
        for line in ("M83", "M221 S50", "G92 X5 E2"):  # of E, which only the filament shows
            self.assertEqual(shown[line], set(FIRMWARES), line)
        both = {"x", "ox", "hx", "e", "distance", "e_mode", "flow", "speed", "tool"}
        for firmware, more in zip(FIRMWARES, ({"y", "z", "oy", "oz"}, set(), set())):  # G92 alone
            changed = {f for line in cases.SETTERS for a, b in [self.states(firmware, line)] for f in a if a[f] != b[f]}
            self.assertEqual(changed, both | more, firmware)

    def probed(self, firmware, lines):
        printer = Printer(firmware, bare=True)
        printer.set("tool", 0)
        moves = [printer.line(line).moves for line in [*cases.PAIR_START, *lines, *cases.PROBE]]
        return repr(moves[-len(cases.PROBE):])

    def states(self, firmware, line):
        printer = Printer(firmware, bare=True)
        printer.set("tool", 0)
        for before in cases.PAIR_START:
            printer.line(before)
        result = printer.line(line)
        return result.before, result.after

    def test_every_row_has_an_example_of_its_own(self):
        for row in interpreter.load()[0]["row"]:
            self.assertTrue(row["examples"], row["commands"])


class Watched(Printer):
    """The firmware alone, which writes down the conditions and actions it meets."""
    def __init__(self, firmware, seen):
        super().__init__(firmware, bare=True)
        self.seen = seen
        self.set("tool", 0)  # README.md: a job has a tool

    def obey(self, row):
        self.at = "unknown command" if row[self.firmware] == "unknown" else row["commands"][0]
        return super().obey(row)

    def test(self, condition):
        truth = super().test(condition)
        self.seen.setdefault((self.at, condition), set()).add(truth if known(truth) else "unknown")
        return truth

    def act(self, action):
        self.seen.setdefault((self.at, action), set()).add(True)
        return super().act(action)


def sweep(firmware):
    """Every program of cases.py: where the normal reading contradicts the firmware alone, and what was met."""
    wrong, seen = [], {}
    for name, lines in cases.cases():
        careful, alone = Printer(firmware), Watched(firmware, seen)
        for text in lines:
            b = alone.line(text)
            # `joined` has nothing that `apart` does not have, but for the conditions. After T-1 and an unknown command
            # the normal reading assumes a tool, as README.md says, and the firmware alone has none.
            if name.startswith(("joined", "alone: no tool")):
                continue
            a = careful.line(text)
            if b.stopped or a.stopped:
                if a.stopped and not b.stopped:
                    wrong.append((name, text, "stopped"))
                break
            wrong += [(name, text, f) for f, v in a.after.items() if known(v) and not isinstance(v, dict)
                      and v != b.after[f] and known(b.after[f]) and not close(v, b.after[f])]
    return wrong, seen


class Programs(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with ProcessPoolExecutor(len(FIRMWARES)) as pool:
            cls.found = dict(zip(FIRMWARES, pool.map(sweep, FIRMWARES)))

    def test_what_is_known_is_what_the_firmware_does(self):
        """The careful reading never contradicts the firmware alone."""
        for firmware, (wrong, _) in self.found.items():
            self.assertEqual(wrong[:5], [], firmware)

    def test_every_statement_of_the_table_is_reached(self):
        """And every condition is true in one program and false in another."""
        missing = []
        for row in interpreter.load()[0]["row"]:
            for firmware, (_, seen) in self.found.items():
                for statement in row[firmware]["do"] if row[firmware] != "unknown" else ():
                    condition, action = interpreter.parts_of(statement)
                    met = seen.get((row["commands"][0], condition), set())
                    if condition and not {True, False} <= met:
                        missing.append((firmware, row["commands"][0], condition))
                    if action not in ("ignore", "stop") and (row["commands"][0], action) not in seen:
                        missing.append((firmware, row["commands"][0], action))
        self.assertEqual(missing, [])


if __name__ == "__main__":
    unittest.main()
