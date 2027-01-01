# Complete File for Open Firmware: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `dry compile DESIGN --profile PROFILE -o OUT.gcode` writes a file that a printer with open firmware can run from
cold, Dry reads that file back as its IR, Klipper in CI executes it and moves as the IR says, and a picture is drawn from
the file.

**Architecture:** A new core module `complete` puts the profile's start sequence, the modes, the design's motion and the
end sequence into one file. It writes the motion with the existing writer and then steps every line of the file through
the machine state of December (`machine::Machine`), so that the writer and the reader agree by construction. The CLI gets
one command, `compile`, which resolves a design, checks it, writes the file, and draws the picture from what the machine
state read.

**Tech Stack:** Rust (`crates/core`, `crates/cli`), Python 3.12 for the tools, Klipper at the commit pinned in
`tools/klipper_check.sh`.

**Spec:** `docs/00-vision-and-scope.md` after Task 1; until then `.stos/spec-2027-01-01.md` (with its notes for the plan).

**This is the first of three plans for stage 1.** It closes gates 1, 2, 3 and 5. The second plan (Bambu: the template
filler and gate 4) is written after step 0 shows that the X1C takes such a file. Gate 6 is a print, not code.

**Step 0 runs beside this plan and needs no task here.** It waits for the maker's exported file. The tool is ready:
`.stos/spike-bambu/from_export.py EXPORT MOTION IR OUT` refuses unless the export's own start and end are reproduced from
its templates, and `.stos/spike-bambu/check.py` reads the result back without Dry's code.

## Global Constraints

- Printing on 3 axes only. Frozen, with no new work: CNC, laser, plasma, robots and 5 axes, lathe, the hosted service,
  Studio, the licence issuer, new proofs. A defect found there is a row in `docs/findings.md`, not work.
