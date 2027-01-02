"""tools/card.py must refuse a step whose condition is not met."""

import importlib.util
import io
import json
import os
import shutil
import subprocess
import tempfile
import time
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

    def test_a_card_without_an_issue_only_when_it_is_the_one_next(self):
        row = {"issue": None, "state": "next"}
        self.assertIsNone(card.may_start(self.BOARD[1:] + [row], None))
        for board, why in ((self.BOARD, "no card without an issue"),
                           (self.BOARD[1:] + [row | {"state": "waits"}], "'waits'"),
                           (self.BOARD[1:] + [row | {"state": "frozen"}], "'frozen'"),
                           (self.BOARD[1:] + [row, dict(row)], "without an issue is next"),
                           (self.BOARD[1:] + [row, row | {"state": "running"}], "without an issue is running"),
                           (self.BOARD + [row], "#1 is next"),
                           (self.BOARD[1:] + [row, {"issue": 5, "state": "running"}], "#5 is running")):
            self.assertIn(why, card.may_start(board, None) or "", board)

    def test_not_beside_another_card_that_is_next(self):
        for other in ({"issue": None, "state": "next"}, {"issue": 7, "state": "next"}, {"issue": None, "state": "running"}):
            self.assertIn("one card at a time", card.may_start(self.BOARD + [other], 1) or "", other)
        self.assertIsNone(card.may_start([{"issue": 1, "state": "running"}], 1))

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


