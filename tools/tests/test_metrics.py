"""tools/metrics.py must compute the same figures from the same files, and refuse records that disagree."""

import copy
import base64
import importlib.util
import io
import tempfile
import unittest
from contextlib import redirect_stderr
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
                         "limits": {"broken": 7, "kept": 9, "honest": 1, "MISSED": 2, "false": 3, "guessed": 4},
                         "known": {"import: F1 klipper": 5, "verify MISSED: F1 rrf": 2}},
        "plan": {"start": {"at": "then", "differences": {"F1": 10}},
                 "steps": [{"id": "P0", "what": "measure", "cards": [10], "findings": []},
                           {"id": "P1", "what": "repair", "cards": [12], "findings": ["F1"]},
                           {"id": "P2", "what": "more files", "cards": [], "findings": [], "goal": "corpus"}]},
        "cards": [{"issue": 10, "pr": 11, "review_rounds": 2, "escaped": []}],
        "github": {"collected_at": "2026-12-29T10:00Z", "required_checks": ["core"],
                   "main_ci": {"commit": "a", "jobs": {"core": "success", "klipper (x)": "success", "z": "skipped"}},
                   "pull_requests": {"11": {"opened": "2026-12-29T01:00:00Z", "merged": "2026-12-29T01:25:00Z",
                                            "first_commit": "2026-12-29T00:45:00Z", "added": 10, "removed": 5, "open_defects": 2,
                                            "runs": [run("CI", 5), run("image", 22)]}}}}


def figure(d, name):
    return next(f[2:] for f in metrics.figures(d) if f[1].startswith(name))


