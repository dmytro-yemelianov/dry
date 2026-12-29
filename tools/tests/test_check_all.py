"""tools/check_all.py must follow the CI workflow, and the git hooks must refuse what they claim to."""

import importlib.util
import io
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("check_all", ROOT / "tools/check_all.py")
check_all = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_all)


def workflow(**jobs):
    return {"jobs": {name.replace("_", "-"): {"steps": steps} for name, steps in jobs.items()}}


class Plan(unittest.TestCase):
    def test_every_run_step_of_the_real_workflow_is_planned_or_reported(self):
        data = check_all.load_workflow(ROOT / check_all.WORKFLOW)
        jobs, skipped = check_all.plan(data)
        for job, body in data["jobs"].items():
            wanted = [s["name"] for s in body["steps"] if "run" in s and s["name"] != "gate summary"]
            reported = {what for what, _ in skipped}
            if job in reported:
                continue
            planned = [s["name"] for s in jobs[job]]
            self.assertEqual([n for n in wanted if f"{job}: {n}" not in reported], planned, job)

    def test_steps_keep_order_directory_and_environment(self):
        jobs, _ = check_all.plan(workflow(core=[
            {"uses": "actions/checkout"},
            {"name": "a", "run": "one", "working-directory": "py", "env": {"K": "v", "E": "${{ github.sha }}"}},
            {"name": "b", "run": "two"},
        ]))
        self.assertEqual([(s["name"], s["cmd"], s["dir"]) for s in jobs["core"]], [("a", "one", "py"), ("b", "two", ".")])
        self.assertEqual(check_all.step_env(jobs["core"][0], {"P": "1"}), {"P": "1", "K": "v"})

    def test_a_job_without_a_lane_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "brand-new"):
            check_all.plan(workflow(brand_new=[{"name": "a", "run": "true"}]))

    def test_an_expression_in_a_command_is_refused(self):
        with self.assertRaisesRegex(RuntimeError, "workflow expression"):
            check_all.plan(workflow(core=[{"name": "a", "run": "echo ${{ github.sha }}"}]))

    def verdicts(self, steps):
        jobs = {"core": [{"name": n, "cmd": c, "dir": ".", "env": {}, **more} for n, c, more in steps]}
        rows = []
        with tempfile.TemporaryDirectory() as logs, open(os.devnull, "w") as null:
            with redirect_stdout(null):
                check_all.run_lane(["core"], jobs, dict(os.environ), Path(logs), rows, check_all.threading.Lock())
        return [r[2] for r in rows]

    def test_a_failed_step_stops_its_job(self):
        steps = [("a", "true", {}), ("b", "false\ntrue", {}), ("c", "true", {})]
        self.assertEqual(self.verdicts(steps), ["PASS", "FAIL", "NOT RUN"])

    def test_a_step_ci_continues_after_does_not_hide_the_next(self):
        steps = [("a", "false", {"go_on": True}), ("b", "true", {})]
        self.assertEqual(self.verdicts(steps), ["FAIL", "PASS"])

    def test_a_missing_folder_is_a_failed_step(self):
        self.assertEqual(self.verdicts([("a", "true", {"dir": "no/such/folder"})]), ["FAIL"])

    def test_unsupported_workflow_features_are_refused_or_reported(self):
        step = {"name": "a", "run": "true"}
        with self.assertRaisesRegex(RuntimeError, "shell"):
            check_all.plan(workflow(core=[{**step, "shell": "python"}]))
        with self.assertRaisesRegex(RuntimeError, "defaults"):
            check_all.plan({**workflow(core=[step]), "defaults": {}})
        with self.assertRaisesRegex(RuntimeError, "OS uses an expression"):
            check_all.plan(workflow(core=[{**step, "env": {"OS": "${{ matrix.os }}"}}]))
        jobs, _ = check_all.plan({**workflow(core=[step]), "env": {"TOP": "1"}})
        self.assertEqual(jobs["core"][0]["env"], {"TOP": "1"})
        _, skipped = check_all.plan(workflow(core=[{"name": "scan", "uses": "x/scanner@v1"}]))
        self.assertEqual(skipped, [("core: scan", "is a GitHub action")])

    def test_two_rust_versions_are_refused(self):
        def job(v):
            return [{"uses": "dtolnay/rust-toolchain@x", "with": {"toolchain": v}}]
        self.assertEqual(check_all.toolchain(workflow(core=job("1.88.0"), wasm=job("1.88.0"))), "1.88.0")
        with self.assertRaises(RuntimeError):
            check_all.toolchain(workflow(core=job("1.88.0"), wasm=job("1.89.0")))


