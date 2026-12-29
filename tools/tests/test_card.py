"""tools/card.py must refuse a step whose condition is not met."""

import importlib.util
import io
import json
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("card", ROOT / "tools/card.py")
card = importlib.util.module_from_spec(spec)
spec.loader.exec_module(card)

HEAD = "e23760635c67d803a40722173f4d0802440a649d"
GREEN = {"name": "core", "status": "COMPLETED", "conclusion": "SUCCESS"}


def pr(**change):
    return {"state": "OPEN", "headRefOid": HEAD, "headRefName": "card/1-x", "baseRefName": "main", "body": "text", "mergeStateStatus": "CLEAN",
            "statusCheckRollup": [GREEN]} | change


class Start(unittest.TestCase):
    BOARD = [{"issue": 1, "state": "next"}, {"issue": 2, "state": "waits"}, {"issue": 3, "state": "done"}]

    def test_only_a_card_whose_turn_it_is(self):
        self.assertIsNone(card.may_start(self.BOARD, 1))
        for issue, why in ((2, "waits"), (3, "done"), (9, "not on the board")):
            self.assertIn(why, card.may_start(self.BOARD, issue))

    def test_not_beside_a_running_card(self):
        self.assertIn("#5 is running", card.may_start(self.BOARD + [{"issue": 5, "state": "running"}], 1))


class Checks(unittest.TestCase):
    def test_states(self):
        running = {"name": "image", "status": "IN_PROGRESS", "conclusion": ""}
        failed = {"name": "docs", "status": "COMPLETED", "conclusion": "FAILURE"}
        cancelled = {"name": "docs", "status": "COMPLETED", "conclusion": "CANCELLED"}
        skipped = {"name": "deploy", "status": "COMPLETED", "conclusion": "SKIPPED"}
        self.assertEqual(card.check_state([]), ("pending", []))
        self.assertEqual(card.check_state([GREEN, skipped]), ("passed", []))
        self.assertEqual(card.check_state([GREEN, running]), ("pending", ["image"]))
        self.assertEqual(card.check_state([running, failed]), ("failed", ["docs"]))
        self.assertEqual(card.check_state([cancelled]), ("failed", ["docs"]))
        queued = {"name": "core", "status": "QUEUED", "conclusion": "", "startedAt": "0001-01-01T00:00:00Z"}
        for pair in ([GREEN, queued], [queued, GREEN]):
            self.assertEqual(card.check_state(pair), ("pending", ["core"]))
        push = GREEN | {"conclusion": "FAILURE", "startedAt": "2026-01-01T00:00:00Z"}
        for pair in ([GREEN | {"startedAt": "2026-01-01T00:00:05Z"}, push], [push, GREEN]):
            self.assertEqual(card.check_state(pair), ("failed", ["core"]))
        self.assertEqual(card.check_state([{"context": "bot", "state": "PENDING"}]), ("pending", ["bot"]))
        self.assertEqual(card.check_state([{"context": "bot", "state": "SUCCESS"}]), ("passed", []))


class Merge(unittest.TestCase):
    def test_the_accepted_green_commit_merges(self):
        self.assertEqual(card.may_merge(pr(), HEAD[:7], True), [])

    def test_everything_else_is_refused(self):
        for change, accepted, recorded, why in (
                ({}, "deadbee", True, "the review accepted"),
                ({}, "", True, "the review accepted"),
                ({}, HEAD[:3], True, "the review accepted"),
                ({}, HEAD, False, "no entry"),
                ({"state": "MERGED"}, HEAD, True, "merged"),
                ({"baseRefName": "stack/x"}, HEAD, True, "stack/x"),
                ({"statusCheckRollup": [GREEN | {"conclusion": "FAILURE"}]}, HEAD, True, "failed"),
                ({"mergeStateStatus": "BEHIND"}, HEAD, True, "BEHIND"),
                ({"statusCheckRollup": []}, HEAD, True, "none started")):
            found = card.may_merge(pr(**change), accepted, recorded)
            self.assertEqual(len(found), 1, found)
            self.assertIn(why, found[0])


class Description(unittest.TestCase):
    def test_needs_an_issue_and_test_output(self):
        self.assertEqual(card.body_problems("Closes #1\n\n## Test output\nok"), [])
        self.assertEqual(len(card.body_problems("text about #1")), 2)


class CleanUp(unittest.TestCase):
    def test_only_build_output_may_go(self):
        self.assertEqual(card.to_keep(["target/", "web/node_modules/", "web/dist-ci/", "sdk/ts/wasm/", "py/python/dry/_native.abi3.so"]), [])
        for path in (".env", ".stos/", "pkg/.env", "target/.env", "wasm/", "notes.md"):
            self.assertEqual(card.to_keep([path]), [path])


