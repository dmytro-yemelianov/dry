# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""The tables of the engine's machine state (conformance/machine-model/rust_table.py) and its comparison with the model
(tools/state_model_diff.py), without the engine."""
import copy
import sys
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "conformance/machine-model"), str(ROOT / "tools")]
import rust_table  # noqa: E402
import state_model_diff as tool  # noqa: E402
from cases import cases, odd  # noqa: E402
from interpreter import Unknown, load  # noqa: E402

# No T: on Klipper that may be a macro, after which nothing is known. So the tool of RepRapFirmware is unknown, and its flow.
STATED = ["G21", "G90", "M82", "G92 E0", "G1 X10 Y10 Z0.3 F1200"]


def runs(program):
    return [tool.machine_for(firmware).run(program) for firmware in tool.FIRMWARES]


def unnamed(*lines):
    """The Left of the last line if nobody named the firmware."""
    before, out = (None,) * 3, None
    for steps in zip(*runs([*STATED, *lines])):
        out = tool.together([step.line for step in steps], before)
        before = tuple(step.line.stopped for step in steps)
    return out


class Tables(unittest.TestCase):
    def test_the_engine_has_the_tables_that_effects_toml_says(self):
        self.assertEqual(rust_table.FILE.read_text(encoding="utf-8"), rust_table.rust(),
                         "run conformance/machine-model/rust_table.py --write")

    def test_what_is_not_understood_is_an_error(self):
        table, _ = load()
        for change in (lambda t: t["row"][4]["klipper"]["do"].append("jump"),
                       lambda t: t["row"][4]["klipper"]["do"].append("when F ~ 0: stop"),
                       lambda t: t["row"][4]["klipper"]["do"].append("feedrate = F * speeed"),
                       lambda t: t["row"][4]["klipper"]["do"].append("feedrate = twice(F)"),
                       lambda t: t["row"][4]["klipper"]["do"].append("tool = T * 2"),
                       lambda t: t["row"][4]["klipper"]["do"].append("forget xx: why"),
                       lambda t: t["rule"][0]["klipper"].update({"is": "from #"}),
                       lambda t: t["rule"].pop(),
                       lambda t: t["field"].pop()):
            other = copy.deepcopy(table)
            change(other)
            rows = {name: row for row in other["row"] for name in row["commands"]}
            with mock.patch.object(rust_table, "load", lambda: (other, rows)), self.assertRaises((ValueError, KeyError)):
                rust_table.rust()

    def test_a_misspelt_key_is_an_error(self):
        table, _ = load()
        for key, change in (("mayy", lambda t: t["row"][4]["klipper"].update(mayy=t["row"][4]["klipper"].pop("may", []))),
                            ("whol", lambda t: t["row"][4]["klipper"].update(whol=["P"])),
                            ("form", lambda t: t["row"][4].update(form=[])),
                            ("jobb", lambda t: t["field"][0]["rrf"].update(jobb="x")),
                            ("iss", lambda t: t["rule"][0]["rrf"].update(iss="x")),
                            ("whatt", lambda t: next(iter(t["neutral"].values())).update(whatt="x")),
                            ("rows", lambda t: t["left_out"][0].update(rows="macro")),
                            ("extra", lambda t: t.update(extra=[]))):
            other = copy.deepcopy(table)
            change(other)
            rows = {name: row for row in other["row"] for name in row["commands"]}
            with mock.patch.object(rust_table, "load", lambda: (other, rows)), self.assertRaisesRegex(ValueError, f"no such key: {key}"):
                rust_table.rust()

    def test_every_change_of_a_cell_changes_the_tables(self):
        table, _ = load()
        now = rust_table.rust()
        for n, row in enumerate(table["row"]):
            for firmware in tool.FIRMWARES:
                for key in ("do", "may", "whole"):
                    if row[firmware] != "unknown" and row[firmware].get(key):
                        other = copy.deepcopy(table)
                        other["row"][n][firmware][key].pop()
                        rows = {name: r for r in other["row"] for name in r["commands"]}
                        rows |= {name: rows[g["row"]] for g in other["left_out"] if "row" in g for name in g["commands"]}
                        with mock.patch.object(rust_table, "load", lambda: (other, rows)):
                            self.assertNotEqual(rust_table.rust(), now, (row["commands"], firmware, key))


class Unnamed(unittest.TestCase):
    """What the three firmwares give together, worked out by hand."""

    def test_a_value_that_all_have_is_known(self):
        left = unnamed("G1 X20 E1")
        self.assertEqual((left.state["x"], left.state["e"], left.stopped), (20, 1, None))
        (kind, start, end, _, feedrate, _, temperature), = left.moves
        self.assertEqual((kind, start, end, feedrate, temperature.reason), ("line", (10, 10, 0.3), (20, 10, 0.3), 1200, "never stated"))
        self.assertFalse(unnamed("G1 X20").reported)

    def test_the_filament_differs_as_long_as_only_some_know_the_active_tool(self):
        self.assertTrue(unnamed("G1 X20 E1").reported)  # from here on nobody knows what is withdrawn
        left = unnamed("G1 X20 E1", "G1 X30 E2")
        self.assertEqual((left.state["tool"], left.moves[0][3], left.reported), (tool.DIFFER, tool.DIFFER, False))

    def test_a_rate_that_only_some_firmwares_scale_is_reported(self):
        left = unnamed("M220 S50", "G1 E-1")
        self.assertEqual((left.moves[0][4], left.reported), (tool.DIFFER, True))

    def test_a_value_that_differs_is_unknown_and_the_line_reported_that_parts_them(self):
        self.assertTrue(unnamed("M83", "G1 E5").reported)
        left = unnamed("M83", "G1 E5", "M82")
        self.assertEqual((left.state["e"], left.reported), (tool.DIFFER, False))
        self.assertEqual(unnamed("M83", "G1 E5", "M82", "G1 E6").state["e"], 6)

    def test_a_move_that_not_all_make_has_no_known_value(self):
        left = unnamed("G92 E0 G1 X20 E1")
        self.assertEqual(left.moves, [("line", (tool.DIFFER,) * 3, (tool.DIFFER,) * 3, *[tool.DIFFER] * 4)])
        self.assertTrue(left.reported)

    def test_where_nobody_knows_a_value_the_reason_of_the_first_stands(self):
        left = unnamed("M9999")
        self.assertEqual(left.state["x"], Unknown("a macro of this name may exist in printer.cfg"))
        self.assertEqual(left.state["units"], tool.DIFFER)

    def test_the_end_of_the_print_on_one_firmware_is_reported_once(self):
        left = unnamed("G20")
        self.assertEqual((left.stopped, left.reported), (tool.DIFFER, True))
        self.assertFalse(unnamed("G20", "M400").reported)
        left = unnamed("G20", "G1 X20", "G1 X30")  # X differs from the first of them on
        self.assertEqual((left.moves[0][2], left.reported), ((tool.DIFFER,) * 3, False))

    def test_the_active_tool_may_have_a_known_temperature_though_its_number_is_not(self):
        left = unnamed("M104 S50")
        self.assertEqual((left.state["tool"], left.state["nozzle"]["active"], left.state["nozzle"][0]), (tool.DIFFER, 50, tool.DIFFER))


class Tools(unittest.TestCase):
    def test_an_expression_may_name_another_tool_than_the_active_one(self):
        for program in (["M104 T{a} S200", "G1 X20 E1"], ["M104 S50", "M104 T{a} S200", "G1 X20 E1"], ["T{a}", "M104 T{a} S200", "G1 X20 E1"]):
            line = tool.machine_for("rrf").run([*STATED, *program])[-1].line
            self.assertIsInstance(line.moves[0].temperature, Unknown, program)
        line = tool.machine_for("rrf").run([*STATED, "M104 S50", "G1 X20 E1"])[-1].line
        self.assertEqual(line.moves[0].temperature, 50)  # of the active one, whichever it is

    def test_a_file_cannot_name_more_tools_than_there_can_be(self):
        ran = tool.machine_for("rrf").run([f"M104 T{n} S200" for n in range(100)])
        self.assertEqual(len(ran[98].line.after["nozzle"]), 100)  # and `*`
        self.assertEqual(ran[99].line.after["nozzle"], {"*": Unknown("the file names more tools than a printer can have")})


class Comparison(unittest.TestCase):
    def test_every_wrong_answer_is_noticed(self):
        missed, tried = tool.missed_controls()
        self.assertEqual(missed, [])
        self.assertGreater(tried, 1000)

    def test_a_difference_is_counted_on_every_line_and_firmware_that_has_it(self):
        program = [*STATED, "G1 X20", "G1 X20"]
        left, lines, before = [], [[], [], [], []], (None,) * 3
        for steps in zip(*runs(program)):
            of = [step.line for step in steps]
            for n, want in enumerate([*(tool.Left(o.after, [tuple(m) for m in o.moves], o.stopped, o.refused, False) for o in of),
                                      tool.together(of, before)]):
                lines[n].append(len(left))
                left.append(want)
            before = tuple(o.stopped for o in of)
        self.assertEqual(tool.judge(program, lines, left), (Counter(), []))
        for at in lines[1][-2:]:
            left[at] = left[at]._replace(state={**left[at].state, "x": 21})
        for steps in runs(program):
            for step in steps:
                step.notes.clear()
        counts, texts = tool.judge(program, lines, left)
        self.assertEqual(counts, Counter({("marlin", "x"): 2}))
        self.assertEqual(texts[0], ("marlin", "line 6: x is 21, the model has 20.0"))
        figures = tool.figures(counts, [("one", program)])
        self.assertEqual((figures["differences"], figures["by field"]),
                         ({"klipper": 0, "marlin": 2, "rrf": 0, "unnamed": 0}, {"marlin: x": 2}))
        with self.assertRaises(ValueError):
            tool.judge(program, [one[1:] for one in lines], left)

    def test_the_odd_programs_are_apart_from_the_others(self):
        names = [name for name, _ in odd()]
        self.assertEqual(len(names), len({*names}))
        self.assertFalse({*names} & {name for name, _ in cases()})


if __name__ == "__main__":
    unittest.main()