class Cheap(unittest.TestCase):
    def test_which_steps_of_the_real_workflow_run_first(self):
        jobs, _ = check_all.plan(check_all.load_workflow(ROOT / check_all.WORKFLOW))
        first, rest = check_all.cheap_first(jobs)
        self.assertEqual(sorted((j, s["name"]) for j, s in first), sorted([
            ("core", "fmt"), ("wasm", "fmt (the wasm binding)"),
            ("test-weakening", "the board, the findings and the metrics page agree"),
            ("test-weakening", "the system description names tests that run and findings that are open"),
            ("test-weakening", "every weakened test has a Test-change trailer"),
            ("python-sdk", "rust check (the binding) (format, run early)"),
            ("cloud", "check archived spike (wasm32) (format, run early)"),
            ("verify-runner", "rust check (the verify runner) (format, run early)")]))
        for job, step in first:
            if step["name"].endswith("early)"):
                self.assertEqual(step["cmd"], "cargo fmt --check")
        moved = {(j, s["name"]) for j, s in first}
        for job, steps in jobs.items():   # no step is lost, and a step only partly run first still runs whole
            self.assertEqual([s for s in steps if (job, s["name"]) not in moved], rest[job], job)

    def test_a_command_with_anything_more_is_not_cheap(self):
        for cmd in ("cargo fmt --check\ncargo test", "python3 tools/metrics.py check && cargo build",
                    "python3 tools/check_system.py --listed x", "cargo fmt"):
            first, rest = check_all.cheap_first({"core": [{"name": "a", "cmd": cmd, "dir": ".", "env": {}}]})
            self.assertEqual(len(rest["core"]), 1, cmd)


