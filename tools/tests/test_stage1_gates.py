# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""Each computed gate of stage 1 must fail on a `dry` that is wrong. A stub stands in for it; Klipper is not needed."""
import contextlib
import io
import math
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import stage1_gates as tool  # noqa: E402

# `dry compile` and `dry simulate` for one made-up toolpath: a travel, a line, an arc about (100, 100) of radius 60 from
# 7.5° to 97.5°, a retraction and a prime in place. STUB_WRONG names what is wrong with it.
STUB = '''
import json, math, os, sys
wrong, argv = os.environ.get("STUB_WRONG", ""), sys.argv[1:]

def at(degrees):
    return [100 + 60 * math.cos(math.radians(degrees)), 100 + 60 * math.sin(math.radians(degrees)), 0.2]

def segment(start, end, filament, length=0.0, kind="line", **more):
    return {"kind": kind, "start": start, "end": end, "filament": filament, "length": length, "travel": filament == 0,
            "centre": None, "clockwise": False, **more}

low, high, line = at(7.5), at(97.5), 10.0
arc = 60 * math.pi / 2
segments = [
    segment([None] * 3, [low[0] - line, low[1], 0.2], 0.0),
    segment([low[0] - line, low[1], 0.2], low, 0.5, line),
    segment(low, high, 4.0, arc, "arc", centre=[100.0, 100.0]),
    segment(high, high, -0.8, kind="retract"),
    segment(high, high, 0.8, kind="unretract"),
]
metrics = {"filament_length": 4.5, "extruding_distance": line + arc}

if argv[0] == "simulate":
    if wrong == "simulate fails":
        sys.exit("error: simulate cannot read it")
    print(json.dumps(metrics))
    sys.exit()

def path(flag):
    return argv[argv.index(flag) + 1]

if wrong == "refuses" and argv[1].endswith("arc.json"):
    print("first line of what it says", file=sys.stderr)
    print("error: the design leaves the build volume", file=sys.stderr)
    sys.exit(1)
profile = json.load(open(path("--profile")))
modes = ["G90", "G21", "M83"]
if wrong == "no M83":
    modes.remove("M83")
if wrong.startswith("mode "):  # that line is another one, and the others stay where they are
    modes[int(wrong.split()[1])] = "; not it"
start, end = profile["start_gcode"], profile["end_gcode"]
if wrong == "start":
    start = start[1:]
if wrong == "end":
    end = end[:-1]
lines = [*start, *modes, "; design motion", "G1 X1", "G1 X2", "; end of design motion", *end]
first = len(start) + len(modes) + 2
if wrong == "end inside the design":
    lines = [*start, *modes, "; design motion", *end]
    first = len(start) + len(modes) + 2
facts = {"design_lines": [first, first + 1], "filament_mm": metrics["filament_length"],
         "printed_length_mm": metrics["extruding_distance"],
         "extents": {"x": [high[0], low[0]], "y": [low[1], 160.0], "z": [0.2, 0.2]}}
if wrong == "filament":
    facts["filament_mm"] += 0.01
if wrong == "length":
    facts["printed_length_mm"] += 0.01
if wrong.startswith("many"):  # a hundred travels more, and of X, Y or Z a bound that is off
    segments += [segment(high, high, 0.0) for _ in range(100)]
if wrong == "many, extent":
    facts["extents"]["x"][1] += 0.00001
if wrong == "nothing prints":
    segments = [segment(low, high, 0.0)]
if wrong == "extents":
    facts["extents"]["y"][1] = max(low[1], high[1])  # of the ends of the arc, not of its curve
if wrong.startswith("extent "):
    axis, bound = wrong.split()[1:]
    facts["extents"][axis][int(bound)] += 0.01
if wrong == "off filament":
    facts["filament_mm"] += 0.00001
if wrong == "off length":
    facts["printed_length_mm"] += 0.00001
if wrong == "many, sums":
    facts["filament_mm"] += 0.00001
    facts["printed_length_mm"] += 0.00001
if wrong == "spline":
    segments.append(segment(high, high, 0.0, kind="spline"))
out = path("-o")
open(out, "w").write("\\n".join(lines) + "\\n")
open(path("--ir"), "w").write(json.dumps({"version": 0, "segments": segments}))
open(path("--facts"), "w").write(json.dumps(facts))
views = {view: ['<polyline class="travel"/>', '<polyline class="print"/>', '<polyline class="print"/>',
                '<polyline class="sequence dashed"/>'] for view in ("above", "side")}
if wrong == "nothing prints":
    views = {view: ['<polyline class="travel"/>'] for view in views}
if wrong.startswith("picture "):
    views[wrong.split()[1]].remove('<polyline class="print"/>')
if wrong.startswith("more "):
    views[wrong.split()[1]].append('<polyline class="print"/>')
if wrong.startswith("no view "):
    del views[wrong.split()[2]]
if wrong != "no picture":
    groups = "".join(f'<g id="{view}">{"".join(parts)}</g>' for view, parts in views.items())
    end_tag = "" if wrong == "broken picture" else "</svg>"
    open(os.path.splitext(out)[0] + ".svg", "w").write(f'<svg xmlns="http://www.w3.org/2000/svg">{groups}{end_tag}')
'''


