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
fn a_real_test() { assert!('"' != '}'); }

#[test]
#[allow(deprecated)]
// a word about it
#[should_panic(expected = "] fn")]
pub(crate) fn behind_attributes() { panic!("{") }

#[test]
fn through_a_helper() { let x = r#"a "quoted" { "#; assert_same(x); }

fn a_helper() { assert!(true); }

// #[test]
// fn commented_out() { assert!(true); }
/* outer /* inner */
#[test]
fn in_a_block_comment() { assert!(true); }
*/
const TEXT: &str = r##"
#[test]
fn in_a_raw_string() { assert!(true); }
"# "##;
#[test]
#[ignore = "slow"]
fn ignored() { assert!(true); }
#[test]
#[ ignore ]
fn ignored_with_spaces() { assert!(true); }
#[test]
#[cfg(any())]
fn never_built() { assert!(true); }
#[test]
#[cfg_attr(all(), ignore)]
fn ignored_by_cfg() { assert!(true); }
#[test]
fn empty() {}
#[test]
fn only_a_comment() { /* assert */ }
#[test]
fn checks_nothing() { let _ = "assert"; }
"""
LISTED = """   Compiling x
     Running unittests src/lib.rs (target/debug/deps/dry_core-1)
codec::json::tests::inside: test
     Running tests/x.rs (target/debug/deps/x-1)
a_real_test: test
behind_attributes: test

2 tests, 0 benchmarks
     Running tests/y.rs (target/debug/deps/y-1)
through_a_helper: test
"""
SYSTEM = """# System

Rows: 2 SYS, 1 ST, 3 REQ.

| ID | Part | Input | Output | Source | Status |
|---|---|---|---|---|---|
| SYS-01 | Verify | segments | findings | `verify.rs` | supported |
| SYS-02 | Robots | - | - | `crates/core/src/verify.rs` | frozen |

| ID | Field | Set by | Unknown after | Start | Tracked by |
|---|---|---|---|---|---|
| ST-01 | Position | `G0` | `G28` | unknown | verify |

| ID | Rule | Applies to | State | Tests | Open findings |
|---|---|---|---|---|---|
| REQ-01 | One. | verify | ST-01 | `core/tests/x.rs::a_real_test`, `core/tests/x.rs::behind_attributes` | - |
| REQ-02 | Two. | verify | - | `core/tests/x.rs::a_real_test` | F1 |
| REQ-03 | Three. | verify, emit | - | - | F1 |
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
        for name in ("no_such_test", "a_helper", "commented_out", "a_real", "in_a_block_comment", "in_a_raw_string", "ignored",
                     "ignored_with_spaces", "never_built", "ignored_by_cfg", "empty", "only_a_comment", "checks_nothing"):
            self.one("x.rs::behind_attributes", f"x.rs::{name}", f"REQ-01: {name} is not a test")
        self.one("x.rs::behind_attributes", "y.rs::behind_attributes", "crates/core/tests/y.rs does not exist")
        self.one("x.rs::behind_attributes", "../../x.rs::behind_attributes", "does not exist")

    def test_a_requirement_needs_a_test_or_an_open_finding(self):
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | - | - |", "REQ-03 names neither a test nor an open finding")

    def test_only_open_findings_may_be_named(self):
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | - | F2 |", "REQ-03: F2 is fixed, not open")
        self.one("a_real_test` | F1 |", "a_real_test` | F2 |", "REQ-02: F2 is fixed, not open")
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | - | F3 |", "REQ-03: F3 is frozen, not open")
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | - | F99 |", "REQ-03: F99 is not in docs/findings.md")

    def test_words_in_a_cell_of_names_are_not_skipped(self):
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | - | F1, see F2x |", "REQ-03: 'see F2x' is not a finding")
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | a_real_test | F1 |", "REQ-03: 'a_real_test' is not a test")
        self.one("| verify, emit | - | - | F1 |", "| verify, emit | - | `a_real_test` | F1 |", "is not a test")
        self.one("| verify | ST-01 |", "| verify | position |", "REQ-01: 'position' is not a state")

    def test_ids(self):
        got = self.found(SYSTEM.replace("| REQ-03 |", "| REQ-02 |"))
        self.assertIn("REQ-02 is used twice", got)
        for bad in ("REQ-3", "REQ3", "req-03", "REQ-003", "**REQ-03**", ""):
            self.one("| REQ-03 |", f"| {bad} |", "is not understood")
        self.one("| verify | ST-01 |", "| verify | ST-09 |", "ST-09 is not defined")
        self.one("# System", "# System\n\nSee REQ-09.", "REQ-09 is not defined")

    def test_a_row_that_cannot_be_read_is_refused(self):
        self.one("| REQ-03 | Three. | verify, emit |", "| REQ-03 | Three. |", "is not understood")
        self.one("| REQ-03 | Three. | verify, emit |", "| REQ-03 | a | b | verify, emit |", "is not understood")
        self.one("| REQ-03 | Three.", "REQ-03 | Three.", "is not understood")

    def test_a_row_in_the_table_of_another_kind_is_refused(self):
        self.one("| REQ-03 | Three. | verify, emit | - | - | F1 |\n", "| ST-02 | Three. | verify, emit | - | - | F1 |\n", "ST-02 stands in the table of REQ")

    def test_an_empty_kind_is_refused(self):
        got = self.found(SYSTEM[:SYSTEM.index("| ID | Rule")])
        self.assertEqual(got[0], "docs/system.md has no REQ row")

    def test_a_deleted_row_is_noticed(self):
        lines = SYSTEM.splitlines(keepends=True)
        for gone, want in (("SYS-01", "SYS-01 is missing"), ("REQ-02", "REQ-02 is missing"),
                           ("REQ-03", "says 3 REQ rows, there are 2")):
            text = "".join(x for x in lines if not x.startswith(f"| {gone} "))
            self.assertTrue(any(want in x for x in self.found(text)), self.found(text))
        self.one("Rows: 2 SYS, 1 ST, 3 REQ.", "Rows: many.", "does not say how many rows")

    def test_a_row_that_a_reader_does_not_see_is_refused(self):
        self.one("| REQ-03 |", "<!-- --> | REQ-03 |".replace(" | REQ", "\n| REQ"), "a comment or a code block")
        self.one("# System", "# System\n```\n```", "a comment or a code block")

    def test_an_empty_cell_is_refused(self):
        self.one("| Three. |", "| |", "REQ-03 has an empty cell")
        self.one("| verify, emit | - | - |", "| verify, emit | | - |", "REQ-03 has an empty cell")
        self.one("| ST-01 | Position |", "| ST-01 | |", "ST-01 has an empty cell")
        self.one("| segments |", "| |", "SYS-01 has an empty cell")
        self.one("| Three. |", "| - |", "REQ-03 has no rule")

    def test_an_unknown_part_is_refused(self):
        self.one("| verify, emit |", "| verify, emitter |", "REQ-03: 'emitter' is not a part")
        self.one("| verify, emit |", "| - |", "REQ-03 names no part")

    def test_names_are_compared_with_what_cargo_built(self):
        text = SYSTEM.replace("| - | `core/tests/x.rs::a_real_test` | F1", "| - | `core/tests/x.rs::through_a_helper` | F1")
        self.assertEqual(self.found(text), [])
        got = check_system.problems(text, LOG, self.root, LISTED)
        self.assertEqual(got, ["REQ-02: cargo does not list through_a_helper in crates/core/tests/x.rs"])
        self.assertEqual(check_system.problems(SYSTEM, LOG, self.root, LISTED), [])
        self.assertIn("lists no test", check_system.problems(SYSTEM, LOG, self.root, "error: could not compile")[0])

    def test_unit_tests_are_found_by_their_module(self):
        built = check_system.listed(LISTED)
        for file, want in (("core/src/codec/json.rs", True), ("core/src/codec/mod.rs", True), ("core/src/lib.rs", True),
                           ("core/src/emit/tests.rs", False), ("core/tests/x.rs", False)):
            self.assertEqual(check_system.is_listed(built, file, "inside"), want, file)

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
            self.assertEqual(check_system.main(["--listed"], self.root), 2)
            self.assertEqual(check_system.main(["--listed", "gone"], self.root), 2)
            (self.root / "docs/system.md").unlink()
            self.assertEqual(check_system.main([], self.root), 2)


class ColouredCargoOutput(unittest.TestCase):
    def test_a_coloured_list_reads_like_a_plain_one(self):
        # CI sets CARGO_TERM_COLOR=always.
        plain = "     Running unittests src/lib.rs (target/a)\nx::one: test\n     Running tests/b.rs (target/b)\ntwo: test\n"
        coloured = plain.replace("     Running", "\x1b[1m\x1b[92m     Running\x1b[0m")
        self.assertEqual(check_system.listed(plain), {"src": {"x::one"}, "tests/b.rs": {"two"}})
        self.assertEqual(check_system.listed(coloured), check_system.listed(plain))


if __name__ == "__main__":
    unittest.main()
