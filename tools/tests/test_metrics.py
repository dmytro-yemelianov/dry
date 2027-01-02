"""tools/metrics.py must compute the same figures from the same files, and refuse records that disagree."""

import copy
import base64
import importlib.util
import io
import json
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("metrics", ROOT / "tools/metrics.py")
metrics = importlib.util.module_from_spec(spec)
spec.loader.exec_module(metrics)

FINDINGS = """| ID | Kind | What | Where | Evidence | State |
|---|---|---|---|---|---|
| F1 | defect | a \\| b | `x` | reproduced | open |
| F2 | defect | c | `x` | read in code | open |
| F3 | gap | d | `x` | reproduced | open, #9 |
| F4 | defect | e | `x` | reproduced | fixed, #11; see F1 |
| F5 | defect | f | `x` | reproduced | frozen, #9 |
"""
BOARD = "| Card | What | State |\n|---|---|---|\n| #10 | one | done, #11 |\n| #12 | two | next |\n"

SYSTEM = """| ID | Rule | Applies to | State | Tests | Open findings |
|---|---|---|---|---|---|
| ST-01 | not a requirement | | | `a.rs::b` | |
| REQ-01 | met | import | ST-01 | `a.rs::b`, `a.rs::c` | |
| REQ-02 | partly met | import | | `a.rs::b` | F1 |
| REQ-03 | broken | import | | | F1 |
| REQ-04 | the finding is no longer open | import | | `a.rs::b` | F4 |
"""


def run(workflow, mins, conclusion="success"):
    return {"workflow": workflow, "commit": "a" * 12, "conclusion": conclusion, "seconds": mins * 60}


def data():
    return {
        "findings": metrics.findings(FINDINGS), "board": metrics.board(BOARD), "status_lines": 30, "unread": [],
        "requirements": metrics.requirements(SYSTEM),
        "corpus": [{"slicer": "OrcaSlicer 2.4", "printer_profile": "A"}, {"slicer": "OrcaSlicer 2.5", "printer_profile": "B"}],
        "engine_model": {"cells": {"import cells": {"violates": 2, "unknown": 3, "agrees": 4, "not checked": 5}},
                         "state": {"lines": 70, "differences": {"klipper": 0, "unnamed": 0}},
                         "limits": {"broken": 7, "kept": 9, "open": 1, "MISSED": 2, "false": 3, "guessed: pass": 4,
                                    "guessed: pass, nothing reported": 5, "reported: MISSED": 6, "reported: false": 8},
                         "programs": 50, "wrong": {"import": 5, "verify": 1}, "known": {"import: F1 klipper": 5, "verify MISSED: F1 rrf": 2}},
        "plan": {"first_card": 12,
                 "steps": [{"id": "P0", "what": "measure", "kind": "measure", "cards": [10], "findings": []},
                           {"id": "P1", "what": "repair", "kind": "repair", "cards": [12], "findings": ["F1"]},
                           {"id": "P2", "what": "more files", "kind": "corpus", "cards": [], "findings": []},
                           {"id": "P3", "what": "the rest", "kind": "later", "cards": [], "findings": []}]},
        "cards": [{"issue": 10, "pr": 11, "review_rounds": 2, "escaped": []}],
        "github": {"collected_at": "2026-12-29T10:00Z", "required_checks": ["core"],
                   "main_ci": {"commit": "a", "jobs": {"core": "success", "klipper (x)": "success", "z": "skipped"}},
                   "pull_requests": {"11": {"opened": "2026-12-29T01:00:00Z", "merged": "2026-12-29T01:25:00Z",
                                            "first_commit": "2026-12-29T00:45:00Z", "added": 10, "removed": 5, "open_defects": 2,
                                            "engine": {"programs": 40, "wrong": {"import": 9}, "findings": {"F1": 10}}, 
                                            "plan": [{"id": "P0", "kind": "measure", "findings": []}, {"id": "P1", "kind": "repair", "findings": ["F1"]}],
                                            "runs": [run("CI", 5), run("image", 22)]}}}}


def figure(d, name):
    return next(f[2:] for f in metrics.figures(d) if f[1].startswith(name))


def built(test, *unbuilt):
    """The gates of stage 1, with those of `unbuilt` not built, whatever is built today."""
    real, metrics.GATES = metrics.GATES, tuple((n, f"gate {n}", n not in unbuilt) for n in range(1, 7))
    test.addCleanup(setattr, metrics, "GATES", real)


