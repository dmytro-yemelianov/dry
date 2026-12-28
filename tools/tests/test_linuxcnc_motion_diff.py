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

    def test_a_tool_length_offset_changes_what_a_coordinate_means(self):
        offset = "USE_TOOL_LENGTH_OFFSET(0.0000 0.0000 -9.0000, 0.0000 0.0000 0.0000, 0.0000 0.0000 0.0000)"
        before = [MM, rapid(0, 0, 5), offset, rapid(0, 0, 5), F100, feed(10, 0, 5)]
        self.assertIsNotNone(self.check([MM, rapid(0, 0, 5), offset, F100, feed(10, 0, 5)], before=before))

    def test_a_gentle_curve_is_not_its_chord(self):
        curve = [feed(0.2 * i, (0.2 * i) ** 2 / 2000) for i in range(1, 101)]
        self.assertIsNotNone(self.check([MM, rapid(0), F100, curve[-1]], before=[MM, rapid(0), F100, *curve]))

    def test_feed_per_revolution_is_scaled_by_the_unit(self):
        inch = [INCH, "SET_FEED_MODE(0, 1)", rapid(0), "SET_FEED_RATE(0.0100)", feed(1)]
        mm = [MM, "SET_FEED_MODE(0, 1)", rapid(0), "SET_FEED_RATE(0.0100)", feed(25.4)]
        self.assertIsNotNone(self.check(mm, before=inch))
        mm[3] = "SET_FEED_RATE(0.2540)"
        self.assertIsNone(self.check(mm, before=inch))

    def test_a_joined_inverse_time_move_has_another_feed(self):
        # G93 with F2 over 10 mm and 20 mm, as rs274 prints it; joined, it would be 60.
        before = [MM, rapid(0), "SET_FEED_RATE(20.0000)", feed(10), "SET_FEED_RATE(40.0000)", feed(30)]
        self.assertIsNotNone(self.check([MM, rapid(0), "SET_FEED_RATE(60.0000)", feed(30)], before=before))

    def test_rounded_feeds_are_joined_without_drift(self):
        steps = [op for i in range(1, 6) for op in (f"SET_FEED_RATE({100 + i * 0.008:.4f})", feed(10 * i))]
        self.assertIsNone(self.check([MM, rapid(0), F100, feed(20)], before=[MM, rapid(0), *steps[:2], feed(20)]))
        self.assertIsNotNone(self.check([MM, rapid(0), F100, feed(50)], before=[MM, rapid(0), *steps]))

    def test_the_blending_tolerance_is_scaled_by_the_unit(self):
        blend = "SET_MOTION_CONTROL_MODE(CANON_CONTINUOUS, 0.050000)"
        self.assertIsNotNone(self.check([MM, blend, rapid(0)], before=[INCH, blend, rapid(0)]))

    def test_a_tool_length_is_scaled_by_the_unit(self):
        offset = "USE_TOOL_LENGTH_OFFSET(0.0000 0.0000 1.0000, 0.0000 0.0000 0.0000, 0.0000 0.0000 0.0000)"
        before = [INCH, rapid(0, 0, 5), offset, rapid(0, 0, 5)]
        self.assertIsNotNone(self.check([INCH, rapid(0, 0, 5), MM, offset, INCH, rapid(0, 0, 5)], before=before))

    def test_a_shift_along_turned_axes_keeps_the_next_move(self):
        def shift(x):
            return f"SET_G5X_OFFSET(1, {x:.4f}, 0.0000, 0.0000, 0.0000, 0.0000, 0.0000)"
        before = [MM, shift(0), "SET_XY_ROTATION(90.0000)", rapid(0), F100, shift(5), feed(-5), feed(0, 7)]
        self.assertIsNotNone(self.check([op for op in before if op != feed(-5)], before=before))

    def test_operations_it_cannot_compare_are_an_error(self):
        for op in ("STRAIGHT_PROBE(0.0000, 0.0000, 0.5000, 0.0000, 0.0000, 0.0000)",
                   "START_SPEED_FEED_SYNC(0, 0.0500, 0)", "SOMETHING_NEW()", "SET_SPINDLE_MODE(0 100.0000)"):
            with self.subTest(op), self.assertRaises(ValueError):
                MODULE.operations(canon(MM, rapid(0), op))

    def test_numbered_lines_and_the_default_plane(self):
        text = canon(MM, rapid(0), F100, ARC, feed(40), feed(50))
        self.assertIsNone(MODULE.difference(text, text.replace("N.....", "N10   ")))

    def test_empty_or_unreadable_output_is_not_a_pass(self):
        self.assertIsNotNone(self.check([MM], before=[MM]))
        with self.assertRaises(ValueError):
            MODULE.operations("Segmentation fault\n")


if __name__ == "__main__":
    unittest.main()
