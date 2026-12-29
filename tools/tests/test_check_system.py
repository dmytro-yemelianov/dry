"""tools/check_system.py must refuse a docs/system.md that names what does not exist or skips a row."""

import importlib.util
import io
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("check_system", ROOT / "tools/check_system.py")
check_system = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check_system)

LOG = """| ID | Kind | What | Where | Evidence | State |
|---|---|---|---|---|---|
| F1 | defect | a | `verify.rs` | reproduced | open |
| F2 | defect | b | `verify.rs` | reproduced | fixed, #9 |
| F3 | gap | c | `verify.rs` | read in code | frozen |
"""
RUST = """
/// Doc.
#[test]
fn a_real_test() {}

#[test]
#[cfg(unix)]
// a word about it
fn behind_attributes() {}

#[test]
#[ignore = "slow"]
fn an_ignored_test() {}

fn a_helper() {}

// #[test]
// fn commented_out() {}
"""
SYSTEM = """# System

| ID | Part | Input | Output | Source | Status |
|---|---|---|---|---|---|
| SYS-01 | Verify | segments | findings | `verify.rs` | supported |
| SYS-02 | Robots | - | - | `crates/core/src/verify.rs` | frozen |

| ID | Field | Set by | Unknown after | Start | Tracked by |
|---|---|---|---|---|---|
| ST-01 | Position | `G0` | `G28` | unknown | verify |

| ID | Rule | Applies to | State | Tests | Open findings |
|---|---|---|---|---|---|
| REQ-01 | One. | verify | ST-01 | `core/tests/x.rs::a_real_test`, `core/tests/x.rs::behind_attributes` | |
| REQ-02 | Two. | verify | | `core/tests/x.rs::a_real_test` | F1 |
| REQ-03 | Three. | verify | | | F1 |
"""


class System(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        for name, text in (("crates/core/tests/x.rs", RUST), ("crates/core/src/verify.rs", ""),
                           ("docs/findings.md", LOG), ("docs/system.md", SYSTEM)):
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            (self.root / name).write_text(text, encoding="utf-8")

    def found(self, text):
        return check_system.problems(text, LOG, self.root)

    def one(self, old, new, want):
        self.assertEqual(self.found(SYSTEM), [])
        self.assertIn(old, SYSTEM)
        got = self.found(SYSTEM.replace(old, new, 1))
        self.assertEqual(len(got), 1, got)
        self.assertIn(want, got[0])

    def test_a_test_that_does_not_exist_or_does_not_run_is_refused(self):
        for name in ("no_such_test", "a_helper", "commented_out", "an_ignored_test", "a_real"):
            self.one("x.rs::behind_attributes", f"x.rs::{name}", f"REQ-01: {name} is not a test")
        self.one("x.rs::behind_attributes", "y.rs::behind_attributes", "crates/core/tests/y.rs does not exist")
        self.one("x.rs::behind_attributes", "../../x.rs::behind_attributes", "does not exist")

    def test_a_requirement_needs_a_test_or_an_open_finding(self):
        self.one("| verify | | | F1 |", "| verify | | | |", "REQ-03 names neither a test nor an open finding")

    def test_only_open_findings_may_be_named(self):
        self.one("| verify | | | F1 |", "| verify | | | F2 |", "REQ-03: F2 is fixed, not open")
        self.one("a_real_test` | F1 |", "a_real_test` | F2 |", "REQ-02: F2 is fixed, not open")
        self.one("| verify | | | F1 |", "| verify | | | F3 |", "REQ-03: F3 is frozen, not open")
        self.one("| verify | | | F1 |", "| verify | | | F99 |", "REQ-03: F99 is not in docs/findings.md")

    def test_words_in_a_cell_of_names_are_not_skipped(self):
        self.one("| verify | | | F1 |", "| verify | | | F1, see F2x |", "REQ-03: 'see F2x' is not a finding")
        self.one("| verify | | | F1 |", "| verify | | a_real_test | F1 |", "REQ-03: 'a_real_test' is not a test")
        self.one("| verify | | | F1 |", "| verify | | `a_real_test` | F1 |", "is not a test")
        self.one("| verify | ST-01 |", "| verify | position |", "REQ-01: 'position' is not a state")

    def test_ids(self):
        self.one("| REQ-03 |", "| REQ-02 |", "REQ-02 is used twice")
        for bad in ("REQ-3", "REQ3", "req-03", "REQ-003", "**REQ-03**", ""):
            self.one("| REQ-03 |", f"| {bad} |", "is not understood")
        self.one("| verify | ST-01 |", "| verify | ST-09 |", "ST-09 is not defined")
        self.one("# System", "# System\n\nSee REQ-09.", "REQ-09 is not defined")

    def test_a_row_that_cannot_be_read_is_refused(self):
        self.one("| REQ-03 | Three. | verify |", "| REQ-03 | Three. |", "is not understood")
        self.one("| REQ-03 | Three. | verify |", "| REQ-03 | a | b | verify |", "is not understood")
        self.one("| REQ-03 | Three.", "REQ-03 | Three.", "is not understood")

    def test_a_row_in_the_table_of_another_kind_is_refused(self):
        self.one("| REQ-03 | Three. | verify | | | F1 |\n", "| ST-02 | Three. | verify | | | F1 |\n", "ST-02 stands in the table of REQ")

    def test_an_empty_kind_is_refused(self):
        got = self.found(SYSTEM[:SYSTEM.index("| ID | Rule")])
        self.assertEqual(got, ["docs/system.md has no REQ row"])

    def test_parts_have_a_status_and_a_source_that_exists(self):
        self.one("| supported |", "| working |", "SYS-01: unknown status 'working'")
        self.one("| `verify.rs` | supported", "| `gone.rs` | supported", "SYS-01: gone.rs does not exist")
        self.one("| `verify.rs` | supported", "| verify | supported", "SYS-01 names no source file")

    def test_exit_codes(self):
        with redirect_stderr(io.StringIO()):
            self.assertEqual(check_system.main([], self.root), 0)
            (self.root / "docs/system.md").write_text(SYSTEM.replace("| F1 |\n", "| F2 |\n"), encoding="utf-8")
            self.assertEqual(check_system.main([], self.root), 1)
            self.assertEqual(check_system.main(["x"], self.root), 2)
            (self.root / "docs/system.md").unlink()
            self.assertEqual(check_system.main([], self.root), 2)


if __name__ == "__main__":
    unittest.main()
