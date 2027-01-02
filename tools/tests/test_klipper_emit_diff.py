# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The comparison of Klipper's moves with those of the IR must notice every difference. Klipper is not needed."""
import contextlib
import io
import json
import math
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import klipper_emit_diff as tool  # noqa: E402

FILE = """G28
M83
; design motion
G1 F1200 X10 Y10 Z0.2 E0
G1 X30 E0.8
G1 Y30 E0.9
G1 F1800 E-0.5
; end
M84""".split("\n")
DESIGN = (4, 7)
WANTED = [((10, 10, 0.2), 0, 20), ((30, 10, 0.2), 0.8, 20), ((30, 30, 0.2), 0.9, 20), ((30, 30, 0.2), -0.5, 30)]

# The same with a temperature and a fan, and what Klipper needs to be told for them.
WARM = """G28
M109 S220
M83
; design motion
M109 S215
M106 S0
G1 F1200 X10 Y10 Z0.2 E0
G1 X30 E0.8
M104 S205.5
M106 S128
G1 Y30 E0.9
G1 F1800 E-0.5
; end
M104 S0
M84""".split("\n")
WARM_DESIGN = (5, 12)


def warm():
    moves = [tool.Move(move) for move in WANTED]
    for move, state in zip(moves, ((215, 0), (215, 0), (205.5, 0.5), (205.5, 0.5))):
        move.nozzle, move.fan = state
    return moves


def trace(lines):
    """What Klipper would write down for the few commands of FILE and WARM."""
    out, at, speed, relative, state = [], [3.7, 4.3, 1.9, 0.0], 25.0, False, {"nozzle": [0.0, 0.0], "fan": 0.0}
    for line in lines:
        out.append(json.dumps(line))  # with its state Klipper writes an empty line down too
        if not out[1:]:
            out.append(json.dumps(state))
        before = dict(state)
        if line.startswith(("M104", "M109")):
            state["nozzle"] = [float(line.split("S")[1]), 0.0]
        if line.startswith("M106"):
            state["fan"] = float(line.split("S")[1]) / 255
        relative = relative or line == "M83"
        if line.startswith("G1"):
            words = {word[0]: float(word[1:]) for word in line.split()[1:]}
            speed = words.get("F", speed * 60) / 60
            end = [words.get(axis, value) for axis, value in zip("XYZ", at)]
            end.append(at[3] + words.get("E", 0) if relative else words.get("E", at[3]))
            out.append(json.dumps([at, end, speed]))
            at = end
        changed = {name: value for name, value in state.items() if value != before[name]}
        out += [json.dumps(changed)] if changed else []
    return "\n".join(out) + "\n"


def segment(kind="line", end=(None, None, None), filament=0.0, speed=1200.0, **more):
    return {"kind": kind, "start": [None] * 3, "end": list(end), "filament": filament, "speed": speed, "centre": None,
            "clockwise": False, **more}


def arc(n=50, clockwise=False, radius=10, rise=0.0):
    """The moves of a quarter of a circle round 0, 0 from X10 to Y10, or the other way round to there, as n chords."""
    sweep = -1.5 * math.pi if clockwise else 0.5 * math.pi
    return [((radius * math.cos(sweep * i / n), radius * math.sin(sweep * i / n), 0.2 + rise * i / n), 1 / n, 20)
            for i in range(1, n + 1)]