class Run(unittest.TestCase):
    """main() against a temporary repository and a made-up workflow."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name).resolve() / "repo"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        (self.repo / "a").write_text("a")
        self.git("add", "-A"); self.git("commit", "-qm", "a")
        saved = {n: getattr(check_all, n) for n in ("ROOT", "load_workflow", "toolchain", "prepare", "plan", "CHEAP")}
        self.addCleanup(lambda: [setattr(check_all, n, v) for n, v in saved.items()])
        check_all.ROOT = self.repo
        check_all.load_workflow = lambda path: {}
        check_all.toolchain = lambda workflow: "1"
        check_all.prepare = lambda tools, rust: dict(os.environ)
        check_all.CHEAP = check_all.re.compile(r".*# cheap")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
                               "-C", str(self.repo), *args], capture_output=True, text=True, check=True).stdout.strip()

    def check(self, core, docs=(), argv=()):
        jobs = {job: [{"name": n, "cmd": c, "dir": ".", "env": {}} for n, c in steps] for job, steps in (("core", core), ("docs", docs))}
        check_all.plan = lambda workflow: (jobs, [("lean", "needs Lean")])
        text = io.StringIO()
        with redirect_stdout(text), redirect_stderr(text):
            code = check_all.main(list(argv))
        return code, text.getvalue()

    def stamp(self):
        return (self.repo / ".git/dry-checked" / self.git("rev-parse", "HEAD")).is_file()

    def test_every_cheap_failure_is_listed_and_nothing_slow_starts(self):
        mark = self.repo.parent / "ran"
        code, text = self.check([("slow", f"touch '{mark}'"), ("one", "false # cheap"), ("good", "true # cheap")],
                                [("two", "false # cheap"), ("build", f"touch '{mark}'")])
        self.assertEqual(code, 1, text)
        for line in ("FAIL  core: one", "FAIL  docs: two", "NOT RUN  core: slow  (a cheap step failed)",
                     "NOT RUN  docs: build  (a cheap step failed)", "CI only  lean (needs Lean)", "4 of 5 steps did not pass"):
            self.assertIn(line, text)
        self.assertFalse(mark.exists())
        self.assertFalse(self.stamp())

    def test_all_steps_run_and_are_in_the_stamp(self):
        code, text = self.check([("slow", "true"), ("quick", "true # cheap")], [("build", "true")])
        self.assertEqual(code, 0, text)
        self.assertLess(text.index("core: quick"), text.index("core: slow"))
        stamp = check_all.json.loads((self.repo / ".git/dry-checked" / self.git("rev-parse", "HEAD")).read_text())
        self.assertEqual(stamp["steps"], ["core: quick", "core: slow", "docs: build"])

    def test_a_step_that_no_lane_takes_refuses_the_stamp(self):
        lanes = check_all.LANES
        self.addCleanup(setattr, check_all, "LANES", lanes)
        check_all.LANES = [["core"]]
        code, text = self.check([("quick", "true # cheap")], [("lost", "true")])
        self.assertEqual(code, 1, text)
        self.assertFalse(self.stamp())

    def test_a_step_not_run_names_the_failure_before_it(self):
        code, text = self.check([("first", "false"), ("second", "true")])
        self.assertIn("NOT RUN  core: second  (core: first failed)", text)

    def test_a_second_run_in_the_same_worktree_is_refused(self):
        with open(self.repo / ".git/dry-check.lock", "a") as held:
            check_all.fcntl.flock(held, check_all.fcntl.LOCK_EX)
            code, text = self.check([("a", "true")])
            self.assertEqual(code, 2, text)
            self.assertIn("another run", text)
            self.assertNotIn("core: a", text)
        self.assertEqual(self.check([("a", "true")])[0], 0)

    def test_a_run_of_some_jobs_writes_no_stamp(self):
        code, text = self.check([("a", "true")], [("b", "true")], argv=("--job", "core"))
        self.assertEqual(code, 0, text)
        self.assertFalse(self.stamp())

    def test_no_stamp_for_a_tree_that_was_dirty_at_the_start_only(self):
        (self.repo / "new").write_text("x")
        code, text = self.check([("a", "rm new")])
        self.assertEqual(code, 0, text)
        self.assertFalse(self.stamp())

    def test_the_lock_excludes_also_a_run_that_only_shares_it(self):
        with open(self.repo / ".git/dry-check.lock", "a") as held:
            check_all.fcntl.flock(held, check_all.fcntl.LOCK_SH)
            self.assertEqual(self.check([("a", "true")])[0], 2)

    def test_the_lock_is_one_a_worktree(self):
        tree = self.repo.parent / "tree"
        self.git("worktree", "add", "-q", "-b", "other", str(tree))
        with open(self.repo / ".git/dry-check.lock", "a") as held:
            check_all.fcntl.flock(held, check_all.fcntl.LOCK_EX)
            check_all.ROOT = tree
            code, text = self.check([("a", "true")])
            self.assertEqual(code, 0, text)

    def test_no_stamp_when_head_or_files_change(self):
        git = "git -c user.name=t -c user.email=t@t -c commit.gpgsign=false -c core.hooksPath=/dev/null"
        for name, cmd in (("a commit", f"{git} commit -q --allow-empty -m b"), ("a file", "echo b > a"), ("a new file", "touch new"),
                          ("a commit taken back", f"{git} commit -q --allow-empty -m b && git reset -q --hard HEAD~1")):
            with self.subTest(name):
                self.setUp()
                code, text = self.check([("a", cmd)])
                self.assertEqual(code, 0, text)
                self.assertIn("no stamp written", text)
                self.assertFalse(self.stamp())


class Hooks(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name)
        self.git("init", "-q", "-b", "main")
        (self.repo / "tools").mkdir()
        (self.repo / "tools/check_test_weakening.py").write_text((ROOT / "tools/check_test_weakening.py").read_text())
        self.test = self.repo / "t.rs"
        self.test.write_text("#[test]\nfn holds() {\n    assert_eq!(1 + 1, 2);\n}\n")
        self.git("add", "-A")
        self.git("commit", "-qm", "base")

    def git(self, *args):
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", str(self.repo), *args],
                              capture_output=True, text=True, check=True).stdout.strip()

    def hook(self, name, *args, stdin="", **env):
        clean = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "DRY_"))}
        return subprocess.run([str(ROOT / "tools/hooks" / name), *args], cwd=self.repo, input=stdin,
                              capture_output=True, text=True, env={**clean, **env})

    def test_commit_msg_wants_the_weakened_test_named(self):
        self.test.write_text("#[test]\nfn holds() {\n    assert_eq!(1 + 1, 3);\n}\n")
        self.git("add", "-A")
        message = self.repo / "msg"
        message.write_text("change\n")
        refused = self.hook("commit-msg", str(message))
        self.assertEqual(refused.returncode, 1)
        self.assertIn("holds", refused.stderr)
        message.write_text("change\n\nTest-change: holds: the contract moved\n")
        self.assertEqual(self.hook("commit-msg", str(message)).returncode, 0)

    def test_pre_push_wants_a_stamp(self):
        head = self.git("rev-parse", "HEAD")
        line = f"refs/heads/fix/x {head} refs/heads/fix/x {'0' * 40}\n"
        refused = self.hook("pre-push", "origin", "url", stdin=line)
        self.assertEqual(refused.returncode, 1)
        self.assertIn("fix/x", refused.stderr)
        self.assertEqual(self.hook("pre-push", stdin=line, DRY_PUSH_UNCHECKED="1").returncode, 0)
        (self.repo / ".git/dry-checked").mkdir()
        (self.repo / ".git/dry-checked" / head).write_text("{}")
        self.assertEqual(self.hook("pre-push", stdin=line).returncode, 0)

    def test_pre_push_reads_a_local_ref_with_spaces(self):
        head = self.git("rev-parse", "HEAD")
        line = f"HEAD^{{/fix bug}} {head} refs/heads/byp {'0' * 40}\n"
        self.assertEqual(self.hook("pre-push", stdin=line).returncode, 1)

    def test_commit_msg_sees_a_file_name_outside_ascii(self):
        self.git("mv", "t.rs", "t\u00e9st.rs")
        self.git("commit", "-qm", "rename")
        (self.repo / "t\u00e9st.rs").write_text("#[test]\nfn holds() {}\n")
        self.git("add", "-A")
        message = self.repo / "msg"
        message.write_text("change\n")
        self.assertEqual(self.hook("commit-msg", str(message)).returncode, 1)

    def test_pre_push_allows_deleting_a_branch(self):
        line = f"(delete) {'0' * 40} refs/heads/old {'1' * 40}\n"
        self.assertEqual(self.hook("pre-push", stdin=line).returncode, 0)


if __name__ == "__main__":
    unittest.main()