class Plan(unittest.TestCase):
    def step(self, d, which):
        return next(s for s in metrics.plan(d) if s["id"] == which)

    def fixed(self, left):
        d = data()
        d["findings"][0]["state"], d["findings"][0]["note"] = "fixed", "fixed, #13"
        d["engine_model"]["known"] = {"import: F1 klipper": left} if left else {}
        d["board"][1].update(state="done", pr=13)
        d["cards"].append({"issue": 12, "pr": 13, "escaped": []})
        return d

    def test_the_steps_say_where_the_work_is(self):
        self.assertEqual([(s["id"], s["state"], s["start"], s["left"]) for s in metrics.plan(data())],
                         [("P0", "done", 0, 0), ("P1", "**now**", 10, 7), ("P2", "next", 0, 0)])

    def test_a_step_is_done_only_when_nothing_is_wrong_any_more(self):
        self.assertTrue(self.step(self.fixed(0), "P1")["done"])
        self.assertFalse(self.step(self.fixed(1), "P1")["done"])
        only_the_card = data()
        only_the_card["board"][1].update(state="done", pr=13)
        self.assertFalse(self.step(only_the_card, "P1")["done"])
        only_the_finding = self.fixed(0)
        only_the_finding["board"][1].update(state="running", pr=None)
        self.assertFalse(self.step(only_the_finding, "P1")["done"])

    def test_the_corpus_step_needs_files_and_slicers(self):
        d = data()
        d["corpus"] = [{"slicer": f"{s} 1", "printer_profile": "A"} for s in ("A", "B", "C") for _ in range(7)]
        self.assertTrue(self.step(d, "P2")["done"])
        d["corpus"] = d["corpus"][:14] * 2
        self.assertFalse(self.step(d, "P2")["done"])

    def test_fixed_with_wrong_answers_left_is_refused(self):
        self.assertEqual(metrics.plan_problems(self.fixed(0)), [])
        self.assertIn("F1 is marked fixed, but 3 answers", metrics.plan_problems(self.fixed(3))[0])
        self.assertTrue(any("F1 is marked fixed" in p for p in metrics.problems(self.fixed(3))))

    def test_what_no_step_repairs_is_refused(self):
        d = data()
        d["plan"]["steps"][1]["findings"] = []
        self.assertIn("F1 is an open defect", metrics.plan_problems(d)[0])
        d = data()
        d["engine_model"]["known"]["rewrite: F3 marlin"] = 1   # a gap, but it makes answers wrong
        self.assertIn("F3 is an open defect or makes", metrics.plan_problems(d)[0])
        d = data()
        d["plan"]["steps"][1]["cards"] = []
        self.assertIn("card #12 is next, but no step", metrics.plan_problems(d)[0])
        d = data()
        d["plan"]["steps"][2]["findings"] = ["F1", "F99"]
        self.assertEqual(metrics.plan_problems(d), ["F1 is in the plan more than once", "F99 is in the plan but not in docs/findings.md"])

    def test_the_page_shows_start_and_now(self):
        page = metrics.render_plan(data())
        self.assertIn("**Now:** P1, repair.", page)
        self.assertIn("10 at the start (then), 7 now (-3). By part: import 5, verify 2.", page)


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
            self.assertEqual(figure(d, "Change of that"), want)
        d["findings"], old["open_defects"] = [], 0
        self.assertEqual(figure(d, "Change of that"), ("+0", "below 0", True))   # none left is good as well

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
        self.assertFalse([f for f in metrics.figures(data()) if f[1].startswith("Change of that")])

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
            if "engine_model.json" in url:
                self.assertTrue(url.endswith("?ref=c12"))
                return {"content": base64.b64encode(b'{"known": {"import: F1 rrf": 2, "import reports: F1 any": 1, "rewrite lines: F2 any": 4}}').decode()}
            if "/contents/" in url:
                self.assertTrue(url.endswith("?ref=c12"))
                return {"content": base64.b64encode(FINDINGS.encode()).decode()}
            if url.endswith("/rulesets"):
                return [{"id": 1, "enforcement": "active"}, {"id": 2, "enforcement": "disabled"}]
            if url.endswith("/rulesets/1"):
                return {"rules": [{"type": "required_status_checks", "parameters": {"required_status_checks": [{"context": "core"}]}}]}
            if "/jobs" in url:
                return {"jobs": [job("05:00") | {"name": "core"}]}
            return {"workflow_runs": [FirstAttempt.RUN | {"id": 7} | ({"status": "in_progress"} if "busy" in url else {})]}
        real, metrics.gh = metrics.gh, gh
        try:
            got = metrics.collect([{"pr": n} for n in (14, 13, 12, 11)], {"11": {"kept": True, "open_defects": 4}, "10": {"kept": True}})
        finally:
            metrics.gh = real
        self.assertEqual(list(got["pull_requests"]), ["10", "11", "12"])
        changed = {"found": ["F1", "F2", "F4", "F5"], "fixed": ["F4"], "differences": {"import": 3, "rewrite": 4}}
        self.assertEqual(got["pull_requests"]["10"], {"kept": True, "open_defects": 1} | changed)
        self.assertEqual(got["pull_requests"]["11"], {"kept": True, "open_defects": 4} | changed)
        self.assertEqual({k: got["pull_requests"]["12"][k] for k in ("found", "fixed", "differences", "full_checks")},
                         changed | {"full_checks": {"run": 3, "passed": 1}})
        self.assertEqual(got["pull_requests"]["12"]["open_defects"], 1)
        new = got["pull_requests"]["12"]
        self.assertEqual((new["first_commit"], new["review_rounds"], len(new["runs"])), ("2026-12-29T00:30:00Z", 2, 1))
        self.assertEqual(got["required_checks"], ["core"])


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
        self.one(lambda d: d["board"][0].update(pr=None), "done without a pull request")
        self.one(lambda d: d["board"][1].update(state="soon"), "unknown state")
        self.one(lambda d: (d["board"].extend([{"issue": i, "state": "running", "pr": None} for i in (1,)]),
                            d["plan"]["steps"][1]["cards"].append(1)), "more than one")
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