- What `dry emit` writes today does not change. No golden file or expectation that a card finds on main changes. A card
  that changes an expectation it wrote itself in an earlier commit puts the change in a commit of its own with the
  `Test-change:` trailer, as `docs/workflow.md` asks (#438 did, in f337cbe7).
- Clean room (`docs/CLEANROOM.md`): no slicer source is read to write Dry code, and no vendor text goes into Dry's code,
  profiles or releases.
- One card at a time, through `tools/card.py` as `docs/workflow.md` says. `crates/core` and `conformance/` go to
  `kernel-engineer`, the rest to `routine-dev`, and an independent `reviewer` checks each card.
- Every card's pull request closes its issue, adds its entry to `docs/metrics/records.json`, runs
  `tools/metrics.py collect` and `write`, marks its own row of the board `done` with the pull request number, and makes
  the next card `next`, with that card's issue in `cards` of the step of `docs/metrics/plan.json` that is now.
- A card that touches emit names the rows of the machine model (`conformance/machine-model`) it relies on, and the
  `REQ-*` rows of `docs/system.md` it adds. New behaviour gets its requirement first.
- Every check must fail on a version known to be wrong before it counts.
- The tolerance of a read-back is the writer's own rounding: `num()` in `crates/core/src/emit/gcode.rs` writes 6 decimals,
  so 0.0000005 per number. No new tolerance is invented.
- The public site (`index.html`) is not changed by this plan.

## Review Focus

1. **A start sequence after which the machine state does not know where the head is or how much filament a move
   pushes** (Klipper's `START_PRINT` macro leaves offsets, flow and tool unknown; RepRapFirmware without a selected tool
   pushes filament only if `config.g` selected one). `compile` refuses, names the first value it does not know and the
   machine state's reason, and writes nothing. A findings row records the limit. Tests in Task 2 and Task 4.
2. **A verbatim line in the design that changes a mode** (`manual_gcode` with `M82` or `G91`). The moves after it read
   back differently, and `compile` refuses and names the line. Test in Task 2.
3. **A design outside the profile's build volume, or with no move at all.** `compile` refuses, writes no file, and names
   the rule. Test in Task 5.
4. **A failed compile over an existing output file.** The old file stays as it was and no partial file remains. Test in
   Task 5.
5. **A design with arcs.** The machine state and Klipper both read an arc; the read-back compares its end and its
   filament, and the Klipper check accepts Klipper's chords. Tests in Task 2 and Task 3.

---

### Task 1: The accepted text lands

**Owner:** `routine-dev`. **Card slug:** `compiler-spec`.

**Files:**
- Modify: `docs/00-vision-and-scope.md` (replaced by the spec's text above "Notes for the plan")
- Create: `docs/history/2026-12-30-product-a-then-b.md` (the text `docs/00` holds today, with one line on top saying when
  it was accepted and when it was replaced)
- Create: `docs/superpowers/specs/2027-01-01-compiler-stage-1-design.md` (the whole of the accepted spec)
- Create: `docs/superpowers/plans/2027-01-01-complete-file.md` (this file)
- Modify: `README.md` (the top, up to the first `##`: what Dry is, for whom first, and that no complete printable file is
  written yet; and every later sentence of the README that says what the product is, so that none contradicts `docs/00`)
- Modify: `docs/README.md`, `py/README.md`, `CONTRIBUTING.md`, `docs/09-customer-readiness.md` (only the sentences that
  say what the product is by pointing at `docs/00`)
- Modify: `docs/01-architecture.md` (two notes: L3 is described here and is not in the code; the pass manager of §4 is not
  built)
- Modify: `docs/02-roadmap.md` (as the spec says: phases 0–5 lose "Completed" where no complete file closed the gate, and
  say what was shown instead, parity of moves with FullControl; a note on top names stages 1 and 2 of `docs/00` as the
  current gates. History below that is not rewritten)
- Modify: `docs/adr/0004-program-ir.md` (status: the order of steps decided on 2026-12-30 is suspended since 2027-01-01;
  the writer of complete files is the first user of the state; the sentences that cite `docs/00` for that order say so)
- Modify: `docs/workflow.md` (under "The plan of the repairs", one paragraph dated 2027-01-01: the order of 2026-12-30 is
  suspended; stage 1 of `docs/00` is built by the cards of this plan; each is a card of the step that is now, moves no
  count of the plan unless it says so, and names the gate of stage 1 it serves)
- Modify: `docs/metrics/plan.json`, then regenerate `docs/plan.md` and `docs/metrics.md`. The steps stay exactly as they
  are: `tools/metrics.py check` refuses a step that is removed or changes its kind, and the spec says that P2–P9 stay
  suspended. The issue of this card and of the card that is next are added to `cards` of the step that is now
- Modify: `docs/metrics/records.json` (this card's entry), then `tools/metrics.py collect`
- Modify: `docs/status.md` (milestone, product and goal: stage 1 of `docs/00`; "The order of the work" is the one of
  2027-01-01; the board names this card and Tasks 2–7, Task 2 as `next` and Tasks 3–7 as `waits`; old rows that are
  `done` leave the board so that the page keeps to 60 lines; "Waiting on the owner": the maker's exported file)
- Modify: `docs/findings.md` (one new row: 24 of the 28 fixtures of `conformance/gallery/` extrude nothing, their
  expected G-code has no `E` word, so their parity with FullControl is parity of travel; found 2027-01-01. And
  F105 is reworded to what is true once `docs/00` is the compiler again; it stays open)
- Modify: `CHANGELOG.md` (one entry under Unreleased: what Dry is)

**Interfaces:**
- Produces: the paths above, which later tasks cite. Nothing in code.

- [ ] **Step 1: The worktree.** `tools/card.py start` reads the board of `origin/main`, which cannot name this card before
  this card lands. The worktree and the branch `card/<issue>-compiler-spec` are made from `origin/main` by hand, as for
  #434 and #436. Every later card starts with `tools/card.py start`.
- [ ] **Step 2: Move the texts** as the file list says. The words of the accepted spec are not edited.
- [ ] **Step 3: Regenerate and check.** Run `python3 tools/metrics.py collect && python3 tools/metrics.py write &&
  python3 tools/metrics.py check`, `python3 tools/check_system.py` and `python3 tools/validate_spec_claim_links.py`.
  Expected: each exits 0, and `docs/plan.md` shows this card and the next one in the step that is now.
- [ ] **Step 4: Check that nothing else moved.** Run `git diff --stat origin/main -- crates conformance spec proofs formal`.
  Expected: empty.
- [ ] **Step 5: Open the pull request.** Run `tools/card.py check`, then `tools/card.py open` with the title
  `docs: Dry is the toolpath compiler again; stage 1 and its plan`.

---

### Task 2: A complete file, read back through the machine state

**Owner:** `kernel-engineer`. **Card slug:** `complete-file`. Gates 1 and 3; F43 for this route.

**Files:**
- Create: `crates/core/src/complete.rs`
- Modify: `crates/core/src/lib.rs` (`pub mod complete;`, and the `#[allow(dead_code)]` on `mod machine` is taken away;
  what is still unused gets a narrower `allow` with its reason)
- Modify: `crates/core/src/emit/gcode.rs` (`emit_gcode_resuming` and `ModalState` become `pub(crate)`; no behaviour changes)
- Modify: `crates/cli/src/main.rs` (the `Compile` variant and its arm)
- Modify: `docs/system.md` (new `REQ-*` rows, next free numbers), `docs/findings.md` (F43: narrowed to `dry emit` and Studio)
- Test: `crates/core/tests/complete_file.rs`, `crates/cli/tests/compile.rs`

**Interfaces:**
- Consumes: `Profile::{from_json, stated_flavor, resolve_params}`, `GcodeProcedure::to_lines`,
  `emit_gcode_resuming(segments, &EmitParams, &mut writer, &mut ModalState)`, `machine::Machine::{start, line, state}`,
  `resolve_checked(&Design, &ResolveParams)`, `write_program` and `load_profile` of the CLI.
- Produces:

```rust
// crates/core/src/complete.rs
pub struct CompleteFile {
    pub lines: Vec<String>,
    /// 1-based numbers of the first and the last line of the design's motion.
    pub design_lines: (usize, usize),
    /// Every move the machine state made of the file, in order, start and end sequences included.
    pub moves: Vec<FileMove>,
    /// Of the design's motion, as read back from the file. Millimetres.
    pub facts: FileFacts,
}
/// `None` is a value the machine state does not know. It occurs only outside `design_lines`, and in the start of the
/// first move.
pub struct FileMove {
    pub line: usize, pub start: [Option<f64>; 3], pub end: [Option<f64>; 3],
    pub filament: Option<f64>, pub feedrate: Option<f64>,
}
/// `extents` are of the moves that print: [[x lo, x hi], [y lo, y hi], [z lo, z hi]].
pub struct FileFacts { pub printed_length: f64, pub filament: f64, pub extents: [[f64; 2]; 3] }
pub enum CompleteError {
    /// The profile names no firmware, or one that is not Klipper, Marlin or Duet.
    Firmware(String),
    NoStart,
    NoEnd,
    /// The design has no move that prints.
    Empty,
    /// The firmware refuses a command of the file.
    Refused { line: usize, word: String },
    /// The machine state read a line differently from the IR.
    ReadBack { line: usize, what: String },
    Emit(String),
}
pub fn complete_file(toolpath: &Toolpath, profile: &Profile) -> Result<CompleteFile, CompleteError>;
pub fn read_back(lines: &[String], firmware: FirmwareFlavor, toolpath: &Toolpath, design_lines: (usize, usize))
    -> Result<(Vec<FileMove>, FileFacts), CompleteError>;
```

```
dry compile DESIGN --profile PROFILE -o OUT.gcode [--ir IR.json] [--facts FACTS.json]
```
  `DESIGN` is JSON with the operations at `ops` or at `l1.ops` (the shape of the conformance fixtures). Resolve parameters
  come from `resolve_params` in that file, else from `Profile::resolve_params()`. `--facts` writes
  `{"design_lines":[a,b],"printed_length_mm":..,"filament_mm":..,"extents":{"x":[lo,hi],"y":[lo,hi],"z":[lo,hi]}}`.
  Exit 0: written. Exit 1: refused, with the `CompleteError` on stderr. Exit 2: usage or unreadable input (`die`).

**Pinned by the spec and this plan:**
- The file is, in this order: the profile's start lines; `G90`, `G21`, `M83`, each on its own line; the line
  `; design motion, written by Dry`; the motion exactly as `emit_stream` writes it for the same toolpath with
  `relative_e: true` and the profile's flavor; the line `; end of design motion`; the profile's end lines.
- Flavors: `Klipper` → `Firmware::Klipper`, `Marlin` → `Firmware::Marlin`, `Duet` → `Firmware::RepRapFirmware`. Any other
  flavor, or none, is `CompleteError::Firmware`.
- `read_back` steps every line through `Machine::start(Some(firmware))`. The moves made by the lines of `design_lines`
  must equal, in order, the segments of the toolpath that move or push filament: each end coordinate and each filament
  amount within 0.0000005, and a start only where the state knows it. A `refused` word anywhere is `Refused`.
- A value of a design move that the machine state does not know is not equal: it is `ReadBack`, and `what` gives the
  value and the state's reason. So a file whose start leaves the position, the offsets, the flow or the tool unknown is
  refused. The start of the first move is the one exception.
- The centre and the direction of an arc come from what `machine::read` gives for that line, or from `machine::Move` if
  they are added to it there; `complete.rs` holds no reader of G-code words of its own. An arc is refused unless the
  state knows the plane to be XY.
- An entry of a start or end list that holds a line break is split into its lines, as `GcodeProcedure::to_lines` does for
  a single string, so that one element of `lines` is one line of the file.
- A move prints if it pushes filament and the head moves; filament pushed in place counts in `filament` only.
- `complete_file` calls `read_back` on what it wrote and returns its error. There is no way to get lines that were not
  read back.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/complete_file.rs`. The helper `profile(flavor)` loads
  `spec/examples/profiles/ender3-pla-marlin.json` and sets `firmware.flavor`; `ir(name)` loads the `ir` of
  `conformance/gcode/{name}.json`.

```rust
#[test] fn a_complete_file_has_start_modes_motion_and_end() {
    let p = profile("marlin"); let f = complete_file(&ir("square"), &p).unwrap();
    let start = p.start_gcode.as_ref().unwrap().to_lines(); let end = p.end_gcode.as_ref().unwrap().to_lines();
    assert_eq!(&f.lines[..start.len()], &start[..]);
    assert_eq!(&f.lines[start.len()..start.len() + 4], ["G90", "G21", "M83", "; design motion, written by Dry"]);
    assert_eq!(&f.lines[f.lines.len() - end.len()..], &end[..]);
    assert_eq!(f.lines[f.design_lines.1], "; end of design motion");   // the line after the last design line
    assert_eq!(f.design_lines.1 - f.design_lines.0 + 1, 5);             // square.json has 5 expected lines
}
// `profile("duet")` puts `T0` first in the start: RepRapFirmware pushes no filament while no tool is selected.
#[test] fn the_file_reads_back_as_the_ir_on_every_firmware() {
    for flavor in ["klipper", "marlin", "duet"] {
        let tp = ir("square"); let f = complete_file(&tp, &profile(flavor)).unwrap();
        let filament: f64 = tp.segments.iter().map(|s| s.filament.value()).sum();
        assert!((f.facts.filament - filament).abs() < 5.0 * 0.0000005, "{flavor}");
        assert!((f.facts.filament - 1.996).abs() < 0.001, "{flavor}");
    }
}
#[test] fn a_file_without_m83_does_not_read_back() {
    let (tp, p) = (ir("square"), profile("marlin")); let f = complete_file(&tp, &p).unwrap();
    let lines: Vec<String> = f.lines.iter().filter(|l| *l != "M83").cloned().collect();
    let shifted = (f.design_lines.0 - 1, f.design_lines.1 - 1);
    assert!(matches!(read_back(&lines, p.stated_flavor().unwrap(), &tp, shifted), Err(CompleteError::ReadBack { .. })));
}
#[test] fn a_verbatim_line_that_changes_a_mode_is_caught() {       // Review Focus 2
    let tp = with_manual_gcode_first(ir("square"), "M82");
    assert!(matches!(complete_file(&tp, &profile("marlin")), Err(CompleteError::ReadBack { .. })));
}
#[test] fn a_start_that_leaves_the_filament_unknown_is_refused() {  // Review Focus 1
    let no_tool = with_start(profile("duet"), &["G28"]);
    let Err(CompleteError::ReadBack { what, .. }) = complete_file(&ir("square"), &no_tool) else { panic!() };
    assert!(what.contains("tool"), "{what}");
}
#[test] fn a_printing_arc_reads_back() {                              // Review Focus 5
    let tp = design_ir(&[extruder_on(), quarter_arc()]);               // one printing `Op::Arc`, written in the test
    let f = complete_file(&tp, &profile("klipper")).unwrap();
    assert!(f.lines.iter().any(|l| l.starts_with("G2 ") || l.starts_with("G3 ")));
    assert!((f.facts.filament - tp.segments.iter().map(|s| s.filament.value()).sum::<f64>()).abs() < 0.0000005);
}
#[test] fn what_cannot_be_a_complete_file_is_refused() {
    let mut p = profile("marlin"); p.start_gcode = None;
    assert!(matches!(complete_file(&ir("square"), &p), Err(CompleteError::NoStart)));
    let mut p = profile("marlin"); p.end_gcode = None;
    assert!(matches!(complete_file(&ir("square"), &p), Err(CompleteError::NoEnd)));
    assert!(matches!(complete_file(&ir("square"), &profile("grbl")), Err(CompleteError::Firmware(_))));
    assert!(matches!(complete_file(&Toolpath { version: 1, meta: None, segments: vec![] }, &profile("marlin")), Err(CompleteError::Empty)));
}
```
  And in `crates/cli/tests/compile.rs`, in the style of `cli.rs`: `compile_writes_a_file_from_a_design` (runs
  `dry compile conformance/gcode/square.json --profile <ender3> -o OUT --facts F`, asserts exit 0, that `OUT` contains
  the line `M83`, and that `F`'s `filament_mm` is within 0.001 of 1.996) and `compile_refuses_an_ir_file_kindly` (a file
  with `segments` and no `ops` gives exit 2 and a message that names `dry emit`).

- [ ] **Step 2: Run them.** `cargo test -p dry-core --test complete_file && cargo test -p dry-cli --test compile`.
  Expected: they do not compile, `complete` is not defined.
- [ ] **Step 3: Add the requirement rows** to `docs/system.md`: a complete file holds start, modes, motion and end; what
  is written is read back through the machine state before it is returned. Name the machine-model rows for `G90`, `G21`,
  `M82`/`M83`, `G0`/`G1` and `G2`/`G3` on the three firmwares.
- [ ] **Step 4: Implement** `complete.rs` and the `Compile` arm to the interfaces above. Write the motion with
  `emit_gcode_resuming` into a `Vec<String>`; do not copy the writer.
- [ ] **Step 5: Run the tests of both crates and the unchanged goldens.** `cargo test -p dry-core && cargo test -p dry-cli`.
  Expected: all pass; `git diff --stat -- conformance` is empty.
- [ ] **Step 6: Open the pull request.** `tools/card.py check`, then `tools/card.py open` with the title
  `feat(core): a complete file for a printer, read back through the machine state`. The body lists every route to the
  new behaviour (one: `dry compile`) and every mode (three firmwares).

---

### Task 3: Klipper executes what `dry compile` wrote

**Owner:** `kernel-engineer` (it adds `conformance/` files). **Card slug:** `klipper-reads-compile`. Gate 2.

**Files:**
- Create: `conformance/stage1/vase.py` (the trial vase as code: standard library only, prints `{"ops": [...]}`; taken
  from `.stos/spike-bambu/design.py`, with the centre at X 100 Y 100 and no hand-written fan line; it states a nozzle
  temperature of 215 and turns the fan on after the first layer, as operations of the design; its first operation that
  moves is a travel and the retraction follows it, because `compile` refuses a design that pulls filament before a move
  has said where the head is)
- Create: `conformance/stage1/klipper.profile.json` (a copy of `conformance/profile-matrix/klipper-pla-corexy/profile.json`
  with `start_gcode` `["G28", "M140 S60", "M109 S220", "M190 S60"]` and `end_gcode` `["M104 S0", "M140 S0", "M107", "M84"]`;
  `M107` came with #440, when the design's fan reached the file)
- Create: `conformance/stage1/arc.json` (`{"ops": [...]}`: one layer of a circle of radius 10 mm made of four printing
  arcs; `conformance/gallery/arc_vase.json` cannot serve, all its 61 segments are travel without filament)
- Create: `conformance/stage1/cases.json` (`[{"design": "conformance/gcode/square.json"}, {"design":
  "conformance/stage1/arc.json"}, {"design": "conformance/stage1/vase.py"}]`)
- Create: `tools/klipper_emit_diff.py`
- Modify: `.github/workflows/ci.yml` (one step in the job `klipper`, after the two it has)
- Modify: `docs/17-provenance-and-licensing.md` (a ledger row for `conformance/stage1/`: written here, no third party)
- Modify: `docs/system.md` (a part row for this comparison, as SYS-14 is for `tools/klipper_motion_diff.py`; no `REQ-*`
  row, because such a row may cite only Rust tests and no Rust test shows what Klipper does), `docs/findings.md` and
  `docs/14-known-limitations.md` (the design that pulls filament before its first move, a `gap`)
- Test: `tools/tests/test_klipper_emit_diff.py`

**Interfaces:**
- Consumes: `dry compile … --ir IR --facts FACTS` (Task 2); `tools/klipper_check.sh TMP FILES...`; and from
  `tools/klipper_motion_diff.py`: `events(source, trace)`, `TOLERANCE` (0.002 mm), `FILAMENT_TOLERANCE` (0.0005 mm),
  `DRIFT_TOLERANCE` (0.005 mm), `SPEED_TOLERANCE` (0.01 mm/s).
- Produces:

```python
# tools/klipper_emit_diff.py DRY [--local SOURCE]      exit 0 same motion, 1 a difference or a control not noticed, 2 a fault of the setup
def ir_moves(ir: dict) -> list[tuple[tuple, float, float]]:
    """(end x, y, z), filament in mm, speed in mm/s, for every segment that moves or pushes filament."""