class Answers(unittest.TestCase):
    def test_only_a_definite_answer_of_github_is_one(self):
        for text in ("gh pr view 5: HTTP 401: Bad credentials", "HTTP 403: API rate limit exceeded", "HTTP 404: Not Found",
                     "GraphQL: Could not resolve to a PullRequest with the number of 5. (repository.pullRequest)",
                     'no pull requests found for branch "x"', "To get started with GitHub CLI, please run:  gh auth login",
                     "You are not logged into any GitHub hosts."):
            self.assertTrue(card.DEFINITE.search(text), text)
        for text in ("read tcp 10.0.0.1:5->1.2.3.4:443: read: operation timed out", "http2: client connection lost",
                     "error connecting to api.github.com", "HTTP 502: Bad Gateway", "gh pr view 404: no answer in 60 s", "something new"):
            self.assertFalse(card.DEFINITE.search(text), text)

    def test_a_gh_that_hangs_is_given_up(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "gh").write_text("#!/bin/sh\nexec sleep 30\n")
            (Path(tmp) / "gh").chmod(0o755)
            saved = os.environ["PATH"], card.GH_TIMEOUT, card.GH_LAST
            os.environ["PATH"], card.GH_TIMEOUT, card.GH_LAST = f"{tmp}:{saved[0]}", 1, 0.2
            try:
                for timeout, most in ((None, 5), (0.2, 0.9)):   # a gh call has a limit of its own, a caller may give less
                    start = time.monotonic()
                    with self.assertRaisesRegex(RuntimeError, "no answer"):
                        card.out("gh", "pr", "view", "5", cwd=tmp, timeout=timeout)
                    self.assertLess(time.monotonic() - start, most)
                text = io.StringIO()
                card.GH_TIMEOUT, start = 30, time.monotonic()
                with redirect_stderr(text):
                    self.assertEqual(card.main(["wait", "5", "--minutes", "0"]), 2)   # the time limit of wait holds
                self.assertLess(time.monotonic() - start, 5)
                self.assertIn("could not be reached", text.getvalue())
            finally:
                os.environ["PATH"], card.GH_TIMEOUT, card.GH_LAST = saved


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
        # The machine these tests run on must not decide them.
        real_machine = getattr(card, "free_bytes", None), getattr(card, "load_now", None)
        self.addCleanup(lambda: (setattr(card, "free_bytes", real_machine[0]), setattr(card, "load_now", real_machine[1])))
        self.free, self.load = {}, (1.0, 10)   # free GiB by folder, 100 where not said; load and processors
        card.free_bytes = lambda path: self.free.get(Path(path), 100) << 30
        card.load_now = lambda: self.load

        self.fail = {}   # gh subcommand -> the errors its next calls raise

        def out(*cmd, cwd=None, timeout=None):
            if cmd[0] != "gh":
                return real_out(*cmd, cwd=cwd or card.ROOT)
            self.calls.append(cmd)
            if self.fail.get(cmd[2]) and (error := self.fail[cmd[2]].pop(0)):
                raise RuntimeError(error)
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

    def started(self, records=None):
        self.assertEqual(self.run_card("start", "1", "x")[0], 0)
        tree = self.repo.parent / "repo-wt-x"
        (tree / "new").write_text("x")
        if records:
            (tree / card.metrics.RECORDS).write_text(records)
        self.git("add", "new", card.metrics.RECORDS, cwd=tree); self.git("commit", "-q", "-m", "b", cwd=tree)
        self.git("push", "-q", "origin", "card/1-x", cwd=tree)
        self.pr = pr(headRefOid=self.git("rev-parse", "HEAD", cwd=tree))
        return tree

    def merge(self, *more):
        return self.run_card("merge", "5", "--accepted", self.pr["headRefOid"], "--rounds", "2", *more)

    def test_start_of_a_card_without_an_issue(self):
        (self.repo / card.metrics.STATUS).write_text("| Card | What | State |\n|---|---|---|\n| - | c | next |\n| #2 | b | waits |\n")
        self.git("commit", "-q", "-am", "board"); self.git("push", "-q", "origin", "HEAD:main")
        self.assertEqual(self.run_card("start", "1", "y")[0], 1)
        code, text = self.run_card("start", "-", "new-card")
        self.assertEqual(code, 0, text)
        self.assertEqual(self.git("branch", "--show-current", cwd=self.repo.parent / "repo-wt-new-card"), "card/new-card")

    def test_start_refuses_a_branch_that_is_on_origin(self):
        self.git("push", "-q", "origin", "HEAD:refs/heads/card/1-gone", "HEAD:refs/heads/x/card/1-y")
        code, text = self.run_card("start", "1", "gone")
        self.assertEqual(code, 1, text)
        self.assertIn("on origin", text)
        self.assertEqual(self.run_card("start", "1", "y")[0], 0)

    def test_wait_says_when_github_still_blocks_the_merge(self):
        self.pr = pr(mergeStateStatus="BLOCKED")
        code, text = self.run_card("wait", "5")
        self.assertEqual(code, 0)
        self.assertIn("still blocks the merge", text)
        self.pr = pr()
        self.assertNotIn("blocks", self.run_card("wait", "5")[1])

    def test_a_line_that_cannot_be_read_counts_as_a_run_without_a_pass(self):
        tree = self.started()
        log = Path(self.git("rev-parse", "--path-format=absolute", "--git-dir", cwd=tree)) / "card-checks.jsonl"
        good = json.dumps({"branch": "card/1-x", "result": "passed"})
        log.write_text(f'{good}\n{{"commit": "ab')
        (tree / "tools").mkdir()
        (tree / "tools/check_all.py").write_text("print('check_all: stamp written for abc')")
        card.ROOT = tree
        self.run_card("check")   # its line must not run into the half one
        (tree / "tools/check_all.py").unlink(); (tree / "tools").rmdir()
        with open(log, "ab") as f:
            f.write(b'"text"\n{}\n{"x": "\xff')
        card.ROOT = self.repo
        code, text = self.merge()
        self.assertEqual(code, 0, text)
        self.assertIn("Full-checks: 6, 2 passed", next(c for c in self.calls if c[2] == "edit")[-1])
        for n in (2, 4, 5, 6):
            self.assertIn(f"line {n} cannot be read", text)

    def test_what_git_status_does_not_show_is_kept_too(self):
        def hidden(tree, flag, name):
            self.git("update-index", flag, name, cwd=tree)
            (tree / name).write_text("mine")

        def env(tree, name):
            (tree / name).parent.mkdir(parents=True)
            (tree / name).write_text("mine")

        for name, make in ((".gitignore", lambda t: hidden(t, "--skip-worktree", ".gitignore")),
                           ("new", lambda t: hidden(t, "--assume-unchanged", "new")),
                           ("target/.env", lambda t: env(t, "target/.env")),
                           ("target/a/.env.local", lambda t: env(t, "target/a/.env.local"))):
            with self.subTest(name):
                self.setUp()
                tree = self.started()
                make(tree)
                code, text = self.merge()
                self.assertEqual(code, 0, text)
                self.assertIn(f"it holds {name}", text)
                self.assertEqual((tree / name).read_text(), "mine")

    def test_a_flag_without_an_edit_and_an_example_file_keep_nothing(self):
        tree = self.started()
        self.git("update-index", "--skip-worktree", "new", cwd=tree)
        self.git("update-index", "--assume-unchanged", ".gitignore", cwd=tree)
        (tree / "target").mkdir(); (tree / "target/.env.example").write_text("x")
        code, text = self.merge()
        self.assertEqual(code, 0, text)
        self.assertFalse(tree.exists(), text)

    def test_wait_tries_again_after_a_network_error_until_the_time_is_up(self):
        real = card.time.sleep
        self.addCleanup(setattr, card.time, "sleep", real)
        naps = []
        card.time.sleep = naps.append
        self.pr = pr()
        self.fail = {"view": ["error connecting to api.github.com"] * 2}
        code, text = self.run_card("wait", "5")
        self.assertEqual((code, len(naps), len(self.calls)), (0, 2, 3), text)
        self.fail, self.calls = {"view": ["error connecting to api.github.com"] * 2}, []
        code, text = self.run_card("wait", "5", "--minutes", "0")
        self.assertEqual((code, len(self.calls)), (2, 1))
        self.assertIn("could not be reached", text)
        self.fail, self.calls = {"view": ["HTTP 401: Bad credentials"]}, []
        code, text = self.run_card("wait", "5")
        self.assertEqual((code, len(self.calls)), (2, 1), text)

    def test_a_merge_that_fails_half_way_says_where_the_pull_request_stands(self):
        down = "error connecting to api.github.com"
        for fail, code, said in (({"view": [down]}, 2, "nothing was changed"),
                                 ({"edit": [down]}, 2, "is not merged, it is open"),
                                 ({"merge": [down]}, 2, "is not merged, it is open"),
                                 ({"merge": [down], "view": [None, down]}, 2, "not known")):
            with self.subTest(said=said, fail=fail):
                self.setUp()
                tree = self.started()
                self.fail = fail
                got, text = self.merge()
                self.assertEqual(got, code, text)
                self.assertIn(said, text)
                self.assertNotIn("#5 merged", text)
                self.assertTrue(tree.exists())

    def test_a_merge_that_happened_despite_the_error_is_finished(self):
        tree = self.started()
        real = card.out

        def out(*cmd, cwd=None, timeout=None):
            got = real(*cmd, cwd=cwd)
            if cmd[1:3] == ("pr", "merge"):
                raise RuntimeError("error connecting to api.github.com")
            return got
        card.out = out
        code, text = self.merge()
        self.assertEqual(code, 0, text)
        self.assertIn("#5 merged", text)
        self.assertFalse(tree.exists())

    def test_a_merge_of_another_commit_removes_nothing(self):
        tree = self.started()
        real, accepted = card.out, self.pr["headRefOid"]

        def out(*cmd, cwd=None, timeout=None):
            got = real(*cmd, cwd=cwd)
            if cmd[1:3] == ("pr", "merge"):
                self.pr["headRefOid"] = HEAD
            return got
        card.out = out
        code, text = self.run_card("merge", "5", "--accepted", accepted, "--rounds", "2")
        self.assertEqual(code, 2, text)
        self.assertIn("not the accepted commit", text)
        self.assertTrue(tree.exists())

    def test_each_check_leaves_a_line_and_the_merge_counts_them(self):
        tree = self.started()
        card.ROOT = tree
        log = Path(self.git("rev-parse", "--path-format=absolute", "--git-dir", cwd=tree)) / "card-checks.jsonl"
        (tree / "tools").mkdir()
        fake = tree / "tools/check_all.py"
        for body in ("print('FAIL     3s  core: fmt'); print('FAIL  docs: build'); raise SystemExit(1)",
                     "print('check_all: stamp written for abc')", "print('all passed, not clean')",
                     "raise SystemExit(2)", "import os, signal; os.kill(os.getpid(), signal.SIGKILL)"):
            fake.write_text(body)
            self.run_card("check")
        lines = [json.loads(x) for x in log.read_text().splitlines()]
        self.assertEqual([x["result"] for x in lines], ["failed", "passed", "no-stamp", "error", "stopped"])
        self.assertEqual([x["first_failed"] for x in lines], ["core: fmt", None, None, None, None])
        for x in lines:
            self.assertEqual((x["commit"], x["branch"]), (self.pr["headRefOid"], "card/1-x"))
            self.assertRegex(x["start"], r"^20\d\d-\d\d-\d\dT")
            self.assertIsInstance(x["seconds"], int)
        with open(log, "a") as f:
            f.write(json.dumps(lines[1] | {"branch": "other"}) + "\n")
        self.assertEqual(list(log.parent.glob("card-check.*.log")), [])
        fake.unlink(); (tree / "tools").rmdir()
        card.ROOT, self.pr["body"] = self.repo, "text\n\nFull-checks: 99, 99 passed\nReview-rounds: 9\n"
        code, text = self.merge()
        self.assertEqual(code, 0, text)
        self.assertEqual(next(c for c in self.calls if c[2] == "edit")[-1], "text\n\nReview-rounds: 2\nFull-checks: 4, 1 passed\n")

    def test_no_log_gives_no_count(self):
        self.started()
        self.pr["body"] = "text\nFull-checks: 3, 3 passed\n"
        self.assertEqual(self.merge()[0], 0)
        self.assertNotIn("Full-checks", next(c for c in self.calls if c[2] == "edit")[-1])

    UNNUMBERED = '{"cards": [{"issue": 1, "pr": null}]}'

    def test_merge_accepts_a_record_without_a_number_for_the_issue_it_closes(self):
        for body in ("Closes #1\n\ntext", "text\n\nfixes #1\n"):
            with self.subTest(body):
                self.setUp()
                self.started(self.UNNUMBERED)
                self.pr["body"] = body
                code, text = self.merge()
                self.assertEqual(code, 0, text)
                self.assertIn("#5 merged", text)

    def test_merge_refuses_when_the_issue_differs(self):
        self.started(self.UNNUMBERED)
        for body in ("Closes #2", "Closes #10", "text about #1", "it closes #1 not"):
            self.pr["body"] = body
            code, text = self.merge()
            self.assertEqual(code, 1, text)
            self.assertIn("no entry", text)
        self.assertEqual({c[2] for c in self.calls}, {"view"})
        self.assertIn("no entry", card.may_merge(pr(), HEAD, False)[0])

    def checked(self, output="check_all: stamp written for abc", code=0):
        """A card's tree whose check_all says `output`; -> the log of its checks."""
        if card.ROOT == self.repo:
            card.ROOT = self.started()
            (card.ROOT / "tools").mkdir()
        (card.ROOT / "tools/check_all.py").write_text(f"open('ran', 'a').write('x'); print({output!r}); raise SystemExit({code})")
        return Path(self.git("rev-parse", "--path-format=absolute", "--git-dir", cwd=card.ROOT)) / "card-checks.jsonl"

    def lines(self, log):
        return [json.loads(x) for x in log.read_text().splitlines()] if log.exists() else []

    def test_check_refuses_a_machine_that_is_not_ready(self):
        log = self.checked()
        temporary = Path(tempfile.gettempdir())
        for free, load, why in (({card.ROOT: 12}, (1.0, 10), f"12 GiB free in {card.ROOT}, at least 20 are needed"),
                                ({temporary: 19}, (1.0, 10), f"19 GiB free in {temporary}, at least 20 are needed"),
                                ({}, (25.0, 10), "load of the last minute 25.0 on 10 processors, it must be under 20"),
                                ({}, (20.0, 10), "it must be under 20")):
            self.free, self.load = free, load
            code, text = self.run_card("check")
            self.assertEqual(code, 1, text)
            self.assertIn(why, text)
        self.assertEqual((self.lines(log), (card.ROOT / "ran").exists(), (log.parent / "card-check.log").exists()), ([], False, False))
        for free, load in (({card.ROOT: 20, temporary: 20}, (19.9, 10)), ({}, (None, 10)), ({}, (99.0, None))):
            self.free, self.load = free, load
            code, text = self.run_card("check")
            self.assertEqual(code, 0, text)
        self.assertEqual([x["machine"] for x in self.lines(log)],
                         [{"free_gib": 20, "load": 19.9, "anyway": False}, {"free_gib": 100, "load": None, "anyway": False},
                          {"free_gib": 100, "load": 99.0, "anyway": False}])

    def test_the_figures_of_the_machine_can_be_read(self):
        for name in ("free_bytes", "load_now"):   # the ones setUp replaced
            spec.loader.exec_module(fresh := importlib.util.module_from_spec(spec))
            setattr(card, name, getattr(fresh, name))
        self.assertGreater(card.free_bytes(self.repo), 0)
        self.assertEqual(card.load_now()[1], os.cpu_count())
        real = os.getloadavg, card.shutil.disk_usage
        self.addCleanup(lambda: (setattr(os, "getloadavg", real[0]), setattr(card.shutil, "disk_usage", real[1])))
        os.getloadavg = lambda: (1.0, 5.0, 15.0)
        self.assertEqual(card.load_now()[0], 1.0)   # of the last minute
        card.shutil.disk_usage = lambda path: shutil._ntuple_diskusage(total=3, used=2, free=1)
        self.assertEqual(card.free_bytes(self.repo), 1)

        def none():
            raise OSError("no load average")
        os.getloadavg = none
        self.assertIsNone(card.load_now()[0])

    def naps(self, then):
        """`time.sleep` passes the time at once and calls `then` with the number of the nap."""
        real_sleep, real_clock, slept = time.sleep, time.monotonic, []
        self.addCleanup(lambda: (setattr(time, "sleep", real_sleep), setattr(time, "monotonic", real_clock)))

        def sleep(seconds):
            slept.append(seconds)
            then(len(slept))
        time.sleep, time.monotonic = sleep, lambda: real_clock() + sum(slept)
        return slept

    def test_check_waits_until_ready(self):
        log = self.checked()
        self.load = (25.0, 10)
        slept = self.naps(lambda n: setattr(self, "load", (25.0, 10) if n < 3 else (2.0, 10)))
        code, text = self.run_card("check", "--wait", "10")
        self.assertEqual((code, slept), (0, [30, 30, 30]), text)
        self.assertEqual(text.count("load of the last minute 25.0"), 1, text)
        self.assertEqual(self.lines(log)[0]["machine"], {"free_gib": 100, "load": 2.0, "anyway": False})
        self.load = (25.0, 10)
        slept.clear()
        time.sleep = lambda seconds: slept.append(seconds)
        code, text = self.run_card("check", "--wait", "2")   # the time is over
        self.assertEqual((code, len(slept)), (1, 4), text)
        self.assertIn("load of the last minute 25.0", text)
        self.assertEqual(len(self.lines(log)), 1)

    def test_check_starts_anyway_and_says_so_in_the_log(self):
        log = self.checked()
        self.free = {card.ROOT: 12}
        code, text = self.run_card("check", "--anyway")
        self.assertEqual(code, 0, text)
        self.free = {}
        self.assertEqual(self.run_card("check", "--anyway")[0], 0)
        self.assertEqual([x["machine"] for x in self.lines(log)],
                         [{"free_gib": 12, "load": 1.0, "anyway": True}, {"free_gib": 100, "load": 1.0, "anyway": False}])
        with self.assertRaises(SystemExit) as usage:
            self.run_card("check", "--anyway", "--wait", "1")
        self.assertEqual(usage.exception.code, 2)

    def test_a_full_disk_is_recorded(self):
        said = "error: failed to write: No space left on device (os error 28)"
        for output, code in ((said, 1), (said, 2), ("FAIL  core: test", 1), (said + "\ncheck_all: stamp written for abc", 0)):
            log = self.checked(output, code)
            self.run_card("check")
        self.assertEqual([x.get("disk_full") for x in self.lines(log)], [True, True, None, None])

    def test_a_full_disk_is_found_in_the_log_of_a_failed_step(self):
        full, gone = self.repo.parent / "step-03.log", self.repo.parent / "gone.log"
        full.write_text("error: [Errno 28] No space left on device\n" + "more\n" * 30)
        summary = "FAIL     3s  formal: mutations (format, run early)\n\nFAIL  formal: mutations (format, run early)  ({})\n    more"
        log = self.checked(summary.format(full), 1)
        self.run_card("check")
        self.checked(summary.format(gone), 1)
        self.assertEqual(self.run_card("check")[0], 1)
        full.write_text("more\n")
        self.checked(summary.format(full), 1)
        self.run_card("check")
        self.assertEqual([x.get("disk_full") for x in self.lines(log)], [True, None, None])

    def held_by_main(self):
        """Main holds card #1 without a number: it is merged and nothing has collected since."""
        (self.repo / card.metrics.RECORDS).write_text(self.UNNUMBERED)
        self.git("commit", "-q", "-am", "merged"); self.git("push", "-q", "origin", "HEAD:main")

    def test_merge_refuses_a_record_that_main_already_holds(self):
        self.held_by_main()
        self.started()
        for body in ("Fixes #1", "Closes #2\n\nFixes #1"):
            self.pr["body"] = body
            code, text = self.merge()
            self.assertEqual(code, 1, text)
            self.assertIn(f"it has no entry in {card.metrics.RECORDS}", text)
        self.assertEqual({c[2] for c in self.calls}, {"view"})

    def test_merge_accepts_the_next_card_beside_a_record_that_main_holds(self):
        for old in ("null", "9"):   # the next card's collect brought the number, or could not yet
            with self.subTest(old):
                self.setUp()
                self.held_by_main()
                self.started(f'{{"cards": [{{"issue": 1, "pr": {old}}}, {{"issue": 2, "pr": null}}]}}')
                self.pr["body"] = "Closes #2"
                code, text = self.merge()
                self.assertEqual(code, 0, text)

    def test_merge_asks_main_as_it_is_on_origin(self):
        self.started()
        self.pr["body"] = "Closes #1"
        other = self.repo.parent / "other"   # main moved on origin after this clone last saw it
        self.git("clone", "-q", str(self.repo.parent / "origin"), str(other), cwd=self.repo.parent)
        (other / card.metrics.RECORDS).write_text(self.UNNUMBERED)
        self.git("commit", "-q", "-am", "merged", cwd=other); self.git("push", "-q", "origin", "HEAD:main", cwd=other)
        branch = self.repo.parent / "repo-wt-x"
        (branch / card.metrics.RECORDS).write_text(self.UNNUMBERED)
        self.git("commit", "-q", "-am", "c", cwd=branch); self.git("push", "-q", "origin", "card/1-x", cwd=branch)
        self.pr["headRefOid"] = self.git("rev-parse", "HEAD", cwd=branch)
        self.assertEqual(self.merge()[0], 1)

    def test_a_line_with_a_machine_that_is_null_cannot_be_read(self):
        tree = self.started()
        log = Path(self.git("rev-parse", "--path-format=absolute", "--git-dir", cwd=tree)) / "card-checks.jsonl"
        log.write_text(json.dumps({"branch": "card/1-x", "result": "passed", "machine": None}) + "\n")
        code, text = self.merge()
        self.assertEqual(code, 0, text)
        self.assertIn("line 1 cannot be read", text)
        self.assertIn("Full-checks: 1, 0 passed", next(c for c in self.calls if c[2] == "edit")[-1])

    def test_the_line_of_the_merge_counts_the_machine(self):
        tree = self.started()
        log = Path(self.git("rev-parse", "--path-format=absolute", "--git-dir", cwd=tree)) / "card-checks.jsonl"
        ready, anyway = {"free_gib": 100, "load": 1.0, "anyway": False}, {"free_gib": 12, "load": 1.0, "anyway": True}
        runs = [{"result": "failed", "disk_full": True, "machine": ready}, {"result": "stopped", "machine": anyway},
                {"result": "failed", "machine": ready}, {"result": "failed"},   # a line of before
                {"result": "passed", "machine": anyway}, {"result": "passed"}]
        log.write_text("".join(json.dumps(r | {"branch": "card/1-x"}) + "\n" for r in runs))
        self.assertEqual(card.full_checks("card/1-x"), "Full-checks: 6, 2 passed, 2 on a machine that was not ready")
        self.assertEqual(card.metrics.full_checks(card.full_checks("card/1-x")), {"run": 6, "passed": 2, "not_ready": 2})
        log.write_text("".join(json.dumps(r | {"branch": "card/1-x"}) + "\n" for r in runs[2:]))
        self.assertEqual(card.full_checks("card/1-x"), "Full-checks: 4, 2 passed")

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
