# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
"""tools/engine_model_diff.py without the engine: a made-up one that says what the machine model says."""
import re
import sys
import unittest
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
import engine_model_diff as tool  # noqa: E402
import import_model_diff as imports  # noqa: E402
import rewrite_model_diff as rewrites  # noqa: E402
import verify_model_diff as reviews  # noqa: E402
from interpreter import known, lift  # noqa: E402
from model_machine import Remembered  # noqa: E402

START = ["G21", "G90", "M83", "T0", "M104 S200", "M106 S51", "G1 X10 Y10 Z0.3 E1 F1200"]


def said(program, machine):
    """What an engine says of a program that takes the firmware as this machine does."""
    def claim(value):
        return value if known(value) else None

    segments, lines, first = [], [], [None] * len(program)
    for number, text in enumerate(program, 1):
        for move, beside in zip(machine.line(text).moves, machine.beside):
            if first[number - 1] is None:
                first[number - 1] = len(segments)
            lines.append(number)
            segments.append({
                "start": [*map(claim, move.start)], "end": [*map(claim, move.end)], "kind": move.kind,
                "filament": claim(move.filament), "volume": claim(lift(lambda f: imports.AREA * max(0, f), move.filament)),
                "length": claim(imports.length(move, beside)), "speed": claim(move.feedrate) or 0, "tool": claim(move.tool),
                "travel": beside.rapid or not beside.extrudes, "at_feed": not beside.rapid and not beside.extrudes,
                "centre": beside.centre and [*beside.centre], "clockwise": bool(beside.clockwise),
                "temperature": claim(move.temperature), "fan": claim(beside.fan), "flow": claim(beside.flow)})
    meta = {"generator": "dry gcode importer", "units": "mm", "invariants": ["imported-from-gcode"]}
    return {"toolpath": {"version": 0, "meta": meta, "segments": segments}, "source_lines": program,
            "segment_source_lines": lines, "source_line_segments": first, "unmodeled_commands": []}


def found(program, engine, firmware="marlin"):
    return [*imports.compare(program, engine, Remembered(imports.Import(firmware)))]


def fields(path, name):
    """The fields of a struct in the source of the engine."""
    body = re.search(rf"^pub struct {name} \{{\n(.*?)^\}}", (ROOT / "crates/core/src" / path).read_text(encoding="utf-8"), re.M | re.S)[1]
    return re.findall(r"^    (?:pub(?:\(\w+\))? )?(\w+):", body, re.M)