class Plan(unittest.TestCase):
    def step(self, d, which):
        return next(s for s in metrics.plan(d) if s["id"] == which)

    def repaired(self, left=0):
        """F1 is `fixed` and its card is merged; `left` wrong answers belong to it."""
        d = data()
        d["findings"][0].update(state="fixed", note="fixed, #13")
        d["engine_model"]["known"] = {"import: F1 klipper": left} if left else {}
        d["board"][1].update(state="done", pr=13)
        d["cards"].append({"issue": 12, "pr": 13, "escaped": []})
        return d

    def refused(self, d, text):
        self.assertTrue(any(text in p for p in metrics.problems(d)), metrics.problems(d))

    def test_the_steps_say_where_the_work_is(self):
        self.assertEqual([(s["id"], s["state"], s["start"], s["left"]) for s in metrics.plan(data())],
                         [("P0", "done", None, None), ("P1", "**now**", 10, 7), ("P2", "next", None, None), ("P3", "next", None, None)])

    def test_a_repair_is_done_only_when_nothing_is_wrong_any_more(self):
        self.assertTrue(self.step(self.repaired(), "P1")["done"])
        self.assertEqual(metrics.problems(self.repaired()), [])
        self.assertFalse(self.step(self.repaired(1), "P1")["done"])
        d = self.repaired()
        d["findings"][0].update(state="open", note="open")   # no count is left, but nobody calls it fixed
        self.assertFalse(self.step(d, "P1")["done"])
        for state in ("next", "running", "waits"):
            d = self.repaired()
            d["board"][1].update(state=state)
            self.assertFalse(self.step(d, "P1")["done"])
        d = self.repaired()
        d["plan"]["steps"][1]["cards"] = [12, 14]   # the second is not merged
        self.assertFalse(self.step(d, "P1")["done"])
        d = self.repaired()
        d["plan"]["steps"][1]["cards"] = []
        self.assertFalse(self.step(d, "P1")["done"])

    def test_no_kind_of_step_is_done_with_a_finding_left(self):
        d = data()
        d["plan"]["steps"][1]["kind"] = "measure"
        d["board"][1].update(state="done", pr=13)
        self.assertFalse(self.step(d, "P1")["done"])

    def test_a_file_that_a_merge_did_not_have_is_not_an_error_and_any_other_failure_is(self):
        real = metrics.gh
        self.addCleanup(setattr, metrics, "gh", real)
        for code, fails in (("404", False), ("500", True)):
            def gh(*args):
                raise RuntimeError(f"gh api x: gh: no (HTTP {code})")
            metrics.gh = gh
            if fails:
                self.assertRaises(RuntimeError, metrics.saved_at, "m")
            else:
                self.assertEqual(metrics.saved_at("m"), {"engine": None, "plan": None})

    def test_only_one_step_is_now(self):
        d = data()
        d["corpus"] = [{"slicer": f"{s} 1", "printer_profile": "A"} for s in ("A", "B", "C") for _ in range(7)]
        d["plan"]["steps"][2]["cards"] = [14]
        d["cards"].append({"issue": 14, "pr": 15, "escaped": []})
        self.assertEqual([s["state"] for s in metrics.plan(d)], ["done", "**now**", "done", "next"])

    def test_the_start_is_the_first_merge_with_a_plan_and_says_what_was_not_measured(self):
        d = data()
        prs = d["github"]["pull_requests"]
        prs["9"] = prs["11"] | {"merged": "2026-12-30T00:00:00Z", "engine": {"wrong": {}, "findings": {}}}
        prs["5"] = prs["11"] | {"merged": "2026-12-28T00:00:00Z", "plan": None}
        self.assertEqual((metrics.baseline(d)[0], self.step(d, "P1")["start"]), (11, 10))
        prs["11"]["engine"] = {"wrong": {}, "findings": {}}
        self.assertEqual((self.step(d, "P1")["start"], self.step(d, "P1")["left"]), (None, 7))

    def test_a_card_that_left_the_board_is_still_done(self):
        d = data()
        d["board"] = d["board"][1:]
        self.assertTrue(self.step(d, "P0")["done"])

    def test_a_finding_moved_away_holds_back_the_step_it_began_in(self):
        d = data()
        d["findings"][1]["evidence"] = "reproduced"
        d["plan"]["steps"][1]["findings"] = ["F2"]
        d["plan"]["steps"].insert(2, {"id": "PX", "what": "x", "kind": "repair", "cards": [], "findings": ["F1"]})
        d["findings"][1].update(state="fixed", note="fixed, #13")
        d["board"][1].update(state="done", pr=13)
        d["cards"].append({"issue": 12, "pr": 13, "escaped": []})
        step = self.step(d, "P1")
        self.assertEqual((step["done"], step["still"], step["left"]), (False, ["F1"], 7))
        self.assertIn("Moved since the start: F1 from P1 to PX.", metrics.render_plan(d))

    def test_steps_without_findings_are_not_done_by_word(self):
        d = data()
        d["cards"].append({"issue": 13, "pr": 14, "escaped": []})
        for s in d["plan"]["steps"][2:]:
            s["cards"] = [13]
        self.assertEqual([self.step(d, s)["done"] for s in ("P2", "P3")], [False, False])
        files = [{"slicer": f"{s} 1", "printer_profile": "A"} for s in ("A", "B", "C") for _ in range(7)]
        for corpus, done in ((files, True), (files[:14] * 2, False), (files[2:], False)):
            self.assertEqual(self.step(d | {"corpus": corpus}, "P2")["done"], done)
        d["plan"]["steps"][3]["kind"] = "adr"
        with self.assertRaises(KeyError):
            metrics.plan(d)

    def test_fixed_with_wrong_answers_left_is_refused(self):
        self.refused(self.repaired(3), "F1 is marked fixed, but 3 answers")

    def test_a_plan_that_leaves_something_out_is_refused(self):
        def change(what):
            d = data()
            what(d, d["plan"]["steps"])
            return d
        self.refused(change(lambda d, s: s[1].update(findings=[])), "F1 is an open defect")
        self.refused(change(lambda d, s: s[1].update(findings=[])), "P1: a step has findings if and only if")
        self.refused(change(lambda d, s: d["engine_model"]["known"].update({"rewrite: F3 marlin": 1})), "F3 is an open defect, makes")
        self.refused(change(lambda d, s: s[1].update(cards=[])), "card #12 is next, but")
        self.refused(change(lambda d, s: (s[1].update(cards=[]), s[2].update(cards=[12]))), "in the step that is now (P1)")
        self.refused(change(lambda d, s: s[2].update(cards=[9])), "P2: card #9 is older than the plan")
        self.refused(change(lambda d, s: s[2].update(cards=[12])), "card #12 is in the plan more than once")
        self.refused(change(lambda d, s: s[1].update(findings=["F1", "F1"])), "F1 is in the plan more than once")
        self.refused(change(lambda d, s: s[1].update(findings=["F1", "F99"])), "F99 is in the plan but not in")

        def lost(d, s):
            d["plan"]["steps"] = s[:1] + s[2:]
        self.refused(change(lost), "step P1 was in the plan as 'repair' and is 'gone'")
        self.refused(change(lambda d, s: s[1].update(id="P1a")), "step P1 was in the plan")
        self.refused(change(lambda d, s: s[1].update(kind="measure")), "and is 'measure'")
        self.refused(change(lambda d, s: s.append(s[0] | {"id": "P9", "cards": [12]})), "P9: a step that measures cannot be added")
        self.refused(change(lambda d, s: (s[1]["findings"].append("F4"), d["findings"][3].update(note="fixed, #1, see #13"), d["cards"].append({"issue": 12, "pr": 13}))),
                     "F4 is in the plan and 'fixed, #1, see #13'")
        self.refused(change(lambda d, s: s[2].update(id="P1")), "step P1 is in the plan more than once")
        self.refused(change(lambda d, s: s[1]["findings"].append("F4")), "F4 is in the plan and 'fixed, #11; see F1', but")   # #11 only measured

        def uncounted(d, s):   # a defect that nothing measures, once by its own row and once after it was turned into a gap
            d["engine_model"]["known"], s[1]["findings"] = {}, ["F3"]
        self.refused(change(uncounted), "F1 is an open defect")
        self.refused(change(lambda d, s: d["findings"][1].update(evidence="reproduced")), "F2 is an open defect")   # new, and nothing measures it
        self.refused(change(lambda d, s: (d["board"][1].update(state="running"), s[1].update(cards=[]))), "card #12 is running, but")
        self.refused(change(lambda d, s: (uncounted(d, s), d["findings"][0].update(kind="gap"))), "F1 is an open defect, makes answers wrong or was in the plan")

    def test_a_count_without_a_finding_is_an_error(self):
        with self.assertRaisesRegex(ValueError, "no finding in"):
            metrics.differences({"known": {"import: NEW rrf": 1}})

    def test_the_page_shows_start_and_now_and_what_nobody_measures(self):
        page = metrics.render_plan(data())
        self.assertIn("**Done:** 1 of 4 steps; 0 of 1 findings", page)
        self.assertIn("**Now:** P1 repair.\n- **Next:** P2 more files.", page)
        self.assertIn("9 at the start (after #11), 6 now.", page)
        self.assertIn("| the start | 40 | import 9 |\n| now | 50 | import 5, verify 1 |", page)
        self.assertIn("| P1 | repair | #12 | 0 of 1 | 10 | 7 | F1 | **now** |", page)
        self.assertIn("| #10 | 0 | 0 | 9: import 9 |", page)
        self.assertIn("because they are gaps, tests or questions: F2, F3.", page)
        d = data()
        d["engine_model"].update(known={}, wrong={})
        d["github"]["pull_requests"]["11"]["engine"] = {"programs": 40, "wrong": {}, "findings": {}}
        page = metrics.render_plan(d)
        self.assertIn("| 0 of 1 | not measured | not measured | F1 (not measured) |", page)
        self.assertIn("| #10 | 0 | 0 | 0: 0 |", page)

    def test_before_its_own_merge_the_plan_starts_from_now(self):
        d = data()
        d["github"]["pull_requests"]["11"]["plan"] = None
        step = self.step(d, "P1")
        self.assertEqual((step["start"], step["left"]), (7, 7))

    def test_a_page_that_is_not_what_the_files_say_is_refused(self):
        with tempfile.TemporaryDirectory() as root:
            real, metrics.ROOT = metrics.ROOT, Path(root)
            load, metrics.load = metrics.load, data
            try:
                (Path(root) / "docs").mkdir()
                self.assertEqual(metrics.main(["write"]), 0)
                self.assertEqual(metrics.main(["check"]), 0)
                for name in (metrics.PAGE, metrics.PLAN_PAGE):
                    text = (Path(root) / name).read_text()
                    (Path(root) / name).write_text(text + "x")
                    with redirect_stderr(io.StringIO()) as err:
                        self.assertEqual(metrics.main(["check"]), 1)
                    self.assertIn(f"{name} is out of date", err.getvalue())
                    (Path(root) / name).write_text(text)
            finally:
                metrics.ROOT, metrics.load = real, load


    def staged(self, d, conclusion="success"):
        """`d` with a step of a stage after P1, whose card is merged."""
        d["plan"]["steps"].insert(2, {"id": "S1", "what": "stage 1", "kind": "stage", "cards": [14], "findings": []})
        d["cards"].append({"issue": 14, "pr": 15, "escaped": []})
        d["github"]["main_ci"].update(gates=conclusion, built=[1, 2, 3, 4, 5, 6])
        return d

    def test_a_stage_step_is_now_until_its_gates_hold(self):
        built(self, 4, 6)
        self.assertEqual(self.step(self.staged(self.repaired()), "S1")["state"], "**now**")
        built(self)
        self.assertEqual(self.step(self.staged(self.repaired()), "S1")["state"], "done")
        for conclusion in (None, "failure", "skipped"):
            self.assertEqual(self.step(self.staged(self.repaired(), conclusion), "S1")["state"], "**now**", conclusion)
        d = self.staged(self.repaired())
        del d["github"]["main_ci"]["gates"]   # collected before the key
        self.assertFalse(self.step(d, "S1")["done"])
        d = self.staged(self.repaired())
        d["plan"]["steps"][2]["cards"] = [14, 16]   # the second is not merged
        self.assertFalse(self.step(d, "S1")["done"])

    def test_a_gate_built_here_has_not_run_on_main(self):
        built(self, 6)   # gate 4 is built here, and was not at the commit of the run
        for conclusion, line, state in (
                ("success", "gates 1, 2, 3 and 5 hold on main (a); gate 4 has not run on main yet", "holds on main"),
                ("failure", "the CI step of gates 1, 2, 3 and 5 did not pass on main (a: failure); gate 4 has not run on main yet",
                 "its CI step did not pass on main"),
                (None, "gates 1, 2, 3, 4 and 5 have not run on main yet", "has not run on main yet")):
            d = data()
            d["github"]["main_ci"].update(gates=conclusion, built=[1, 2, 3, 5])
            page = metrics.render_plan(d)
            self.assertIn(f"- **Stage 1:** {line}; gate 6 is not built.\n", page)
            self.assertIn(f"| 3 | gate 3 | {state} |\n| 4 | gate 4 | has not run on main yet |\n", page)
        d = data()
        d["github"]["main_ci"]["gates"] = "success"   # collected before the list: it claims nothing
        page = metrics.render_plan(d)
        self.assertIn("- **Stage 1:** gates 1, 2, 3, 4 and 5 have not run on main yet; gate 6 is not built.\n", page)
        self.assertNotIn("holds on main", page)
        built(self)
        d = self.staged(self.repaired())
        d["github"]["main_ci"]["built"] = [1, 2, 3, 5]
        self.assertEqual(self.step(d, "S1")["state"], "**now**")

    def test_a_waits_that_is_not_text_is_refused_by_the_rule(self):
        for said in (None, 2027, ["owner", "2027-01-01"]):
            d = data()
            d["plan"]["steps"][3]["waits"] = said
            load, metrics.load = metrics.load, lambda: d
            try:
                with redirect_stderr(io.StringIO()) as err, redirect_stdout(io.StringIO()):
                    self.assertEqual(metrics.main(["check"]), 1)
            finally:
                metrics.load = load
            self.assertIn("step P3: `waits` is not 'who, YYYY-MM-DD'", err.getvalue())

    def test_a_step_that_waits_is_not_next(self):
        d = self.staged(data())
        for i in (1, 3):   # P1 and P2
            d["plan"]["steps"][i]["waits"] = "owner, 2027-01-01"
        self.assertEqual([(s["id"], s["state"]) for s in metrics.plan(d)],
                         [("P0", "done"), ("P1", "waits"), ("S1", "**now**"), ("P2", "waits"), ("P3", "next")])
        self.assertIn("- **Now:** S1 stage 1.\n- **Next:** P3 the rest.\n- **Waiting:** P1, P2 since 2027-01-01 (owner).\n",
                      metrics.render_plan(d))
        d["plan"]["steps"][3]["waits"] = "owner, 2027-02-02"
        self.assertIn("**Waiting:** P1 since 2027-01-01 (owner); P2 since 2027-02-02 (owner).", metrics.render_plan(d))
        d = self.repaired()
        d["plan"]["steps"][1]["waits"] = "owner, 2027-01-01"   # done before it waited
        self.assertEqual(self.step(d, "P1")["state"], "done")
        self.assertIn("**Waiting:** nothing.", metrics.render_plan(d))

    def test_a_card_that_is_next_in_a_step_that_waits_is_a_problem(self):
        d = data()
        d["plan"]["steps"][1]["waits"] = "owner, 2027-01-01"
        self.refused(d, "card #12 is next, but")
        d["board"][1]["state"] = "running"
        self.refused(d, "card #12 is running, but")

    def test_what_a_step_waits_for_says_who_and_since_when(self):
        for said in ("owner 2027-01-01", "owner", "", "2027-01-01"):
            d = data()
            d["plan"]["steps"][3]["waits"] = said
            self.refused(d, "step P3: `waits` is not 'who, YYYY-MM-DD'")

    def test_a_card_of_a_stage_may_fix_a_finding_of_the_plan(self):
        d = self.staged(self.repaired())
        d["plan"]["steps"][1]["cards"], d["plan"]["steps"][2]["cards"] = [], [12]
        d["cards"].pop()
        self.assertEqual(metrics.problems(d), [])
        d["plan"]["steps"][2]["kind"] = "later"
        self.refused(d, "F1 is in the plan and 'fixed, #13'")

    def test_the_stage_line_has_three_states(self):
        built(self, 4, 6)
        for conclusion, line, state in (
                ("success", "gates 1, 2, 3 and 5 hold on main (a)", "holds on main"),
                (None, "gates 1, 2, 3 and 5 have not run on main yet", "has not run on main yet"),
                ("failure", "the CI step of gates 1, 2, 3 and 5 did not pass on main (a: failure)", "its CI step did not pass on main")):
            d = data()
            d["github"]["main_ci"].update(gates=conclusion, built=[1, 2, 3, 5])
            page = metrics.render_plan(d).splitlines()
            self.assertEqual(page[0], "# Plan: stage 1, then the repairs")
            self.assertEqual(page[4], f"- **Stage 1:** {line}; gates 4 and 6 are not built.")
            self.assertEqual([x.split(":**")[0] for x in page[4:10]],
                             ["- **Stage 1", "- **Done", "- **Now", "- **Next", "- **Waiting", "- **Wrong answers of the engine"])
            rows = page[page.index("| Gate | What | State |") + 2:][:6]
            self.assertEqual(rows, [f"| {n} | gate {n} | {'not built' if n in (4, 6) else state} |" for n in range(1, 7)])
        self.assertIn("have not run on main yet", metrics.render_plan(data()))   # collected before the key
        built(self)
        self.assertIn("- **Stage 1:** gates 1, 2, 3, 4, 5 and 6 have not run on main yet.\n", metrics.render_plan(data()))


