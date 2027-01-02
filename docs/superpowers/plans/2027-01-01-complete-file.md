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

**Decided by the owner on 2027-01-02, while this plan ran:** the plan page must show stage 1, and the card tools must
stop guessing. Task 7 gives the gates a name that the page can read. Task 8 makes `docs/plan.md` show stage 1, what is
now and what waits. Task 9 repairs three things in the card tools that cost this plan checks and review rounds. Tasks 8
and 9 change `tools/metrics.py` and `tools/card.py`. Task 10 repairs what the final review of the whole plan found. Targets, the steps of the repairs and their findings stay as they are.

**Step 0 runs beside this plan and needs no task here.** It waits for the maker's exported file. The tool is ready:
`.stos/spike-bambu/from_export.py EXPORT MOTION IR OUT` refuses unless the export's own start and end are reproduced from
its templates, and `.stos/spike-bambu/check.py` reads the result back without Dry's code.

## Global Constraints

- Printing on 3 axes only. Frozen, with no new work: CNC, laser, plasma, robots and 5 axes, lathe, the hosted service,
  Studio, the licence issuer, new proofs. A defect found there is a row in `docs/findings.md`, not work.
- What `dry emit` writes today does not change. No golden file or expectation that a card finds on main changes. A card
  that changes an expectation it wrote itself in an earlier commit puts the change in a commit of its own with the
  `Test-change:` trailer, as `docs/workflow.md` asks (#438 did, in f337cbe7). Tasks 8 and 9 change the tools of the
  plan and of the cards on the owner's decision, so a test of `tools/tests/` found on main may have to change: each such
  change goes into a commit of its own with the trailer. No expectation of the engine changes. Task 10 refuses files that
  Tasks 2 to 6 accepted, so tests of `dry compile` whose start does not home, for example, get another start: in a commit
  of its own with the trailer too.
- Clean room (`docs/CLEANROOM.md`): no slicer source is read to write Dry code, and no vendor text goes into Dry's code,
  profiles or releases.
- One card at a time, through `tools/card.py` as `docs/workflow.md` says. `crates/core` and `conformance/` go to
  `kernel-engineer`, the rest to `routine-dev`, and an independent `reviewer` checks each card.
- Every card's pull request closes its issue, adds its entry to `docs/metrics/records.json`, runs
  `tools/metrics.py collect` and `write`, marks its own row of the board `done` with the pull request number, and makes
  the next card `next`, with that card's issue in `cards` of the step of `docs/metrics/plan.json` that is now.
  Task 9 changes this for itself and for the cards after it: the record holds no number (see there).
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
6. **A `github.json` or a log of the checks written before Tasks 8 and 9.** The pages and `card.py merge` read the old
   forms: no `gates` key means the gates have not run, and a run's line without `machine` counts as before. Tests in
   Tasks 8 and 9.
7. **A card whose pull request is not known**, before its merge and after it until the next `collect`. The pages show
   it by its issue, `check` passes, and `collect` leaves it alone while no merged pull request closed the issue. Test in
   Task 9.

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
- Modify: `tools/klipper_emit_diff.py` (it runs `compile`, whose new lines on stdout it takes away, so that its own
  output stays as it was)
- Test: `crates/cli/tests/compile.rs`

**Interfaces:**
- Consumes: `complete::in_effect` (Task 4); `contracts_from_inputs(profile.as_ref(), ContractOverrides { .. })` and the
  verify call of the `Cmd::Verify` arm (`main.rs`, near line 3398), with every override left empty; `simulate(&toolpath)`.
- Produces: on success `compile` prints four lines to stdout, in this order and with these labels: `printed length`,
  `filament`, `time`, `extent` (x, y and z ranges); `--facts` gains `"time_s"`. A verify error gives exit 1, prints the
  findings as `dry verify` does, and writes nothing. A verify warning is printed to stderr as `dry verify` prints it and
  does not stop the file.
- `in_effect` (Task 4) reads the file that `complete_file` would write and fails as it fails, so its refusal is the
  refusal of `compile`; the file is built twice, which is fine.
- Two of `-o`, `--ir`, `--facts` whose paths are the same when case is ignored are a usage error (exit 2) on every
  system: on a file system that ignores case they are one file (a Minor finding of #438's review).
- A `temperature` or `fan` operation that stands after the design's last move, dwell or verbatim line reaches no
  segment of the IR and is not written (#440). `compile` has the design, so it says so: one line on stderr that names
  the operation, exit code unchanged. The help of `compile`, `docs/14-known-limitations.md` and the changelog entry of
  #440 say "after its last move" only; they get the exact wording. `docs/14-known-limitations.md` also gains: a
  temperature that changes after the first printed move is written as `M104`, which does not wait, so a design that
  cools the nozzle and heats it again prints on before it is hot.

- [ ] **Step 1: Write the failing tests**: `compile_refuses_a_design_outside_the_build_volume` (a square moved to X 400
  with the stage-1 Klipper profile: exit 1, stderr names the rule `bounds`, `OUT` does not exist);
  `compile_refuses_a_design_without_moves` (exit 1); `a_failed_compile_leaves_the_old_file` (write `OUT` first with the
  text `old`, run the failing compile, assert `OUT` still reads `old` and `OUT.dry-partial` does not exist);
  `compile_states_the_facts` (stdout has the four labels; `time_s` in `--facts` equals what `dry simulate --json` gives
  for the same IR); `outputs_that_differ_only_in_case_are_refused` (`-o same.out --ir SAME.out`: exit 2, neither file
  exists); `a_temperature_after_the_last_move_is_named` (a design that ends with `fan 0` and `temperature 0` after its
  last move: exit 0, stderr names both; the same design with a move after them: nothing on stderr);
  `a_design_that_leaves_heating_to_the_start_passes` (the square with the stage-1 Klipper profile: exit 0, no
  `cold-extrusion`).
- [ ] **Step 2: Run them.** `cargo test -p dry-cli --test compile`. Expected: the new tests fail, each for its own reason.
- [ ] **Step 3: Implement**: resolve, `in_effect`, verify what is in effect, then `complete_file`, then write. Today
  `dry verify` with a profile that has `min_nozzle_temperature_c` reports `cold-extrusion` for every printing segment
  without a temperature; `in_effect` is what lets a design that leaves the heating to the start sequence pass, and only
  when that sequence really heats.
- [ ] **Step 4: Run** `cargo test -p dry-cli`. Expected: pass. One test of #440 expects nothing on stderr for a heated
  square with the Ender profile, for which verify has three `junction-velocity` warnings. Its expectation becomes: every
  line of stderr is one of these three warnings or verify's summary line, which says `0 error(s)`. The change is a
  commit of its own with the `Test-change:` trailer.
- [ ] **Step 5: Open the pull request** with the title `feat(cli): compile checks a design against the profile before it writes`.

---

### Task 6: A picture drawn from the file

**Owner:** `routine-dev`. **Card slug:** `picture-from-file`. Gate 5.

**Files:**
- Modify: `crates/core/src/complete.rs` (a move of the file carries its arc; this part goes to `kernel-engineer`, first)
- Create: `crates/cli/src/picture.rs`
- Modify: `crates/cli/src/main.rs` (`--picture PATH`, `--no-picture`; default: `OUT` with the extension `svg`)
- Test: `crates/core/tests/complete_file.rs`, `crates/cli/tests/compile.rs`, and unit tests in `picture.rs`

**Interfaces:**
- Consumes: `CompleteFile::{moves, design_lines}` (Task 2).
- Produces, in core: `FileMove` gains `pub turn: Option<FileTurn>`, with
  `pub struct FileTurn { pub clockwise: bool, pub to_centre: [Option<f64>; 2] }`: the arc of the move as the machine
  state read it, `None` for a straight move. `to_centre` goes from the start of the move to the centre, in mm; `None`
  is a value the state does not know, as in `start` and `end`. Nothing else in core changes: `FileMove` as #438 left it
  says where a move starts and ends, and a picture of that alone would draw an arc as a straight line.
- Produces: `pub fn picture_svg(moves: &[FileMove], design_lines: (usize, usize)) -> String`.

**Pinned:**
- The picture is drawn from `moves`, which the machine state read from the file. It never takes the toolpath. A move
  with an end the state does not know (`None`: in the start and end sequences, and the start of the design's first
  move, which comes from where the start sequence left the head) is not drawn; the picture says how many there are.
- One SVG, 1200 × 1200, two views side by side: from above (X, Y) and from the side (X, Z). Printing moves of the design
  are solid lines with `stroke-opacity="0.5"`, so that a line printed twice is darker. Moves without filament are dashed
  and grey. Moves of the start and end sequences have the class `sequence` and a third colour.
- Coordinates are written with 2 decimals. The same file gives the same bytes.
- Each view carries a scale bar of 10 mm and the extents as text.
- An arc is drawn round: one element, whose chords each span at most 5 degrees, with Z going evenly from the start of
  the move to its end. An arc whose centre the state does not know is not drawn, and is counted with the moves that are
  not drawn.
- The picture is one more output of `compile`. Its path joins the check of #441 for paths that are the same when case is
  ignored, also when it is the default path and `-o` itself ends in `.svg` (exit 2). It is written as the other outputs
  are: a failed compile leaves no picture and does not touch an old one.

- [ ] **Step 0 (`kernel-engineer`): the arc of a move.** Test first, in `crates/core/tests/complete_file.rs`:
  `the_moves_of_a_file_carry_their_arcs` (`conformance/stage1/arc.json`: the four printing moves have a `turn`, and the
  start of each plus its `to_centre` is the centre of the circle, within the writer's rounding; the square has none).
  Then the field. `cargo test -p dry-core --test complete_file`. Expected: pass.
- [ ] **Step 1: Write the failing tests**: `a_printing_move_is_a_solid_line_and_a_travel_is_dashed` (two moves in, one
  element of each class out); `an_arc_is_drawn_round` (a quarter of a circle of radius 10 about the origin: one element,
  at least 18 chords, every point 10 mm from the centre within 0.01); `a_move_of_the_start_sequence_is_marked` (a move whose `line` is before `design_lines.0`
  has the class `sequence`); `the_same_moves_give_the_same_bytes`; and in `compile.rs`
  `compile_draws_a_picture_next_to_the_file` (`OUT.svg` exists and has as many solid lines as the IR has printing
  segments), `no_picture_when_asked` (`--no-picture`), `the_picture_of_arcs_is_round` (`conformance/stage1/arc.json`:
  four solid elements, each with more than two points), `a_picture_path_that_is_another_output_is_refused`
  (`-o part.svg` with the default picture: exit 2, nothing written) and `a_failed_compile_leaves_no_picture` (the
  design outside the build volume of #441: no picture, and an old picture at that path still reads as it did).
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
- Modify: `.github/workflows/ci.yml` (the job `klipper` runs it with `--klipper` in a step named `the gates of stage 1`,
  in place of Task 3's step, so that Klipper reads the cases once)
- Modify: `docs/status.md` (one line: the state of stage 1 is what this tool prints), `docs/16-support-matrix.md` (a note
  on top: what is shown for printers today is what `tools/stage1_gates.py` prints; the matrix below predates it. Where
  the matrix calls an area "Deferred" that `docs/00-vision-and-scope.md` lists as frozen, it says "frozen")
- Test: `tools/tests/test_stage1_gates.py`, `tools/tests/test_klipper_emit_diff.py`

**Interfaces:**
- Consumes: `dry compile` (Tasks 2, 4, 5, 6), `tools/klipper_emit_diff.py` (Task 3), `conformance/stage1/cases.json`.
- Produces: `tools/stage1_gates.py DRY [--klipper]` prints six lines, `gate N: holds | fails | not built | not run here`,
  each followed by what was checked. Exit 1 if gate 1, 2, 3 or 5 fails; gates 4 and 6 print `not built` and do not
  change the exit code.
- Produces for Task 8: `GATES`, a constant of the module: six `(number, what, built)` in the order of the gates, `built`
  true for 1, 2, 3 and 5. Importing the module runs nothing. Task 8 looks for the CI step by its name,
  `the gates of stage 1`.

**Pinned:** gate 1 holds when every case compiles to a file that has the profile's start and end lines and the three
mode lines; gate 3 when `filament_mm` and `printed_length_mm` of `--facts` equal the filament length and the extruding distance
of `dry simulate --json` on the `--ir` file, each within 0.0000005 times the number of segments, because each is a sum
over them; and when the extents equal those the tool works out itself from the printing segments of that file (for an
arc, of its curve), within 0.000002, because an extent does not add up over the segments: at most four written numbers
make one (for an arc its start, the offset of the centre and the two that give the radius); gate 5 when something
prints and the picture of every case exists and has, in each of its two views, as many elements of the class `print` as
the `--ir` file has printing segments (a segment prints if it pushes filament and the head moves); gate 2 is the exit
code of `tools/klipper_emit_diff.py`, or `not run here` without `--klipper`.

- [ ] **Step 1: Write the failing tests** with a stub in place of `dry`: a stub that writes a file without `M83` makes
  gate 1 print `fails` and the tool exit 1; a stub whose facts differ from simulate by 0.01 mm makes gate 3 fail; a stub
  whose picture lacks one printing element, and one that writes no picture, make gate 5 fail; gates 4 and 6 print
  `not built` and leave the exit code at 0 when the others hold.
- [ ] **Step 2: Run them.** `python3 -m unittest discover -s tools/tests -p 'test_stage1_gates.py'`. Expected: import error.
- [ ] **Step 3: Implement** the tool.
- [ ] **Step 4: Run it.** `python3 tools/stage1_gates.py target/debug/dry`. Expected: gates 1, 3, 5 `holds`, gate 2
  `not run here`, gates 4 and 6 `not built`, exit 0.
- [ ] **Step 5: Close four gaps in the tests of Task 3's tool** (`tools/tests/test_klipper_emit_diff.py`). Its review
  found the tool right and the tests short: a move that only pushes filament, put behind the design, is noticed; a move
  on the line straight before the design's first line is noticed; a radius that is off by twice the tolerance is noticed
  (today no test fails when the tolerance is made five times larger); `--local` with a folder that exists and is not
  Klipper's source exits 2. Each new test must fail on a tool made wrong for it. If one shows that the tool is wrong,
  that is a row in `docs/findings.md` and a report, not a repair in this card.
- [ ] **Step 6: Open the pull request** with the title `tools: the gates of stage 1 are computed, not written`.

---

### Task 8: The plan page shows stage 1

**Owner:** `routine-dev`. **Card slug:** `plan-shows-stage1`.

Decided by the owner on 2027-01-02. Today `docs/plan.md` says that the step that is now is P2, a repair of import and
rewrite, and that P3 is next. The cards of stage 1 stand in P2, which the page counts as "0 of 6 repaired". The six
gates are on no page. The count of open defects does not say which of them a design meets on its way to a file.

**Files:**
- Modify: `tools/metrics.py`, `docs/metrics/plan.json`, `docs/workflow.md`, `docs/status.md`
- Written by the tool: `docs/plan.md`, `docs/metrics.md`, `docs/metrics/github.json`
- Test: `tools/tests/test_metrics.py`

**Interfaces:**
- Consumes: `stage1_gates.GATES` and the CI step `the gates of stage 1` (Task 7).
- Produces: the pages. No later task builds on its code.

**Pinned:**
- `collect` saves `main_ci["gates"]`: the conclusion of the step named `the gates of stage 1` in the latest finished CI
  run on main, and `null` when no job of that run has such a step. A function `gates_of(jobs)` picks it out of the
  answer of GitHub's jobs API, so that it is tested without GitHub. A `github.json` written before this card has no such
  key; the page reads that as `null`. `collect` takes the latest finished run that was not cancelled: a push that
  follows cancels the run before it, and such a run says nothing.
- `collect` also saves `main_ci["built"]`: the numbers of the gates that `GATES` of `tools/stage1_gates.py` calls built
  **at the commit of that run** (read from git, without running the file), and `[]` when the file is not there. Without
  it the card that builds a gate would say that the gate holds on main before it has run there.
- `docs/metrics/plan.json`: a step `S1` of the new kind `stage` stands after `P1`: "Stage 1 of the compiler: one design,
  one complete file, one real print". It has no findings. Its cards are #437 to #443, #449 and #450, which leave `P2`
  (`P2` keeps #434). A step `S2` of kind `later` stands after it: "Stage 2: the designs of the gallery print; it gets
  its own spec". `P2` to `P9` each get `"waits": "owner, 2027-01-01"`.
- A `stage` step is done when every gate of `GATES` is built and in `main_ci["built"]`, `main_ci["gates"]` is `success`,
  and its cards are merged.
  A finding of the plan may be fixed by the pull request of a card of a `stage` step as well as of a repair (today only
  a repair's counts): a defect on the way from a design to a file is repaired there while `P2` to `P9` wait.
  A step that waits and is not done has the state `waits`; it is neither the step that is now nor the next one. No step
  is removed or renamed, no finding moves, and no count of the wrong answers changes.
- `docs/plan.md` has the title `# Plan: stage 1, then the repairs` and begins with these lines, in this order:
  **Stage 1**, **Done**, **Now**, **Next**, **Waiting** (the steps that wait, and since when), **Wrong answers of the
  engine**. The line of stage 1 names the built gates by number with one of three states: they hold on main, with the
  commit; they have not run on main yet, when the key is `null`; they did not pass on main, with the commit and the
  conclusion, otherwise. A gate that is built here and is not in `main_ci["built"]` has not run on main yet, whatever
  the key says, and the line names it apart. Then it names the gates that are not built. A table of the six gates
  follows: number, what, state.
- `docs/metrics.md` gets two rows straight after "Known, reproduced, still open defects", each with the numbers of its
  findings and no target: the defects on the way from a design to a file, and those in import and rewrite only, whose
  repair waits. The row that follows them, "Change of that number", names the number it means: the open defects. The
  rule reads the `Where` cell of a finding and takes, of the names in backticks, those that are files
  (`name.ext`, with or without folders, also with a line or a range of lines behind it). A defect is in import and rewrite only when it names at least one file and
  every file it names is `gcode.rs` or lies under `gcode/`. `emit/gcode.rs` is another file, the writer that every
  design goes through: a defect that names it is on the way. Every other open defect is on the way too. Today: 15 on the way
  (F33, F34, F37, F43, F54, F55, F69, F71, F72, F96, F97, F98, F99, F100, F110) and 19 in import and rewrite only. The
  target of the total stays where it is: targets are the owner's.
- `docs/workflow.md`: the point "Decided by the owner on 2027-01-01" says that stage 1 is the step `S1`, which is now,
  that its state is the six gates on top of `plan.md`, and that `P2` to `P9` wait. The point on what to give the owner
  after a merge names the gates first. The point on open defects names the split. `docs/status.md`: the line that Task 7
  added points to the gates on `plan.md`.

- [ ] **Step 1: Write the failing tests**, with made-up data as the tests of `plan` and `render_plan` have it:
  `a_stage_step_is_now_until_its_gates_hold` (gates 4 and 6 not built: the step is now although the key says `success`
  and its cards are merged; with every gate built and `success` it is done); `a_step_that_waits_is_not_next` (now and
  next skip it, its state is `waits`, and the **Waiting** line lists it); `the_stage_line_has_three_states` (`success`,
  `null`, `failure`); `gates_of_finds_the_step` (a jobs answer with the step, one without it, one where it failed);
  `a_gate_built_here_has_not_run_on_main` (gate 4 is built in `GATES`, is not in the saved list, and the key says
  `success`: neither the line nor the table says that it holds; with all six built here the step stays now);
  `defects_are_split_by_the_files_they_name` (`gcode/lift.rs` and the name of a function: import and rewrite only;
  `verify.rs` and `gcode/lift.rs`: on the way; `emit/gcode.rs` alone: on the way; no file named: on the way);
  `a_card_that_is_next_in_a_step_that_waits_is_a_problem` (`check` refuses it, as it refuses a running card outside the
  step that is now); `a_card_of_a_stage_may_fix_a_finding_of_the_plan`.
- [ ] **Step 2: Run them.** `python3 -m unittest discover -s tools/tests -p 'test_metrics.py'`. Expected: the new tests
  fail.
- [ ] **Step 3: Implement**, change `plan.json`, then run `python3 tools/metrics.py collect`. A test found on main that
  pins the old first lines of the page changes in a commit of its own with the `Test-change:` trailer.
- [ ] **Step 4: Run** `python3 tools/metrics.py plan | sed -n '5,10p'` and `python3 tools/metrics.py check`. Expected:
  the first line says that gates 1, 2, 3 and 5 hold on main (Task 7 is merged, so the step has run there) and that 4 and
  6 are not built; **Now** is `S1`, **Next** is `S2`, **Waiting** lists `P2` to `P9`; the wrong answers are the numbers
  of before; `check` exits 0.
- [ ] **Step 5: Open the pull request** with the title `tools: the plan page shows stage 1 and what waits`.

---

### Task 9: The card tools stop guessing

**Owner:** `routine-dev`. **Card slug:** `card-tools`.

Decided by the owner on 2027-01-02, from what this plan cost. #440 wrote the number of its pull request before it had
one. A dependency update took that number, which cost a commit, a review round and two full checks. One full check
failed because the disk was full, and two because the machine was busy with other work. #438 lost a review round to the
generated CLI reference, which the list of steps before a review does not name.

**Files:**
- Modify: `tools/card.py`, `tools/metrics.py`, `docs/workflow.md`
- Written by the tool: `docs/metrics.md`, `docs/plan.md`
- Test: `tools/tests/test_card.py`, `tools/tests/test_metrics.py`

**Pinned, the number:**
- A record of `docs/metrics/records.json` may hold `"pr": null`: the pull request of that card is not known yet. A
  card's own pull request writes it so, and its row of the board says `done` with no number.
- `tools/metrics.py collect` fills it in. For a record without a number it asks GitHub which merged pull request closed
  the issue (`gh issue view N --json closedByPullRequestsReferences`), writes the number into `records.json`, and keeps
  the layout of the file, one card a line. An issue that no merged pull request closed stays `null`. Where several
  merged pull requests name the issue, it is the one that closed it: the last one merged not later than the issue was
  closed (`closedAt`), and none while the issue is open. So the next card brings the number, as it brings the review
  rounds today.
- `tools/metrics.py check` accepts one record without a number, the card of this very pull request. Two are a problem
  ("run tools/metrics.py collect"). A record without a number is not "the pull request of two cards". The pages show such a
  card by its issue, and "not known yet" where the number would stand.
- A row of the board that says `done` needs a record of that card, and no longer a number. Where a row gives a number,
  it must be the record's, as today.
- A finding is `fixed` with the number of its card or of its pull request (`fixed, #441`). For a finding of the plan
  that number must be a card of a repair or of a `stage` step, or its pull request.
- `tools/card.py merge PR` accepts a record that names this pull request, or a record without a number whose issue the
  pull request closes (the `Closes #N` of its description) and that main does not hold yet: after a merge main holds the
  card's record without a number until the next `collect`, and a later `Fixes #N` must not pass on it.
- This card's own record is the first without a number.

**Pinned, the machine:**
- `card.py check` does not start on a machine that is not ready, and says why. Not ready: less than 20 GiB free on the
  volume of the worktree or of the temporary folder (`tempfile.gettempdir()`), or a load average of the last minute of
  twice the number of processors or more (`os.getloadavg()`, `os.cpu_count()`; where the system gives no load average,
  the load is not asked). A refused start is not a run and leaves no line in the log of the checks.
- `--wait MINUTES` asks again every 30 seconds until the machine is ready or the time is over. `--anyway` starts at once.
- Every run's line in the log of the checks gains `"machine"`: the free space and the load at its start, and whether it
  was started with `--anyway` on a machine that was not ready. A run that did not pass and whose output, or the full
  log of one of its failed steps, says `No space left on device` gains `"disk_full": true` (`check_all.py` prints only
  the last 15 lines of such a log, and in #440 the message stood on line 13 of 43).
- `card.py merge` writes `Full-checks: 4, 2 passed, 1 on a machine that was not ready` when at least one run that did
  not pass had a full disk or was started on a machine that was not ready, and the line of today otherwise.
  `tools/metrics.py` reads both forms and shows the third number in the column "Full checks" of `docs/metrics.md`. What
  is saved for the pull requests of before does not change.
- The check at the start cannot see other work that fills the disk or loads the machine while the full check runs. That
  happened in #440, with more than 30 GiB free at the start. The log then says `disk_full`, and the page counts the run
  as one on a machine that was not ready.

**Pinned, the text** (`docs/workflow.md`): the list before a review names the generated CLI reference (`npm run
reference` in `docs/site`, when the help of a command or a source that
`docs/site/reference/generated/manifest.json` lists changed: #443 lost a full check to the hash of `docs/16`). The section on metrics says that a card's record holds
no number and that the next card's `collect` fills it in. "After a merge" says that a finding is `fixed` with the number
of its card or of its pull request. The guards say that `card.py check` does not start on a machine that is not ready.

- [ ] **Step 1: Write the failing tests.** In `tools/tests/test_metrics.py`: `one_record_without_a_number_is_accepted`;
  `two_records_without_a_number_are_a_problem`; `collect_fills_in_the_number` (an answer of GitHub that names the pull
  request; one that names none leaves `null`; the file keeps one card a line); `a_done_row_needs_a_record_not_a_number`;
  `a_finding_is_fixed_with_the_number_of_its_card`; `full_checks_reads_both_forms`. In `tools/tests/test_card.py`:
  `merge_accepts_a_record_without_a_number_for_the_issue_it_closes`; `merge_refuses_when_the_issue_differs`;
  `check_refuses_a_machine_that_is_not_ready` (12 GiB free: refused, the message names the figure, no line in the log;
  a load of 25 on 10 processors: refused); `check_waits_until_ready`; `check_starts_anyway_and_says_so_in_the_log`;
  `a_full_disk_is_recorded` (an output with `No space left on device`); `the_line_of_the_merge_counts_the_machine`. The
  machine's figures come from functions that the tests replace: no test fills a disk or loads a machine.
- [ ] **Step 2: Run them.** `python3 -m unittest discover -s tools/tests -p 'test_card.py'`, and the same for
  `test_metrics.py`. Expected: the new tests fail.
- [ ] **Step 3: Implement.** A test found on main that pins what this card changes on purpose (a `done` row without a
  number is a problem; a record needs a number) changes in a commit of its own with the `Test-change:` trailer.
- [ ] **Step 4: Run** both test files and `python3 tools/metrics.py check`. Expected: pass, exit 0.
- [ ] **Step 5: Open the pull request** with the title
  `tools: a card does not guess its pull request number, and a check waits for a machine that is ready`.

### Task 10: What the final review found at the edges of `dry compile`

**Owner:** `kernel-engineer`. **Card slug:** `compile-edges`.

The final review of the plan found the design's motion, filament, temperature and fan right in every file it made, and six
faults around them. Each is silent today. This card is the one repair of that review; what is not listed here is a row of
`docs/findings.md` or belongs to the next plan.

**Files:**
- Modify: `crates/core/src/complete.rs`, `crates/cli/src/main.rs`, `crates/cli/src/picture.rs`
- Modify: `README.md`, `crates/cli/README.md`, `docs/14-known-limitations.md`, `docs/16-support-matrix.md`,
  `docs/system.md`, `docs/findings.md`, `docs/status.md`, `docs/metrics/records.json`
- Written by tools: `docs/metrics.md`, `docs/plan.md`, `docs/site/reference/generated/`
- Test: `crates/core/tests/complete_file.rs`, `crates/cli/tests/compile.rs`

**Interfaces:**
- Produces: `CompleteFile.warnings: Vec<String>`, in the order of the file: what the reader of a good file must know. The
  CLI prints each on stderr as `warning: PROFILE: TEXT`, writes the files and exits 0.
- Produces: `CompleteError::NotHomed`, with the axes that no command homed.

**Pinned, refusals** (exit 1, nothing written, the old files stay):
- **Homing.** At the first move of the design, X, Y and Z have each been homed by an earlier line of the file, a verbatim
  line of the design included. Otherwise the message names the axes and says to put `G28` in the start of the profile.
  What is refused today for an unknown value (a start with a macro, F109) keeps its message, so this check comes after the
  comparison of that move.
- **Tool.** Where a segment states a tool, the machine state knows the active tool and it is that one. Otherwise the
  message names both and says that Dry writes no tool change (F34) and that the start has to select the tool.
- **Tilt.** A segment whose orientation is stated and is not exactly (0, 0, 1) is refused: the file has three axes.

**Pinned, the end of the file:**
- The end of the profile runs in the mode of `E` that the profile means, not in the design's `M83`. If the start is known
  to leave `E` relative, nothing is added. Otherwise `M82` and `G92 E0` stand between `; end of design motion` and the end.
- Why `G92 E0`, and why also for a start that says nothing: of the 635 ends of `conformance/profiles`, 89 move another
  amount of filament under `M83` than under these two lines when they are read as Marlin, which all of them name, and 95
  when they are read as Klipper. All of them are of profiles whose start says `M82` or nothing, and that are written for
  absolute `E`; `G92 E10` and `G1 E7` pull 3 mm there and push 7 mm today. `M82` alone would leave `E` at the sum of the
  print, and `G1 E-1` would pull back all of it.
- `G90` and `G21` stay in force for the end, as a slicer leaves them. No start of the catalogue leaves `G91` or `G20`.

**Pinned, warnings:**
- **Arcs.** The design's moves, as read back, hold an arc, and the firmware is Klipper: how many, that Klipper runs
  `G2` and `G3` only with a `[gcode_arcs]` section in `printer.cfg`, and that without it the arcs are missing and the move
  after each starts elsewhere. On Marlin the same with `ARC_SUPPORT`, which is on by default and which small boards turn
  off. None on RepRapFirmware.
- **Heaters.** After the last line of the file a nozzle or bed target above 0 is known: which, how hot, and the command that
  turns it off. An unknown target gives no warning.
- **Filament.** The design brings its own `resolve_params` and its filament diameter is not the profile's: both numbers, and
  that the design's is used. This one is of the CLI.

**Pinned, the user's files:**
- The design and the profile join the comparison of paths: no output may be one of them. Exit 2 before anything is read, like
  two outputs at one place.
- A picture that Dry draws holds a comment, `<!-- drawn by dry compile -->`. The default picture, `OUT` with the extension
  `svg`, never replaces a file without it: exit 2 before anything is read, with a message that names the file, `--picture`
  and `--no-picture`. A path given with `--picture` is replaced like `--out`.
- Standard output gains the line `picture: PATH` when a picture was written.

**Pinned, the docs:**
- `README.md`, `crates/cli/README.md` and `docs/16` say what `dry compile` does today, that gates 1, 2, 3 and 5 hold, and that
  nothing has been printed yet. The quickstart has a `dry compile` command that works from the root of the repository, and
  says how a design of the Python SDK gets there. Run what you write.
- `docs/14` names what a file of `dry compile` takes for granted: the sections and build options of arcs, that no built-in
  command is replaced, that factors and offsets have their power-on values. `conformance/machine-model/README.md` has the
  list. It says that `SET_GCODE_OFFSET X=0 Y=0 Z=0` also clears a `Z` offset the user tuned, and that an end that moves
  filament more than once should state `M82` or `M83`.
- `docs/findings.md`: a row, `fixed` with this card, for each of the six faults (arcs, files, the mode of `E` at the end,
  tool, homing, `README.md`), and its number in `escaped` of the card that brought it in. Open rows of the kind `gap`: a
  design's unknown fields are ignored (`{"op":"temperature","nozzle":215,"bed":60}` says nothing about the bed);
  `dry verify` rejects the `--ir` of an accepted design whose start does the heating; the `dry-check-*` folders of
  `tools/check_all.py` are never removed. F109 also says that the refusal names the value and not the line that lost it
  (`M862.3` in the start, 73 starts of the catalogue).
- `docs/system.md`: the requirement comes first, as always.

- [ ] **Step 1: Write the failing tests.** In `complete_file.rs`, each for the firmwares it concerns: a start without `G28`,
  and with `G28 X Y`, is refused and names the axes, and a verbatim `G28` of the design counts; a tool that the start did
  not select is refused, before the first move and after it, and the one it did select passes; a tilted segment is refused;
  the end `G92 E10`, `G1 E7` pulls 3 mm behind a start with `M82` and behind one that says nothing, and runs as it stands
  behind one with `M83`; an arc warns on Klipper and Marlin and not on RepRapFirmware, and a straight design does not; the
  end `M84` warns of both heaters, and an end that turns them off does not. Also the test that no card has: `ACTIVATE_EXTRUDER`
  of Klipper in the design. In `compile.rs`: an output at the place of the design and of the profile; a default picture over
  a foreign `.svg`, and over one of Dry's own; the line `picture:`; the two diameters.
- [ ] **Step 2: Run them** and keep the output. Expected: every one fails for its own reason.
- [ ] **Step 3: Implement.** Starts of older tests that do not home change in a commit of their own with the
  `Test-change:` trailer.
- [ ] **Step 4: Run** the tests of both crates, `python3 tools/stage1_gates.py DRY --klipper --local KLIPPER`, and
  `npm run reference` in `docs/site` if a listed source changed. Expected: pass; gates 1, 2, 3 and 5 hold.
- [ ] **Step 5: Open the pull request** with the title
  `fix: dry compile homes, ends as the profile means, and keeps your files`.