class KlipperEmitDiff(unittest.TestCase):
    def noticed(self, wanted, klipper):
        self.assertIsInstance(tool.difference(wanted, klipper), str)

    def test_the_moves_of_an_ir(self):
        ir = {"segments": [segment(end=(1, 2, 0.2), speed=6000), segment(end=(11, None, None), filament=0.5),
                           segment("retract", filament=-0.8, speed=1800)]}
        self.assertEqual(tool.ir_moves(ir), [((1, 2, 0.2), 0, 100), ((11, 2, 0.2), 0.5, 20), ((11, 2, 0.2), -0.8, 30)])

    def test_what_is_no_move_is_left_out(self):
        ir = {"segments": [segment(end=(1, 2, 0.2)), segment(end=(1, 2, 0.2)), segment("dwell"),
                           segment("manual_gcode"), segment(end=(1, 2, 0.20000001))]}
        self.assertEqual(len(tool.ir_moves(ir)), 1)

    def test_an_ir_that_cannot_be_compared_is_a_fault(self):
        for segments in ([segment(end=(1, None, 0.2))], [segment("spline", (1, 2, 0.2))],
                         [segment("arc", (0, 10, 0.2), 1, centre=[0, 0])]):
            with self.assertRaises(ValueError):
                tool.ir_moves({"segments": segments})

    def test_the_moves_of_the_lines_of_the_design(self):
        lines = ["G28", "", "G1 X1 Y1 Z1 F600", *FILE[1:-1], "G1 X0", "M84"]
        found = tool.design_moves("\n".join(lines) + "\n", trace(lines), (6, 9))
        self.assertEqual([end for end, *_ in found], [end for end, *_ in WANTED])
        self.assertIsNone(tool.difference(WANTED, found))

    def test_a_file_that_klipper_did_not_read_to_its_end_is_a_fault(self):
        with self.assertRaises(ValueError):
            tool.design_moves("\n".join(FILE), trace(FILE[:-1]), DESIGN)

    def test_the_same_moves(self):
        self.assertIsNone(tool.difference(WANTED, WANTED))

    def test_every_control_is_noticed(self):
        self.assertEqual(len(tool.CONTROLS), 7)
        for name, control in tool.CONTROLS:
            with self.subTest(name):
                lines = control(FILE, DESIGN)
                self.assertEqual(len(lines), len(FILE))  # or the lines of the design would be others
                self.assertIsInstance(tool.judge(WANTED, "\n".join(lines), trace(lines), DESIGN)[0], str)

    def judged(self, lines, design=WARM_DESIGN):
        return tool.judge(warm(), "\n".join(lines), trace(lines), design)[0]

    def test_the_temperature_and_the_fan_of_an_ir(self):
        ir = {"segments": [segment(end=(1, 2, 0.2)), segment(end=(5, 2, 0.2), temperature=215.0, fan=0.5)]}
        self.assertEqual([(move.nozzle, move.fan) for move in tool.ir_moves(ir)], [(None, None), (215.0, 0.5)])

    def test_every_control_of_the_temperature_and_the_fan_is_noticed(self):
        self.assertIsNone(self.judged(WARM))
        self.assertEqual(len(tool.CONTROLS) + len(tool.CHANNEL_CONTROLS), 9)
        for (name, control), says in zip(tool.CHANNEL_CONTROLS, ("the nozzle is 220, not 215", "the fan is 0, not 0.5")):
            with self.subTest(name):
                lines = control(WARM, WARM_DESIGN)
                self.assertEqual(len(lines), len(WARM))
                self.assertIn(says, self.judged(lines))

    def test_every_change_of_a_command_is_noticed(self):
        commands = [n for n, line in enumerate(WARM) if n in range(4, 12) and line.startswith("M10")]
        self.assertEqual(len(commands), 4)
        for n in commands:
            move = next(at for at in range(n, len(WARM)) if WARM[at].startswith("G1"))
            one_off = WARM[n].replace(" S", " S1")
            earlier = WARM[:n - 1] + [WARM[n], WARM[n - 1]] + WARM[n + 1:]
            for lines in ([*WARM[:n], "", *WARM[n + 1:]], [*WARM[:n], one_off, *WARM[n + 1:]],
                          [*WARM[:n], *WARM[n + 1:move + 1], WARM[n], *WARM[move + 1:]]):
                self.assertIsNotNone(self.judged(lines), lines)
            if WARM[n - 1].startswith("G1"):
                self.assertIsNotNone(self.judged(earlier))

    def test_a_target_that_is_not_waited_for_is_noticed(self):
        for old, new, needs in (("M109 S215", "M104 S215", "M109"), ("M104 S205.5", "M109 S205.5", "M104")):
            self.assertIn(f"needs {needs}", self.judged([new if line == old else line for line in WARM]))

    def test_a_command_that_klipper_refuses_is_a_difference(self):
        text = "\n".join(WARM)
        entries = trace(WARM).splitlines()
        at = entries.index('"M109 S215"') + 1
        read = "\n".join([*entries[:at], json.dumps({"error": "out of range"})])
        found, count = tool.judge(warm(), text, read, WARM_DESIGN)
        self.assertIn("line 5, 'M109 S215': out of range", found)

    def test_half_a_part_of_the_fan_is_rounded_up(self):
        move, part = tool.Move(WANTED[0]), tool.Move(WANTED[0])
        for fan, of_255 in ((0.5, 128), (126.5 / 255, 127), (1.0, 255)):
            move.fan, part.fan = fan, of_255 / 255
            self.assertIsNone(tool.held(move, part))
            part.fan = (of_255 - 1) / 255
            self.assertIsNotNone(tool.held(move, part))

    def test_a_move_outside_of_the_design_is_noticed(self):
        self.assertEqual(tool.judge(WANTED, "\n".join(FILE), trace(FILE), DESIGN), (None, 4))
        for line, number, design in ((2, 3, (5, 8)), (7, 8, DESIGN), (9, 10, DESIGN)):
            lines = [*FILE[:line], "G1 X50 Y50 E5 F3000", *FILE[line:]]
            lines = ["", *lines]  # an empty line has a number too
            found, _ = tool.judge(WANTED, "\n".join(lines), trace(lines), (design[0] + 1, design[1] + 1))
            self.assertIn(f"line {number + 1} ", found)

    def test_filament_pushed_behind_the_design_is_noticed(self):
        lines = [*FILE[:DESIGN[1]], "G1 E5 F1800", *FILE[DESIGN[1]:]]
        found, _ = tool.judge(WANTED, "\n".join(lines), trace(lines), DESIGN)
        self.assertIn(f"line {DESIGN[1] + 1} ", found)

    def test_a_move_straight_before_the_design_is_noticed(self):
        lines = [*FILE[:DESIGN[0] - 1], "G1 X50 Y50 E5 F3000", *FILE[DESIGN[0] - 1:]]
        found, _ = tool.judge(WANTED, "\n".join(lines), trace(lines), (DESIGN[0] + 1, DESIGN[1] + 1))
        self.assertIn(f"line {DESIGN[0]} ", found)

    def test_a_folder_that_is_no_klipper_is_a_fault(self):
        with contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(tool.main(["dry", "--local", "/nonexistent"]), 2)
        self.assertEqual(said.getvalue().count("\n"), 1)
        self.assertIn("/nonexistent is no Klipper source tree", said.getvalue())

    def test_a_folder_that_is_there_and_is_no_klipper_is_a_fault(self):
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stderr(io.StringIO()) as said:
            self.assertEqual(tool.main(["dry", "--local", folder]), 2)
        self.assertIn(f"{folder} is no Klipper source tree", said.getvalue())

    def test_every_change_of_a_move_is_noticed(self):
        for n, (end, filament, speed) in enumerate(WANTED):
            for axis in range(3):
                moved = tuple(v + 0.003 * (i == axis) for i, v in enumerate(end))
                self.noticed(WANTED, [*WANTED[:n], (moved, filament, speed), *WANTED[n + 1:]])
            self.noticed(WANTED, [*WANTED[:n], (end, filament + 0.0006, speed), *WANTED[n + 1:]])
            self.noticed(WANTED, [*WANTED[:n], (end, filament, speed + 0.02), *WANTED[n + 1:]])
            self.noticed(WANTED, WANTED[:n] + WANTED[n + 1:])
        self.noticed(WANTED, [*WANTED, WANTED[-1]])
        self.noticed([], [])

    def test_a_small_error_of_filament_in_every_move_is_noticed(self):
        wanted = [((i, 0, 0.2), 0.1, 20) for i in range(20)]
        self.noticed(wanted, [(end, filament + 0.0004, speed) for end, filament, speed in wanted])

    def test_a_line_is_one_move(self):
        self.noticed(WANTED, [WANTED[0], ((20, 15, 0.2), 0.4, 20), ((30, 10, 0.2), 0.4, 20), *WANTED[2:]])

    def arc(self, clockwise=False, rise=0.0):
        start = segment(end=(10, 0, 0.2))
        return tool.ir_moves({"segments": [start, segment("arc", (0, 10, 0.2 + rise), 1, centre=[0, 0],
                                                          clockwise=clockwise), segment(end=(0, 20, 0.2 + rise))]})

    def test_an_arc_is_its_chords(self):
        for clockwise, rise, n in ((False, 0.0, 50), (True, 0.0, 200), (False, 1.0, 50)):
            wanted = self.arc(clockwise, rise)
            self.assertEqual(len(wanted), 3)
            self.assertIsNone(tool.difference(wanted, [wanted[0], *arc(n, clockwise, rise=rise), wanted[2]]))

    def test_a_whole_circle_is_its_chords(self):
        start = segment(end=(10, 0, 0.2))
        wanted = tool.ir_moves({"segments": [start, segment("arc", (10, 0, 0.2), 1, centre=[0, 0])]})
        circle = [((10 * math.cos(math.tau * i / 200), 10 * math.sin(math.tau * i / 200), 0.2), 1 / 200, 20)
                  for i in range(1, 201)]
        self.assertIsNone(tool.difference(wanted, [wanted[0], *circle]))
        self.noticed(wanted, wanted[:1])

    def test_an_arc_that_turns_the_other_way_to_the_same_end_is_noticed(self):
        wanted, chords = self.arc(), arc()
        long_way = arc(200, clockwise=True)  # `G2` for `G3`: round the same centre
        mirrored = [((10 - y, 10 - x, z), filament, speed) for (x, y, z), filament, speed in reversed(chords[:-1])]
        mirrored = [*((place, 0.02, 20) for place, *_ in mirrored[::-1]), chords[-1]]  # round 10, 10
        for other in (long_way, mirrored):
            self.assertLess(math.dist(other[-1][0], wanted[1][0]), 1e-9)
            self.assertAlmostEqual(sum(filament for _, filament, _ in other), 1)
            self.noticed(wanted, [wanted[0], *other, wanted[2]])

    def test_an_arc_round_a_slightly_wrong_centre_is_noticed(self):
        # Start, end, filament and speed are right, so only the distance of the chords from the centre shows it.
        wanted = tool.ir_moves({"segments": [segment(end=(110, 100, 0.2)),
                                             segment("arc", (100, 110, 0.2), 1, centre=[100, 100])]})
        for off in (-0.1, 0.1):
            x = y = 100 + off
            radius, first, last = math.dist((110, 100), (x, y)), math.atan2(100 - y, 110 - x), math.atan2(110 - y, 100 - x)
            angles = [first + (last - first) * i / 200 for i in range(1, 201)]
            chords = [((x + radius * math.cos(a), y + radius * math.sin(a), 0.2), 1 / 200, 20) for a in angles]
            self.assertLess(math.dist(chords[-1][0], wanted[1][0]), 1e-9)
            self.noticed(wanted, [wanted[0], *chords])

    def test_a_radius_off_by_twice_the_tolerance_is_noticed(self):
        wanted, chords = self.arc(), arc(200)
        for off in (-0.004, 0.004):  # the tolerance is 0.002 mm
            bent = [((x * (1 + off / 10), y * (1 + off / 10), z), filament, speed)
                    for (x, y, z), filament, speed in chords[:-1]]  # the end stays where it is
            self.noticed(wanted, [wanted[0], *bent, chords[-1], wanted[2]])

    def test_another_way_to_the_end_of_an_arc_is_noticed(self):
        wanted, chords = self.arc(), arc()
        uneven = [(end, filament * (1.5 if i < 25 else 0.5), speed) for i, (end, filament, speed) in enumerate(chords)]
        slow = [*chords[:20], (*chords[20][:2], 19), *chords[21:]]
        bump = [*chords[:20], ((*chords[20][0][:2], 0.21), *chords[20][1:]), *chords[21:]]
        for other in (arc(1), arc(5), chords[:-1], uneven, slow, bump,
                      [(end, filament * 1.01, speed) for end, filament, speed in chords],
                      arc(radius=10.01)):  # which ends elsewhere too
            self.noticed(wanted, [wanted[0], *other, wanted[2]])

    def test_what_compile_says_is_not_part_of_the_output(self):
        with tempfile.TemporaryDirectory() as folder:
            dry, said = Path(folder, "dry"), Path(folder, "said")
            dry.write_text(f"""#!{sys.executable}
import sys
def path(flag):
    return sys.argv[sys.argv.index(flag) + 1]
open(path("--ir"), "w").write('{{"segments": []}}')
open(path("--facts"), "w").write('{{"design_lines": [1, 2]}}')
print("printed length: 1.000 mm")
""")
            dry.chmod(0o755)
            # The process writes to file descriptor 1 itself, past `sys.stdout`.
            sys.stdout.flush()
            kept = os.dup(1)
            with open(said, "w") as file:
                os.dup2(file.fileno(), 1)
                try:
                    made = tool.compiled(str(dry), "design.json", Path(folder, "case.gcode"))
                finally:
                    os.dup2(kept, 1)
                    os.close(kept)
            self.assertEqual(made, ([], [1, 2]))
            self.assertEqual(said.read_text(), "")


if __name__ == "__main__":
    unittest.main()
