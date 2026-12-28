"""tools/check_all.py must follow the CI workflow, and the git hooks must refuse what they claim to."""

import importlib.util
import os
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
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

    def test_a_failed_step_stops_its_job(self):
        jobs = {"core": [{"name": n, "cmd": c, "dir": ".", "env": {}} for n, c in
                         [("a", "true"), ("b", "false\ntrue"), ("c", "true")]]}
        rows = []
        with tempfile.TemporaryDirectory() as logs, open(os.devnull, "w") as null:
            with redirect_stdout(null):
                check_all.run_lane(["core"], jobs, dict(os.environ), Path(logs), rows, check_all.threading.Lock())
        self.assertEqual([r[2] for r in rows], ["PASS", "FAIL", "NOT RUN"])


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

    def test_pre_push_allows_deleting_a_branch(self):
        line = f"(delete) {'0' * 40} refs/heads/old {'1' * 40}\n"
        self.assertEqual(self.hook("pre-push", stdin=line).returncode, 0)


if __name__ == "__main__":
    unittest.main()