def difference(wanted: list, klipper: list) -> str | None:
    """The first difference between the IR's moves and Klipper's, or None. A Klipper arc is its chords."""
CONTROLS: list[tuple[str, Callable[[list[str], tuple[int, int]], list[str]]]]
```

**Pinned:**
- For each case: compile with `conformance/stage1/klipper.profile.json`, let Klipper read the file, take the moves that
  the lines of `design_lines` made, and compare them with `ir_moves` using the four tolerances above. The sum of
  filament is compared with `DRIFT_TOLERANCE`.
- `CONTROLS`, each applied to the file of the first case, each must be reported or the tool prints `NOT NOTICED: <name>`
  and exits 1: the `M83` line removed; one `E` word doubled; 0.01 added to one `X`; one move removed; two neighbouring
  moves swapped; one `F` word halved; a move put behind the design, in place of the comment there (a move that Klipper makes
  for a line outside the design's lines is a difference: the pinned start and end hold no move).
- `tools/klipper_emit_diff.py DRY` is Linux only, as `klipper_check.sh` is; on another system it exits 2 and says so.
  `tools/klipper_emit_diff.py DRY --local SOURCE` reads the files with Klipper's own G-code handling
  (`tools/klipper/local.py`; SOURCE is a Klipper source tree at the commit `klipper_check.sh` pins), as
  `tools/klipper_state_diff.py --local SOURCE` does, and says in its output that it is the stand-in. CI runs the form
  without `--local`; only that run counts for gate 2.

- [ ] **Step 1: Write the failing tests** in `tools/tests/test_klipper_emit_diff.py` (no Klipper needed): `ir_moves` of
  a three-segment IR with a travel, a print and a retraction gives three moves with speeds divided by 60;
  `difference(m, m)` is `None`; for each of the controls, applied to a synthetic list of moves, `difference` returns
  a string; an arc given as 50 chords against one IR arc move is `None`.
- [ ] **Step 2: Run them.** `python3 -m unittest discover -s tools/tests -p 'test_klipper_emit_diff.py'`. Expected: import error.
- [ ] **Step 3: Write the fixtures and the tool** to the interfaces above.
- [ ] **Step 4: Run the unit tests, then the tool on Linux.** `python3 tools/klipper_emit_diff.py target/debug/dry`.
  Expected: three cases `same motion`, seven controls `noticed`, exit 0. If Klipper and the IR differ, stop and report: it
  is a finding about the writer, not something to tune the tolerances for.
- [ ] **Step 5: Add the CI step** `what Dry writes for a design moves as its IR says` with that command, and open the pull
  request with the title `test: Klipper executes the file that compile wrote and moves as the IR says`.

---

### Task 4: The design's nozzle temperature and fan are written

**Owner:** `kernel-engineer`. **Card slug:** `design-temperature-fan`. Closes F34 for `dry compile`.

**Files:**
- Modify: `crates/core/src/complete.rs`
- Modify: `crates/cli/src/main.rs` (the help of `emit` says it writes motion only and names `compile`; if a test pins
  that help text, `emit`'s help stays as it is and the help of `compile` says it instead)
- Modify: `docs/system.md`, `docs/findings.md` (F34 is narrowed, not closed: `dry emit` still writes motion only; F109
  gains what a RepRapFirmware start must heat with), `docs/14-known-limitations.md`, `conformance/stage1/cases.json` and
  `tools/klipper_emit_diff.py` (a case with a temperature and a fan change)
- Modify: `docs/site/reference/generated/` (regenerated with `npm run reference` in `docs/site` if a help text changes).
  `crates/core/src/emit/gcode.rs` does not change: the existing `emit_span` writes a run.
- Test: `crates/core/tests/complete_file.rs`, `crates/cli/tests/compile.rs`, `tools/tests/test_klipper_emit_diff.py`

**Interfaces:**
- Consumes: Task 2's `complete_file`; `Segment::{temperature, fan}` (`Option<f64>`; the fan is 0..1);
  `machine::State` fields `nozzle`, and `Field::Fan`.
- Produces: one more variant, `CompleteError::NoNozzleTemperature(String)` (the string says why: what the state holds
  or which command left the target unknown), and

```rust
/// The toolpath with every unset nozzle temperature replaced by the nozzle target in force at that segment, as the
/// machine state reads the complete file: what the start leaves, or what a verbatim line of the design set since.
/// Fails as `complete_file` fails, so `NoNozzleTemperature` when a segment that moves filament has neither.
pub fn in_effect(toolpath: &Toolpath, profile: &Profile) -> Result<Toolpath, CompleteError>;
```

**Pinned by the spec ("Who sets temperatures"):**
- The start sequence owns the cold start. The design owns the print. The bed is never written by `complete_file`.
- Before a segment whose `temperature` is `Some(t)` and differs from the nozzle target the machine state holds, or the
  state does not know it: `M109 S{t}` if no printing move has been written yet, else `M104 S{t}`.
- Before a segment whose `fan` is `Some(f)` and differs from the fan the state holds, or the state does not know it:
  `M106 S{n}` with `n = round(f × 255)`.
- Numbers are written with `num()`. A `None` writes nothing.
- If the state does not know a nozzle target above 0 at the first move that moves filament (a print, a prime or a
  retraction), or at any later move that pushes filament forward (a print or a prime), the result is
  `CompleteError::NoNozzleTemperature`. Its message says which it is (the target is 0 or was never set, or a named
  command left it unknown) and names both ways out: state the temperature in the design, or heat in the start with a
  command whose effect the machine state knows. What it knows is what the machine model says, and the texts follow the
  model: on RepRapFirmware `T0` leaves the target unknown, and after it `G10 P0 S…`, `M568 P0 S…` and `M109 S…` leave it
  known; `M568` with `A` leaves it unknown. The warning of #438 that a file does not heat becomes this refusal: the
  warning and its tests go, in a commit of their own with `Test-change:` trailers.
- A start that heats without waiting (`M104`) and a design that states the same temperature give no line, so nothing
  in the file waits for the heat. That is the profile's to decide; `docs/14-known-limitations.md` says so.
- A retraction after the design cooled the nozzle (`temperature 0`, then retract) is allowed: it is how a print ends.
  A temperature or a fan that a design states after its last move reaches no segment of the IR and is not written; the
  end sequence of the profile owns cooling down and stopping the fan, and `docs/14-known-limitations.md` says so.
- The advice of #438 for a value the design left unknown ("take it back at the end of the design") is wrong when
  nothing can take it back (a trailing `G17` on Marlin, `M900` or `G29` on Klipper): it then says to remove the command
  or to move it out of the design.
- These lines are inside `design_lines`. `read_back` checks at every design move that the machine state holds the
  nozzle target and the fan of its segment, as the firmware reads the lines written: the temperature as `num()` wrote
  it, the fan as the whole `S` written. So 215.5 °C on Marlin (it reads 215) and a fan of 1/255 on RepRapFirmware
  (`M106 S1` is full speed there) are refused, and a fan of 0.5 (`S128`) is not.
- The design lines without their `M104`, `M109` and `M106` lines are exactly the lines `emit_stream` writes for the
  design; a test holds that for a design with several temperature and fan changes.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn the_first_temperature_waits_and_a_later_one_does_not() {
    let f = complete_file(&design_ir(&[temp(220.0), line(), temp(205.0), line()]), &profile("marlin")).unwrap();
    let d = &f.lines[f.design_lines.0 - 1..f.design_lines.1];
    assert_eq!(d.iter().filter(|l| l.starts_with("M10")).collect::<Vec<_>>(), ["M109 S220", "M104 S205"]);
    assert!(d.iter().position(|l| l == "M109 S220") < d.iter().position(|l| l.starts_with("G1")));
}
#[test] fn the_fan_is_written_when_it_changes() {
    let f = complete_file(&design_ir(&[temp(220.0), fan(0.0), line(), fan(1.0), line(), line()]), &profile("klipper")).unwrap();
    let fans: Vec<_> = f.lines.iter().filter(|l| l.starts_with("M106")).collect();
    assert_eq!(fans, ["M106 S0", "M106 S255"]);
}
#[test] fn a_start_that_heats_is_not_repeated() {
    let p = with_start(profile("marlin"), &["G28", "M109 S220"]);
    let f = complete_file(&design_ir(&[temp(220.0), line()]), &p).unwrap();
    assert!(!f.lines[f.design_lines.0 - 1..f.design_lines.1].iter().any(|l| l.starts_with("M10")));
}
#[test] fn nothing_that_heats_is_refused() {
    assert!(matches!(complete_file(&ir("square"), &profile("marlin")), Err(CompleteError::NoNozzleTemperature(_))));
}
#[test] fn a_macro_in_the_start_is_refused_with_its_reason() {       // Review Focus 1
    let p = with_start(profile("klipper"), &["START_PRINT"]);
    let Err(CompleteError::ReadBack { what, .. }) = complete_file(&design_ir(&[temp(220.0), line()]), &p) else { panic!() };
    assert!(what.contains("START_PRINT") || what.contains("macro"), "{what}");
}
#[test] fn a_start_that_does_not_heat_leaves_the_design_to_heat() {
    let f = complete_file(&design_ir(&[temp(220.0), line()]), &with_start(profile("marlin"), &["G28"])).unwrap();
    assert!(f.lines.contains(&"M109 S220".to_string()) && f.lines.contains(&"M83".to_string()));
}
#[test] fn what_is_in_effect_is_what_the_start_leaves() {
    let tp = in_effect(&ir("square"), &with_start(profile("marlin"), &["G28", "M109 S220"])).unwrap();
    assert!(tp.segments.iter().all(|s| s.temperature == Some(220.0)));
    let stated = in_effect(&design_ir(&[temp(205.0), line()]), &with_start(profile("marlin"), &["M109 S220"])).unwrap();
    assert!(stated.segments.iter().filter(|s| !s.travel).all(|s| s.temperature == Some(205.0)));
    assert!(matches!(in_effect(&ir("square"), &profile("marlin")), Err(CompleteError::NoNozzleTemperature(_))));
}
```
  Task 2's tests that use the `ender3` profile, whose start does not heat, get a start that does: `with_start` in
  `complete_file.rs`, and `conformance/stage1/klipper.profile.json` (Task 3) in `crates/cli/tests/compile.rs`. This is
  a change to tests of this plan, not to an old expectation.
