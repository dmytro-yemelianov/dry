# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""tools/engine_model_diff.py without the engine: a made-up one that says what the machine model says."""
import re
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import engine_model_diff as tool  # noqa: E402
import import_model_diff as imports  # noqa: E402
import rewrite_model_diff as rewrites  # noqa: E402
from interpreter import known  # noqa: E402

START = ["G21", "G90", "M83", "T0", "M104 S200", "M106 S51", "G1 X10 Y10 Z0.3 E1 F1200"]


def said(program, machine):
    """What an engine says of a program that takes the firmware as this machine does."""
    def claim(value):
        return value if known(value) else None

    out = {"segments": [], "lines": [], "reported": []}
    for number, text in enumerate(program, 1):
        for move, fan in zip(machine.line(text).moves, machine.fans):
            out["lines"].append(number)
            out["segments"].append({
                "start": [*map(claim, move.start)], "end": [*map(claim, move.end)], "kind": move.kind, "filament": claim(move.filament),
                "speed": claim(move.feedrate) or 0, "tool": claim(move.tool), "temperature": claim(move.temperature), "fan": claim(fan)})
    return out


def found(program, engine, firmware="marlin"):
    return imports.compare(program, engine, imports.Import(firmware))


class Import(unittest.TestCase):
    def test_an_engine_that_says_what_the_model_says_is_right(self):
        for firmware in tool.FIRMWARES:
            claims = found(START, said(START, imports.Import(firmware)), firmware)
            self.assertEqual({how for _, _, how, _, _ in claims}, {"right"})

    def test_a_value_the_engine_does_not_know_is_no_error(self):
        engine = said(START, imports.Import("marlin"))
        engine["segments"][0]["temperature"] = None
        self.assertEqual([c[:3] for c in found(START, engine) if c[2] != "right"], [(7, "temperature", "unknown")])

    def test_a_reported_line_excuses_its_own_move_only(self):
        program = [*START, "G1 X20 E1"]
        engine = said(program, imports.Import("marlin"))
        for segment in engine["segments"]:
            segment["tool"] = 3
        engine["reported"] = [7]
        self.assertEqual([c[:3] for c in found(program, engine) if c[2] != "right"], [(7, "tool", "reported"), (8, "tool", "wrong")])

    def test_a_value_the_model_does_not_know_is_wrong_and_belongs_to_its_finding(self):
        program = [*START, "M600", "G1 X20 E1"]
        engine = said(program, imports.Import("marlin", [imports.KNOWN["F57"]["marlin"]], program))
        self.assertTrue(imports.wrong(found(program, engine)))
        self.assertEqual(imports.findings(program, engine, "marlin"), ("F57",))
        engine["segments"][-1]["filament"] = 1.01
        self.assertIsNone(imports.findings(program, engine, "marlin"))

    def test_a_reading_of_one_firmware_explains_nothing_on_another(self):
        program = ["G21", "G90", "M82", "G20", "G1 X1 F100"]
        engine = said(program, imports.Import("marlin", [imports.KNOWN["F83"]["marlin"]], program))
        self.assertEqual(imports.findings(program, engine, "marlin"), ("F83",))
        engine["segments"][-1]["end"][0] = 25.0
        self.assertIsNone(imports.findings(program, engine, "rrf"))

    def test_every_wrong_answer_is_noticed(self):
        self.assertEqual([*imports.missed_controls(said(imports.BASE, imports.Import("marlin")))], [])


class Rewrite(unittest.TestCase):
    def test_every_wrong_rewrite_is_noticed(self):
        self.assertEqual([*rewrites.missed_controls()], [])

    def test_the_source_itself_is_no_difference(self):
        marked = rewrites.marked([*rewrites.HEAD, "M400"])
        for firmware in tool.FIRMWARES:
            for mode in rewrites.MODES:
                for compare in rewrites.ASPECTS.values():
                    self.assertIsNone(compare(rewrites.run(marked, firmware), rewrites.run(marked, firmware), mode))

    def test_moves_on_one_line_may_become_one(self):
        source = ["M83", "G1 X10 Y0 Z0 F600", "G1 X20 E1", "G1 X30 E1"]
        runs = [rewrites.run(lines, "klipper") for lines in (rewrites.marked(source), ["M83 ;@0", "G1 X10 Y0 Z0 F600", "G1 X30 E2"])]
        self.assertIsNone(rewrites.other_difference(*runs, "safe"))


class Findings(unittest.TestCase):
    def test_only_open_findings_explain(self):
        log = (ROOT / "docs/findings.md").read_text(encoding="utf-8")
        state = {row.split("|")[1].strip(): row.rsplit("|", 2)[1].strip() for row in re.findall(r"^\| F\d+ .*\|$", log, re.M)}
        for finding in {*imports.KNOWN, *rewrites.KNOWN}:
            self.assertTrue(state.get(finding, "").startswith("open"), f"{finding}: {state.get(finding)}")

    def test_a_new_and_a_stale_one_are_faults(self):
        listed = {f"{part}: {finding} {firmware}": 1 for part, module in (("import", imports), ("rewrite filament", rewrites))
                  for finding, on in module.KNOWN.items() for firmware in on}
        self.assertEqual([*tool.unexplained_or_stale(listed)], [])
        del listed["import: F32 rrf"]
        listed["import: NEW rrf"] = 2
        self.assertEqual(len([*tool.unexplained_or_stale(listed)]), 2)


class Cells(unittest.TestCase):
    def states(self, name, *programs, engine=imports.Import):
        """{(firmware, field): state} of a row in import."""
        def answer(program, _):
            return {"imports": [None, *(said(program, engine(firmware)) for firmware in tool.FIRMWARES)]}
        tool.engine = answer
        return {(firmware, field): state for part, _, _, firmware, field, state in
                tool.judge_cells(("row", name, [(False, program) for program in programs])) if part == "import"}

    def test_a_cell_counts_only_if_its_loss_is_noticed(self):
        relative = ["G91", "G90", "G1 X5 Y5 Z5 F600", "G1 X6"]
        self.assertEqual(self.states("G90", relative)["rrf", "distance"], "agrees")
        self.assertEqual(self.states("G90", relative[1:])["rrf", "distance"], "not checked")

    def test_a_field_that_no_engine_claims_is_not_checked(self):
        self.assertEqual(self.states("M140", [*START, "M140 S60", "G1 X20 E1"])["marlin", "bed"], "not checked")

    def test_a_cell_the_engine_takes_otherwise_violates(self):
        program = [*START, "M106 S1", "G1 X20 E1"]
        states = self.states("M106", program, engine=lambda f: imports.Import(f, [imports.KNOWN["F58"][f]], program))
        self.assertEqual(states["marlin", "fan"], "violates")
        self.assertEqual(self.states("M106", program)["marlin", "fan"], "agrees")


if __name__ == "__main__":
    unittest.main()
