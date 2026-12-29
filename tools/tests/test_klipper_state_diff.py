# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The comparison of Klipper's state with the interpreter's must notice every difference. Klipper is not needed."""
import contextlib
import copy
import io
import json
import sys
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import klipper_state_diff as tool  # noqa: E402

START = {"absolute_coord": True, "absolute_extrude": True, "last_position": [0, 0, 0, 0], "base_position": [0, 0, 0, 0],
         "homing_position": [0, 0, 0, 0], "speed": 25, "speed_factor": 1 / 60, "extrude_factor": 1, "plane": 0,
         "nozzle": [0, 0], "bed": 0, "fan": 0, "tool": "extruder"}
TRACE = ["DRY_RESET", START, "G1 X10 E1 F600", [[0, 0, 0, 0], [10, 0, 0, 1], 10], {"last_position": [10, 0, 0, 1], "speed": 10},
         "M106 S51", {"fan": 0.2}, "G91", {"absolute_coord": False}, "M9999", "G1 F0", {"error": "Invalid speed"}]
LINES = ["G1 X10 E1 F600", "M106 S51", "G91", "M9999", "G1 F0", "never read"]


class KlipperStateDiff(unittest.TestCase):
    def found(self, change=lambda trace: None):
        trace = copy.deepcopy(TRACE)
        change(trace)
        program, = tool.programs(map(json.dumps, trace))
        return [tool.compare(program, tool.Printer("klipper", bare), Counter(), Counter(), LINES) for bare in (True, False)]

    def test_the_same(self):
        self.assertEqual(self.found(), [None, None])

    def test_a_difference(self):
        for change in (
            lambda t: t[1].update(bed=60),
            lambda t: t[3][1].__setitem__(0, 11),
            lambda t: t[3].__setitem__(2, 11),
            lambda t: t[3][1].__setitem__(3, 1.1),
            lambda t: t.pop(3),
            lambda t: t[4].update(speed=11),
            lambda t: t[6].update(fan=0.3),
            lambda t: t.pop(8),
            lambda t: t.insert(7, [[10, 0, 0, 1], [10, 1, 0, 1], 10]),
            lambda t: t.pop(),
            lambda t: t.insert(7, {"error": "stopped"}),
        ):
            self.assertIsNotNone(self.found(change)[0])

    def test_a_small_difference(self):
        for by, same in ((1e-8, True), (5e-5, False)):
            for change in (lambda t: t[4].update(last_position=[10 + by, 0, 0, 1]), lambda t: t[6].update(fan=0.2 + by),
                           lambda t: t[3][1].__setitem__(0, 10 + by)):
                self.assertEqual(self.found(change)[0] is None, same)

    def test_klipper_read_other_lines(self):
        for change in (
            lambda t: t.__delitem__(slice(9, None)),  # cut off after G91
            lambda t: t.__delitem__(slice(5, 9)),  # M106 and G91 are missing
            lambda t: t.insert(9, "G4"),
            lambda t: t.__setitem__(5, "M106 S052"),
        ):
            self.assertIsNotNone(self.found(change)[1])

    def test_what_bare_may_not_know(self):
        printer = tool.Printer("klipper", bare=True)
        def explained(field, reason, *above):
            return tool.explained(field, reason, above, printer)
        self.assertTrue(explained("x", "homing", "G28"))
        self.assertTrue(explained("ox", "homing", "G1 X5", "g28 x0", "G1 Y5"))
        self.assertFalse(explained("y", "homing", "G28 X"))
        self.assertFalse(explained("x", "homing", "G1 X5"))
        self.assertFalse(explained("x", "homing", "M117 G28"))
        self.assertFalse(explained("fan", "homing", "G28"))
        self.assertTrue(explained("retracted", "the length is configured in the firmware", "G10"))
        self.assertFalse(explained("e", "the length is configured in the firmware", "G10"))
        self.assertFalse(explained("x", "never stated", "G28"))
        # Each reason stands in the table, or in the interpreter.
        text = tool.TABLE.read_text(encoding="utf-8") + tool.TABLE.with_name("interpreter.py").read_text(encoding="utf-8")
        for reason in tool.ALLOWED:
            self.assertIn(reason, text)

    def test_the_model_forgets_too_much(self):
        """`bare` says so at once, the normal reading by the share that it knows."""
        class Forgetful(tool.Printer):
            def line(self, text):
                self.forget("fan", "homing")
                return super().line(text)
        program, = tool.programs(map(json.dumps, TRACE))
        self.assertIsNotNone(tool.compare(program, Forgetful("klipper", True), Counter(), Counter(), LINES))
        fields = {*tool.model_state(tool.Printer("klipper"))}
        for reading in ("bare", "normal"):
            self.assertEqual({*tool.KNOWN[reading]}, fields)
            exact = Counter({field: least * 10 for field, least in tool.KNOWN[reading].items()})
            self.assertEqual(tool.too_little(reading, exact, 1000), [])
            for field in fields:
                self.assertTrue(tool.too_little(reading, exact - Counter({field: 10}), 1000), field)

    def run_main(self, trace=TRACE, known=0, controls=None, program=LINES):
        """The exit code and the output of `main`, with this trace in the place of Klipper."""
        def klipper(folder, files, local):
            for file in files:
                file.with_name(file.name + ".trace").write_text("\n".join(map(json.dumps, trace)) + "\n", encoding="utf-8")
            return 0

        def written(folder):
            (folder / "a.gcode").write_text("", encoding="utf-8")
            return {"a": [("a program", program)]}

        out = io.StringIO()
        least = {reading: {"fan": known} for reading in ("bare", "normal")}
        with (mock.patch.multiple(tool, run_klipper=klipper, write_programs=written, KNOWN=least, CONTROLS=controls or {}),
              contextlib.redirect_stdout(out), contextlib.redirect_stderr(out)):
            return tool.main([]), out.getvalue()

    def test_main_tells_every_fault(self):
        self.assertEqual(self.run_main()[0], 0)
        other = copy.deepcopy(TRACE)
        other[6]["fan"] = 0.3
        never = {"no difference here": ("# What each G-code", "# What every G-code")}
        self.assertEqual(self.run_main(controls={"a fan": tool.CONTROLS["a fan speed on the wrong scale"]})[0], 0)
        for code, text, faults in (
            (1, "fan is 0.3 in Klipper", {"trace": other}),
            (1, "Klipper read 3 lines of 6", {"trace": TRACE[:9]}),
            (1, "Klipper read other lines", {"program": ["G28", *LINES]}),
            (1, "DIFFERENT, normal: fan is known after", {"known": 90}),
            (1, "NOT NOTICED: no difference here", {"controls": never}),
            (2, "Klipper read 2 programs of 1", {"trace": TRACE + TRACE}),
        ):
            with self.subTest(text):
                found, said = self.run_main(**faults)
                self.assertEqual(found, code, said)
                self.assertIn(text, said)

    def test_what_the_careful_reading_does_not_know_may_differ(self):
        def macro(trace):  # M9999 does something after all
            trace.insert(10, {"fan": 0.9})
        bare, careful = self.found(macro)
        self.assertIsNotNone(bare)
        self.assertIsNone(careful)

    def test_every_program_is_read(self):
        self.assertEqual(len(list(tool.programs(map(json.dumps, TRACE + TRACE)))), 2)

    def test_each_wrong_table_changes_one_place(self):
        text = tool.TABLE.read_text(encoding="utf-8")
        for what, (old, new) in tool.CONTROLS.items():
            self.assertEqual(text.count(old), 1, what)
            self.assertNotEqual(old, new)


if __name__ == "__main__":
    unittest.main()