- [ ] **Step 2: Run them.** `cargo test -p dry-core --test complete_file`. Expected: the seven fail.
- [ ] **Step 3: Implement** by cutting the segments into runs of equal temperature and fan and writing each run with
  the existing `emit_span`, carrying the modal state from run to run.
- [ ] **Step 4: Extend the Klipper check**: the vase case changes the fan and states a temperature, so its commands must
  stand between the same moves in Klipper's reading as in the IR. Two more controls, applied to the vase's file because
  the square has neither command: the `M109` line removed; an `M106` moved one move later. That makes nine.
- [ ] **Step 5: Run everything of Tasks 2–4 and open the pull request** with the title
  `feat(core): the nozzle temperature and the fan of a design are written (F34)`.

---

### Task 5: `compile` refuses what breaks the profile's limits, and states the facts

**Owner:** `routine-dev`. **Card slug:** `compile-checks`.

**Files:**
- Modify: `crates/cli/src/main.rs`
- Test: `crates/cli/tests/compile.rs`

**Interfaces:**
- Consumes: `complete::in_effect` (Task 4); `contracts_from_inputs(profile.as_ref(), ContractOverrides { .. })` and the
  verify call of the `Cmd::Verify` arm (`main.rs`, near line 3398), with every override left empty; `simulate(&toolpath)`.