class Commands(unittest.TestCase):
    """The commands against a real temporary repository and a fake `gh`."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name).resolve()
        self.repo, self.calls, self.pr = base / "repo", [], None
        self.git("init", "-q", "--bare", "-b", "main", str(base / "origin"), cwd=base)
        self.git("clone", "-q", str(base / "origin"), str(self.repo), cwd=base)
        for path, text in ((card.metrics.STATUS, "| #1 | a | next |\n| #2 | b | waits |\n"),
                           (card.metrics.RECORDS, '{"cards": [{"issue": 1, "pr": 5}]}'), (".gitignore", ".env\ntarget/\n")):
            (self.repo / path).parent.mkdir(parents=True, exist_ok=True)
            (self.repo / path).write_text(text)
        self.git("add", "-A"); self.git("commit", "-q", "-m", "a"); self.git("push", "-q", "origin", "HEAD:main")
        real_out, real_root = card.out, card.ROOT
        self.addCleanup(lambda: (setattr(card, "out", real_out), setattr(card, "ROOT", real_root)))
        card.ROOT = self.repo

        def out(*cmd, cwd=None):
            if cmd[0] != "gh":
                return real_out(*cmd, cwd=cwd or card.ROOT)
            self.calls.append(cmd)
            if cmd[1:3] == ("pr", "merge"):
                self.pr["state"] = "MERGED"
            return json.dumps(self.pr) if cmd[1:3] == ("pr", "view") else "https://example.invalid/5"
        card.out = out

    def git(self, *args, cwd=None):
        cmd = ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", *args]
        return subprocess.run(cmd, cwd=cwd or self.repo, check=True, capture_output=True, text=True).stdout.strip()

    def run_card(self, *args):
        text = io.StringIO()
        with redirect_stdout(text), redirect_stderr(text):
            code = card.main(list(args))
        return code, text.getvalue()

    def started(self):
        self.assertEqual(self.run_card("start", "1", "x")[0], 0)
        tree = self.repo.parent / "repo-wt-x"
        (tree / "new").write_text("x")
        self.git("add", "new", cwd=tree); self.git("commit", "-q", "-m", "b", cwd=tree)
        self.git("push", "-q", "origin", "card/1-x", cwd=tree)
        self.pr = pr(headRefOid=self.git("rev-parse", "HEAD", cwd=tree))
        return tree

    def merge(self, *more):
        return self.run_card("merge", "5", "--accepted", self.pr["headRefOid"], "--rounds", "2", *more)

    def test_start(self):
        self.assertEqual(self.run_card("start", "2", "y")[0], 1)
        self.assertEqual(self.run_card("start", "1", "Bad/slug")[0], 1)
        self.git("branch", "card/1-taken")
        code, text = self.run_card("start", "1", "taken")
        self.assertEqual(code, 1)   # refused, not a git error
        self.assertIn("exists", text)
        tree = self.started()
        self.assertEqual(self.git("branch", "--show-current", cwd=tree), "card/1-x")
        self.assertEqual(self.run_card("start", "1", "x")[0], 1)

    def test_merge_names_the_commit_records_the_rounds_and_removes_build_output(self):
        tree = self.started()
        (tree / "target").mkdir(); (tree / "target/a").write_text("x")
        code, text = self.merge()
        self.assertEqual(code, 0, text)
        merge = next(c for c in self.calls if c[2] == "merge")
        self.assertEqual(merge[merge.index("--match-head-commit") + 1], self.pr["headRefOid"])
        self.assertIn("Review-rounds: 2", next(c for c in self.calls if c[2] == "edit")[-1])
        self.assertFalse(tree.exists())
        self.assertEqual(self.git("branch", "--list", "card/1-x"), "")

    def test_what_is_nowhere_else_is_kept_after_the_merge(self):
        for name in (".env", "untracked", "new"):
            with self.subTest(name):
                self.setUp()
                tree = self.started()
                (tree / name).write_text("mine")
                code, text = self.merge()
                self.assertEqual(code, 0)
                self.assertIn(f"it holds {name}", text)
                self.assertEqual((tree / name).read_text(), "mine")

    def test_a_commit_that_was_not_pushed_is_kept_even_beside_a_tag_of_the_same_name(self):
        tree = self.started()
        self.git("tag", "card/1-x", self.pr["headRefOid"])
        (tree / "more").write_text("x")
        self.git("add", "more", cwd=tree); self.git("commit", "-q", "-m", "c", cwd=tree)
        self.assertIn("other commits", self.merge()[1])
        self.assertTrue((tree / "more").exists())

    def test_a_refused_merge_calls_nothing(self):
        self.started()
        self.pr["statusCheckRollup"] = [GREEN | {"conclusion": "FAILURE"}]
        self.assertEqual(self.merge()[0], 1)
        self.pr["statusCheckRollup"] = [GREEN]
        self.assertEqual(self.merge("--rounds", "0")[0], 1)
        self.assertEqual({c[2] for c in self.calls}, {"view"})

    def test_open_needs_a_clean_checked_commit(self):
        tree = self.started()
        card.ROOT, body = tree, self.repo.parent / "body.md"
        body.write_text("Closes #1\n\n## Test output\nok\n")
        args = ("open", "--title", "t", "--body-file", str(body))
        self.assertIn("no stamp", self.run_card(*args)[1])
        stamps = self.repo / ".git/dry-checked"
        stamps.mkdir(); (stamps / self.pr["headRefOid"]).write_text("")
        (tree / "untracked").write_text("x")
        self.assertIn("uncommitted", self.run_card(*args)[1])
        self.assertEqual(self.calls, [])
        (tree / "untracked").unlink()
        self.assertEqual(self.run_card(*args)[0], 0)
        self.assertEqual(self.calls[0][1:3], ("pr", "create"))

    def test_wait_ends(self):
        for change, code in (({}, 0), ({"state": "CLOSED"}, 1), ({"mergeStateStatus": "DIRTY", "statusCheckRollup": []}, 1),
                             ({"statusCheckRollup": [GREEN | {"conclusion": "FAILURE"}]}, 1)):
            self.pr = pr(**change)
            self.assertEqual(self.run_card("wait", "5")[0], code, change)
        self.pr = pr(statusCheckRollup=[])
        self.assertIn("pending", self.run_card("wait", "5", "--minutes", "0")[1])


if __name__ == "__main__":
    unittest.main()