class Import(unittest.TestCase):
    def test_every_field_of_an_import_is_compared_or_named(self):
        listed = [*imports.COMPARED, *imports.COMPARED_ELSEWHERE, *imports.NEVER_CLAIMED, *imports.NOT_COMPARED]
        self.assertEqual(sorted(listed), sorted(fields("ir.rs", "Segment")))
        self.assertEqual(sorted(imports.RESULT), sorted(fields("gcode/lift.rs", "ImportedGcode")))
        self.assertEqual(fields("gcode/lift.rs", "UnmodeledGcode"), ["source_line", "command", "raw"])

    def test_going_on_after_the_end_of_the_print_is_wrong(self):
        program = ["G21", "G90", "M82", "G20", "G1 X1 F100"]
        engine = said(program, imports.Import("rrf"))
        self.assertEqual(imports.wrong(found(program, engine, "klipper"))[:3], (4, "the end", "wrong"))
        self.assertEqual(imports.findings(program, engine, "klipper"), ("F83",))

    def test_only_what_import_is_known_to_apply_goes_without_a_report(self):
        for line in ("G1 X1 E.5 F600", "N3 g01x1y-2*7", "G92", "M106", "M104 T1 S0 G90", "T-1", " ; M9999", "G1 X1 ; M9999"):
            self.assertIsNone(imports.silent(line, False), line)
        for line in ("M204 S500", "M9999", "M104", "M104 T1", "M221", "G1 X1 H1", "G28", "START_PRINT", "G4 P1", "M1040 S1", "G90 M9999"):
            self.assertEqual(imports.silent(line, False), (), line)
        self.assertEqual([*imports.unreported(["G21", "M204 S5"], {"unmodeled_commands": []})], [(2, "M204 S5", ())])
        self.assertEqual([*imports.unreported(["G21", "M204 S5"], {"unmodeled_commands": [{"source_line": 2}]})], [])

    def test_a_remembered_machine_does_what_a_new_one_does(self):
        machine = Remembered(imports.Import("marlin"))
        for program in (START, [*START, "G28", "G1 X1 E1"], [*START, "M600", "G1 X1 E1"], [*START, "G28", "G1 X1 E1"]):
            new = imports.Import("marlin")
            self.assertEqual([step.line for step in machine.run(program)], [new.line(text) for text in program])
    def test_an_engine_that_says_what_the_model_says_is_right(self):
        for firmware in tool.FIRMWARES:
            claims = found(START, said(START, imports.Import(firmware)), firmware)
            self.assertEqual({how for _, _, how, _, _ in claims}, {"right"})

    def test_a_value_the_engine_does_not_know_is_no_error(self):
        engine = said(START, imports.Import("marlin"))
        engine["toolpath"]["segments"][0]["temperature"] = None
        self.assertEqual([c[:3] for c in found(START, engine) if c[2] != "right"], [(7, "temperature", "unknown")])

    def test_a_reported_line_excuses_its_own_move_only(self):
        program = [*START, "G1 X20 E1"]
        engine = said(program, imports.Import("marlin"))
        for segment in engine["toolpath"]["segments"]:
            segment["tool"] = 3
        engine["unmodeled_commands"] = [{"source_line": 7}]
        self.assertEqual([c[:3] for c in found(program, engine) if c[2] != "right"], [(7, "tool", "reported"), (8, "tool", "wrong")])

    def test_a_value_the_model_does_not_know_is_wrong_and_belongs_to_its_finding(self):
        program = [*START, "M600", "G1 X20 E1"]
        engine = said(program, imports.Import("marlin", [imports.KNOWN["F57"]["marlin"]], program))
        self.assertTrue(imports.wrong(found(program, engine)))
        self.assertEqual(imports.findings(program, engine, "marlin"), ("F57",))
        engine["toolpath"]["segments"][-1]["filament"] = 1.01
        self.assertIsNone(imports.findings(program, engine, "marlin"))

    def test_a_reading_of_one_firmware_explains_nothing_on_another(self):
        program = ["G21", "G90", "M82", "G20", "G1 X1 F100"]
        engine = said(program, imports.Import("marlin", [imports.KNOWN["F83"]["marlin"]], program))
        self.assertEqual(imports.findings(program, engine, "marlin"), ("F83",))
        engine["toolpath"]["segments"][-1]["end"][0] = 25.0
        self.assertIsNone(imports.findings(program, engine, "rrf"))

    def test_every_wrong_answer_is_noticed(self):
        self.assertEqual([*imports.missed_controls(said(imports.BASE, imports.Import("marlin")))], [])


class Rewrite(unittest.TestCase):
    def test_every_line_that_is_no_motion_must_be_there_as_it_was(self):
        program = ["M83", "M204 S500", "G1 X10 E1", "N3 g1 x11 e1*5"]
        self.assertEqual(rewrites.other_lines(program, ["M83 ;@0", "M204 S500 ;@1", "G1 X11 E2"]), [])
        for wrong in (["M83 ;@0", "G1 X11 E2"], ["M83 ;@0", "M204 S50 ;@1", "G1 X11 E2"]):
            (what, why), = rewrites.other_lines(program, wrong)
            self.assertIsNone(why, what)

    def test_a_rewrite_adds_only_what_it_writes_and_copies_a_line_once_and_in_its_place(self):
        program = ["M83", "M400", "M105", "G1 X10 E1"]
        right = ["M83 ;@0", "M400 ;@1", "M105 ;@2", "G21", "G90", "G92 E0.5", "M221 S95", "G1 F600 X10 E1"]
        self.assertEqual(rewrites.other_lines(program, right), [])
        for wrong in ([*right, "M84"], [*right, "M105 ;@2"], [right[0], right[2], right[1], *right[3:]], [*right, "G28"]):
            (what, why), *_ = rewrites.other_lines(program, wrong)
            self.assertIsNone(why, what)

    def test_the_mode_of_e_that_a_profile_assumes_is_f93_and_only_with_a_profile(self):
        program = ["G92 E0", "G1 X0 Y0 Z0 F600", "G1 X10 E1", "G1 X20 E2", "G1 X30 E3"]
        rewrite = {"safe": ["G92 E0 ;@0\nM83\nG1 X0 Y0 Z0 F600\nG1 X10 E1\nG1 X20 E2\nG1 X30 E3\n"]}
        for named, why in ((True, ("F93",)), (False, None)):
            self.assertEqual({one[5] for one in rewrites.judge(program, rewrite, ("klipper",), named)}, {why})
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