class Figures(unittest.TestCase):
    def test_only_open_reproduced_defects_count(self):
        self.assertEqual(figure(data(), "Known, reproduced"), ("1 (F1)", "0", False))
        self.assertEqual(figure(data(), "Other open")[0], "2")
        self.assertEqual(figure(data(), "Fixed")[0], "1")

    def test_requirements_with_a_test_and_no_open_finding(self):
        self.assertEqual(figure(data(), "Requirements with a test")[0], "2 of 4")
        d = data()
        d["requirements"] = []
        self.assertEqual(figure(d, "Requirements with a test")[0], "0 of 0")

    def test_open_core_findings_without_a_requirement(self):
        name = "Open core findings not linked"
        self.assertEqual(figure(data(), name)[0], "2 (F2, F3)")   # F4 is fixed, F5 frozen, F1 linked
        d = data()
        for where, core in (("`tools/card.py`", False), ("`web/a.ts`, `sdk/mcp`", False), ("`emit/gcode.rs`, `web/a.ts`", True),
                            ("[limitations](14.md)", True), ("`crates/core/tests/a.rs`", True), ("`crates/cli/a.rs`", False)):
            d["findings"][1]["where"] = where
            self.assertEqual(figure(d, name)[0], "2 (F2, F3)" if core else "1 (F3)", where)
        d["requirements"][0]["findings"] = ["F2", "F3"]
        self.assertEqual(figure(d, name)[0], "0")

    def test_defects_are_split_by_the_files_they_name(self):
        way, waits = "Of them, on the way from a design to a file", "Of them, in import and rewrite only"
        for where, only in (("`gcode/lift.rs`, `classify_record`", True), ("`gcode.rs:699`, `gcode/rewrite.rs`", True),
                            ("`crates/core/src/gcode/lift.rs`", True), ("`verify.rs`, `gcode/lift.rs`", False),
                            ("`emit/gcode.rs`", False), ("`classify_record`", False), ("[limitations](14.md)", False),
                            ("`gcode/`, `emit/`", False)):
            d = data()
            d["findings"][0]["where"] = where
            self.assertEqual((figure(d, way), figure(d, waits)),
                             ((("0", "", None), ("1 (F1)", "", None)) if only else (("1 (F1)", "", None), ("0", "", None))), where)
        for d in (data(), self.six()):
            names = [f[1] for f in metrics.figures(d)]
            at = names.index("Known, reproduced, still open defects")
            self.assertEqual([n.split(",")[0] for n in names[at + 1:at + 3]], ["Of them", "Of them"])

    def only_name_of_its_cell(self, where):
        d = data()
        d["findings"][0]["where"] = where
        return figure(d, "Of them, in import and rewrite only")[0]

    def test_a_file_with_a_line_is_a_file(self):
        self.assertEqual(self.only_name_of_its_cell("`gcode/lift.rs:5`"), "1 (F1)")

    def test_a_file_with_a_range_of_lines_is_a_file(self):
        self.assertEqual(self.only_name_of_its_cell("`gcode/lift.rs:10-20`"), "1 (F1)")
        self.assertEqual(self.only_name_of_its_cell("`verify.rs:10-20`, `gcode/lift.rs`"), "0")

    def test_versions_of_one_slicer_are_one_slicer(self):
        self.assertEqual(figure(data(), "Slicers they")[0], "1 (OrcaSlicer)")

    def test_times_and_the_slowest_workflow(self):
        self.assertEqual(figure(data(), "Pull request open"), ("25 min", "10 min", False))
        self.assertEqual(figure(data(), "First commit")[0], "40 min")
        self.assertEqual(figure(data(), "Slowest")[0], "image, 22 min")

    def six(self):
        """An old, slow, large card, then five quick ones, recorded newest first."""
        d = data()
        prs, old = d["github"]["pull_requests"], d["github"]["pull_requests"]["11"]
        for n in range(20, 25):
            prs[str(n)] = old | {"opened": "2026-12-30T01:00:00Z", "first_commit": "2026-12-30T00:50:00Z",
                                 "merged": f"2026-12-30T01:0{[2, 2, 6, 8, 8][n - 20]}:00Z", "added": [1, 1, 5, 9, 9][n - 20],
                                 "removed": 0, "runs": [run("CI", n - 15)], "review_rounds": 1, "open_defects": n - 20}
            d["cards"].insert(0, {"issue": n, "pr": n, "escaped": []})
        return d

    def test_pace_and_review_follow_the_latest_cards(self):
        d = self.six()   # with the old card every median lies between the third and the fourth value
        self.assertEqual(figure(d, "Pull request open"), ("6 min", "10 min", True))
        self.assertEqual(figure(d, "First commit")[0], "16 min")
        self.assertEqual(figure(d, "Lines changed")[0], "5")
        self.assertEqual(figure(d, "Cards accepted in the first")[0], "5 of 5")
        self.assertEqual(figure(d, "Slowest")[0], "CI, 9 min")   # 23 and 24 merged together: the higher number is later

    def test_unknown_rounds_do_not_pull_in_an_older_card(self):
        d = self.six()
        d["github"]["pull_requests"]["24"]["review_rounds"] = None
        self.assertEqual(figure(d, "Cards accepted in the first")[0], "4 of 4")

    def test_the_change_of_open_defects(self):
        d = self.six()
        old = d["github"]["pull_requests"]["11"]
        for before, want in ((2, ("-1", "below 0", True)), (1, ("+0", "below 0", False)), (0, ("+1", "below 0", False))):
            old["open_defects"] = before
            self.assertEqual(figure(d, "Change of the number of open defects"), want)
        d["findings"], old["open_defects"] = [], 0
        self.assertEqual(figure(d, "Change of the number of open defects"), ("+0", "below 0", True))   # none left is good as well

    def test_found_fixed_and_brought_in_with_sums_of_the_latest_cards(self):
        d = self.six()
        prs = d["github"]["pull_requests"]
        prs["11"] |= {"found": ["F1"] * 50, "fixed": ["F1"] * 50, "full_checks": {"run": 50, "passed": 50}}
        for n in range(20, 25):
            prs[str(n)] |= {"found": ["F1", "F2"], "fixed": ["F4"], "full_checks": {"run": 3, "passed": 1}}
        d["cards"][-1]["escaped"] = ["F1"] * 7   # the old card
        d["cards"][0]["escaped"] = ["F1", "F2", "F3"]
        self.assertEqual(figure(d, "Defects found, last")[0], "10")
        self.assertEqual(figure(d, "Defects fixed, last")[0], "5")
        self.assertEqual(figure(d, "Defects brought in, last")[0], "3")
        self.assertEqual(figure(d, "Full checks a card")[0], "3.0")
        self.assertEqual(figure(d, "Recorded defects that")[0], "10")
        self.assertIn("| #24 | #24 | 9 | 1 | 18 min | 8 min | 4 | 2 | 1 | 3 | 3, 1 passed |", metrics.render(d))
        prs["24"] |= {"found": None, "fixed": None, "full_checks": None}
        self.assertEqual(figure(d, "Defects found, last")[0], "8 (4 of 5 cards known)")
        self.assertEqual(figure(d, "Defects fixed, last")[0], "4 (4 of 5 cards known)")
        self.assertEqual(figure(d, "Full checks a card")[0], "3.0 (4 of 5 cards known)")
        self.assertIn("| #24 | #24 | 9 | 1 | 18 min | 8 min | 4 | not known | not known | 3 | not known |", metrics.render(d))

    def test_figures_without_the_new_data_are_not_known(self):
        d = data()
        for name in ("Defects found, last", "Defects fixed, last", "Full checks a card"):
            self.assertEqual(figure(d, name)[0], "not known")
        self.assertIn("| 2 | not known | not known | 0 | not known |", metrics.render(d))

    def test_the_page_says_what_is_counted(self):
        page = metrics.render(data())
        for said in ("A gap that becomes a defect counts as found", "found and fixed in one card counts in both",
                     "runs of `card.py check`, those that stopped at a cheap step"):
            self.assertIn(said, page)

    def test_a_card_row(self):
        self.assertIn("| #10 | #11 | 15 | 2 | 40 min | 25 min | 2 |", metrics.render(data()))

    def test_no_change_is_claimed_without_enough_cards(self):
        self.assertFalse([f for f in metrics.figures(data()) if f[1].startswith("Change of the number of open defects")])

    def test_a_job_that_does_not_block_is_named_and_a_skipped_one_is_not(self):
        self.assertEqual(figure(data(), "Jobs of ci.yml"), ("1: klipper (x)", "0", False))

    def test_klipper_failing_or_absent_is_a_miss(self):
        d = data()
        d["github"]["main_ci"]["jobs"]["klipper (x)"] = "failure"
        self.assertEqual(figure(d, "Klipper")[2], False)
        del d["github"]["main_ci"]["jobs"]["klipper (x)"]
        self.assertEqual(figure(d, "Klipper")[0], "not run")
        self.assertEqual(figure(d, "Klipper")[2], False)

    def test_a_failed_run_is_seen(self):
        d = data()
        d["github"]["pull_requests"]["11"]["runs"].append(run("CI", 4, "failure"))
        self.assertEqual(figure(d, "Pull requests with no failed")[0], "0 of 1")

    def test_a_run_cancelled_by_a_newer_push_is_not_a_failure(self):
        d = data()
        d["github"]["pull_requests"]["11"]["runs"].append(run("CI", 1, "cancelled"))
        self.assertEqual(figure(d, "Pull requests with no failed")[0], "1 of 1")

    def test_the_rounds_written_at_the_merge_win(self):
        d = data()
        d["github"]["pull_requests"]["11"]["review_rounds"] = 1
        self.assertEqual(figure(d, "Cards accepted in the first")[0], "1 of 1")

    def test_what_counts_as_reproduced(self):
        for text, want in (("reproduced", True), ("Reproduced", True), ("speed reproduced", True),
                           ("tried, not reproduced", False), ("read in code", False)):
            self.assertEqual(metrics.is_reproduced({"evidence": text}), want, text)

    def test_a_merge_not_collected_yet_is_named_and_gives_no_time(self):
        d = data()
        d["github"]["pull_requests"] = {}
        self.assertEqual(figure(d, "Cards not in")[0], "#11")
        self.assertIsNone(figure(d, "Pull request open")[2])

    def test_same_input_same_page_whatever_the_order_of_keys(self):
        a, b = data(), copy.deepcopy(data())
        jobs = b["github"]["main_ci"]["jobs"]
        b["github"]["main_ci"]["jobs"] = dict(reversed(list(jobs.items())))
        self.assertEqual(metrics.render(a), metrics.render(b))


