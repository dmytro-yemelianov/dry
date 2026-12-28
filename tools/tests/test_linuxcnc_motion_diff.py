# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The canonical-output comparison must notice every change of motion. LinuxCNC is not needed."""
import importlib.util
import unittest
from pathlib import Path

PATH = Path(__file__).resolve().parents[1] / "linuxcnc_motion_diff.py"
SPEC = importlib.util.spec_from_file_location("linuxcnc_motion_diff", PATH)
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)


def canon(*ops):
    return "\n".join(f"{i:5} N..... {op}" for i, op in enumerate(ops, 1)) + "\n"


def feed(x, y=0, z=0):
    return f"STRAIGHT_FEED({x:.4f}, {y:.4f}, {z:.4f}, 0.0000, 0.0000, 0.0000)"


def rapid(x, y=0, z=0):
    return feed(x, y, z).replace("FEED", "TRAVERSE")


MM, INCH = "USE_LENGTH_UNITS(CANON_UNITS_MM)", "USE_LENGTH_UNITS(CANON_UNITS_INCHES)"
F100 = "SET_FEED_RATE(100.0000)"
ARC = "ARC_FEED(30.0000, 0.0000, 25.0000, 0.0000, -1, 0.0000, 0.0000, 0.0000, 0.0000)"
BASE = [MM, "SELECT_PLANE(CANON_PLANE_XY)", rapid(0), F100, feed(10), feed(20), "FLOOD_ON()", feed(20, 5), ARC]


class MotionDiff(unittest.TestCase):
    def check(self, after, before=BASE):
        return MODULE.difference(canon(*before), canon(*after))

    def replaced(self, old, new):
        return [new if op == old else op for op in BASE]

    def test_the_same_program(self):
        self.assertIsNone(self.check(BASE))

    def test_allowed_differences(self):
        without_joint = [op for op in BASE if op != feed(10)]
        self.assertIsNone(self.check(without_joint))
        self.assertIsNone(self.check(BASE, before=without_joint))
        self.assertIsNone(self.check([MM, *BASE[:5], F100, *BASE[5:]]))
        self.assertIsNone(self.check(self.replaced(feed(20, 5), feed(20.0004, 5))))

    def test_units_scale_lengths_and_feeds(self):
        inches = [INCH, rapid(0), "SET_FEED_RATE(10.0000)", feed(1)]
        self.assertIsNone(self.check([MM, rapid(0), "SET_FEED_RATE(254.0000)", feed(25.4)], before=inches))
        self.assertIsNotNone(self.check([MM, *inches[1:]], before=inches))

    def test_changes_of_motion_are_found(self):
        for name, after in {
            "a cut became a rapid": self.replaced(feed(20, 5), rapid(20, 5)),
            "a corner was cut": [op for op in BASE if op != feed(20)],
            "a move is missing": [op for op in BASE if op != feed(20, 5)],
            "another depth": self.replaced(feed(20, 5), feed(20, 5, -1)),
            "another feed": self.replaced(F100, "SET_FEED_RATE(120.0000)"),
            "coolant is missing": [op for op in BASE if op != "FLOOD_ON()"],
            "coolant comes later": [*BASE[:6], feed(20, 5), "FLOOD_ON()", *BASE[8:]],
            "another plane": self.replaced("SELECT_PLANE(CANON_PLANE_XY)", "SELECT_PLANE(CANON_PLANE_XZ)"),
            "the arc turns the other way": self.replaced(ARC, ARC.replace("-1", "1")),
            "the end is missing": BASE[:-1],
            "an overshoot and return": [*BASE[:6], feed(25), feed(20), *BASE[6:]],
        }.items():
            with self.subTest(name):
                self.assertIsNotNone(self.check(after))

    def test_an_offset_changes_what_a_coordinate_means(self):
        offset = "SET_G92_OFFSET(10.0000, 0.0000, 0.0000, 0.0000, 0.0000, 0.0000)"
        before = [MM, rapid(0), F100, feed(10), offset, feed(10)]
        self.assertIsNotNone(self.check(before[:-1], before=before))
        self.assertIsNotNone(self.check([op for op in before if op != offset], before=before))

    def test_moves_are_joined_after_an_arc_and_an_offset(self):
        offset = "SET_G92_OFFSET(10.0000, 0.0000, 0.0000, 0.0000, 0.0000, 0.0000)"
        plane = "SELECT_PLANE(CANON_PLANE_XY)"
        for lead in ([plane, ARC], [plane, ARC, offset]):
            before = [MM, plane, rapid(0), F100, *lead, feed(40), feed(50)]
            self.assertIsNone(self.check([op for op in before if op != feed(40)], before=before))
            self.assertIsNotNone(self.check([op for op in before if op != feed(50)], before=before))
        xz = [MM, "SELECT_PLANE(CANON_PLANE_XZ)", rapid(0), F100,
              "ARC_FEED(0.0000, 40.0000, 0.0000, 35.0000, -1, 0.0000, 0.0000, 0.0000, 0.0000)", feed(45), feed(50)]
        self.assertIsNone(self.check([op for op in xz if op != feed(45)], before=xz))

    def test_inverse_time_moves_are_not_joined(self):
        before = [MM, rapid(0), "SET_FEED_MODE(0, 1)", "SET_FEED_RATE(5.0000)", feed(10), feed(20)]
        self.assertIsNotNone(self.check([op for op in before if op != feed(10)], before=before))

    def test_empty_or_unreadable_output_is_not_a_pass(self):
        self.assertIsNotNone(self.check([MM], before=[MM]))
        with self.assertRaises(ValueError):
            MODULE.operations("Segmentation fault\n")


if __name__ == "__main__":
    unittest.main()