class Verify(unittest.TestCase):
    NOTHING = {"toolpath": {"segments": []}, "segment_source_lines": [], "unmodeled_commands": []}

    def verdict(self, rule, *lines, firmware="klipper"):
        """What the oracle says of the last of these lines."""
        machine, program = imports.machine_for(firmware), [*reviews.BEFORE, *lines]
        of, _ = reviews.verdicts(machine.run(program), machine, self.NOTHING)
        return of[rule].get(len(reviews.BEFORE) + len(lines), False)

    def test_every_rule_of_verify_is_compared_or_named(self):
        source = (ROOT / "crates/core/src/verify.rs").read_text(encoding="utf-8")
        ids = dict(re.findall(r'^ +RuleId::(\w+) => "([a-z-]+)",$', source, re.M))
        self.assertEqual(sorted(ids), sorted(re.findall(r"^    (\w+),$", re.search(r"^pub enum RuleId \{(.*?)^\}", source, re.M | re.S)[1], re.M)))
        self.assertEqual(sorted(reviews.RULES), sorted(ids.values()))
        self.assertEqual([*reviews.CONTROLS], [*reviews.COMPARED])

    def test_there_is_a_limit_for_every_contract_of_a_printer(self):
        given = {name for part in reviews.LIMITS.values() for name in part} | {*reviews.LIMITS["machine"]["kinematics"]}
        mill = {"travel_must_be_dark"}
        for struct in ("Material", "Process", "MachineKinematics"):
            path = ROOT / "crates/core/src/profile/mod.rs"
            body = re.search(rf"^pub struct {struct}\w* \{{\n(.*?)^\}}", path.read_text(encoding="utf-8"), re.M | re.S)
            limits = re.findall(r"^    pub ((?:max|min|first_layer|monotonic|travel_must|bead_volume)\w*):", body[1], re.M) if body else []
            self.assertTrue(limits, struct)
            self.assertLessEqual({*limits} - mill, given, struct)

    def test_every_wrong_review_is_noticed(self):
        self.assertEqual([*reviews.missed_controls()], [])

    def test_a_line_that_import_names_or_verify_left_open_is_no_error(self):
        program = [*reviews.BEFORE, "G1 X80 E7"]
        machine = imports.machine_for("marlin")
        def state(reported=(), unchecked=()):
            imported = {**self.NOTHING, "unmodeled_commands": [{"source_line": n} for n in reported]}
            review = {"findings": {}, "unchecked": {"bounds": [*unchecked]}}
            return {line: is_ for line, rule, is_ in reviews.compare(program, machine, imported, review) if rule == "bounds"}[6]
        self.assertEqual([state(), state(reported=[6]), state(unchecked=[6]), state(reported=[5])], ["MISSED", "reported: MISSED", "open", "MISSED"])

    def test_a_firmware_is_judged_by_what_it_does(self):
        self.assertTrue(self.verdict("speed", "M220 S50", "G1 X20 E1"))
        self.assertTrue(self.verdict("bounds", "G92 X0", "G1 X70 E6"))
        self.assertFalse(self.verdict("max-flow", "G1 E9 F6000"))
        self.assertIsNone(self.verdict("max-flow", "G28", "G1 X20 E1"))
        self.assertTrue(self.verdict("bounds", "G1 X70 E6", "G3 X70 Y22 I0 J6 E1"))  # by the way of the arc, not by its ends
        self.assertFalse(self.verdict("junction-velocity", "G1 X20 E1 F1200", "G1 X20 Y10 E0.1", "G1 Y20 E1"))

    def test_a_rule_counts_only_if_it_was_seen_broken_and_kept(self):
        def state(**lines):
            tally = Counter({("max-flow", "rrf", name): number for name, number in lines.items()})
            return {cell[:2]: cell[2] for cell in reviews.cells(tally)}["max-flow", "rrf"]
        self.assertEqual([state(kept=5, open=1), state(broken=5, MISSED=1, open=1), state(broken=1, kept=1),
                          state(broken=1, kept=1, open=1), state(broken=1, kept=1, open=1, guessed=1)],
                         ["not checked", "not checked", "not checked", "unknown", "violates"])
        self.assertIn(("travel-extrudes", "rrf", "agrees"), [*reviews.cells(Counter(
            {("travel-extrudes", "rrf", "kept"): 1, ("travel-extrudes", "rrf", "broken"): 1}))])
        one_end = Counter({("speed", "rrf", "kept"): 1, ("speed", "rrf", "broken: above"): 1, ("speed", "rrf", "open"): 1})
        self.assertIn(("speed", "rrf", "not checked"), [*reviews.cells(one_end)])
        self.assertIn(("speed", "rrf", "unknown"), [*reviews.cells(one_end + Counter({("speed", "rrf", "broken: below"): 1}))])

    def test_an_arc_is_judged_in_its_plane(self):
        arc = "G2 X10.2 Z0.3 I0.1 K0 F1200"  # radius 0.1; with I and K taken for X and Y it would be 9.7, which keeps the limit
        for firmware in ("klipper", "rrf"):
            self.assertTrue(self.verdict("peak-acceleration", "G18", arc, firmware=firmware))
        # From X10 to X10.4 over the top or the bottom: Klipper turns the other way than RS-274 and RepRapFirmware.
        ways = [self.verdict("bounds", "G18", "G2 X10.4 Z0.3 I0.2 K0", firmware=f) for f in ("klipper", "rrf")]
        self.assertEqual(ways, ["Z above", "Z below"])
        self.assertEqual(self.verdict("bounds", "G19", "G2 Y10.4 Z0.3 J0.2 K0", firmware="rrf"), "Z above")

    def test_a_guess_says_whether_dry_alarms_and_whether_a_line_was_reported(self):
        program = [*reviews.BEFORE, "START_PRINT", "G1 X20 E1"]
        def state(findings, reported):
            imported = {**self.NOTHING, "unmodeled_commands": [{"source_line": n} for n in reported]}
            found = reviews.compare(program, imports.machine_for("klipper"), imported, {"findings": findings, "unchecked": {}})
            return next(is_ for line, rule, is_ in found if (line, rule) == (7, "bounds"))
        self.assertEqual([state({}, []), state({"bounds": [7]}, []), state({}, [6]), state({}, [7])],
                         ["guessed: pass, nothing reported", "guessed: alarm, nothing reported", "guessed: pass", "reported: guessed: pass"])

    def test_every_rule_has_the_severity_of_the_documentation(self):
        self.assertEqual(sorted(reviews.SEVERITY), sorted(reviews.RULES))
        review = {"severities": [["bounds", "warning"], ["max-flow", "warning"], ["travel-extrudes", "warning"]]}
        self.assertEqual(len(reviews.other_severities(review)), 2)

    def test_a_difference_belongs_to_its_finding_only(self):
        program = [*reviews.BEFORE, "M220 S300", "G1 X30 E1 F1200"]
        machine = imports.machine_for("marlin", ("F89",), program)
        imported = said(program, imports.Import("marlin", [imports.KNOWN["F89"]["marlin"]], program))
        of, _ = reviews.verdicts(machine.run(program), machine, imported)
        review = {part: {rule: [n for n, is_ in lines.items() if is_ == verdict or is_ and verdict] for rule, lines in of.items()}
                  for part, verdict in (("findings", True), ("unchecked", None))}

        def why():
            states = reviews.compare(program, imports.machine_for("marlin"), imported, review)
            return {state: why for state, _, _, why in reviews.explained(program, imported, review, "marlin", states)}
        self.assertEqual(why(), {"MISSED": ("F89",)})
        self.assertEqual(review["findings"].pop("bead-volume"), [7])  # Dry misses what the reading does not explain
        self.assertEqual(why(), {"MISSED": None})