def arc(start, end, centre, clockwise=False, filament=1.0):
    return {"kind": "arc", "start": list(start), "end": list(end), "centre": list(centre), "clockwise": clockwise,
            "filament": filament}


def on_circle(degrees, radius=60, centre=(100, 100)):
    return (centre[0] + radius * math.cos(math.radians(degrees)),
            centre[1] + radius * math.sin(math.radians(degrees)), 0.2)


class Stage1Gates(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.dry = self.script("dry", STUB)

    def script(self, name, text):
        path = self.folder / name
        path.write_text(f"#!{sys.executable}\n{text}")
        path.chmod(0o755)
        return str(path)

    def run_tool(self, *args, wrong="", dry=None):
        with mock.patch.dict(os.environ, {"STUB_WRONG": wrong}), \
                contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()) as err:
            code = tool.main([dry or self.dry, *args])
        return code, out.getvalue(), err.getvalue()

    def gates(self, wrong="", *args):
        """The exit code and the six lines, by number."""
        code, out, err = self.run_tool(*args, wrong=wrong)
        lines = [line for line in out.splitlines() if line.startswith("gate ")]
        self.assertEqual([line.split(":")[0] for line in lines], [f"gate {n}" for n in range(1, 7)], out + err)
        return code, dict(enumerate((line.split(": ", 1)[1] for line in lines), 1))

    def fails(self, wrong, gate, says):
        code, lines = self.gates(wrong)
        self.assertEqual(code, 1)
        self.assertEqual([n for n, line in lines.items() if line.startswith("fails")], [gate])
        for part in ("conformance/gcode/square.json", *says):
            self.assertIn(part, lines[gate])

    def test_the_six_gates(self):
        self.assertEqual([number for number, _, _ in tool.GATES], [1, 2, 3, 4, 5, 6])
        self.assertEqual([number for number, _, built in tool.GATES if built], [1, 2, 3, 5])

    def test_what_holds(self):
        code, lines = self.gates()
        self.assertEqual(code, 0)
        for n in (1, 3, 5):
            self.assertTrue(lines[n].startswith("holds"), lines[n])
            self.assertIn("4 designs", lines[n])
        self.assertTrue(lines[2].startswith("not run here"), lines[2])
        for n in (4, 6):
            self.assertTrue(lines[n].startswith("not built"), lines[n])

    def test_a_file_without_m83_fails_gate_1(self):
        self.fails("no M83", 1, ["line 7 ", "not the 'M83' of the mode lines"])

    def test_a_file_without_a_line_of_the_start_or_the_end_fails_gate_1(self):
        self.fails("start", 1, ["line 1 ", "not the 'G28' of the start of the profile"])
        self.fails("end", 1, ["line ", "not the 'M104 S0' of the end of the profile"])
        self.fails("end inside the design", 1, ["end"])

    def test_facts_that_differ_from_simulate_fail_gate_3(self):
        self.fails("filament", 3, ["filament_mm", "4.51", "4.5"])
        self.fails("length", 3, ["printed_length_mm"])

    def test_extents_that_differ_from_those_of_the_ir_fail_gate_3(self):
        self.fails("extents", 3, ["extents", "160"])

    def test_an_extent_does_not_add_up_over_the_segments(self):
        self.fails("many, extent", 3, ["extents in x", "allowed 0.000002"])

    def test_a_design_that_prints_nothing_fails_gate_5(self):
        code, lines = self.gates("nothing prints")
        self.assertEqual(code, 1)
        self.assertTrue(lines[5].startswith("fails"), lines[5])
        self.assertIn("nothing prints", lines[5])

    def test_a_picture_without_a_printing_element_fails_gate_5(self):
        for view in ("above", "side"):
            self.fails(f"picture {view}", 5, [view, "1 ", "2 "])

    def test_no_picture_fails_gate_5(self):
        self.fails("no picture", 5, ["no picture"])

    def test_each_mode_line_is_compared(self):
        for n, mode in enumerate(("G90", "G21", "M83")):
            with self.subTest(mode):
                self.fails(f"mode {n}", 1, [f"not the '{mode}' of the mode lines"])

    def test_each_bound_of_each_extent_is_compared(self):
        for axis in "xyz":
            for bound in (0, 1):
                with self.subTest(axis=axis, bound=bound):
                    self.fails(f"extent {axis} {bound}", 3, [f"extents in {axis}"])

    def test_a_sum_may_be_off_by_half_a_millionth_for_each_segment(self):
        self.fails("off filament", 3, ["filament_mm"])  # 5 segments
        self.fails("off length", 3, ["printed_length_mm"])
        code, lines = self.gates("many, sums")  # 105 segments
        self.assertEqual(code, 0, lines)

    def test_a_picture_without_a_view_or_with_an_element_too_many_fails_gate_5(self):
        for view in ("above", "side"):
            with self.subTest(view):
                self.fails(f"no view {view}", 5, [f"no view {view}"])
                self.fails(f"more {view}", 5, [view, "3 print elements"])

    def test_a_check_that_cannot_be_made_is_not_one_that_holds(self):
        for wrong, gate, says in (("broken picture", 5, "ParseError"), ("simulate fails", 3, "simulate cannot read")):
            with self.subTest(wrong):
                self.fails(wrong, gate, [says])

    def test_a_spline_is_refused_and_not_passed_over(self):
        code, lines = self.gates("spline")
        self.assertEqual(code, 1)
        for n in (3, 5):
            self.assertTrue(lines[n].startswith("fails"), lines[n])
            self.assertIn("spline", lines[n])

    def test_no_design_is_a_fault(self):
        (self.folder / "cases.json").write_text("[]")
        with mock.patch.object(tool, "STAGE1", self.folder):
            code, out, err = self.run_tool()
        self.assertEqual((code, out), (2, ""))
        self.assertIn("no design", err)

    def test_a_wrong_call_is_a_fault(self):
        for argv in ([], ["--klipper"], [self.dry, "--other"], [self.dry, "--local", "/source"],
                     [self.dry, "--klipper", "--local"]):
            with self.subTest(argv), contextlib.redirect_stderr(io.StringIO()) as err:
                self.assertEqual(tool.main(argv), 2)
                self.assertIn("tools/stage1_gates.py DRY", err.getvalue())

    def test_a_refused_design_fails_gates_1_3_and_5_without_a_traceback(self):
        code, out, err = self.run_tool(wrong="refuses")
        self.assertEqual(code, 1)
        for n in (1, 3, 5):
            line = next(line for line in out.splitlines() if line.startswith(f"gate {n}:"))
            self.assertIn("fails", line)
            self.assertIn("conformance/stage1/arc.json", line)
            self.assertIn("error: the design leaves the build volume", line)
        self.assertNotIn("first line", out)
        self.assertNotIn("Traceback", out + err)

    def test_a_binary_that_is_not_there_is_a_fault(self):
        code, out, err = self.run_tool(dry=str(self.folder / "none"))
        self.assertEqual((code, out), (2, ""))
        self.assertIn("none", err)

    def test_gate_2_is_the_exit_code_of_klipper(self):
        for exits, state, code in ((0, "holds", 0), (1, "fails", 1), (2, "fails", 1)):
            klipper = self.script("klipper", f"""
import sys
print("DIFFERENT: arc.json: move 2" if {exits} else "same motion: " + " ".join(sys.argv[2:]))
sys.exit({exits})
""")
            with mock.patch.object(tool, "KLIPPER", Path(klipper)):
                got, out, _ = self.run_tool("--klipper", "--local", "/source")
            with self.subTest(exits):
                self.assertEqual(got, code)
                evidence = "DIFFERENT: arc.json: move 2" if exits else "same motion: --local /source"
                self.assertLess(out.index(evidence), out.index("gate 1:"))
                line = next(line for line in out.splitlines() if line.startswith("gate 2:"))
                self.assertTrue(line.split(": ", 1)[1].startswith(state), line)
                if exits == 1:
                    self.assertIn("arc.json: move 2", line)

    def assert_extents(self, segments, x, y):
        found = tool.extents(segments)
        for got, wanted in zip(found, (x, y, (0.2, 0.2)), strict=True):
            for a, b in zip(got, wanted, strict=True):
                self.assertAlmostEqual(a, b, places=9, msg=found)

    def test_the_extents_of_an_arc_are_of_its_curve(self):
        low, high = on_circle(7.5), on_circle(97.5)  # both ends off the axes
        self.assert_extents([arc(low, high, (100, 100))], (high[0], low[0]), (low[1], 160))
        self.assert_extents([arc(high, low, (100, 100), clockwise=True)], (high[0], low[0]), (low[1], 160))
        # The other way round it passes the other three.
        self.assert_extents([arc(low, high, (100, 100), clockwise=True)], (40, 160), (40, high[1]))
        self.assert_extents([arc(low, low, (100, 100))], (40, 160), (40, 160))  # a whole circle

    def test_the_extents_are_of_what_prints(self):
        def line(start, end, filament):
            return {"kind": "line", "start": list(start), "end": list(end), "filament": filament}

        segments = [line([None] * 3, (900, 900, 0.2), 0), line((900, 900, 0.2), (1, 2, 0.2), 0),
                    line((1, 2, 0.2), (3, 4, 0.2), 1), line((3, 4, 0.2), (3, 4, 0.2), 1),
                    line((3, 4, 0.2), (500, 500, 0.2), -1)]
        self.assert_extents(segments, (1, 3), (2, 4))
        self.assertEqual(len(tool.printing(segments)), 1)


if __name__ == "__main__":
    unittest.main()