- Produces: on success `compile` prints four lines to stdout, in this order and with these labels: `printed length`,
  `filament`, `time`, `extent` (x, y and z ranges); `--facts` gains `"time_s"`. A verify error gives exit 1, prints the
  findings as `dry verify` does, and writes nothing.

- [ ] **Step 1: Write the failing tests**: `compile_refuses_a_design_outside_the_build_volume` (a square moved to X 400
  with the stage-1 Klipper profile: exit 1, stderr names the rule `bounds`, `OUT` does not exist);
  `compile_refuses_a_design_without_moves` (exit 1); `a_failed_compile_leaves_the_old_file` (write `OUT` first with the
  text `old`, run the failing compile, assert `OUT` still reads `old` and `OUT.dry-partial` does not exist);
  `compile_states_the_facts` (stdout has the four labels; `time_s` in `--facts` equals what `dry simulate --json` gives
  for the same IR).
- [ ] **Step 2: Run them.** `cargo test -p dry-cli --test compile`. Expected: the four fail.
- [ ] **Step 3: Implement**: resolve, `in_effect`, verify what is in effect, then `complete_file`, then write. Today
  `dry verify` with a profile that has `min_nozzle_temperature_c` reports `cold-extrusion` for every printing segment
  without a temperature; `in_effect` is what lets a design that leaves the heating to the start sequence pass, and only
  when that sequence really heats.