class Findings(unittest.TestCase):
    def test_only_open_findings_explain(self):
        log = (ROOT / "docs/findings.md").read_text(encoding="utf-8")
        state = {row.split("|")[1].strip(): row.rsplit("|", 2)[1].strip() for row in re.findall(r"^\| F\d+ .*\|$", log, re.M)}
        for finding in {*reviews.KNOWN, *imports.KNOWN, *imports.SILENT, *rewrites.KNOWN, *rewrites.ADDED, *rewrites.LOST}:
            self.assertTrue(state.get(finding, "").startswith("open"), f"{finding}: {state.get(finding)}")

    def test_a_new_and_a_stale_one_are_faults(self):
        listed = {f"{part}: {finding} {firmware}": 1 for part, module in (("import", imports), ("rewrite filament", rewrites))
                  for finding, on in module.KNOWN.items() for firmware in on}
        listed |= dict.fromkeys([f"import reports: {f} any" for f in imports.SILENT]
                                + [f"verify MISSED: {f} rrf" for f in reviews.KNOWN]
                                + [f"rewrite lines: {f} any" for f in (*rewrites.ADDED, *rewrites.LOST)], 1)
        self.assertEqual([*tool.unexplained_or_stale(listed)], [])
        del listed["import: F32 rrf"], listed["import reports: F75 any"], listed["verify MISSED: F96 rrf"]
        listed["import: NEW rrf"] = 2
        self.assertEqual(len([*tool.unexplained_or_stale(listed)]), 4)