def job(end, conclusion="success", attempt=1):
    return {"run_attempt": attempt, "completed_at": end and f"2026-12-29T01:{end}Z", "conclusion": conclusion}


class FirstAttempt(unittest.TestCase):
    RUN = {"name": "CI", "head_sha": "b" * 40, "conclusion": "success", "created_at": "2026-12-29T01:00:00Z", "status": "completed",
           "updated_at": "2027-06-01T00:00:00Z"}

    def test_a_rerun_does_not_hide_the_failure_or_add_time(self):
        got = metrics.first_attempt(self.RUN, [job("05:00", "failure"), job("04:00"), job("50:00", attempt=2)])
        self.assertEqual((got["conclusion"], got["seconds"]), ("failure", 300))

    def test_a_workflow_that_could_not_start_failed(self):
        self.assertEqual(metrics.first_attempt(self.RUN | {"conclusion": "startup_failure"}, [])["conclusion"], "failure")

    def test_skipped_and_cancelled(self):
        self.assertEqual(metrics.first_attempt(self.RUN, [job("05:00"), job("09:00", "skipped")])["seconds"], 300)
        self.assertEqual(metrics.first_attempt(self.RUN, [job("05:00"), job("02:00", "cancelled")])["conclusion"], "cancelled")


class Gates(unittest.TestCase):
    def test_gates_of_finds_the_step(self):
        def jobs(*steps):
            return [{"name": "core", "steps": [{"name": "build", "conclusion": "success"}]}, {"name": "no steps"},
                    {"name": "klipper", "steps": [{"name": n, "conclusion": c} for n, c in steps]}]
        self.assertEqual(metrics.gates_of(jobs(("build", "failure"), ("the gates of stage 1", "success"))), "success")
        self.assertEqual(metrics.gates_of(jobs(("the gates of stage 1", "failure"))), "failure")
        self.assertIsNone(metrics.gates_of(jobs(("build", "success"))))


    def test_built_of_reads_the_gates_from_the_text_without_running_it(self):
        text = ("import not_there\nraise SystemExit(3)\n"
                "# number, what, whether it is built\nGATES = (\n    (1, 'a', True),\n    (2, 'b', False),\n    (3, 'c', True),\n)\n")
        self.assertEqual(metrics.built_of(text), [1, 3])
        self.assertEqual(metrics.built_of("OTHER = 1\n"), [])

    def test_built_at_reads_the_file_of_that_commit(self):
        real = metrics.git
        self.addCleanup(setattr, metrics, "git", real)
        for listed, want in (("100644 blob x\ttools/stage1_gates.py\n", [2]), ("", [])):
            def git(*args):
                if args[0] == "ls-tree":
                    self.assertEqual(args[1], "c1")
                    return listed
                self.assertEqual(args, ("show", "c1:tools/stage1_gates.py"))
                return "GATES = ((1, 'a', False), (2, 'b', True))\n"
            metrics.git = git
            self.assertEqual(metrics.built_at("c1"), want)
        metrics.git = real
        with self.assertRaisesRegex(RuntimeError, "git fetch origin main"):
            metrics.built_at("0" * 40)

    def test_built_of_sees_gates_with_a_type_annotation(self):
        self.assertEqual(metrics.built_of("GATES: tuple = ((1, 'a', True), (2, 'b', False))\n"), [1])
        self.assertEqual(metrics.built_of("GATES: tuple\n"), [])

    def test_a_run_that_could_not_start_is_passed_over(self):
        runs = [{"id": 0, "conclusion": "startup_failure"}, {"id": 1, "conclusion": "failure"}]
        self.assertEqual(metrics.latest_run(runs)["id"], 1)

    def test_a_cancelled_run_is_passed_over(self):
        runs = [{"id": i, "conclusion": c} for i, c in enumerate(("cancelled", "failure", "success"))]
        self.assertEqual(metrics.latest_run(runs)["id"], 1)
        with self.assertRaisesRegex(RuntimeError, "cancelled"):
            metrics.latest_run(runs[:1])