- [ ] **Step 4: Run** `cargo test -p dry-cli`. Expected: pass.
- [ ] **Step 5: Open the pull request** with the title `feat(cli): compile checks a design against the profile before it writes`.

---

### Task 6: A picture drawn from the file

**Owner:** `routine-dev`. **Card slug:** `picture-from-file`. Gate 5.

**Files:**
- Create: `crates/cli/src/picture.rs`
- Modify: `crates/cli/src/main.rs` (`--picture PATH`, `--no-picture`; default: `OUT` with the extension `svg`)
- Test: `crates/cli/tests/compile.rs`, and unit tests in `picture.rs`

**Interfaces:**
- Consumes: `CompleteFile::{moves, design_lines}` (Task 2).
- Produces: `pub fn picture_svg(moves: &[FileMove], design_lines: (usize, usize)) -> String`.

**Pinned:**
- The picture is drawn from `moves`, which the machine state read from the file. It never takes the toolpath. A move
  with an end the state does not know (`None`, only in the start and end sequences) is not drawn; the picture says how
  many there are.
- One SVG, 1200 × 1200, two views side by side: from above (X, Y) and from the side (X, Z). Printing moves of the design
  are solid lines with `stroke-opacity="0.5"`, so that a line printed twice is darker. Moves without filament are dashed
  and grey. Moves of the start and end sequences have the class `sequence` and a third colour.
