# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The comparison of Klipper's moves must notice every change of motion. Klipper is not needed."""
import importlib.util
import json
import unittest
from pathlib import Path

PATH = Path(__file__).resolve().parents[1] / "klipper_motion_diff.py"
spec = importlib.util.spec_from_file_location("klipper_motion_diff", PATH)
tool = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tool)

HOME, HEAT = "G28", "M104 S200"
SOURCE = [HOME, ((0, 0, 0, 0), (0, 0, 0.2, 0), 50), HEAT, ((0, 0, 0.2, 0), (10, 0, 0.2, 1), 20),
          ((10, 0, 0.2, 1), (20, 0, 0.2, 2), 20), ((20, 0, 0.2, 2), (20, 0, 0.2, 1.2), 30),
          ((20, 0, 0.2, 1.2), (20, 10, 0.2, 1.2), 100), "M104 S0"]


def path(points, speed=20):
    """Moves from the origin through the points."""
    return [(a, b, speed) for a, b in zip([(0, 0, 0, 0), *points], points)]


class KlipperMotionDiff(unittest.TestCase):
    def same(self, before, after):
        self.assertIsNone(tool.difference(before, after))

    def noticed(self, before, after):
        self.assertIsNotNone(tool.difference(before, after))

    def test_joining_or_splitting_one_line_is_the_same_motion(self):
        joined = SOURCE[:3] + [((0, 0, 0.2, 0), (20, 0, 0.2, 2), 20)] + SOURCE[5:]
        self.same(SOURCE, SOURCE)
        self.same(SOURCE, joined)
        self.same(joined, SOURCE)

    def test_every_change_of_a_move_is_noticed(self):
        for index in (1, 3, 5, 6):
            start, end, speed = SOURCE[index]
            for axis in range(4):
                moved = [v + 0.01 * (n == axis) for n, v in enumerate(end)]
                self.noticed(SOURCE, SOURCE[:index] + [(start, moved, speed)] + SOURCE[index + 1:])
            self.noticed(SOURCE, SOURCE[:index] + [(start, end, speed + 1)] + SOURCE[index + 1:])

    def test_a_joined_line_with_two_beads_or_speeds_is_noticed(self):
        joined = path([(20, 0, 0, 2)])
        self.noticed(path([(10, 0, 0, 0.5), (20, 0, 0, 2)]), joined)
        self.noticed(path([(10, 0, 0, 1)], 30) + path([(10, 0, 0, 1), (20, 0, 0, 2)])[1:], joined)

    def test_a_command_lost_moved_or_added_is_noticed(self):
        for index in (0, 2, 7):
            self.noticed(SOURCE, SOURCE[:index] + SOURCE[index + 1:])
        self.noticed(SOURCE, [SOURCE[0], SOURCE[2], SOURCE[1], *SOURCE[3:]])
        self.noticed(SOURCE, SOURCE + ["M106 S0"])

    def test_a_lost_or_extra_move_is_noticed(self):
        for index in (1, 3, 4, 5, 6):
            self.noticed(SOURCE, SOURCE[:index] + SOURCE[index + 1:])
        self.noticed(SOURCE, SOURCE + [((20, 10, 0.2, 1.2), (0, 0, 5, 1.2), 100)])

    def test_a_small_error_in_every_move_is_noticed(self):
        for error in ((0.0019, 0, 0, 0), (0, 0, 0.0019, 0), (0, 0, 0, 0.0004)):
            before = [(i, i % 2, 0, i) for i in range(1, 100)]
            after = [tuple(v + i * d for v, d in zip(p, error)) for i, p in enumerate(before)]
            self.noticed(path(before), path(after))

    def test_an_arc_flattened_to_a_line_is_noticed(self):
        arc = [(i / 10, 0.5 - 0.5 * ((i - 500) / 500) ** 2, 0, i / 250) for i in range(1, 1001)]
        self.noticed(path(arc), path([arc[-1]]))

    def test_going_back_on_a_joined_line_is_noticed(self):
        self.noticed(path([(10, 0, 0, 0), (5, 0, 0, 0), (20, 0, 0, 0)]), path([(20, 0, 0, 0)]))

    def commands(self, *lines):
        return tool.events("\n".join(lines), "\n".join(map(json.dumps, lines)))

    def test_a_command_under_other_modes_is_noticed(self):
        lift = ("G380 S2 Z30",)
        self.assertNotEqual(self.commands("G90", "G91", *lift), self.commands("G90", *lift))
        self.assertNotEqual(self.commands("G1 F300", *lift), self.commands("G1 F600", *lift))
        self.assertNotEqual(self.commands("G92 Z5", *lift), self.commands(*lift))
        self.assertNotEqual(self.commands("G90", "M83", *lift), self.commands("M83", "G90", *lift))
        self.assertEqual(self.commands("G90", "M83", *lift), self.commands("G21", "g90 ; abs", "N4 M83", *lift))

    def test_filament_under_another_mode_is_noticed(self):
        move = ("G1 E5 F200", "M82")
        self.assertNotEqual(self.commands("G90", "M83", *move), self.commands("M83", "G90", *move))

    def test_a_place_stated_again_after_a_tool_change_is_kept(self):
        for command, needed in (("T1", True), ("M620 S0", True), ("M204 S500", False)):
            again, lost = self.commands(command, "G1 X54", "G1 Y2"), self.commands(command, "G1 Y2")
            self.assertEqual(again != lost, needed, command)

    def test_the_modes_at_the_end_are_compared(self):
        self.assertNotEqual(self.commands("G28", "G91"), self.commands("G28"))

    def test_a_long_push_of_filament_on_a_short_line_is_not_averaged(self):
        self.noticed(path([(0.005, 0, 0, 0.69), (0.01, 0, 0, 1)]), path([(0.01, 0, 0, 1)]))

    def test_nothing_is_not_the_same(self):
        self.noticed([], [])
        self.noticed(["G28"], ["G28"])

    def test_a_file_not_read_to_its_end_is_an_error(self):
        source = "G28\nG1 X1 F600 ; go\n\nM104 S0\n"
        trace = ['"G28"', '"G1 X1 F600 ; go"', "[[0, 0, 0, 0], [1, 0, 0, 0], 10]", '"M104 S0"']
        after = {**tool.AT_START, "feed": 600.0}
        self.assertEqual(tool.events(source, "\n".join(trace)),
                         [f"G28 {tool.AT_START}", ([0, 0, 0, 0], [1, 0, 0, 0], 10), f"M104 S0 {after}",
                          f"the end {after}"])
        with self.assertRaises(ValueError):
            tool.events(source, "\n".join(trace[:-1]))


if __name__ == "__main__":
    unittest.main()