class Collect(unittest.TestCase):
    def test_a_known_pull_request_is_kept_and_a_new_one_is_read(self):
        def gh(*args):
            url = args[1]
            if args[0] == "pr" and args[-1] == "mergeCommit":   # only for an entry without its count
                self.assertIn(args[2], ("10", "11"))
                return {"mergeCommit": {"oid": "c12"}}
            if args[0] == "pr":
                if args[2] == "14":
                    return {"mergedAt": "x", "headRefName": "busy", "body": ""}
                if args[2] == "13":
                    raise RuntimeError("gh pr view 13: Could not resolve to a PullRequest with the number of 13.")
                self.assertEqual(args[2], "12")   # 11 is not fetched again
                return {"createdAt": "2026-12-29T01:00:00Z", "mergedAt": "2026-12-29T01:09:00Z", "additions": 1, "deletions": 2,
                        "commits": [{"authoredDate": "2026-12-29T00:50:00Z"}, {"authoredDate": "2026-12-29T00:30:00Z"}],
                        "headRefName": "x", "body": "text\n\nReview-rounds: 2\nFull-checks: 3, 1 passed\n", "mergeCommit": {"oid": "c12"}}
            if url.endswith("/commits/c12"):
                return {"parents": [{"sha": "c11"}]}
            if url.endswith("?ref=c11"):
                return {"content": base64.b64encode(Changes.HEAD.encode()).decode()}
            if "plan.json" in url:
                self.assertTrue(url.endswith("?ref=c12"))
                return {"content": base64.b64encode(json.dumps({"first_card": 1, "steps": [{"id": "P1", "what": "x", "kind": "repair", "cards": [2],
                                                                                            "findings": ["F1"]}]}).encode()).decode()}
            if "engine_model.json" in url:
                self.assertTrue(url.endswith("?ref=c12"))
                return {"content": base64.b64encode(b'{"programs": 7, "wrong": {"import": 2}, "known": {"import: F1 rrf": 2, "import reports: F1 any": 1, "rewrite lines: F2 any": 4}}').decode()}
            if "/contents/" in url:
                self.assertTrue(url.endswith("?ref=c12"))
                return {"content": base64.b64encode(FINDINGS.encode()).decode()}
            if url.endswith("/rulesets"):
                return [{"id": 1, "enforcement": "active"}, {"id": 2, "enforcement": "disabled"}]
            if url.endswith("/rulesets/1"):
                return {"rules": [{"type": "required_status_checks", "parameters": {"required_status_checks": [{"context": "core"}]}}]}
            if "/jobs" in url:
                return {"jobs": [job("05:00") | {"name": "core", "steps": [{"name": "the gates of stage 1", "conclusion": "success"}]}]}
            if "branch=main" in url:
                return {"workflow_runs": [FirstAttempt.RUN | {"id": 6, "conclusion": "cancelled", "head_sha": "c" * 40},
                                          FirstAttempt.RUN | {"id": 7}]}
            return {"workflow_runs": [FirstAttempt.RUN | {"id": 7} | ({"status": "in_progress"} if "busy" in url else {})]}

        def git(*args):
            self.assertTrue(any("b" * 40 in a for a in args), args)
            return "GATES = ((1, 'a', True), (2, 'b', False))\n" if args[0] == "show" else "100644 blob x\n"
        self.addCleanup(setattr, metrics, "git", getattr(metrics, "git", None))
        metrics.git = git
        real, metrics.gh = metrics.gh, gh
        try:
            got = metrics.collect([{"pr": n} for n in (14, 13, 12, 11)], {"11": {"kept": True, "open_defects": 4, "engine": "saved", "plan": "saved"}, "10": {"kept": True}})
        finally:
            metrics.gh = real
        self.assertEqual(list(got["pull_requests"]), ["10", "11", "12"])
        changed = {"found": ["F1", "F2", "F4", "F5"], "fixed": ["F4"], "engine": {"programs": 7, "wrong": {"import": 2}, "findings": {"F1": 3, "F2": 4}},
                   "plan": [{"id": "P1", "kind": "repair", "findings": ["F1"]}]}
        self.assertEqual(got["pull_requests"]["10"], {"kept": True, "open_defects": 1} | changed)
        self.assertEqual(got["pull_requests"]["11"], changed | {"kept": True, "open_defects": 4, "engine": "saved", "plan": "saved"})
        self.assertEqual({k: got["pull_requests"]["12"][k] for k in ("found", "fixed", "engine", "plan", "full_checks")},
                         changed | {"full_checks": {"run": 3, "passed": 1}})
        self.assertEqual(got["pull_requests"]["12"]["open_defects"], 1)
        new = got["pull_requests"]["12"]
        self.assertEqual((new["first_commit"], new["review_rounds"], len(new["runs"])), ("2026-12-29T00:30:00Z", 2, 1))
        self.assertEqual(got["required_checks"], ["core"])
        self.assertEqual(got["main_ci"]["gates"], "success")
        self.assertEqual((got["main_ci"]["commit"], got["main_ci"]["built"]), ("b" * 12, [1]))