- Coordinates are written with 2 decimals. The same file gives the same bytes.
- Each view carries a scale bar of 10 mm and the extents as text.

- [ ] **Step 1: Write the failing tests**: `a_printing_move_is_a_solid_line_and_a_travel_is_dashed` (two moves in, one
  element of each class out); `a_move_of_the_start_sequence_is_marked` (a move whose `line` is before `design_lines.0`
  has the class `sequence`); `the_same_moves_give_the_same_bytes`; and in `compile.rs`
  `compile_draws_a_picture_next_to_the_file` (`OUT.svg` exists and has as many solid lines as the IR has printing
  segments) and `no_picture_when_asked` (`--no-picture`).
- [ ] **Step 2: Run them.** Expected: they do not compile.
- [ ] **Step 3: Implement** `picture_svg` and the flags.
- [ ] **Step 4: Run** `cargo test -p dry-cli`. Expected: pass. Then look at the picture of `conformance/stage1/vase.py`
  and attach it to the pull request.
- [ ] **Step 5: Open the pull request** with the title `feat(cli): a picture of what the written file will draw`.

---

### Task 7: The gates are computed

**Owner:** `routine-dev`. **Card slug:** `stage1-gates`.

**Files:**
- Create: `tools/stage1_gates.py`
- Modify: `.github/workflows/ci.yml` (the job `klipper` runs it with `--klipper`, in place of Task 3's step, so that
  Klipper reads the cases once)