class Cells(unittest.TestCase):
    def states(self, name, *programs, engine=imports.Import):
        """{(firmware, field): state} of a row in import."""
        def answer(program, _):
            return {"imports": [None, *(said(program, engine(firmware)) for firmware in tool.FIRMWARES)]}
        tool.engine = answer
        tool.answered.cache_clear()
        return {(firmware, field): state for part, _, _, firmware, field, state in
                tool.judge_cells(("row", name, [(False, program) for program in programs])) if part == "import"}

    def test_a_cell_counts_only_if_its_loss_is_noticed(self):
        relative = ["G91", "G90", "G1 X5 Y5 Z5 F600", "G1 X6"]
        self.assertEqual(self.states("G90", relative)["rrf", "distance"], "agrees")
        self.assertEqual(self.states("G90", relative[1:])["rrf", "distance"], "not checked")

    def test_a_shorter_comparison_is_no_check(self):
        right = (1, "x", "right", None)
        self.assertIsNone(tool.state_of([right, right], [right]))
        self.assertEqual(tool.state_of([right, right], [right, (1, "x", "wrong", 2)]), "agrees")
        self.assertIsNone(tool.state_of([right], [right, (2, "x", "wrong", 2)]))
        self.assertIsNone(tool.state_of([right, (2, "x", "wrong", 2)], [right]))
        self.assertEqual(tool.state_of([(1, "the end", "wrong", None)], [right]), "violates")
        self.assertEqual(tool.state_of([(1, "the end", "reported", None)], [(2, "x", "wrong", 1)]), "unknown")
        self.assertEqual(tool.state_of([right], [(1, "motion", "wrong", None)]), "agrees")

    def test_a_field_that_no_engine_claims_is_not_checked(self):
        self.assertEqual(self.states("M140", [*START, "M140 S60", "G1 X20 E1"])["marlin", "bed"], "not checked")

    def test_a_cell_the_engine_takes_otherwise_violates(self):
        program = [*START, "M106 S1", "G1 X20 E1"]
        states = self.states("M106", program, engine=lambda f: imports.Import(f, [imports.KNOWN["F58"][f]], program))
        self.assertEqual(states["marlin", "fan"], "violates")
        self.assertEqual(self.states("M106", program)["marlin", "fan"], "agrees")


if __name__ == "__main__":
    unittest.main()