class Changes(unittest.TestCase):
    HEAD = "| ID | Kind | What | Where | Evidence | State |\n|---|---|---|---|---|---|\n"

    def log(self, *rows):
        return self.HEAD + "".join(f"| {i} | {kind} | a | `x` | reproduced | {state} |\n" for i, kind, state in rows)

    def test_new_defects_are_found_and_newly_fixed_ones_are_fixed(self):
        before = self.log(("F1", "defect", "open"), ("F2", "defect", "fixed, #1"), ("F3", "gap", "open"), ("F4", "defect", "open"))
        after = self.log(("F1", "defect", "fixed, #2"), ("F2", "defect", "fixed, #1"), ("F3", "gap", "fixed, #2"),
                         ("F4", "defect", "disabled"), ("F10", "defect", "open"), ("F9", "defect", "fixed, #2"), ("F11", "test", "open"))
        self.assertEqual(metrics.changes(before, after), {"found": ["F9", "F10"], "fixed": ["F1", "F9"]})
        self.assertEqual(metrics.changes(None, after), {"found": None, "fixed": None})   # the log began here

    def test_read_from_the_merge_and_its_first_parent(self):
        def gh(*args):
            url = args[1]
            if url.endswith("/commits/m"):
                return {"parents": [{"sha": "p1"}, {"sha": "p2"}]}
            if url.endswith("?ref=p1"):
                if self.gone:
                    raise RuntimeError(f"gh api x: gh: {self.gone}")
                return {"content": base64.b64encode(self.log().encode()).decode()}
            self.assertTrue(url.endswith("?ref=m"), url)
            return {"content": base64.b64encode(self.log(("F1", "defect", "open")).encode()).decode()}
        real, metrics.gh = metrics.gh, gh
        self.addCleanup(setattr, metrics, "gh", real)
        self.gone = None
        self.assertEqual(metrics.defect_changes("m"), {"found": ["F1"], "fixed": []})
        self.gone = "Not Found (HTTP 404)"
        self.assertEqual(metrics.defect_changes("m"), {"found": None, "fixed": None})
        self.gone = "HTTP 502"
        with self.assertRaises(RuntimeError):
            metrics.defect_changes("m")

    def test_the_count_of_full_checks_is_read_exactly(self):
        for body, want in (("a\n\nReview-rounds: 2\nFull-checks: 12, 3 passed\n", {"run": 12, "passed": 3}),
                           ("Full-checks: 0, 0 passed\r\n", {"run": 0, "passed": 0}), ("no line", None),
                           ("Full-checks: 3, 1 passed or so\n", None), ("see Full-checks: 3, 1 passed\n", None)):
            self.assertEqual(metrics.full_checks(body), want, body)


class Gh(unittest.TestCase):
    def test_a_gh_that_hangs_is_given_up(self):
        def run(cmd, **kw):
            self.assertEqual(kw["timeout"], metrics.GH_TIMEOUT)
            raise metrics.subprocess.TimeoutExpired(cmd, kw["timeout"])
        real, metrics.subprocess.run = metrics.subprocess.run, run
        self.addCleanup(setattr, metrics.subprocess, "run", real)
        with self.assertRaisesRegex(RuntimeError, "no answer"):
            metrics.gh("api", "x")


