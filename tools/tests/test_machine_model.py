# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The effects table, its interpreter and its generator (conformance/machine-model).

Klipper itself judges the interpreter in tools/klipper_state_diff.py. For Marlin and RepRapFirmware there is no
program to ask, so the expected values here were worked out from their sources."""
import copy
import sys
import unittest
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
        self.each("M206 X2 / G28", "ox", 0, 2, -2)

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
            self.assertEqual(state.after["x"], 5)
            self.assertFalse(known(state.after["y"]) or known(state.after["feedrate"]))
            self.assertFalse(known(state.moves[0].temperature))

    def test_what_a_macro_may_do(self):
        for program, unknown_after in {"G1 X5 / M9999": (True, True, True), "G1 X5 / START_PRINT": (True, False, False),
                                       "G1 X5 / T1": (True, True, True), "G1 X5 / G28 X": (True, True, True)}.items():
            for firmware, unknown in zip(FIRMWARES, unknown_after):
                with self.subTest(program=program, firmware=firmware):
                    self.assertEqual(not known(end(program, firmware, bare=False).after["x"]), unknown)
        # The modes are RepRapFirmware's own for each file; a macro of Klipper changes those of the print.
        self.assertFalse(known(end("G91 / M9999", "klipper", bare=False).after["distance"]))
        self.assertEqual(end("G91 / M9999", "rrf", bare=False).after["distance"], "relative")

    def test_a_condition_that_nobody_can_decide(self):
        # An arc ends the print on Klipper if the mode is relative, and after M9999 it may be.
        self.assertEqual(end("G90 / M106 S51 / G2 X9 I2", "klipper", bare=False).after["fan"], 0.2)
        self.assertFalse(known(end("M9999 / M106 S51 / G2 X9 I2", "klipper", bare=False).after["fan"]))

    def test_a_reason_is_the_first_one(self):
        self.assertEqual(end("G1 X5 / G28 / M9999", "klipper", False).after["x"].reason, "homing")

    def test_the_known_mode_after_an_unknown_one(self):
        printed = end("G1 X5 / M9999 / G90 / G1 X7", "klipper", bare=False)
        self.assertEqual(printed.after["x"], 7)
        self.assertFalse(known(printed.moves[0].start[0]))

    def test_what_is_known_is_what_the_firmware_does(self):
        """The careful reading never contradicts the firmware alone."""
        for firmware in FIRMWARES:
            for name, lines in cases.cases():
                if name.startswith("joined"):
                    continue  # nothing that `apart` does not have
                careful, alone = Printer(firmware), Printer(firmware, bare=True)
                alone.set("tool", 0)  # README.md: a job has a tool
                for text in lines:
                    a, b = careful.line(text), alone.line(text)
                    if b.stopped or a.stopped:
                        self.assertTrue(b.stopped or not a.stopped, f"{firmware}: {name}")
                        break
                    wrong = {f for f, v in a.after.items() if known(v) and not isinstance(v, dict) and v != b.after[f]
                             and known(b.after[f]) and not close(v, b.after[f])}
                    self.assertFalse(wrong, f"{firmware}: {name}: {text}")


def close(a, b):
    return isinstance(a, (int, float)) and isinstance(b, (int, float)) and abs(a - b) < 1e-9


class Table(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.table, cls.commands, cls.corpus = interpreter.load()[0], check.read_commands(), command_list.corpus_names()

    def errors(self, change=lambda table: None, corpus=()):
        table = copy.deepcopy(self.table)
        change(table)
        return list(check.errors(table, self.commands, self.corpus | set(corpus)))

    def row(self, table, name):
        return next(row for row in table["row"] if name in row["commands"])

    def test_it_is_well_formed_and_complete(self):
        self.assertEqual(self.errors(), [])

    def test_a_command_of_the_corpus_that_is_nowhere(self):
        self.assertTrue(any("M9997" in e for e in self.errors(corpus=["M9997"])))
        self.assertTrue(any("M107" in e for e in self.errors(lambda t: self.row(t, "M107")["commands"].remove("M107"))))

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

    def test_every_row_has_an_example_of_its_own(self):
        for row in interpreter.load()[0]["row"]:
            self.assertTrue(row["examples"], row["commands"])

    def test_every_statement_of_the_table_is_reached(self):
        """And every condition is true in one program and false in another."""
        seen = {}

        class Watched(Printer):
            def obey(self, row):
                self.at = "unknown command" if row[self.firmware] == "unknown" else row["commands"][0]
                return super().obey(row)

            def do(self, statement):
                truth = self.test(statement[5:].split(": ", 1)[0]) if statement.startswith("when ") else True
                seen.setdefault((self.firmware, self.at, statement), set()).add(truth if known(truth) else "unknown")
                return super().do(statement)

        for firmware in FIRMWARES:
            for _, lines in cases.cases():
                printer = Watched(firmware, bare=True)
                for text in lines:
                    printer.line(text)
        missing = [(firmware, row["commands"][0], statement)
                   for row in interpreter.load()[0]["row"] for firmware in FIRMWARES if row[firmware] != "unknown"
                   for statement in row[firmware]["do"]
                   if not ({True, False} if statement.startswith("when ") else {True})
                   <= seen.get((firmware, row["commands"][0], statement), set())]
        self.assertEqual(missing, [])


if __name__ == "__main__":
    unittest.main()