- Modify: `docs/status.md` (one line: the state of stage 1 is what this tool prints), `docs/16-support-matrix.md` (a note
  on top: what is shown for printers today is what `tools/stage1_gates.py` prints; the matrix below predates it)
- Test: `tools/tests/test_stage1_gates.py`

**Interfaces:**
- Consumes: `dry compile` (Tasks 2, 4, 5, 6), `tools/klipper_emit_diff.py` (Task 3), `conformance/stage1/cases.json`.
- Produces: `tools/stage1_gates.py DRY [--klipper]` prints six lines, `gate N: holds | fails | not built | not run here`,
  each followed by what was checked. Exit 1 if gate 1, 2, 3 or 5 fails; gates 4 and 6 print `not built` and do not
  change the exit code.

**Pinned:** gate 1 holds when every case compiles to a file that has the profile's start and end lines and the three
mode lines; gate 3 when `filament_mm` and `printed_length_mm` of `--facts` equal the filament length and the extruding distance
of `dry simulate --json` on the `--ir` file, and the extents equal those the tool works out itself from the printing
segments of that file, each within 0.0000005 times the number of segments; gate 5 when the picture exists and is not empty; gate 2 is
the exit code of `tools/klipper_emit_diff.py`, or `not run here` without `--klipper`.

- [ ] **Step 1: Write the failing tests** with a stub in place of `dry`: a stub that writes a file without `M83` makes
  gate 1 print `fails` and the tool exit 1; a stub whose facts differ from simulate by 0.01 mm makes gate 3 fail; gates
  4 and 6 print `not built` and leave the exit code at 0 when the others hold.
- [ ] **Step 2: Run them.** `python3 -m unittest discover -s tools/tests -p 'test_stage1_gates.py'`. Expected: import error.
- [ ] **Step 3: Implement** the tool.
- [ ] **Step 4: Run it.** `python3 tools/stage1_gates.py target/debug/dry`. Expected: gates 1, 3, 5 `holds`, gate 2
  `not run here`, gates 4 and 6 `not built`, exit 0.
- [ ] **Step 5: Open the pull request** with the title `tools: the gates of stage 1 are computed, not written`.