class Numbers(unittest.TestCase):
    """A card does not know the number of its own pull request: its record holds null until the next card collects."""

    def unnumbered(self):
        """Card #12 is done in this very pull request: no number on the board, null in the record."""
        d = data()
        d["board"][1].update(state="done", pr=None)
        d["cards"].append({"issue": 12, "pr": None, "escaped": []})
        return d

    def test_one_record_without_a_number_is_accepted(self):
        d = self.unnumbered()
        self.assertEqual(metrics.problems(d), [])
        again = data()
        again["cards"].append({"issue": 10, "pr": None, "escaped": []})   # a second pull request of a recorded issue
        self.assertEqual(metrics.problems(again), [])
        self.assertIn("| #12 | not known yet |  | not known |", metrics.render(d))
        self.assertEqual(figure(d, "Cards not in")[0], "card #12 (pull request not known yet)")
        self.assertNotIn("None", metrics.render(d) + metrics.render_plan(d))
        d["cards"].append({"issue": 20, "pr": 20})   # an earlier card that was not collected is still refused
        self.assertEqual(metrics.problems(d), [f"{metrics.GITHUB} lacks #20, card #12: run tools/metrics.py collect"])

    def test_two_records_without_a_number_are_a_problem(self):
        d = self.unnumbered()
        d["cards"].append({"issue": 14, "pr": None})
        self.assertEqual(metrics.problems(d),
                         ["cards #12, #14 have no pull request number and only one may: run tools/metrics.py collect, "
                          f"and type into {metrics.RECORDS} the number of one that it does not find"])

    def test_a_done_row_needs_a_record_not_a_number(self):
        d = data()
        d["board"][0].update(pr=None)
        self.assertEqual(metrics.problems(d), [])
        d["cards"][0]["issue"] = 9
        self.assertEqual(metrics.problems(d), [f"card #10 is done but has no entry in {metrics.RECORDS}"])
        d = self.unnumbered()
        d["board"][1]["pr"] = 13   # a row that gives a number must give the record's
        self.assertEqual(metrics.problems(d), [f"card #12 (#13) is done but has no entry in {metrics.RECORDS}"])

    def test_a_finding_is_fixed_with_the_number_of_its_card(self):
        d = self.unnumbered()
        d["engine_model"]["known"] = {}
        for note, good in (("fixed, #12", True), ("fixed, #10", False), ("fixed, #11", False), ("fixed, #14", False)):
            d["findings"][0].update(state="fixed", note=note)   # #10 and its #11 only measured
            self.assertEqual([p for p in metrics.problems(d) if p.startswith("F1 ")] == [], good, note)
        d["plan"]["steps"][1]["cards"], d["cards"] = [12], d["cards"][:1]   # no record of #12: nothing of it counts
        d["findings"][0].update(note="fixed, #12")
        self.assertTrue(any(p.startswith("F1 is in the plan") for p in metrics.problems(d)))

    def test_full_checks_reads_both_forms(self):
        for body, want in (("Full-checks: 4, 2 passed\n", {"run": 4, "passed": 2}),
                           ("Full-checks: 4, 2 passed, 1 on a machine that was not ready\r\n", {"run": 4, "passed": 2, "not_ready": 1}),
                           ("Full-checks: 4, 2 passed, 1 on a slow machine\n", None)):
            self.assertEqual(metrics.full_checks(body), want, body)
        d = data()
        d["github"]["pull_requests"]["11"]["full_checks"] = {"run": 4, "passed": 2}
        self.assertIn("| 0 | 4, 2 passed |", metrics.render(d))
        d["github"]["pull_requests"]["11"]["full_checks"]["not_ready"] = 1
        self.assertIn("| 0 | 4, 2 passed, 1 on a machine that was not ready |", metrics.render(d))

    def closed(self, closed_at, merged):
        """`metrics.gh` for an issue closed at `closed_at`, named by the pull requests of `merged`, {number: when}."""
        def gh(*args):
            if args[:2] == ("issue", "view"):
                self.assertIn("closedAt", args[4].split(","))
                return {"url": "u/issues/1", "closedAt": closed_at,
                        "closedByPullRequestsReferences": [{"number": n, "url": f"u/pull/{n}"} for n in merged]}
            return {"mergedAt": merged[int(args[2])]}
        real, metrics.gh = metrics.gh, gh
        self.addCleanup(setattr, metrics, "gh", real)

    def test_the_pull_request_that_closed_the_issue_is_the_last_merged_by_then(self):
        # neither the lowest number nor the highest: 30 closed the issue, 20 was merged before it, 40 long after
        self.closed("2026-08-01T20:10:42Z", {20: "2026-07-01T00:00:00Z", 30: "2026-08-01T20:10:41Z", 40: "2026-09-04T06:57:59Z"})
        self.assertEqual(metrics.closed_by(1, set()), 30)
        self.assertEqual(metrics.closed_by(1, {30}), 20)   # another record of the issue holds 30
        self.closed("2026-08-01T20:10:42Z", {40: "2026-09-04T06:57:59Z"})
        self.assertIsNone(metrics.closed_by(1, set()))

    def test_an_open_issue_has_no_closing_pull_request(self):
        self.closed(None, {30: "2026-08-01T20:10:41Z"})
        self.assertIsNone(metrics.closed_by(1, set()))

    def test_a_number_goes_into_one_line_only(self):
        line = '{"issue": 12, "pr": null, "escaped": []}'
        self.assertEqual(metrics.with_numbers(f"{line}\n{line}\n", {12: 13}), line.replace("null", "13") + f"\n{line}\n")

    def test_a_number_that_cannot_be_written_is_an_error(self):
        with self.assertRaisesRegex(RuntimeError, "type it there"):
            metrics.with_numbers('{"pr": null, "issue": 12}', {12: 13})

    def test_collect_fills_in_the_number(self):
        repo = "https://github.com/o/r"
        refs = {12: [(repo, 13), (repo, 15), ("https://github.com/o/other", 99)],   # 15 is open, 99 is not of here
                14: [(repo, 16)],   # closed without a merge
                10: [(repo, 11), (repo, 17)]}   # 11 is the first record's, 17 the second's
        merged = {13: "2026-12-29T01:09:00Z", 15: None, 16: None, 11: "x", 17: "2026-12-30T00:00:00Z"}
        known = {"opened": "2026-12-29T01:00:00Z", "merged": "2026-12-29T01:25:00Z", "open_defects": 1, "found": [], "engine": None}

        def gh(*args):
            if args[:2] == ("issue", "view"):
                self.assertEqual(args[3:], ("--json", "closedByPullRequestsReferences,url,closedAt"))
                n = int(args[2])
                return {"url": f"{repo}/issues/{n}", "closedAt": "2026-12-30T00:00:00Z", "closedByPullRequestsReferences":
                        [{"number": number, "url": f"{at}/pull/{number}"} for at, number in refs[n]]}
            if args[0] == "pr" and args[-1] == "mergedAt":
                return {"mergedAt": merged[int(args[2])]}
            if args[0] == "pr":
                fetched.append(args[2])
                return {"mergedAt": None}
            if "branch=main" in args[1]:
                return {"workflow_runs": [FirstAttempt.RUN | {"id": 7}]}
            return {"jobs": []} if "/jobs" in args[1] else []

        text = ('{\n "cards": [\n'
                '  {"issue": 10, "pr": 11, "review_rounds": 2, "escaped": []},\n'
                '  {"issue": 10, "pr": null, "escaped": []},\n'
                '  {"issue": 12, "pr": null, "escaped": ["F1"]},\n'
                '  {"issue": 14, "pr": null, "escaped": []}\n'
                ' ]\n}\n')
        fetched = []
        with tempfile.TemporaryDirectory() as root:
            records = Path(root) / metrics.RECORDS
            records.parent.mkdir(parents=True)
            records.write_text(text)
            (Path(root) / metrics.GITHUB).write_text(json.dumps({"pull_requests": {"11": known}}))
            saved = metrics.ROOT, metrics.load, metrics.gh, metrics.git
            metrics.ROOT, metrics.load, metrics.gh, metrics.git = Path(root), data, gh, lambda *args: ""
            try:
                with redirect_stderr(io.StringIO()) as err:
                    self.assertEqual(metrics.main(["collect"]), 0, err.getvalue())
            finally:
                metrics.ROOT, metrics.load, metrics.gh, metrics.git = saved
            self.assertEqual(records.read_text(), text.replace('10, "pr": null', '10, "pr": 17').replace('12, "pr": null', '12, "pr": 13'))
        self.assertEqual(sorted(fetched), ["13", "17"])   # the numbers just found are collected in the same run


