# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The comparison of Klipper's state with the interpreter's must notice every difference. Klipper is not needed."""
import copy
import json
import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import klipper_state_diff as tool  # noqa: E402

START = {"absolute_coord": True, "absolute_extrude": True, "last_position": [0, 0, 0, 0], "base_position": [0, 0, 0, 0],
         "homing_position": [0, 0, 0, 0], "speed": 25, "speed_factor": 1 / 60, "extrude_factor": 1, "plane": 0,
         "nozzle": [0, 0], "bed": 0, "fan": 0, "tool": "extruder"}
TRACE = ["DRY_RESET", START, "G1 X10 E1 F600", [[0, 0, 0, 0], [10, 0, 0, 1], 10], {"last_position": [10, 0, 0, 1], "speed": 10},
         "M106 S51", {"fan": 0.2}, "G91", {"absolute_coord": False}, "M9999", "G1 F0", {"error": "Invalid speed"}]


class KlipperStateDiff(unittest.TestCase):
    def found(self, change=lambda trace: None):
        trace = copy.deepcopy(TRACE)
        change(trace)
        program, = tool.programs(map(json.dumps, trace))
        return [tool.compare(program, tool.Printer("klipper", bare), Counter(), Counter()) for bare in (True, False)]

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
