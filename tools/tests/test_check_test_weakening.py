#!/usr/bin/env python3
"""Tests for tools/check_test_weakening.py on a temporary repository."""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(os.environ.get("CTW_SCRIPT") or Path(__file__).resolve().parents[1] / "check_test_weakening.py")
A = "crates/c1/tests/a.rs"
B = "crates/c1/tests/b.rs"

BASE = """\
#[test]
fn keeps_one() {
    let x = 1;
    assert_eq!(x, 1);
    assert!(x > 0);
}

#[test]
fn keeps_two() {
    assert_eq!(2 + 2, 4);
}
"""


class Weakening(unittest.TestCase):
    def setUp(self):
        self.repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.repo, True)
        self.git("init", "-q", "-b", "main")
        (self.repo / "crates/c1/tests").mkdir(parents=True)
        self.write(A, BASE)
        self.commit("base")
        self.base = self.rev()

    def git(self, *args):
        p = subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", str(self.repo), *args],
                           capture_output=True, text=True)
        if p.returncode:
            raise AssertionError(p.stderr)
        return p.stdout

    def write(self, path, text):
        (self.repo / path).write_text(text)

    def rev(self):
        return self.git("rev-parse", "HEAD").strip()

    def commit(self, msg):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", msg)

    def check(self, *extra, base=None):
        p = subprocess.run(["python3", str(SCRIPT), "--base", base or self.base, *extra],
                           cwd=self.repo, capture_output=True, text=True)
        return p.returncode, p.stdout

    def change(self, text, trailer="", path=A):
        self.write(path, text)
        self.commit("work" + ("\n\n" + trailer if trailer else ""))

    def expect(self, text, what, test, trailer, path=A):
        self.change(text, path=path)
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn(f"{path}:", out)
        self.assertIn(f"{test}: {what}", out)
        self.git("commit", "-q", "--amend", "-m", f"work\n\n{trailer}")
        code, out = self.check()
        self.assertEqual((code, out), (0, ""))

    def test_untouched_and_added_tests_pass(self):
        self.change(BASE + "\n#[test]\nfn more() {\n    assert_eq!(1, 1);\n}\n")
        self.assertEqual(self.check(), (0, ""))

    def test_deleted_test(self):
        self.expect(BASE.split("\n#[test]\nfn keeps_two")[0], "test is gone", "keeps_two",
                    "Test-change: keeps_two: it tested a stub that is gone")

    def test_moved_test_passes(self):
        keep, moved = BASE.split("\n#[test]\nfn keeps_two")
        self.write(A, keep)
        self.write(B, "#[test]\nfn keeps_two" + moved)
        self.commit("move")
        self.assertEqual(self.check(), (0, ""))

    def test_new_ignore(self):
        self.expect(BASE.replace("#[test]\nfn keeps_two", "#[test]\n#[ignore]\nfn keeps_two"),
                    "new #[ignore", "keeps_two", "Test-change: keeps_two: slow")

    def test_commented_assert(self):
        self.expect(BASE.replace("    assert!(x > 0);", "    // assert!(x > 0);"),
                    "assert! turned into a comment", "keeps_one", "Test-change: keeps_one: C says no")

    def test_removed_assert(self):
        self.expect(BASE.replace("    assert!(x > 0);\n", ""), "assert! removed", "keeps_one",
                    "Test-change: keeps_one: gone in C")

    def test_changed_expected_value(self):
        self.expect(BASE.replace("assert_eq!(x, 1)", "assert_eq!(x, 2)"),
                    "the expected side of assert_eq! changed", "keeps_one",
                    "Test-change: keeps_one: the card says 2")

    def test_reformatted_assert_passes(self):
        self.change(BASE.replace("assert_eq!(2 + 2, 4);", "assert_eq!(\n        2 + 2,\n        4,\n    );"))
        self.assertEqual(self.check(), (0, ""))

    def test_other_name_in_trailer_does_not_cover(self):
        self.change(BASE.replace("    assert!(x > 0);\n", ""), "Test-change: keeps_two: wrong test")
        self.assertEqual(self.check()[0], 1)

    def test_trailer_without_reason_does_not_cover(self):
        self.change(BASE.replace("    assert!(x > 0);\n", ""), "Test-change: keeps_one:")
        self.assertEqual(self.check()[0], 1)

    def test_assert_outside_tests_is_free(self):
        (self.repo / "crates/c1/src").mkdir(parents=True)
        self.write("crates/c1/src/p.rs", "fn helper() {\n    assert!(true);\n}\n")
        self.commit("product")
        base = self.rev()
        self.write("crates/c1/src/p.rs", "fn helper() {\n}\n")
        self.commit("product")
        self.assertEqual(self.check(base=base), (0, ""))

    def test_assert_removed_from_a_helper(self):
        helper = "fn helper(x: i32) {\n    assert!(x > 0);\n    assert_eq!(x, 1);\n}\n"
        self.change(BASE + helper)
        self.base = self.rev()
        self.expect(BASE + helper.replace("    assert!(x > 0);\n", ""), "assert! removed", "helper", "Test-change: helper: gone")

    def test_cfg_attr_ignore(self):
        self.expect(BASE.replace("#[test]\nfn keeps_two", "#[test]\n#[cfg_attr(all(), ignore)]\nfn keeps_two"),
                    "new #[ignore", "keeps_two", "Test-change: keeps_two: x")

    def test_cfg_compiling_a_test_out(self):
        self.expect(BASE.replace("#[test]\nfn keeps_two", "#[test]\n#[cfg(any())]\nfn keeps_two"),
                    "new #[cfg(any())] may compile the test out", "keeps_two", "Test-change: keeps_two: x")

    def test_should_panic_added(self):
        self.expect(BASE.replace("#[test]\nfn keeps_two", "#[test]\n#[should_panic]\nfn keeps_two"),
                    "new #[should_panic", "keeps_two", "Test-change: keeps_two: x")

    def test_moved_and_emptied(self):
        self.write(A, BASE.split("#[test]\nfn keeps_two")[0])
        self.write(B, "#[test]\nfn keeps_two() {\n}\n")
        self.commit("move and empty")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("keeps_two: assert_eq! removed", out)

    def gone(self, text):
        self.change(text)
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("keeps_two: test is gone", out)

    def test_test_attribute_lost_is_gone(self):
        self.gone(BASE.replace("#[test]\nfn keeps_two", "fn keeps_two"))

    def test_test_attribute_replaced_by_allow_dead_code(self):
        self.gone(BASE.replace("#[test]\nfn keeps_two", "#[allow(dead_code)]\nfn keeps_two"))

    def test_test_attribute_replaced_by_cfg_attr_test(self):
        self.gone(BASE.replace("#[test]\nfn keeps_two", "#[cfg_attr(any(), test)]\nfn keeps_two"))

    def test_helper_of_the_same_name_elsewhere_does_not_excuse(self):
        self.write(A, BASE.replace("#[test]\nfn keeps_two", "fn keeps_two"))
        self.write(B, "fn keeps_two() {\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn t() {\n    keeps_two();\n}\n")
        self.commit("work")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("keeps_two: test is gone", out)

    def weakened_with_assert_in(self, tail):
        """keeps_two loses its assert; the same assert is added in `tail`."""
        self.write(A, BASE.replace("    assert_eq!(2 + 2, 4);\n", "") + tail)
        self.commit("work")
        return self.check()

    def test_assert_parked_in_dead_code_is_reported(self):
        code, out = self.weakened_with_assert_in("fn parked() {\n    assert_eq!(2 + 2, 4);\n}\n")
        self.assertEqual(code, 1, out)
        self.assertIn("keeps_two: assert_eq! removed", out)

    def test_assert_parked_in_a_helper_nothing_calls_among_others(self):
        code, out = self.weakened_with_assert_in(
            "fn parked() {\n    assert_eq!(2 + 2, 4);\n}\nfn other() {\n    parked();\n}\n")
        self.assertEqual(code, 1, out)

    def test_assert_moved_to_a_helper_a_test_calls_passes(self):
        code, out = self.weakened_with_assert_in(
            "fn check_it() {\n    assert_eq!(2 + 2, 4);\n}\n#[test]\nfn t() {\n    check_it();\n}\n")
        self.assertEqual((code, out), (0, ""))

    def test_assert_moved_to_a_helper_two_calls_deep_passes(self):
        code, out = self.weakened_with_assert_in(
            "fn deep() {\n    assert_eq!(2 + 2, 4);\n}\nfn mid() {\n    deep();\n}\n"
            "#[test]\nfn t() {\n    mid();\n}\n")
        self.assertEqual((code, out), (0, ""))

    def test_pure_move_of_a_file_passes(self):
        self.git("mv", A, B)
        self.commit("move")
        self.assertEqual(self.check(), (0, ""))

    def test_move_of_a_test_with_its_asserts_passes(self):
        self.write(A, BASE.split("#[test]\nfn keeps_two")[0])
        self.write(B, "#[test]\nfn keeps_two() {\n    assert_eq!(2 + 2, 4);\n}\n")
        self.commit("move")
        self.assertEqual(self.check(), (0, ""))

    def test_trailer_names_the_commit_that_made_it(self):
        self.change(BASE.replace("    assert!(x > 0);\n", ""))
        self.change(BASE.replace("    assert!(x > 0);\n", "") + "\n", "Test-change: keeps_one: late")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertEqual(len(out.splitlines()), 1)

    def test_merge_does_not_repeat_what_its_side_did(self):
        self.git("checkout", "-q", "-b", "side")
        self.change(BASE.replace("    assert!(x > 0);\n", ""), "Test-change: keeps_one: named")
        self.git("checkout", "-q", "main")
        self.write(B, "fn other() {}\n")
        self.commit("main work")
        self.git("merge", "-q", "--no-ff", "-m", "merge side", "side")
        self.assertEqual(self.check(), (0, ""))
        # the same change without its trailer: found once, on the side commit
        self.git("reset", "-q", "--hard", self.base)
        self.git("checkout", "-q", "-b", "side2")
        self.change(BASE.replace("    assert!(x > 0);\n", ""))
        self.git("checkout", "-q", "main")
        self.git("reset", "-q", "--hard", self.base)
        self.write(B, "fn other() {}\n")
        self.commit("main work")
        self.git("merge", "-q", "--no-ff", "-m", "merge side2", "side2")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertEqual(len([l for l in out.splitlines() if "keeps_one" in l]), 1)

    def test_merging_main_does_not_charge_the_branch_for_mains_changes(self):
        self.git("checkout", "-q", "-b", "docs-only")
        self.write("notes.md", "x\n")
        self.commit("docs")
        self.git("checkout", "-q", "main")
        self.change(BASE.replace("    assert!(x > 0);\n", ""))  # on main, without a trailer
        main = self.rev()
        self.git("checkout", "-q", "docs-only")
        self.git("merge", "-q", "--no-ff", "-m", "merge main", "main")
        self.base = main
        self.assertEqual(self.check(), (0, ""))

    def test_evil_merge_is_found(self):
        self.git("checkout", "-q", "-b", "side")
        self.write(B, "fn other() {}\n")
        self.commit("side")
        self.git("checkout", "-q", "main")
        self.write("README.md", "x\n")
        self.commit("main work")
        self.git("merge", "-q", "--no-ff", "--no-commit", "side")
        self.write(A, BASE.replace("    assert!(x > 0);\n", ""))
        self.commit("merge side")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("assert! removed", out)

    def test_staged_with_message_file(self):
        self.write(A, BASE.replace("    assert!(x > 0);\n", ""))
        self.git("add", "-A")
        msg = self.repo / "msg"
        msg.write_text("work\n")
        run = lambda: subprocess.run(["python3", str(SCRIPT), "--staged", "--message-file", str(msg)],
                                     cwd=self.repo, capture_output=True, text=True)
        p = run()
        self.assertEqual(p.returncode, 1)
        self.assertIn("staged crates/c1/tests/a.rs:", p.stdout)
        msg.write_text("work\n\nTest-change: keeps_one: gone in C\n")
        self.assertEqual(run().returncode, 0)

    def fork(self, ours, theirs):
        """main and `side` part at the base; each callable makes one side's commit."""
        self.git("checkout", "-q", "-b", "side")
        theirs()
        self.git("checkout", "-q", "main")
        ours()

    def test_clean_merge_of_two_named_changes_to_one_test_passes(self):
        base = "#[test]\nfn t() {\n    assert_eq!(a(), 1);\n    x();\n    y();\n    z();\n    assert_eq!(b(), 1);\n}\n"
        self.change(base, "Test-change: keeps_one: replaced\nTest-change: keeps_two: replaced")
        self.base = self.rev()
        self.fork(lambda: self.change(base.replace("a(), 1", "a(), 2"), "Test-change: t: a moved"),
                  lambda: self.change(base.replace("b(), 1", "b(), 2"), "Test-change: t: b moved"))
        self.git("merge", "-q", "--no-ff", "-m", "merge side", "side")
        self.assertEqual(self.check(), (0, ""))

    def test_merge_that_drops_the_other_sides_test_is_found(self):
        self.fork(lambda: (self.write("notes.md", "x\n"), self.commit("notes")),
                  lambda: (self.write(B, "#[test]\nfn fresh() {\n    assert!(true);\n}\n"), self.commit("fresh")))
        self.git("merge", "-q", "-s", "ours", "-m", "merge side", "side")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("fresh: test is gone", out)

    def test_merge_that_deletes_a_test_one_side_moved_is_found(self):
        two = BASE[BASE.index("#[test]\nfn keeps_two"):]
        def move():
            self.write(A, BASE.replace(two, ""))
            self.write(B, two)
            self.commit("move")
        self.fork(lambda: (self.write("notes.md", "x\n"), self.commit("notes")), move)
        self.git("merge", "-q", "--no-ff", "--no-commit", "side")
        self.write(B, "fn left() {}\n")
        self.commit("merge side")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("keeps_two: test is gone", out)

    def test_staged_merge_follows_the_same_rule(self):
        self.fork(lambda: (self.write("notes.md", "x\n"), self.commit("notes")),
                  lambda: self.change(BASE.replace("    assert!(x > 0);\n", "")))
        self.git("merge", "-q", "--no-ff", "--no-commit", "side")
        msg = self.repo / "msg"
        msg.write_text("merge side\n")
        run = lambda: subprocess.run(["python3", str(SCRIPT), "--staged", "--message-file", str(msg)],
                                     cwd=self.repo, capture_output=True, text=True)
        self.assertEqual(run().returncode, 0)
        self.write(A, "fn nothing() {}\n")
        self.git("add", "-A")
        self.assertEqual(run().returncode, 1)

    def test_since_file_skips_commits_made_before_its_date(self):
        self.change(BASE.replace("    assert!(x > 0);\n", ""))
        since = self.repo / "since"
        for date, code in (("2100-01-01T00:00:00+00:00", 0), ("2000-01-01T00:00:00+00:00", 1)):
            since.write_text(f"# the rule starts here\n{date}\n")
            self.assertEqual(self.check("--since-file", str(since))[0], code, date)

    def test_since_file_without_a_date_is_an_error(self):
        since = self.repo / "since"
        for text in ("# nothing\n", "not a date\n"):
            since.write_text(text)
            self.assertEqual(self.check("--since-file", str(since))[0], 2)

    def test_non_rust_files_are_ignored(self):
        self.write("notes.md", "#[ignore]\n")
        self.commit("notes")
        self.assertEqual(self.check(), (0, ""))


if __name__ == "__main__":
    unittest.main()