class Messages(unittest.TestCase):
    def test_collect_ends_in_a_message_not_a_traceback(self):
        def hangs(cmd, **kw):
            raise metrics.subprocess.TimeoutExpired(cmd, kw["timeout"])

        def broken(cmd, **kw):
            text = "100644 blob x\n" if cmd[1] == "ls-tree" else "GATES = (\n"
            return metrics.subprocess.CompletedProcess(cmd, 0, text, "")

        real = metrics.subprocess.run
        self.addCleanup(setattr, metrics.subprocess, "run", real)
        collect = metrics.collect
        self.addCleanup(setattr, metrics, "collect", collect)
        metrics.collect = lambda cards, known: metrics.built_at("c" * 40)
        tmp = tempfile.TemporaryDirectory()   # a `collect` that does not fail writes its files
        self.addCleanup(tmp.cleanup)
        self.addCleanup(setattr, metrics, "ROOT", metrics.ROOT)
        metrics.ROOT = Path(tmp.name)
        (metrics.ROOT / metrics.RECORDS).parent.mkdir(parents=True)
        (metrics.ROOT / metrics.RECORDS).write_text('{"cards": []}')
        for run, said in ((hangs, "git ls-tree: no answer"), (broken, "tools/stage1_gates.py at cccccccccccc cannot be read")):
            metrics.subprocess.run = run
            with redirect_stderr(io.StringIO()) as err:
                self.assertEqual(metrics.main(["collect"]), 2)
            self.assertIn(said, err.getvalue())


class Problems(unittest.TestCase):
    def one(self, change, text):
        d = data()
        self.assertEqual(metrics.problems(d), [])
        change(d)
        found = metrics.problems(d)
        self.assertEqual(len(found), 1, found)
        self.assertIn(text, found[0])

    def test_a_missed_target_is_not_a_problem(self):
        self.assertEqual(metrics.problems(data()), [])

    def test_records_that_disagree_are_refused(self):
        self.one(lambda d: d["cards"].clear(), "has no entry")
        self.one(lambda d: d["cards"][0].update(review_rounds=0), "review_rounds")
        self.one(lambda d: d["cards"][0].update(review_rounds=True), "review_rounds")
        self.one(lambda d: d["cards"][0].update(escaped=["F99"]), "F99")
        self.one(lambda d: d["cards"].append(dict(d["cards"][0])), "twice")
        self.one(lambda d: d["findings"].append(dict(d["findings"][0])), "F1 is used twice")
        self.one(lambda d: d["findings"][3].update(note="fixed"), "without a pull request")
        self.one(lambda d: d["findings"][0].update(state="opne"), "unknown state")
        self.one(lambda d: (d["board"][0].update(pr=None), d["cards"].clear()), "is done but has no entry")
        self.one(lambda d: d["board"][1].update(state="soon"), "unknown state")
        self.one(lambda d: (d["board"].extend([{"issue": i, "state": "running", "pr": None} for i in (13,)]),
                            d["plan"]["steps"][1]["cards"].append(13)), "more than one")
        self.one(lambda d: d["board"].append(dict(d["board"][0])), "on the board twice")
        self.one(lambda d: d["findings"][0].update(kind="Defect"), "unknown kind")
        self.one(lambda d: d["cards"].extend({"issue": i, "pr": i} for i in (20, 21)), "lacks #20, #21")
        self.one(lambda d: d["cards"].append(d["cards"][0] | {"issue": 9}), "two cards")
        self.one(lambda d: d["cards"][0].pop("review_rounds"), "without its review rounds")

    def test_one_card_may_be_missing_from_the_github_data(self):
        d = data()
        d["cards"].append({"issue": 20, "pr": 20})
        self.assertEqual(metrics.problems(d), [])

    def test_the_status_page_stays_short(self):
        self.one(lambda d: d.update(status_lines=61), "61 lines")


class Rows(unittest.TestCase):
    def test_a_card_without_an_issue_is_read(self):
        board = "| Card | What | State |\n|---|---|---|\n| - | new | next |\n|-|-|-|\n"
        self.assertEqual(metrics.board(board), [{"issue": None, "state": "next", "pr": None}])
        self.assertEqual(metrics.unread(board, metrics.CARD), [])
        d = data()
        d["board"] = metrics.board("| - | a | waits |\n| - | b | blocked |\n")
        self.assertEqual(metrics.problems(d), [])
        d["board"] = metrics.board("| - | a | done, #11 |\n")
        self.assertIn("without an issue", "".join(metrics.problems(d)))

    def test_a_row_that_would_be_skipped_is_named(self):
        self.assertEqual(metrics.unread(FINDINGS, r"F\d+"), [])
        for row in ("| **F9** | defect | a | b | reproduced | open |", "| [F9](x) | defect | a | b | reproduced | open |",
                    "F9 | defect | a | b | reproduced | open |", "| F9 | defect | open |", "| F9 | defect | a | b | c | d | open |"):
            self.assertEqual(metrics.unread(FINDINGS + row + "\n", r"F\d+"), [row[:60]])

    def test_a_requirement_row_that_would_be_skipped_is_named(self):
        self.assertEqual(metrics.unread(SYSTEM, metrics.ITEM), [])
        for row in ("| REQ-5 | a | b | | | F1 |", "| REQ-05 | a | b | | F1 |"):
            self.assertEqual(metrics.unread(SYSTEM + row + "\n", metrics.ITEM), [row])


class Page(unittest.TestCase):
    def test_check_refuses_an_edited_page_and_write_restores_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            real, metrics.ROOT = metrics.ROOT, Path(tmp)
            load, metrics.load = metrics.load, data
            try:
                (Path(tmp) / "docs").mkdir()
                with redirect_stderr(io.StringIO()):
                    self.assertEqual(metrics.main(["check"]), 1)
                    self.assertEqual(metrics.main(["write"]), 0)
                    self.assertEqual(metrics.main(["check"]), 0)
                    page = Path(tmp) / metrics.PAGE
                    page.write_text(page.read_text(encoding="utf-8").replace("1 (F1)", "0"), encoding="utf-8")
                    self.assertEqual(metrics.main(["check"]), 1)
            finally:
                metrics.ROOT, metrics.load = real, load


if __name__ == "__main__":
    unittest.main()
