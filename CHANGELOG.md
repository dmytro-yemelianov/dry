# Changelog

All notable changes to the Dry compiler project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Dry IR and the
profile/report contracts version independently (see `docs/10-dry-ir-v0-spec.md` and
`docs/11-profiles-and-reports.md`).

## [Unreleased]

### Added
- **`dry compile` checks the edges of its file, and keeps the files of its user** (#455). It refuses a start that does not
  home X, Y and Z, a design for another tool than the one that the start selects, and a tilted design. The end of the
  profile runs with absolute `E` from 0 (`M82`, `G92 E0`) unless the start leaves `E` relative, where it ran in the `M83`
  of the design before. It warns of arcs, which Klipper runs only with `[gcode_arcs]` and Marlin only with `ARC_SUPPORT`, of
  a heater that stays on after the last line, and of a design for another filament diameter than that of the profile. No
  output may be the design or the profile itself, and without `--picture` only a picture that `dry compile` drew is
  replaced. Standard output names the picture. In the core: `CompleteFile::warnings` and `CompleteError::NotHomed`.
- **The gates of stage 1 are computed:** `tools/stage1_gates.py DRY [--klipper]` compiles the designs of
  `conformance/stage1/cases.json` and prints for each of the six gates whether it holds, fails, is not built or was not
  run, and what was checked. It exits with 1 if a built gate fails. CI runs it with `--klipper` (#443).
- **`dry compile` draws a picture of what the written file will draw:** one SVG with a view from above and one from
  the side, out of the moves that were read back from the file, with arcs drawn round. Printing moves are solid, and a
  line printed twice is darker; moves without filament are dashed; the start and the end sequences have their own colour.
  It goes to `OUT` with the extension `svg`, or to `--picture PATH`, and `--no-picture` draws none. A picture is written
  by default, so `-o part.svg` is refused without `--no-picture`. In the
  core: `FileMove::turn`, the arc of a move as it was read (#442).
- **`dry compile` checks a design against the profile before it writes** and states the facts. It verifies the design
  as `dry verify` does, with the temperatures that are in effect in the file, so a design that leaves the heating to the
  start of the profile passes only if that start heats enough. An error, such as a move outside the build volume, writes
  nothing and exits with 1; a warning is printed to stderr and the file is written. On success it prints the printed
  length, filament, time and extent, and `--facts` has `time_s`. A `temperature` or `fan` after the design's last move,
  dwell or verbatim line is named on stderr. Two of `--out`, `--ir` and `--facts` whose paths differ only in case are
  refused on every system (#441).
- **`dry compile` writes the nozzle temperature and the fan of a design** before the first move they hold for, on
  Klipper, Marlin and RepRapFirmware: `M109` until the design has printed, `M104` after that, and `M106`. They are
  read back at every move. A file that is not known to heat the nozzle where the design prints, primes or first
  retracts is refused and no longer written with a warning. So is a value that the firmware takes for another one,
  such as 215.5 °C on Marlin. The bed stays with the start of the profile, and cooling down with its end: what a
  design states after its last move, dwell or verbatim line is not written. CI has Klipper hold the temperature and the fan of each move, for
  the vase and a fourth design, and notice two more wrong files. `dry emit` still writes motion only, and its help
  says so (F34). In the core: `complete::in_effect`, which gives each segment without a temperature the one that the
  file has there (#440).
- **`dry compile DESIGN --profile PROFILE -o OUT.gcode`** writes a complete file for Klipper, Marlin or RepRapFirmware:
  the start of the profile, `G90`, `G21`, `M83`, the motion of the design, the end of the profile. Before it is written,
  the file is read back as that firmware reads it, and every move of the design must have its place, filament and speed;
  otherwise nothing is written and the exit code is 1. `--ir` also writes the IR, `--facts` the length, filament and
  extents that were read back. The tool of a design is not written, and a start sequence that calls a Klipper
  macro, or selects no tool on RepRapFirmware, is refused (F109). In the core: `complete::complete_file` and `read_back` (#438).
- CI has Klipper execute the files that `dry compile` writes for three designs (a square, a circle of arcs and the trial
  vase, `conformance/stage1/`), and every move of the design must have the place, filament and speed of the Dry IR.
  Seven files made wrong on purpose must be noticed. `dry compile` refuses a design that retracts before its first move
  (F111) (#439).
- **`verify` says what it could not check.** The new rule `not-checked` (warning) names a rule in force that could not
  judge some moves, the value that is unknown, the number of moves and the first of them. There is one finding for
  each rule and value. Before, `bounds`, `speed`, `bead`, `bead-volume`, `monotonic-z`, the first-layer rules and
  others skipped such moves in silence. An axis that the program has not stated yet is not reported while the machine
  only travels, so a clean file gets no new warning. The finding itself does not change `ok` or exit codes, and
  `rules_evaluated` has one entry more: 12 without contracts, 29 with all (#411).
- **`upload --print` stops on `not-checked`,** as on any warning, so a few files that used to start need `--force` or a
  correction: those that print before they state X, Y, Z or a feedrate that a limit of the profile or a flag needs (#411).
- CI compares how Klipper understands each slicer corpus file before and after `rewrite-gcode --mode safe`:
  the same path, filament and speed, with every other command kept at its place. What a command does that
  Klipper does not know, such as Bambu's, is not checked (#395).

### Removed
These wrote programs that move a machine wrongly. They now stop with an error and write no file, in the CLI
and in every SDK. Do not run programs that earlier versions made with them (#386).
- **Lathe:** `dry generate lathe-facing` and `lathe-turning`, `lathe_facing_ops` / `latheFacingOps` and
  `lathe_turning_ops` / `latheTurningOps`. Every cut came out as a `G0` rapid. There is no replacement.
- **Helical pocket entry:** `dry generate pocket --helical-entry true` and `helicalEntry: true`. The helix cut into
  the wall of the pocket. Leave the option out for a straight plunge.
- **5-axis G-code, with any rotary axes** (`dry emit --five-axis`, `five_axis=True`, `fiveAxis: true`). For B/C and
  A/C, X, Y and Z were wrong wherever the tool is tilted. For A/B, the default of the SDKs, the sign of `A` was
  wrong. Use 3-axis output, which leaves the tilt out. KRL, APT, IRBCAM and OpenToolpath output still works.
- **`rewrite-gcode --mode max`, `--optimize --reorder-travel` and `upload --rewrite max` on CNC programs.** They
  raised every cut by 0.4 mm. Use `--mode safe`. Printer files are rewritten as before. A file that could be
  either is rewritten with a warning, and `optimize --reorder-travel` warns when the feed moves of its input
  deposit nothing. `explain --llm` no longer runs `max` on such files, and lists the reason under
  `advisories` in its JSON (#382).
- **STEP slicing** (`dry generate brep`, `slice_step_solid` / `sliceStepSolid`, `slice_brep_assembly`,
  `slice_brep_assembly_csg` and their TS forms). Part placement was ignored and other files were sliced as a cylinder
  (#402). The Rust API is unchanged.
- **Studio:** "Download Optimized G-Code" (it held the original lines), and the "G-code + macros" export when its
  `M82` or `M83` would not match the E values. That includes the default settings on a design: tick "Relative E".
- **Purge line macro:** refused by `/api/macros` and MCP (it retracted 28.8 mm in absolute mode), and Studio
  G-code exports with a macro are refused when a move would be read in the wrong E mode, or when a macro that
  touches E stands before the moves of a loaded file. The purge line and prime blob cannot be added at the end. **Studio Macros panel:** the coasting wipe and laser lead-in (#402).
- **FreeCAD module:** `spline`, `clothoid`, `bezier` and `polyline` ops, which were dropped (#402).
- **`/api/macros`:** `coasting_seam_wipe`, `chamber_heatsoak`, `timelapse_park_shutter` and `laser_ramp_leadin` answer
  501, and unknown macros 404. They used to report success with only a comment (#402).
- **MCP server:** `dry_generate_pocket` (cut outside the pocket), `dry_generate_macro`, and unknown machine ids.
  `dry_verify_safety` no longer answers `is_machine_safe: true`; it is `false` or `null` (#402).
- **Fusion 360 post:** helical arcs and arcs outside the XY plane (written without Z). **FreeCAD module:** arc
  conversion (absolute `I`/`J`) (#402).

### Changed
- **Dry is a toolpath compiler again.** A design written as code is lowered to the Dry IR, checked, simulated and written
  for one machine; reading and checking G-code that Dry did not write is part of it, not a separate product. This replaces
  the entry on what Dry is below (#432). Dry does not yet write a complete printable file; stage 1 of
  [`docs/00-vision-and-scope.md`](docs/00-vision-and-scope.md) builds it. No code changes with this (#437).
- In Rust, `dry_llm::generate_offline_cam_from_prompt` returns a `Result`, because lathe prompts are refused (#386).
- **What Dry is.** The README and [`docs/00-vision-and-scope.md`](docs/00-vision-and-scope.md) now describe a check of
  printer G-code before it is printed. Toolpaths written as code come later. CNC, robots, 5-axis, lathe, TPMS, Studio,
  the hosted service and the licence issuer promise nothing. No code changes with this (#432).

### Fixed
- **`dry compile` waits for the nozzle, and its end never pulls back the print** (#458). Until the design has printed,
  `M109` stands before a segment if nothing has waited for the target: a start with only `M104 S220` let the print begin
  while the nozzle was warming up. `G92 E0` stands before every end of a profile; behind a start with `M83`, an end with
  `G90` (Marlin) or `M82` and then `G1 E-2` pulled back all that was printed. On RepRapFirmware the warning about a heater
  that stays on says what `stop.g` may do, and the refusal of an orientation names it and what fits. In the core:
  `machine::Command::name`, and `machine` exports `Whose`.
- **`verify` and `dry compile` refuse a cold `unretract` of a design** (F33, #458). `cold-extrusion` judges every segment that
  pushes filament, also one without volume. A retraction is not judged, and nothing changes for G-code that is read.
- **A Klipper or Duet profile no longer makes `E` relative in a file that never states `M82` or `M83`.** `rewrite-gcode` and
  `upload --rewrite` wrote such a file with a multiple of its filament, 6 mm instead of 3 in a short example, and the other
  commands and the verify runner judged that amount. Do not print files that earlier versions rewrote that way. `E` is now
  absolute, as these printers have it from power-on, and the CLI names on stderr the first line where that matters. If your
  printer has `M83` in force from elsewhere, such as `config.g`, write `M83` at the top of the file (#424).
- **A rewrite of a file that never states `M82` or `M83` is right on a printer in either mode.** Until the
  file states the mode it copies the moves with `E`, and before a `G90` every move, and optimises none of them. Before, five
  moves with `E1` could become 1 mm instead of 5 without a profile. `upload --print` does not start such a file without `--force` (#424).
- After a line such as `M104 S200 M82` a rewrite no longer writes a `G90` that makes `E` absolute on Marlin, and in a printer's
  file it puts a feedrate back as `G1 F50`, not `F50`, which Klipper does not know (#424).
- **`rewrite-gcode` and `upload --rewrite` no longer push too much filament on RepRapFirmware (Duet).** In a file with
  absolute `E` (`M82`), a line that the rewrite keeps, for example the first move after `T0`, `G11` or `M486`, was counted
  from an old coordinate: 101 mm instead of 1 in a short example. `safe`, `balanced`, `--optimize` and the plain rewrite did
  it, and `max` in some files. Such a file now gets a `G92 E` before the kept line, and Klipper and Marlin push what they did.
  Do not print files with `M82` that earlier versions rewrote on such a printer. Files with `M83` were right.
  This holds for kept lines with several commands too, such as `G1 X33 E5 M83` or `M106 S5 G1 X33 E5`. After `G30`, `G53`-`G59`,
  `G80`, `G93`, `G94` and `G1 H1` the rewrite keeps the next move with absolute `E`, because `E` may have changed.
- **Import reports an absolute `E` that comes after relative ones without `G92 E` between**, and says why. RepRapFirmware pushes
  another amount there than Klipper and Marlin. `review-gcode`, `review-batch` and `explain` check limits with the amount of the
  firmware that the profile names, and `upload` with Klipper's, because it sends to Moonraker; it says so if the profile names
  another firmware. Without a named firmware both are checked: an error of only one is `not-checked`, unless the other firmware
  has an error too. So a file that breaks a limit in one reading only now exits 0 without a named firmware, where it exited 1
  if that was the reading of Klipper and Marlin. A profile with the `flavor` `klipper`, `marlin` or `duet` avoids that. Rewrite keeps the line. An `M82` or `M83` beside a move with `E` is reported in CNC programs as well.
- **`verify` and `review-gcode` no longer miss two unsafe moves.** An extruding `G0` below the minimum
  nozzle temperature is now a `cold-extrusion` error, as it already was for `G1`, so such a file now fails.
  The flow of a move cannot be checked against `--max-flow` when its start position is unknown, such as on
  the first line of a file, or when no `F` came before it; the report now says so with a `not-checked`
  warning instead of "no findings". `upload --print` stops on that warning, as on any other. A move after
  homing (`G28`) is not covered yet: the importer keeps the position from before it (#383).
- **Import no longer takes the `T` of a printer command for a tool change.** `M104 S200 T1` selected tool 1 and
  lost the temperature, and `M204 T4000` selected tool 4000. The temperature now belongs to the tool the
  command names, so `verify --min-temp` finds cold extrusion after `M104 T1 S20` and `T1`, and heating one
  tool does not change the moves of another. Once a file heats a tool by number, a tool that it never heats
  counts as cold. This also affects printers with several filaments in one nozzle: a file with `M104 S220 T0`
  now fails `--min-temp` after `T1`, and a nozzle cooled under one tool number can look hot under another.
  Leave the tool number out of all heater commands there. Commands such as `M204 T4000` and `M221 S90 T1`
  are now reported as `unmodeled-gcode`, so `review-gcode` shows more warnings. `T` still selects a tool in
  CNC lines such as `M6 T1`. Beside another command, as in `M5 T1`, the selection is now reported, and beside
  one that has its own `T` on printers (such as `G12`, `G29`, `G31`, `G34`, `M21`, `M24`) it no longer
  selects (#385).
- **`verify --monotonic-z` now checks a spline along its whole curve.** It compared only the two ends, so a
  spline that dipped and came back passed. A spline can also dip between points that never go down, for
  example from Z 0.2 through 0.2 to 0.4, so a design that passed before can now fail. A fall of 0.000001 mm or
  less inside a spline is taken for rounding and passes; because output is rounded, it can still appear as one
  0.000001 mm step in the G-code. The start and end of every move are compared exactly, as before (#384).
- **`verify` no longer judges from a value it only partly knows.** These were false errors: `max-flow` and `bead-volume`
  from the length of some axes only, retraction limits on a wipe from an unknown start, `speed` on a move without a
  feedrate, `arc-length` with an unknown climb taken for 0, and `bounds` at 0 for a spline from an unknown start. They
  are reported as `not-checked` now, or not at all for the last two. A file whose only errors were of this kind now
  passes with a warning and exits 0. That includes `F0`, which the IR cannot tell from no feedrate. What is known is
  still judged: `G1 X500` after `G28` stays a `bounds` error (#411).
- **`verify` finds more where values are known.** `junction-velocity` also judges corners at an unknown Z that does not
  move (#411).
- **The gate of `rewrite-gcode`, `upload --rewrite` and `recommend` refuses a span** in which a rule that gives errors
  can no longer be checked because of the rewrite, and names `not-checked` as the reason. It also refuses a slowed span
  below `speed_range` that it used to accept when another move of the span had no feedrate (#411).

- **Import no longer loses a command when a line of a printer file holds several.** After `M104 S200`, both `G90 M104 S20`
  and `M104 S20 M106 S255` left 200 °C, so cold extrusion passed `--min-temp`, and `G90 T1` lost the tool. RepRapFirmware
  runs every command of a line, Marlin and Klipper only the first. Where that makes a difference, the line is now
  reported as `unmodeled-gcode` with the names of all its commands, and a temperature, tool or fan it may have changed
  counts as not set until the file states it again. This can also fail a file that is hot (`G90 M104 S210`); put each
  command on its own line. A line that begins with a move is read as that one move with all words of the line, as Marlin
  and Klipper make it; a line that begins with another command gives every move on it. `upload --print` stops on such a
  line, as on any warning. Files with one command a line are read as before, and so are CNC programs and all others
  that a mill may run (#413).


## [0.13.0] - 2026-12-28

This release changes what several commands output. Earlier versions could turn imported cuts into rapids
and drop moves after homing, so rewrite and re-check any G-code produced by v0.12.0 or earlier.

**Before upgrading:**
- `dry emit --format robot-rapid` and profiles with `firmware.flavor` set to `rapid` now fail with an error.
- Dry IR written by this version can contain the optional `at_feed` field. A reader that ignores it can
  output a commanded feed move as a rapid.
- The Python safety hooks no longer mark a file as passed when they could not check it.
- For CNC programs use `rewrite-gcode --mode safe`. `--mode max` still lifts cuts above their programmed
  depth (#382).

### Security
- **Imported `G1`/`G2`/`G3` moves are no longer output as rapids.** A move without an `E` word was
  written as `G0`, so every cut of a milling program became a rapid in `emit` and `rewrite-gcode`, for
  all g-code flavors as well as IRBCAM, APT, KRL and STEP-NC, with or without a mill profile. Do not run
  CNC programs that earlier versions imported and wrote out again. Slicer travels written as `G1` now
  stay `G1` too.
- **`rewrite-gcode` and `upload --rewrite` no longer drop moves after homing or an origin reset.** An axis
  equal to its last written value was left out even when `G28`, `G92`, a tool change or a macro had moved
  the machine in between, so `G1 Z10` after `G28` disappeared. Rewritten spans also left `G21`, `G90` and
  the extruder mode in force, which changed the meaning of kept lines: `G92 X1` in an inch program
  became 1 mm. Check files rewritten by earlier versions, above all the first moves after homing.
- **`rewrite-gcode` now rewrites only plain motion lines and copies everything else.** A move on a line
  with another command was not seen, so in `Z-1 M8` followed by `G0 Z5` the retract was dropped and the
  next rapid crossed at Z-1. Holes after `G81` became rapids, `G18`/`G19` arcs became XY arcs, `M3`,
  `M8` and `S` words on a move were deleted, and `G93` moves lost their `F`. All of these are now kept
  as written. Do not run CNC programs rewritten by earlier versions that contain any of them.
- **Travel reordering no longer changes where a toolpath ends.** `--mode max` and `--reorder-travel` could
  print another run last, so the next kept line extruded in a straight line across the part. They could
  also print a higher layer before a lower one. The first and last run now keep their places, runs only
  trade places within a layer, and an order that is not shorter is not used. `rewrite-gcode` refuses any
  replacement that ends elsewhere than the source. Check files written by earlier versions with either
  option.
- **`--mode max` and `--reorder-travel` no longer lose retractions.** Coasting removed a `G1 E-0.8` at the end
  of a run and kept the `G1 E0.8` after the travel, so the nozzle oozed on every such travel and
  over-extruded after it. Coasting now acts on the last bead before the retraction. Reordering keeps each
  prime behind its own retraction. Do not print files that earlier versions wrote with either option if
  the slicer retracts with `E` words.
- **Merging no longer changes a bead.** `optimize`, every `rewrite-gcode` mode, `--optimize` and
  `upload --rewrite` joined straight moves whatever they extruded. A bead followed by a wipe in the same
  direction (`G1 X10 E1`, `G1 X12 E-0.4`) became one thin bead that was 2 mm too long, and the prime after
  the travel then pushed out more than had been retracted. A bead and a thinner one after it were averaged.
  Moves are now joined only if each keeps its filament per millimetre, apart from rounding. Do not print
  files that earlier versions wrote if the slicer wipes while retracting.
- **`rewrite-gcode` handles programs with jumps and subprograms.** It deleted the line numbers that `M97`
  jumps to, and wrote a subprogram called under `G91` in absolute coordinates. Labelled lines are now
  copied, and modes and position are unknown after a call or label until the file states them again.
  Motion under `G41`/`G42` is copied as well.
- **Text and parameters of printer commands are no longer read as moves or modes.** `M117 G91` switched
  import to relative moves, `M106 P0 S1 X0.8` became a move to X0.8, and `M109 S200 B230` failed the import.
  `M38 G91` is a file name on a printer and a mode change on a mill, so `rewrite-gcode` copies all motion
  after such a line until the file states its modes again. A comment in parentheses, as in `M30 (END)`, is
  not such text, except in a program for a printer. A `;` or `*` inside one no longer hides the rest of
  the line, so the `G91` in `M8 (A;B) G91` is seen.
- **`import-gcode` says what it leaves out.** Spindle and coolant words, canned cycles, offsets and arcs
  outside `G17` are not part of the IR, and a program emitted from it lacks them. They are now listed on
  stderr and by `review-gcode`. `Z5 M9` and `G90 X10` are imported as the moves they are, a hole after
  `G81` is no longer imported as a rapid, and a `G18`/`G19` arc is no longer imported as an XY arc.
- **ABB RAPID output is disabled.** The emitter wrote mm/min feedrates as mm/s `speeddata`, so
  programs ran 60 times too fast. It also gave moves without an orientation a tool-up pose and
  silently dropped splines and manual g-code. `dry emit --format robot-rapid`, profiles with
  `firmware.flavor` set to `rapid`, the core API, Python, wasm and TypeScript now refuse with an
  error before writing anything. Do not run RAPID modules emitted by earlier versions. `robot-krl`
  is a separate emitter and is unchanged.
- **Arc fitting is disabled in every optimisation pipeline.** `arc_fit` checked only the vertices of
  a run against the fitted circle, so the four sides of a 20 mm square became one full circle, and
  `rewrite-gcode --mode safe` accepted it. `dry optimize`, `rewrite-gcode` (`--optimize` and every
  `--mode`), `upload --rewrite` and the SDK optimizers no longer turn lines into `G2`/`G3`; arcs
  already in the input are kept. Check any arcs in files rewritten by earlier versions. The Rust
  `arc_fit` function stays callable but is deprecated, with the defect documented.
- **The Python safety hooks no longer report unchecked files as passed.** The slicer, Moonraker,
  OctoPrint and LinuxCNC hooks called a verifier the Python package does not export, so every file
  passed. They now refuse every file until that verifier exists; use `dry review-gcode` instead.
  G-code stamped `Verified: PASSED` by an earlier slicer hook, and its `.dry.html` report, was never
  checked: review those files again before running them. The OctoPrint hook does not block prints.
- **The Cura script and `dry_postprocess.sh` no longer claim to optimize.** The Cura script only
  ever added a header; the shell hook added one or failed. The shell hook now refuses and leaves the
  file untouched, and the Studio slicer wizard no longer offers a command that cannot run.
- **Dependencies with known advisories are updated in every build root.** This includes
  `ed25519-dalek` 2 to 3 (licence verification), `zip` 0.6 to 9.0.5 (tests only), rustls, quinn,
  serde_json, vite, undici and ws. `cargo audit` reports no vulnerabilities in any lockfile, and the
  npm audit gates pass.

### Added
- **Dry IR segments have an optional `at_feed` marker**, set by g-code import on a travel commanded at a
  feedrate. Toolpaths without it are encoded byte for byte as before. With it, `DRY0` is written at
  `enc_ver 4` and `DRY1` sets flag bit 23, so older readers refuse the file. Older `DRY2` and 3MF
  readers see a feed move. Older JSON readers ignore the marker.
- `ImportedGcode::rewrite_spans` in `dry-core` returns the spans a rewrite may replace, and
  `with_rewritten_spans` the whole toolpath with them in place. `emit_source_preserving_spans` takes one
  toolpath per rewrite span instead of one per motion span.

### Changed
- **Merging to `main` no longer deploys `services/cloud` to staging.** The hosted beta is paused until
  the core re-verification milestone is done, so `deploy-verify` deploys only for a manual run or a
  version tag. The policy check fails if the old condition returns (#380).
- `rewrite-gcode` copies motion lines it cannot state exactly, such as a relative move at the start of a
  file, and reports how many. The savings `dry explain` predicts are computed over the same spans.
- Plasma, laser and `reverse` refuse a marked move, because neither a traverse nor a cut is known to be
  right. Dexel stock simulation now removes material along it.

## [0.12.0] - 2026-09-09

### Added
- **Native OpenToolpath (.otp) container packaging and emission.** Added `--format otp` to `dry emit`, producing standardized PKZIP 2.04g archives carrying `mimetype` at byte offset 30, `manifest.json`, `tools.json`, `context.json`, SHA-256 cryptographic digests, and multi-format payload options (`toolpath.json`, `toolpath.dry0`, `toolpath.dry1`).
- **First-class ISO 4343 APT-CL and IRBCAM dialect pipeline CLI integration.** Added `dry import-apt` to lift APT-CL programs into Dry IR JSON with multiaxis tool orientations and cycle expansion; added `dry review-apt` for contract verification and advisory reporting; and extended `dry emit --format` with `irbcam`, `irbcam-csv`, and `apt` targets with comprehensive frame and policy configuration flags (`--irbcam-spin-deg`, `--irbcam-rapid`, `--irbcam-dwell`, `--irbcam-extrusion`, `--irbcam-decimals`, `--irbcam-angle-unit`, `--irbcam-strict`, `--apt-partno`, `--apt-machin`, `--apt-decimals`).
- **Lean 4 formal mathematical theorems for kinematic orientation and arc geometry.** Proved `Dry.Geometry.ZyzEuler` tool direction forward/inverse maps, spin independence theorem (I6), and round-trip theorem (I7); proved `Dry.Geometry.ArcMidpoint` circular arc midpoint construction and sweep preservation theorem (I8).

### Removed
- **Retired legacy Python APT-CL converter.** Removed `integrations/mastercam_nx/dry_apt_cl_converter.py` and `integrations/mastercam_nx/test_apt_converter.py`, superseded by the first-class `dry import-apt` and `dry emit --format irbcam` commands.

### Security
- **Repository and browser security now fail closed on known first-party findings.** The
  TypeScript decimal parser uses a linear scanner instead of a backtracking regular expression;
  the browser verifier renders untrusted diagnostics with DOM text nodes; exported viewers escape
  untrusted titles and pin CDN scripts with Subresource Integrity. CodeQL ignores only vendored
  Three.js, while a dedicated regression gate keeps first-party sources scanned and preserves the
  SRI/DOM contracts.
- **Dependency update automation is bounded per build root.** Dependabot groups minor and patch
  updates while keeping majors isolated, permits at most two open version-update PRs per
  ecosystem/root, and has a CI policy check so a configuration edit cannot silently recreate an
  unbounded backlog. Security-update PRs remain governed by GitHub's separate security queue.
- **Cloudflare development tooling no longer resolves vulnerable Undici releases.** The control
  plane and license issuer use a compatible Wrangler/Vitest pool toolchain whose complete lockfile
  graphs resolve Undici 7.29.0; both roots pass and enforce a moderate-severity `npm audit` gate.
- **The Studio build no longer resolves the unsupported vulnerable UUID 10 release.** Until
  `vite-plugin-top-level-await` updates its exact transitive pin, the web root overrides UUID to
  11.1.1 and enforces a moderate-severity `npm audit` gate in CI.
- **A deployment can no longer promote an unverified verify-runner image.** Every published runner
  image now carries signed build provenance pushed to the registry, and version tags publish a
  semver-named image. Before any deploy, `tools/promote_runner_image.py` resolves the release-named
  tag to an immutable `sha256:` digest and requires the attestation to name the same digest, source
  repository, source commit, builder workflow and builder ref; the deploy then runs from a generated
  config pinned to that image and records release, source commit, image digest and environment
  revision as deployment evidence. Mismatched, missing or tag-only references fail closed, and a CI
  policy gate keeps the builder and deploy workflows bound to that path. Because Cloudflare
  Containers cannot pull from GHCR, the verified image is pulled by digest and re-pushed to the
  Cloudflare managed registry under a digest-derived tag. The Cloudflare-side push and the deployed
  revision id remain unproved until an account-backed staging deploy runs.

## [0.11.0] - 2026-09-06

### Changed
- **Hosted verification now has one product topology.** `services/cloud` is the sole public,
  asynchronous ingress and dispatches persisted jobs to the private native
  `containers/verify-runner`. The duplicate synchronous `deploy/cloudflare` proxy is retired;
  the unauthenticated Pages `/api/verify` implementation and hosted MCP verifier are retired too;
  `@dry/mcp` remains a local package. Historical Pages deployments must be deleted or placed
  behind Cloudflare Access before hosted verification can be called publicly retired. The
  production/staging bindings and the 100 MB/`standard-3` capacity contract now live with the
  control plane. Deployment CI validates both environments but does not claim a live service until
  provisioned deployment, authenticated smoke and rollback evidence exist.
- **The Cloudflare Worker is explicitly archived as a measurement-only feasibility spike.** Its
  product-facing `POST /verify` route and contract-header handling are removed; only
  `POST /spike/verify` and its wasm compile evidence remain. The verify-runner image workflow no
  longer treats the spike as a Tier-2 dependency.

### Fixed
- **The CLI's previously unexecuted `unpack`, offline `explain`, `schema`, and `fleet` paths now
  have end-to-end smoke coverage.** The pack/unpack test pins both semantic and byte-identical DRY1
  round trips, and the no-default-features CI lane proves `fleet` refuses before network access when
  Moonraker support is absent. Codecov now enforces an exact, fail-closed 85% workspace line-
  coverage floor instead of uploading an informational artifact that could never fail CI.
- **ABB RAPID arcs now emit a direction-sensitive `CirPoint` instead of misusing the circle
  centre as `MoveC`'s first target.** CW and CCW sweeps produce distinct points on the requested
  arc; non-finite motion values and CNC-only `cnc_frame` parameters fail closed. Quaternion branch,
  dwell, arc-direction, and structural-golden tests pin the renderer without claiming controller
  or RobotStudio validation.
- **The TypeScript L2 segment kind matches the normative JSON wire spelling.** Rust serde and the
  Dry IR schema encode a manual G-code segment as `manualgcode`, while DRY0 intentionally uses
  `manual_gcode`; the SDK type incorrectly advertised the binary spelling for JSON-decoded
  toolpaths. The public `SegmentKind` now matches the JSON contract, with an end-to-end wasm-backed
  regression test. `machine.ts` also consumes the canonical `FirmwareFlavor` union instead of a
  stale local subset.
- **Formal-assurance evidence now reports what actually discharged each Lean claim.** The claim
  ledger distinguishes kernel-checked proofs from the six theorems discharged by
  `native_decide`, and the validator rejects missing, mismatched, or comment-induced proof-method
  classifications. The assurance sitemap exposes that distinction instead of flattening every
  theorem to `proved`; S-curve and B-Rep claim titles now match the narrower theorems they cite,
  and the Clothoid source reference points at the real engine file.
- **Lean refinement fixtures emit their computed model-check result.** The resolve-channel and
  simulation-metrics documents previously serialized a constant `true`, so the Rust harness could
  not observe those Lean predicates failing. They now serialize the predicates themselves while
  preserving the committed fixture bytes.
- **CI runs the wasm binding's unit tests.** `crates/wasm` is excluded from the workspace, so
  `cargo test --workspace` cannot reach it, and its job had no `cargo test` step: the tests existed
  and executed on no target. The job now runs them and aggregates the result into its gate summary.
- **The wasm rejection path is testable at all.** `parse_kinematics_invalid_json_returns_error` sat
  behind `#[cfg(target_arch = "wasm32")]` because evaluating a `JsError` panics off-wasm with
  "cannot call wasm-bindgen imported functions on non-wasm targets" — and the crate has no wasm test
  runner, so it ran nowhere. The parse is now a `parse_kinematics_inner` returning
  `Result<_, String>`, with the `JsError` conversion at the boundary, and the rejection is asserted
  on the host.
- **CI compiles the release-only emission branch.** `crates/core/tests/emit_rejects_unrepresentable.rs`
  states at `:63-69` that it must run under `--release` to cover the shipping behaviour of `emit()`
  for an out-of-contract `CncFrame` and an endpoint-less arc, but the release step named only
  `emit_refuses_non_finite`. Both files now run; all 13 tests pass.
- **Machine compatibility is checked by the engine on every surface.** The Python and TypeScript
  SDKs each carried a local copy of the pre-flight loop implementing five of the engine's seven
  rules; both walked segment endpoints only and omitted `ARC_OUT_OF_BOUNDS_X` and
  `ARC_OUT_OF_BOUNDS_Y`. An arc whose swept circle leaves the build envelope therefore returned
  **zero findings and `compatible: true`** from those SDKs while `dry_core::check_compatibility`
  refuses the same program with `Severity::Error`. The engine bounds an arc by its full circle
  deliberately — refusing a safe program is recoverable, passing an unsafe one is not — and the two
  SDKs inverted exactly that. Both now delegate to the engine through a boundary adapter; the
  public signatures, the capability document shapes and the result shapes are unchanged. Findings
  gain the two arc codes, and finding messages now come from the engine, so their wording changed.
- **The arc-envelope rule is pinned by a test.** `crates/core/tests/retrospective_audit.rs`
  asserted `ARC_OUT_OF_BOUNDS_X || OUT_OF_BOUNDS_X` over a fixture whose arc endpoint was also
  outside the envelope, so the plain bounds rule satisfied it alone and the arc rule was pinned by
  nothing. A second fixture now places both endpoints inside the envelope so only the arc rule can
  refuse the program.

### Added
- A required `proof_method = "kernel" | "native_decide"` field for every proved claim, enforced
  against the cited Lean declaration and rendered in the generated assurance report.
- `check_compatibility_json` in the Python binding and `checkMachineCompatibility` in `sdk/ts`,
  mirroring the existing wasm `check_machine_compatibility` so the bindings cannot drift again.
- **The capability-parity manifest gates its own completeness.** It verified every cell it declared
  and nothing verified the cells it did not: the wasm binding exports 34 functions against 12
  recorded capabilities, which is why the divergence above had no gate to fail. A
  `machine-compatibility` row now covers all five surfaces, and an `[uncovered]` table records the
  23 wasm and 11 Python exports still awaiting a row. `tools/check_capability_parity.py` fails on
  an export listed in neither place, and on a stale entry, so the backlog cannot rot into a silent
  allowlist.

## [0.10.0] - 2026-09-05

Prospective licensing and registry-publication release; the compiler, IR, and report schemas are
unchanged.

### Changed
- **DryMachina BUSL-1.1 terms.** Version 0.10.0 adopts the canonical Business Source License 1.1
  body with a basic Additional Use Grant for production use by one natural-person User and one
  physical Production Machine, excluding Competing Services. The cap is legal and self-assessed;
  runtime entitlement logic, tokens, reports, and the no-phone-home behavior are unchanged. This
  version converts to MIT on 2030-09-05; earlier releases retain their distributed terms.
- **Registry-ready Rust packages.** `dry-core`, `dry-license`, `dry-moonraker`, `dry-llm`, and
  `dry-cli` are publishable in dependency order. Local workspace dependencies now carry explicit
  `0.10.0` registry versions, while path dependencies remain for repository development.
- **DryMachina branding and legal artifacts.** Public package metadata, legal summaries, SBOMs,
  readmes, and package-local `LICENSE`/`NOTICE` copies use the DryMachina brand and BUSL-1.1.

### Fixed
- **Coverage no longer races the bounded-memory gate.** The two `memory_scale` tests share a
  process-wide counting allocator but Rust's test harness could run them concurrently, allowing one
  test to reset the other's peak baseline. Coverage instrumentation made the race visible as a false
  `verify_stream is buffering` failure on the release candidate. Both measurements are now serialized
  without changing any memory threshold.
- **Verifier state machines and stationary filament moves (#277).** The two per-segment state
  machines in `verify_stream` — the retraction state read by `travel-without-retraction` and the
  junction history read by `junction-velocity` — no longer let a segment that is neither a deposition
  nor a travel silently inherit the previous segment's state. The retraction state now clears on any
  forward filament motion, so a traversing unretract (hand-authored IR) and an imported `G0 E...`
  purge no longer keep `retracted == true` and suppress a `travel-without-retraction` finding
  (fail-open); the junction history now resets on every non-deposition segment, so a stationary prime
  between two prints no longer makes `junction-velocity` compare their tangents across the stop
  (false positive). Rule scopes stay exactly as #276 narrowed them; only state tracking widens.
  Corpus re-measured: all `docs/25` counts unchanged (OrcaSlicer output never puts a stationary move
  between contiguous prints); conformance goldens unchanged.

## [0.9.1] - 2026-09-04

Legal, assurance and release hygiene over the 0.9.0 engine; no engine behaviour changes.

### Fixed
- **Verifier rule scoping (#276).** `max-flow`, the retraction-speed/distance rules and
  `junction-velocity` now fire only on the act each one names: volumetric flow is evaluated only on
  moves that deposit along a path (an E-only prime is timed, not scored as a deposition rate),
  retraction rules require a stationary tool (a wipe while retracting is no longer read as a
  retraction speed), and the junction measure keeps its scope against imported stationary moves.
  The slicer corpus error count drops from 5,948 to 660, matching the baseline already documented
  in `docs/25-slicer-corpus-baseline.md`; the 660 residual findings are genuine profile/geometry
  findings, not verifier noise.
- **Numeric safety.** The new `junction_velocity_limit_mm_s` ordering site is recorded in the
  NaN-guard manifest (an ordering comparison is false for NaN; the site is fail-safe because its
  `cos_half` input is NaN-total via `f64::max`).
- **Docs.** Intra-doc links in `emit/` resolved (public docs no longer reference private items);
  source-preserved rationale now links the modules it names.

### Changed
- **Licensing records.** `LICENSE` change-date parenthetical tracks v0.9.1 (September 4, 2028);
  `README` version badge and MIT-conversion note updated to 0.9.1; `NOTICE` now points at
  `TRADEMARKS.md` and lists per-file third-party license texts; `BSD-3-Clause.txt` (curve25519-dalek)
  and `Zlib.txt` (miniz_oxide) added to `third_party/licenses/` — `NOTICE` previously claimed they
  were preserved but the files were absent. New `TRADEMARKS.md` records Dry/DryMachina as
  unregistered common-law marks without registration claims.
- **SBOMs.** `docs/compliance/cyclonedx.sbom.json` and `spdx.sbom.json` regenerated for 0.9.1 with
  the full shipped component inventory (previously pinned to 0.7.0 with a stale component list).
- **CI.** New `codecov.yml` coverage job (llvm-cov, pinned actions, coverage attached as a CI
  artifact; codecov.io upload behind a token, commented out); npm-audit gate distinguishes an
  advisory-service outage from a real finding (#279).

## [0.9.0] - 2026-08-30

Everything since `bced638` ("document v0.7.0 features"). **This release covers both the v0.8.0 and
v0.9.0 roadmap horizons**: `docs/02-roadmap.md` maps Phase 7 to v0.8.0 and Phase 8 to v0.9.0, both
were merged to `main`, and neither was ever cut — so one release carries both rather than tagging the
same tree twice. Per `docs/12-releasing.md` §1 a strategic roadmap milestone is a MINOR bump, and the
behavioural changes below ("a verification rule's default severity ... warrant at least a minor bump")
are called out individually under **Changed**.

### Added
- **Phase 7 — Manufacturing kernel & motion optimisation.** Direct STEP ISO 10303-21 B-Rep solid and
  multi-solid CSG slicing (analytic plane/cylinder/cone/sphere/torus intersection, no tessellation
  error); a 5-axis synchronised jerk-limited lookahead optimiser; live Moonraker fleet
  synchronisation with thermal-runaway and process-deviation detection; coordinated multi-robot
  workcell clearance with swept-capsule distance checking; and
  `docs/27-system-capabilities-and-architecture-graph.md`.
- **Phase 8 — Industrial dialects, physics and generative CAM.** Emitters for Siemens Sinumerik
  840D/ONE (`TRAORI`/`TRAFOOF`), Haas NextGen (`G187 P2 E0.025` HSM, `G43 H`), Heidenhain TNC
  (`BEGIN PGM`/`TOOL CALL`) and ABB RAPID (`MoveL`/`MoveC` robtargets with quaternions); an analytic
  cutting-force / tool-deflection / thermal / Taylor-wear / chatter simulator (`crates/core/src/physics.rs`);
  a prompt-to-design planner (`crates/llm`); and a WebGL 2.0 toolpath viewer (`web/visualizer.html`).
- **CAM and geometry.** Radial tool engagement with corner trochoidal peeling, helical ramp entry,
  BVH-accelerated mesh heightfield 5-axis drape, graded TPMS metamaterials, CNC lathe turning/facing,
  thread milling, rest machining, chip-thinning compensation, and 3D dexel stock simulation.
- **Robotics.** 6-axis DH forward/inverse kinematics with a spherical-wrist singularity hold, dual-arm
  trajectory interpolation and multi-robot barrier synchronisation.
- **Assurance and compliance.** Lean 4 proofs for clothoid curvature linearity, 5-axis polar hold and
  IEEE-754 refinement; ISO/ASTM 52915 3MF and ISO 14649 STEP-NC AP238 conformance suites; DO-178C/DO-333,
  IEC 62304 and ISO 26262 evidence kits; SLSA L3 provenance, CycloneDX/SPDX SBOMs, CodeQL and Gitleaks.
- **Ecosystem.** Integrations for Fusion 360, FreeCAD, LinuxCNC, Mastercam/NX, slicers, Blender, RoboDK,
  OctoPrint and Moonraker; FSL-1.1-MIT licensing adoption; a 3-tier verification architecture with an
  in-browser wasm verifier.
- **`Contracts::travel_must_be_dark` / `process.travel_must_be_dark`** — opt in to
  `laser-power-during-travel` for a beam-based process.
- **Cross-target capability parity for Phase 7/8.** `analyze_machining_physics` and
  `optimize_five_axis_lookahead` reach Python, wasm and TypeScript; so do the Siemens, Haas,
  Heidenhain and ABB RAPID dialects, together with the `cnc_frame` machine preamble (work offset,
  tool change, spindle, coolant) they need to emit more than bare motion. The Python and TypeScript
  suites cross-check the same physics numbers through two different FFI paths and agree bit for bit.
- **`FirmwareFlavor::named`** — one flavor parser in the engine, shared by the bindings.
- **`dry generate tpms | brep | drape | lathe-facing | lathe-turning`.** Every generator now has a CLI
  surface. TPMS had none at all despite being the most-exposed generator on the SDKs. `tpms` takes
  the camelCase option bundle as JSON (file or stdin) rather than a flag per field, since
  `TpmsOptions` carries 26 fields; facing and turning are separate subcommands because their
  parameters genuinely differ.
- **`conformance/capability-parity.toml` + `tools/check_capability_parity.py`**, gating cross-target
  reachability in CI in both directions: a recorded-reachable symbol that disappears fails, and a
  surface that gains a capability recorded absent fails too. 12 capabilities, 60 cells.
- **`PhysicsAnalysisReport.model_saturated`** — reports when a clamp bound the result, so
  `shear_temperature_c` (rise capped at 1200 °C) and `estimated_tool_life_min` (clamped to
  `[0.1, 10000]`) can be told apart from computed values. Titanium at ~251 m/min pegs both at once.
- **`drapeOps` / `parseObjMesh` on wasm and TypeScript**, closing the last binding gap. Mesh drape had
  been recorded as browser-infeasible; it was not — the mesh crosses as JSON, as it already does for
  Python.

### Changed
- **`laser-power-during-travel` is process-gated rather than always-on.** *Behavioural change to
  `verify`.* It shipped as an always-on `Severity::Error` and was wrong in both directions: `Op::Power`
  carries spindle RPM as well as laser PWM, so it errored on an ordinary milling rapid at `S8000`, and
  it errored on Dry's own resolved laser output because the power channel is sticky. It now fires only
  under `process.travel_must_be_dark`. The always-on rule set drops from 12 to 11 and its
  error-severity subset from 9 to 8, so **a contract-free `verify` certifies slightly less than
  before** — deliberately, since what it certified was partly wrong. Six profile-matrix reports and
  fourteen report goldens no longer list the rule in `rules_evaluated`.
- **`Robot6AxisModel::solve_ik` refuses input that carries no pose.** *Breaking, on a surface with no
  in-tree callers.* A non-finite TCP point, a zero or non-finite tool direction, or a non-finite
  previous joint state now return `Err`; previously they returned `Ok` with `NaN` in every joint,
  because `NaN.abs() > 1.0` is false and the reach check never fired. The tool direction is also
  normalised, so its length no longer displaces the wrist centre by `d6·(‖v‖ − 1)`.
- **An unknown firmware flavor is an error, not silently Marlin.** *Breaking, on the Python and wasm
  bindings.* Each binding carried its own flavor `match` ending in `_ => Marlin`, so asking for a
  dialect that binding had not learned — or mistyping one — emitted FFF G-code for a program that
  asked for a 5-axis mill or a robot. The wasm surface took no flavor argument at all.
- **`check_dual_robot_clearance` and `check_continuous_dual_robot_trajectory` fail closed.**
  *Behavioural change to a safety check.* Every comparison against `NaN` is false, so a non-finite
  joint angle, base offset, link radius or safety margin left the verdict at its initial `safe = true`
  and reported `min_distance_mm = inf` — abundant clearance from arithmetic that never happened. Input
  the check cannot evaluate now returns `safe = false` with zero clearance.
- **`GenerateCmd::Pocket` carries a boxed `PocketArgs`** rather than ~50 inline arguments. No
  behavioural change: the same invocation emits byte-identical output.

### Fixed
- **The release pipeline, which had not published since v0.6.0 (2026-08-03).** Two independent breaks,
  both on release-only surfaces that no CI job exercises, so neither was visible until a tag was
  pushed: the Python wheel smoke ran against the *source* tree rather than the built wheel (a
  `pythonpath = ["python"]` added after the last good release shadowed the installed package with one
  that has no compiled `_native`), and `sdk/mcp` had no lockfile for `npm ci` and no declared
  `typescript` for its own `tsc` build script. `v0.7.0` failed three times and `v0.9.0` once before
  this was found.
- CI's `fmt`, `clippy`, reference-docs and Lean `--wfail` gates, red across five jobs.
- `FM1.F64.VERIFY.COLLISION.HOLDER_DEPTH`'s duplicated source anchor: both tool-holder paths now share
  one `HolderSample`, with the finding message pinned.
- A test fixture path that collided about half the time, making the CLI suite intermittently red.

### Known limitations recorded, not fixed
- `solve_ik` is a **5-DOF solve in a six-joint shape**: `J6` is never determined and always reads `0.0`.
  Only the elbow-up branch is produced.
- `Robot6AxisModel`'s forward solves (`solve_fk`, `solve_fk_pose`, `solve_all_link_positions`) return
  plain values with no error channel, so they still propagate non-finite input.
- The lookahead optimiser, the physics simulator, dexel stock simulation, tool-holder collision and
  STEP **multi-solid** assembly slicing have no CLI surface; mesh drape is absent from wasm and
  TypeScript. Every cell is recorded in `conformance/capability-parity.toml` and gated in CI.
- Whether `resolve` should force travels dark is **decided and closed** — it should not; see
  `docs/04-tasks.md`. `Op::Power` carries spindle RPM as well as laser PWM, and a producer that
  cannot tell the two apart must not zero one of them.
- The digital-twin physics estimates remain analytic and unvalidated against instrumented cuts; two of
  them are clamped, which `model_saturated` now surfaces.

## [0.7.0] - 2026-08-29

### Added
- **Track E — Advanced CAM & Computational Geometry Expansion:**
  - **BVH-Accelerated Mesh Heightfield 5-Axis Drape (`crates/core/src/generate/drape.rs`, E1.3):**
    Implements triangle mesh import (ASCII/Binary STL and Wavefront OBJ), Bounding Volume Hierarchy (BVH) spatial indexing with Möller–Trumbore ray-triangle intersection, and 5-axis surface-normal conformal draping. Exposed in Python SDK (`dry.drape_ops`, `dry.parse_obj_mesh`) and Example 09.
  - **High-Speed CNC Pocket Milling with Helical Ramp-In (E1.1, E1.2):**
    Adaptive radial tool engagement calculation $\theta_e(s)$, inside-corner feedrate deceleration, automated 16-step helical spiral ramp entry, and corner trochoidal peeling loops.
  - **Functionally Graded TPMS Metamaterials (E1.4):**
    Spatially varying scalar density fields $c(x,y,z)$ modulating isovalue contours smoothly across all 10 TPMS surface families in `crates/core/src/generate/tpms.rs` and Example 08.
- **Track M — Deepened Mathematical Assurance (FM2):**
  - **Euler Spiral / Clothoid Curvature Linearity Formal Proof in Lean 4 (`formal/Dry/Geometry/Clothoid.lean`, M2.2):**
    Formally proved $d\kappa/ds = \text{const}$ and tangent angle derivative $d\theta/ds = \kappa(s)$ with exact $C^1$ boundary matching (3,139 Lean jobs, 0 sorry, 0 non-standard axioms).
  - **5-Axis Polar Singularity Hold Invariance Formal Proof (`formal/Dry/Semantics/ResolveOrientation.lean`, M2.3):**
    Machine-checked proof of zero-division immunity and continuous azimuth angle hold ($C_{\text{prev}}$ / $A_{\text{prev}}$) at polar singularities ($k = \pm 1$) for BC and AB kinematics.
  - **IEEE-754 Floating-Point Refinement Proofs ($f64 \to \mathbb{Q}$, M2.1):**
    Formal bounding of 17 named numerical operations against infinite-precision real arithmetic in `formal/Dry/Numeric/Binary64.lean`.
- **Track C — Industrial Standards & Certification:**
  - **ISO/ASTM 52915 3MF Toolpath Extension Conformance Suite (C1.1):**
    Full bi-directional 3MF serialization/deserialization supporting linear/arc/dwell moves, extrusion bead width/height, thermal/fan channels, and 5-axis toolframe orientations with 100% lossless round-trip fidelity in `crates/core/src/codec/threemf.rs` and `crates/core/tests/threemf_conformance.rs`.
  - **ISO 14649 / ISO 10303-238 (STEP-NC AP 238) Compliance (C1.2):**
    Workingsteps, technology parameters, and multi-axis toolframe XML export in `crates/core/src/emit/step_nc.rs`.
  - **DO-178C / DO-333 Formal Methods Evidence Kit Generator (C1.3):**
    Automated tool `tools/generate_do178c_evidence_kit.py` generating aerospace flight-critical (DAL A/B) formal methods qualification packages in `docs/certification/`.
  - **SLSA Level 3 Provenance & Cryptographic Attestation (C1.4):**
    CycloneDX 1.5 and SPDX 2.3 SBOM generator `tools/generate_sbom.py` and GitHub Actions SLSA Level 3 workflow `.github/workflows/slsa_provenance.yml`.
- **Trace analytics and the batch-review envelope in `dry-core` (P3.5, engine half).**
  `trace_summary_with_analytics` fills in `TraceSummary::layers` — declared since P3 and never written —
  as a *partition* of the segment range keyed on extruding Z, and adds an optional `analytics` block:
  phase-split time-weighted statistics, exact nearest-rank percentiles over segment / window-peak /
  layer populations, `travel_time_ratio`, and a flow-outlier window list.
- **`dry trace-gcode --analytics` / `--format` and `dry review-batch` (P3.5, CLI half).**
  `trace-gcode` gains `--analytics` (wires `trace_summary_with_analytics`), `--flow-outlier-k` (usage
  error without `--analytics`/`--format layers-csv`), and `--format json|csv|layers-csv`; the default
  invocation is unchanged. `dry review-batch FILES… [--files-from FILE|-] [--profile P] [--json]
  [--out FILE]` reviews a batch sequentially into a `ReviewBatch` envelope — an unreadable/unimportable
  file becomes an `errored` result rather than aborting the run, license-stamped once on the envelope.
  Exit `0` all clean, `1` any file gates, `2` any file errored (outranks `1`) or on a usage error.

### Fixed
- **Layer-break tolerance unit in `docs/11-profiles-and-reports.md`.** The prose said a break is keyed
  on a Z difference of more than "1 µm"; the constant (`LAYER_Z_EPSILON_MM = 1e-6` mm) is 1 nm.
  Regenerated the mirrored reference page and its manifest entry to match.

## [0.6.0] - 2026-08-03

### Added
- **Commercial licensing: offline Ed25519 license verification, eval mode, and an upload gate (#license-product).**
  - `crates/license` parses and verifies the `DRY-LICENSE-V1.<payload>.<sig>` token format
    (`verify_token`, `LicensePayload`, `Tier`, `LicenseState`, `GRACE_SECS`) against a set of
    verifying keys — no network, no filesystem access. States are `Valid`, `Grace` (14-day window
    past `expires_unix`) and `Expired`; a tampered, malformed or unknown-key token is treated as
    absent rather than a hard failure.
  - `dry license activate <token|file>` verifies and stores a token at
    `<config_dir>/dry/license.token`; `dry license status` reports the active license, its tier and
    expiry state. `DRY_LICENSE` (an inline token) takes precedence over the stored file.
  - Every report-producing command (`review-gcode`, `verify`, `compare`, `explain`, `rewrite-gcode`)
    now resolves the active license once and stamps the result on both JSON and human output via the
    new optional `dry_core::LicenseStamp` field — `None` when no license/eval, so every committed
    golden is byte-identical and the drift gate in `crates/core/tests/report_goldens.rs` proves it.
    Schema: `license` is additive on `VerifyReport`, `ReviewReport`, `RewriteReport` and
    `ExplainBundle` in `spec/dry-reports-v1.schema.json`, in no `required` array.
  - Running without a license (or with a tampered/expired-past-grace one) is **eval mode**: full
    functionality plus a `EVALUATION — not for production gating` stderr banner. A license in its
    grace period prints a days-left warning on every run. Neither ever aborts a report command.
  - `dry upload` refuses to run without a `Valid`/`Grace` license — exit 2, before any Moonraker
    contact — pointing at the pricing page.
  - `tools/license-issuer/`, a Cloudflare Worker, signs tokens (Ed25519 via WebCrypto, RFC 8032) from
    Lemon Squeezy webhooks and a bearer-authed admin endpoint, records each issuance to D1, and emails
    the token to the buyer. The base64url/signing codec is shared between the Worker and the
    committed JS keygen/sign scripts (`tools/license-issuer/scripts/{keygen,sign}.mjs`) so they and
    `crates/license`'s cross-stack fixture test cannot drift apart. Tested under
    `@cloudflare/vitest-pool-workers` with a miniflare D1 and a stubbed `send_email` binding — no real
    network, no real emails.
  - Docs: `docs/site/pricing.md`, `docs/site/activate.md` and
    `docs/site/guide/ci-gate-quickstart.md` cover pricing/tiers, activation, and gating CI on license
    presence.
- **`compare --json` now has a published schema.** `CompareDelta` (with `ScalarDelta`,
  `StringChange`, `TimeDelta`, `SettingChange` and `FindingsDelta`) is a `$def` in
  `spec/dry-reports-v1.schema.json`, and the committed golden
  `conformance/reports/compare/expected.json` is now validated against it by
  `tools/validate_reports.py` alongside the other six envelopes — it was the one report envelope the
  independent validator never saw. The golden is unchanged; `license` is additive here too, in no
  `required` array.

### Changed
- **`travel-extrudes` is now a warning rather than an error — `dry review-gcode` no longer fails on stock
  slicer output.** A notable change under `docs/11` §2 ("changing a rule's default severity is a notable
  change called out in release notes"). OrcaSlicer's stock start G-code writes its purge/prime lines as
  `G0` moves carrying an `E` word, which the importer classifies as travel (`G0`, or no `E` word) while
  the volume it lifts from `E` is positive — so every real file tried tripped the rule (21×, 21×, 4×, 4×
  across four OrcaSlicer files, Bambu X1C and Prusa MK4 profiles) and exited `1` with nothing else
  failing: `travel-extrudes` was the *only* error rule firing on any of them. `G0` is
  not a "do not extrude" command on Marlin, Klipper or RepRapFirmware: they execute it as an ordinary
  coordinated move and honour the `E`, so the programs were commanding exactly what their authors
  intended. The rule stays **always-on** and every finding is still located and counted; what changes is
  that it no longer gates. Also lost, and recorded in `docs/14`: travel-derived accounting still
  mis-attributes such a move (`simulate` travel time/distance, `travel-without-retraction`), and the
  `balanced`/`max` rewrite gate can no longer reject a span on it — inert in practice, since no pipeline
  pass can turn a clean segment into a depositing travel and on imported input the rule already fired
  *before* the rewrite. Severity is deliberately **not** scoped to provenance even though the IR header
  records `imported-from-gcode`: `verify_stream` cannot see the header (so the same bytes would verify
  differently through `dry verify` than through `dry review-gcode`), `Report` echoes `contracts` but not
  `meta` (so the difference would be invisible in the report), and a producer-declared field must not
  choose the severity the verifier assigns it. Goldens `conformance/reports/structural/verify.json` and
  `.../review.json` change by the severity string and `error_count` 5 → 4; nothing else moves.
- **`emit --format krl` now writes a KUKA module instead of substituted g-code words (#181), and
  what "valid" means for it is no longer circular.** The old output was `G0`/`G1`/`G2` with
  `PTP`/`LIN`/`CIRC` swapped in, `F` swapped for `V`, and RS-274 `I`/`J` arc offsets swapped for a
  **Dry-invented** `C`/`D` pair: no `DEF`/`END`, no `$VEL`, no `$TOOL`/`$BASE`, no `E6POS`, and a
  bare `WAIT` that is not the KRL dwell keyword. It is now a `DEF`/`END` module with a pinned
  `$TOOL`/`$BASE`, modal `$VEL.CP` in m/s, `{E6POS: ...}` poses carrying ZYX-Euler `A`/`B`/`C`,
  `WAIT SEC`, and a `CIRC` in the real auxiliary-point form. Full rationale, the BNF, and every
  convention's source: `docs/22-krl-emit.md`.
  - **The output is structurally well-formed per the BNF in `docs/22-krl-emit.md` and has never been
    executed on a KUKA controller or simulator.** "Valid" was previously asserted only against Dry's
    own g-code parser, which proves that Dry agrees with itself and nothing else. `tools/krl_check.sh`
    replaces that with an **external** oracle — the ANTLR `kuka/krl.g4` grammar from
    `antlr/grammars-v4` (LGPL, from the arXiv:1009.5004 reverse-engineering study), fetched at a
    pinned commit with its SHA-256 checked, wired the way `tools/linuxcnc_check.sh` wires `rs274`
    (including treating "parsed cleanly but contains no motion instruction" as a rejection). It
    rejects the previous release's KRL output on line 1, and it now runs in CI as the `krl` job.
    **What it checks is the goldens, not every emitted program**: the emitter runs no grammar, so the
    banner Dry writes into each file says the structure is *checkable with* `tools/krl_check.sh`, not
    that it was checked. No free KRL *execution* environment exists — OfficeLite is proprietary and
    Windows-only — and no claim here depends on one.
  - `CIRC` now carries arc direction. The old `C`/`D` centre offsets were identical for a clockwise
    arc and its counter-clockwise twin; the auxiliary point at the swept-angle midpoint is not.
  - Arcs a three-point `CIRC` cannot describe are **refused**, not approximated: a helix
    (`start.Z ≠ end.Z`), an exact full turn, a zero radius. So are: a CP move with a non-positive
    feedrate **or one whose feedrate would print as `$VEL.CP = 0.0`** (below `3e-8 mm/min`, which is
    half an ulp of the 12 decimals the variable is written to); **any** motion segment with a
    non-finite feedrate, including a `PTP`, which states no speed at all and previously slipped
    through; a `manualgcode` segment, whose content is g-code by definition and is no longer copied
    into the module; a segment that **commands no pose change**, which used to restate the pose the
    robot was already at and so fabricated a zero-distance move (carrying `C_DIS` when blending was
    on) — in practice this means IR with retracts, unretracts or stationary deposits after the first
    move cannot be emitted as KRL, since a KRL program has no filament axis; and a `Kinematics` model
    carrying machine-tool pivot/rotary offsets, which have no meaning for a TCP pose in `$BASE`.
  - `$APO.CDIS` is now written lazily, immediately before the first `LIN`/`CIRC`, instead of in the
    frame prologue. A PTP-only or dwell-only program with `approx_mm` set used to state a blending
    distance no instruction referenced — the vacuity ADR 0002 §4 rules out. `$VEL.CP` likewise goes
    out only with the instruction it governs.
  - Under `--five-axis`, linear components are chosen by exactly the g-code renderer's rule
    (`changed || explicit`). The KRL renderer had used the 3-axis rule, which silently dropped an
    axis that *changed* without being named — `start: [50, 0, 0], end: [null, 10, null]` emitted no
    `X` where `rs274` emits `X50`. Five-axis KRL poses are correspondingly more explicit, and the
    golden moved.
  - **Breaking for KRL consumers**: the output is no longer g-code and Dry's own g-code importer
    refuses it. `dry rewrite-gcode` with a `robot-krl` profile now errors instead of splicing robot
    lines into a g-code file. `EmitParams` gains a `krl_frame` field (`Deserialize`-defaulted, so
    JSON callers are unaffected; a Rust caller writing an exhaustive struct literal must add it).
  - Frozen golden at `conformance/reports/robot/reference-five-axis.src`
    (`UPDATE_GOLDEN=1 cargo test -p dry-core --test krl_program_structure`).
  - **Not** closed, and now recorded as a limitation rather than deferred to a check that does not
    run: arc-radius consistency. `dry emit` runs no verifier, so an arc whose endpoint is off its
    radius reaches a KRL `CIRC` unchecked, and a three-point `CIRC` keeps no trace of the IR centre
    the way RS-274's `I`/`J` does. Also unwritten: `INI`/`BAS(#INITMOV,0)`, so `$ACC.CP`, `$ORI_TYPE`
    and `$APO.CPTP` stay at whatever the previous program set.

### Added
- **The conformance corpus carries an oriented design.** `conformance/vectors/five_axis_drape` is a
  five-point path draped over a 25 mm dome, every extruding move holding the outward surface normal.
  It is the corpus's first non-planar/5-axis fixture and its first authored at the **L1 design** tier:
  it publishes a new per-vector artifact, `design.json` (the `ops[]` and `resolve_params` its IR was
  resolved from), so a binding that builds outside the engine's Cargo workspace can drive the same
  design and diff its own output. `web/smoke.cjs`, `sdk/ts/test/conformance.test.ts` and
  `py/tests/test_five_axis_drape.py` all do — before this, every cross-SDK gate was planar.
  `design.json` is **outside** the IR v0 codec contract: no `spec/` schema, and a format-conformant
  reader never needs it (`docs/10` §9). The fixture is not oracle-backed — FullControl is 3-axis — and
  its `description` says so, along with what does back it.

- **A clothoid (Euler-spiral) corner blend in L1 (#182, P5.5).** The new `Op::Clothoid` rounds the
  corner at an XY construction vertex with a symmetric pair of Euler spirals, consuming a `blend`
  tangent length from each leg:
  `{"op":"clothoid","corner_x":20,"corner_y":0,"x":20,"y":20,"z":0.2,"blend":4}`. The *solved* curve
  has curvature linear in arc length through the whole blend and zero where it meets each straight
  leg — which a circular fillet does not and a Catmull-Rom spline only approximates. What reaches
  the IR is that curve sampled: `resolve` flattens the blend to 32 `SegmentKind::Line` segments, so
  `verify`, `optimize` and every emitter see a polyline with curvature impulses at 32 vertices, not
  a curvature-continuous object. The continuity is a property of the geometry the sampler is drawn
  from, and the sampling error it costs is published (chord deviation under a thousandth of the
  blend). `Op::Spline`, by contrast, survives to L2 as `SegmentKind::Spline`.
  - **A standalone op whose geometry is a corner blend**, rather than a blend parameter on `Op::Move`.
    A parameter would need lookahead, which `resolve`'s single forward pass and
    `validate_design_geometry`'s matching walk do not have, and would change the wire form of the op
    every design already uses. The rationale is written out in `crates/core/src/clothoid.rs`.
  - It carries the same field shape as `Op::Arc` on purpose: an XY construction point the path never
    visits, an end point that inherits unset axes from the running position, and a Z that rises
    linearly along the planar path.
  - **Nothing downstream learns a new kind.** `resolve` lowers the node to `2·SAMPLES` plain
    `SegmentKind::Line` segments plus its two straight legs, so the IR, both binary codecs, `verify`,
    `optimize` and every emitter are unchanged, and `spec/dry-ir-v0.schema.json` is untouched.
  - **Degenerate corners are refused, never clamped** (ADR 0002 §4): a non-positive tangent length,
    a zero-length leg, a zero deflection, a 180° reversal, a blend longer than the leg it is
    consumed from, and a corner whose solve overflows binary64. The last one is refused inside the
    solve rather than left to `require_finite_toolpath`, so this path never hands a non-finite
    coordinate to `Length::mm`. The two collinear refusals are decided on the unit legs
    (`cross == 0.0`, then the sign of the dot product) rather than on the deflection angle: for an
    exact reversal the cross product is a *signed* zero, so an angle test has to survive
    `atan2(-0.0, -1.0) == -π`, and no libm function participates in either decision now.
  - **Admitted is not the same as budgeted.** The node accepts the whole open deflection interval,
    but the two shape ceilings — curvature linearity and chord deviation — were measured over ±179°
    and do not hold outside it: one ulp from a reversal the emitted polyline departs from a clothoid
    by 2.5e2 relative, because `A = blend/(Cf + Sf·tan θ)` is ill-conditioned as `θ → π/2` and the
    whole blend shrinks below what the absolute coordinates carry. That band is published as
    `LIMIT.BUDGETED_DEFLECTION_RAD` and pinned by a test. It is not refused: at the same deflection
    the same corner is inside the ceiling at one blend and outside it at another, so no deflection
    threshold separates them. The corner still *closes* everywhere the node admits.
  - **Native/wasm bit-identity is measured**, not argued from "every transcendental is libm":
    `crates/core/tests/wasm_native_math.rs` resolves and emits a two-corner clothoid design under
    Node and compares the IR bytes and the g-code against the native run. The design lives in the
    test rather than in `conformance/gcode/`, because that corpus is FullControl-oracle output and
    the oracle has no clothoid.
  - **The series tolerance is published** as the fourth numeric-boundary inventory,
    `proofs/resolve-clothoid-numeric-boundaries-v0.toml` with
    `proofs/resolve-clothoid-numeric-profile-v0.toml` (three boundaries, three limits, five budgets).
    `FRESNEL_SERIES_EPSILON` is pinned against the Rust constant by
    `tools/validate_numeric_boundaries.py`, so retuning it fails CI. The measured ceilings — Fresnel
    agreement with independent quadrature, curvature linearity, chord deviation per mm of blend, and
    joint closure — are each guarded by the test that measured them.
  - Rust authoring: `DesignBuilder::clothoid_to`. **Not yet in the Python or TypeScript builders.**
    Python can author the node as raw op JSON today; TypeScript cannot without a cast, because
    `sdk/ts/src/ops.ts` declares `Op` as a closed union and `tsc` rejects an unlisted `op` tag. Both
    wait on a parity slice. `resolve::Op` is also not `#[non_exhaustive]`, so adding this variant is
    a breaking change for any out-of-tree Rust code that matches the enum exhaustively.

- **`arc-radius`'s epsilon is published, and defined once.** `ARC_RADIUS_TOLERANCE_MM` is a
  tolerance-bearing predicate's epsilon that predated H1.3 and was never registered under ADR 0001 —
  and it existed as two independent `1e-6` literals, in `verify.rs` and `resolve.rs`, neither pinned.
  It is now one `pub(crate)` constant in `verify.rs` that `resolve.rs` imports, published as the
  boundary `FM1.F64.VERIFY.ARC_RADIUS` with the budget
  `FM1.NUMERIC.PROFILE.VERIFY.TOLERANCE.V0.BUDGET.ARC_RADIUS_RELATIVE_ERROR` pinned against it.
  `tools/validate_numeric_boundaries.py` additionally fails if any pinned epsilon gains a second
  definition anywhere in `crates/core`, so the collapse cannot silently come apart. **No rule
  behaviour changed**; the value is the same 1e-6 in the same hybrid form.
- **The external KRL grammar check runs in CI** (`krl` job), so a regenerated robot golden that is no
  longer KRL fails there rather than agreeing with the emitter that produced it. `tools/krl_check.sh`
  also pins and verifies the ANTLR tool jar (it previously downloaded an unchecked jar into
  `$HOME/.m2`), and caches it under `$XDG_CACHE_HOME/dry`.

- **A spindle/laser power channel in the IR (#181).** `Segment.power` and the `Power` L1 op carry the
  target controller's `S` word (RPM for a spindle, PWM counts for a laser) per operation, propagated by
  `resolve` like the other channels, carried by both binary codecs and by JSON, and authored from every
  SDK (`.power(level)` in Python and TypeScript). The domain is **finite and `>= 0`**; `0.0` is a legal,
  load-bearing value — "commanded off", distinct from `None` ("never commanded") — and there is no upper
  bound, because the ceiling (GRBL `$30`, a spindle's max RPM) is a machine contract, not a property of
  the IR. It is refused out of domain at three gates: `validate_design` (the L1 op), `verify`
  (`negative-quantity`, which now covers `power`, for an IR file that never passes through L1), and
  `emit` (on every flavor, not only the one that renders the channel).
  - **Only the `grbl` flavor renders it**, as a modal `S` with `M3` on the first nonzero level, `M5` on a
    commanded zero, and a closing `M5` if the program ends lit. Every other flavor **refuses** a toolpath
    that carries the channel rather than dropping a commanded machine state (ADR 0002 §4). RS-274 in
    particular commands its spindle once per program through `machine.cnc.spindle_rpm`; the two ways of
    commanding one spindle are mutually exclusive (`docs/11` §1). The SDKs' `gcode()` emits with the
    default (Marlin) flavor, so it refuses too — render through `dry emit --format grbl` or a `grbl`
    profile.
  - A source-preserving g-code rewrite (`ImportedGcode::emit_source_preserving`) refuses a replacement
    toolpath carrying the channel: `lift` does not read `S`/`M3`/`M5` back, so the preserved source's own
    beam state is unknown and a span prologue cannot restore it.
  - **A travel the optimiser invents commands the beam off.** `travel_reorder` regenerates the connecting
    travels between the runs it reorders; those moves are Dry's, not the program's, so they carry
    `power: 0.0` — spelt out, because an unset level means "never commanded" and leaves the controller
    burning at the last `S`. On a toolpath that never commands power the regenerated travel leaves the
    channel unset, so an ordinary FFF print neither gains an `M5` nor becomes unemittable on the flavors
    that refuse the channel. Everything else the travel carries (bead, temperature, fan, tool,
    orientation) now continues from the run it follows instead of from an arbitrary original travel.
  - No verify rule states the beam analogue of `travel-extrudes`; `docs/14` records why not.
  - DRY0 `enc_ver` now records the **minimum reader version the body requires** (`2` only when a segment
    carries power, `1` otherwise), so every archive written before the column existed is byte-identical.
    DRY1 needs no bump: its rows are self-describing through flag bit 19, and an older reader refuses the
    unknown bit rather than misreading the row.
- **The reference 5-axis machine has limits, and three rules that check them (#180 gaps 1–2).**
  `REFERENCE_FIVE_AXIS_MACHINE` described a B/C kinematic mapping and nothing else — no rotary travel,
  no rotary rate, no envelope — so "emits valid 5-axis g-code" was not a checkable claim. Profiles gain
  an optional `machine.rotary` block (`travel_deg` per axis letter, `max_feed_deg_min`, `envelope_mm` in
  *machine* coordinates), and `dry_core::REFERENCE_FIVE_AXIS_LIMITS` is a worked set of them for the
  reference machine. **Those numbers are illustrative, not any real machine's datasheet**, and nothing
  applies them implicitly: a profile with no `machine.rotary` block is unaffected.
  - `rotary-travel` (error, gated on `machine.rotary.travel_deg`) — a rotary word outside its axis's
    travel range.
  - `rotary-feed` (**warning**, gated on `machine.rotary.max_feed_deg_min`) — the rotary sweep a segment
    asks for, over the segment's own motion time, exceeds the axis rate. A warning because a controller
    does not refuse: it slows the whole synchronised move down, so the plan is wrong, not the geometry.
  - `orientation-reachability` (error, gated on `machine.rotary.envelope_mm`) — the machine position an
    orientation implies, through the same transform the emitter applies, is outside the reachable
    envelope. Distinct from `bounds`, which checks programmed workpiece coordinates.

  All three are **contract-gated, never always-on**: each states a property of a machine, not of the IR,
  so no 3-axis report changes and every existing golden is byte-identical. They resolve orientations
  through the profile's own `machine.five_axis` model (the reference machine when it names none — the
  same fallback `emit_params` uses), so the angles judged are the angles the emitter writes.
- `Contracts` gained an optional `rotary` object and the rule catalog went 24 → 27, both additive in
  `spec/dry-reports-v1.schema.json`; `machine.five_axis` and `machine.rotary` are documented in
  `spec/dry-profile-v1.schema.json`. As with the 0.5.0 report fields, this is breaking only for a
  consumer validating against the *previous* published schema text, since both objects are
  `additionalProperties: false`.

### Changed
- `dry-core` now enables `serde_json`'s `float_roundtrip` feature. The default parser is accurate only
  to within 1 ULP, and 3 of the 70 numeric literals in the new vector's `input.json` decode to the
  wrong neighbouring double without it — which the IR v0 spec's bit-exact f64 conformance rule (§9)
  forbids. No new dependency; `crates/core/tests/ir_contracts.rs` pins it. **This changes JSON float
  parsing for every binding that links `dry-core`** (`crates/wasm`, `crates/cloud`, `py/`,
  `containers/verify-runner`, and `sdk/ts` through wasm): floats that previously came back one ULP off
  now come back exact.
- `dry_core::ResolveParams` derives `Serialize` (it was `Deserialize`-only), so a caller can publish
  the exact parameters an IR was resolved under. Additive.

### Removed
- `dry_core::compute_triangle_normal`, `conformal_surface_z` and `offset_along_normal`, and the
  `nonplanar` module that held them. They had no call sites outside their own unit tests and one
  (`conformal_surface_z(x, y, f)`) was literally `f(x, y)`. For an analytic surface the normal is a
  line of calculus the caller writes (the drape vector's is `point / radius`); the case that would
  justify a core API is a mesh or sampled height field, and core has no mesh type. `crates/core` is
  `publish = false`, so there is no external Rust consumer, and no binding re-exported them.

### Fixed
- **`dry optimize --reorder-travel` no longer panics on a toolpath the pipeline grows.** The summary line
  subtracted two `usize` segment counts in the reduction direction, but the aggressive pipeline can add
  segments — `z_hop` replaces one travel with a lift/traverse/drop triple, `coasting` splits the tail off
  a run — so the command aborted with "attempt to subtract with overflow" (debug) or reported a wrapped
  `18446744073709550816` (release) instead of writing its `--out` file. Measured on **20 of the 28**
  frozen gallery designs. The delta is now signed: `401 → 1201 segments (+800)`.

## [0.5.0] - 2026-08-01

### BREAKING
- **TPMS: `maxFieldSamples` now refuses negative and `NaN` values (H1.4).** Both previously disabled
  the field-sample guardrail *silently*, and the raw-JSON path wasm and PyO3 share made that reachable
  from untrusted input — measured accepted at 8,120,601 samples against a 6,000,000 budget. **`0`
  still means unlimited** and is unchanged: it is the sentinel `sdk/ts` encodes `Infinity` as, so it
  is a wire contract. The accepted residual is recorded deliberately — a caller who can send `0` can
  still disable the guard.
- **TPMS: `adaptiveMaxDepth` is validated and capped at 16.** It was the only integer option with no
  validation. Refinement bisects, so the depth is an exponent.
- **TPMS: `perimeterInset` is now refused when it leaves a rectangle narrower than the 1e-6 mm
  emission grid**, rather than only at an exact `2·inset >= width` boundary. An inset one epsilon
  below the old boundary produced 176 coincident extruding moves with zero extruded length that
  `verify` reported clean. Jobs relying on a sub-grid "perimeter" were producing nothing.
- **`verify` gained six rules, five of them always active, so a toolpath that was previously reported
  clean may now report errors (H1.3).** Each states a property no Dry producer can violate, so the only
  reports that turn red were already describing a program that does not match its own IR:
  - `continuity` (error) — a segment must start where the previous one ended, per axis, within
    `1e-6 mm` absolute below 1 mm and relative above. An undefined (`null`) axis inherits and never
    counts as a violation; `manual_gcode` resets the tracked position rather than being compared.
    This matters because the emitter writes endpoints only: a gap produces **no repositioning move**,
    so the machine cuts a straight line across it along a path no other rule inspects.
  - `segment-length` (error) — for straight or stationary primitives, declared `length` must equal the
    distance between the segment's own endpoints, same tolerance. `arc` and `spline` are excluded.
  - `arc-length` (error) — an arc's `length` must equal `hypot(radius × swept_angle, Δz)`, same
    tolerance.
  - `negative-quantity` (error) — `length`, `volume` and `speed` must not be negative, and `width` /
    `height` must be positive when present. Negative `filament` is a retraction and is excluded.
  - `filament-consistency` (**warning for one minor release**, then error) — `volume / filament` is the
    feedstock cross-section and must be constant per `tool`, within relative `1e-6`. It ships as a
    warning because multi-diameter or multi-material IR is unusual but not ill-formed and no in-tree
    producer emits any; the promotion to error will be its own breaking entry.
  - `bead-volume` (error) — opt-in via `process.bead_volume_tolerance`, so it breaks nobody. It is not
    always active because `coasting` and `arc_fit` both break `volume = length × width × height × flow`
    by design.
- **`VerifyReport` gained `segments_inspected`, `rules_evaluated` and `contracts`.** This is additive to
  `spec/dry-reports-v1.schema.json` — amended in place rather than forked to v2 — and reports written by
  older engines still validate, because the new properties are not `required`. It is nonetheless
  breaking for any consumer validating against the *previous* published schema text, since
  `VerifyReport` is `additionalProperties: false`.
- **`junction-velocity` now measures the vector velocity change** `‖v_b·t̂_b − v_a·t̂_a‖` across a
  junction, using the same arc-aware tangents `optimize::adaptive_speed` uses, instead of the scalar
  feedrate difference `|v_b − v_a|`. The rule id, severity (warning) and gating contract are unchanged.
  The new measure strictly generalises the old one — with equal tangents it reduces to `|v_b − v_a|` —
  so nothing that fired before stops firing, but a constant-speed 90° corner now fires where it
  previously could not. Reported magnitudes change: the kinematics conformance report moves from
  `Δv 25.0` to `55.9` with an unchanged finding set.

### Fixed
- **TPMS: no surface emits a coincident extruding move any more (H1.4 T3).** The path dedupe compared
  points against a 1e-7 threshold while emission rounds coordinates to the 1e-6 grid, so points up to
  five times further apart than the threshold still collapsed onto a single emitted coordinate — an
  extruding move from a point to itself. Measured at *default* options: `schwarz-d` at
  `samplesPerCell 8` produced 4, `fischer-koch-y` 3 across two resolutions, `neovius` 1. Deduplication
  now happens against the grid the points are actually emitted on, so the property holds by
  construction, and a path whose points all land on one coordinate is dropped rather than emitted as a
  travel followed by an extruder-on with no move. `conformance/gallery/gyroid_infill.json` is
  unchanged: the defect is surface- and resolution-dependent and gyroid at the fixture's options never
  had a collapsing pair.
- **TPMS: the adaptive field-sample budget no longer over-estimates by 15×.** It charged every base
  interval as if it refined all the way to `adaptiveMinLayerHeight`, ignoring `adaptiveMaxDepth` — the
  actual limiter at the defaults. Measured 2001 layers estimated against 133 actual, so turning
  `adaptive` on could refuse a job that was legal without it. No previously-accepted job is now
  refused by this change; it only stops false refusals.
- **TPMS: a vacuity refusal no longer blames an option the caller never set.** `minPathLength`
  defaults to a value derived from the sample spacing, and when contours were traced but fell below
  it, the error told the user to lower that derived number — on 7 of 10 surfaces, always in the narrow
  band at the edge of the field range, which is exactly where someone tuning `isoLevel` lands.
  Following the advice did not help. The message now names `isoLevel` when the filter value was
  derived, and keeps naming `minPathLength` when the caller set it. Likewise a `perimeterInset`
  refusal says when the value was defaulted from `beadWidth`.
### Added
- **CNC pocket/profile → RS-274 (P5.3):** a contour-parallel pocket/profile generator for rectangles
  and circles (`dry_core::pocket_design`/`try_pocket_design`, `dry generate pocket --cut-mode
  pocket|profile`, distinct from the `--profile <machine.json>` flag on the same subcommand) and a
  profile-driven RS-274 program frame — `machine.cnc` (`wcs`, `tool`, `spindle_rpm`, `coolant`) brackets
  the motion with `G21 G17 G90` / `G5x` / `T<n> M6` / `S<rpm> M3` / `M8` and `M9` / `M5` / `M30`.
  The frame is opt-in and RS-274-only: without `machine.cnc`, and for every other flavor, emitted
  g-code is byte-identical to before. Acceptance is `crates/core/tests/cnc_pocket_e2e.rs` with the
  drift-gated golden `conformance/reports/cnc/pocket-rect-rs274.ngc`; the program has not been run on
  a physical controller. Generator inputs are bounded at 100,000 total passes (depth passes × rings
  for a pocket, depth passes for a profile), and degenerate fits — a tool filling the pocket in both
  directions, or leaving a cutting region below emission resolution — are rejected instead of
  emitting a program with no cutting moves; a tool filling exactly one direction is a slot and still
  cuts.

### Changed
- **The browser gallery's TPMS generator now delegates to the Rust engine over wasm instead of
  reimplementing it in JavaScript (H1.7).** `web/tpms.js` — a 638-line browser-only marching-squares
  generator with zero engine calls — is gone; `web/designs.js` and `web/index.html` now build TPMS
  ops through `web/tpms-engine.js`, which calls the same `tpms_ops_json` wasm export
  `sdk/ts/src/generators/tpms.ts` already delegates to. This makes the browser demo byte-identical to
  the native CLI, the Python SDK, and the TS SDK, and it stops shipping the JS generator's own
  defects (an isoLevel finite-only check, a perimeter-inset clamp, a single up-front
  `{op:'geometry', height: beadHeight}` op, no vacuity check, and unconditional `height`-sized top
  layers) — all superseded by the engine's own fixes. The browser-only `pathMode` (`linear` /
  `safe-arcs`) and `arcFit*` options are dropped, not ported: the engine's TPMS generator only ever
  emits `move` ops, so there is no G2/G3 arc-fitting equivalent to delegate to. The `tpmsPathMode` UI
  control is removed along with them; TPMS contours generated in the browser are now always linear
  G1 moves. `web/blocks-regression.mjs` is re-baselined: its former dynamic execution of the deleted
  JS generator is replaced with static checks that the delegation wiring is in place, since TPMS
  Op-generation output now requires the wasm build (`web/pkg/`), which this file runs before in CI.
  No behavioural coverage of the browser's TPMS output existed before this fix (`web/smoke.cjs` never
  called `tpms_ops_json`, and no conformance vectors cover TPMS) — `web/smoke.cjs` now asserts
  `tpms_ops_json` output shape (non-empty, `geometry`-first, `move`-only, unknown-surface rejection)
  for a few surfaces against the built `web/pkg-node/`, and `web/designs-import-check.mjs` imports
  `web/designs.js` under Node (against the browser-target `web/pkg/`, when built locally) to catch
  regressions in the lazy TPMS-gallery pattern. `web/pkg/` itself stays git-ignored and must be
  rebuilt locally with `bash web/build.sh` — it is not currently produced by any CI job, so the
  second half of `designs-import-check.mjs` only runs where that build exists.
  Fixed alongside this: `materializeDesign` in `web/designs.js` used to call the (now engine-backed)
  `build` eagerly at module-evaluation time, which threw before wasm `init()` ran and blanked the
  whole gallery page; `docs/site/scripts/stage-gallery.mjs`'s allow-list still named the deleted
  `web/tpms.js` instead of `web/tpms-engine.js`, breaking the docs-site product build.
- **BREAKING (wasm, Python, the TS SDK and the Rust API): every TPMS layer declares the bead height
  it occupies — the clamped top layer included, on the non-adaptive path too.** The per-layer
  declaration added for adaptive slicing (below) was gated on `adaptive`, so a plain job's top layer
  still declared the full `layerHeight` while occupying only the Z that remained after clamping. At
  the generator defaults (`2×2×2`, `cellSize 12`, `layerHeight 0.28`) the top layer spans **0.2 mm and
  declared 0.28 — 1.40× over-extrusion on the top layer of every default gyroid**, and the residual
  was not bounded at 40%: `DEGENERATE_TOP_LAYER_FRACTION` merges only sub-1% remainders, so the worst
  surviving case was **99.95×**, measured at `layerHeight 0.5997` (a 0.006 mm layer declaring 0.5997).
  As with the adaptive case, no verifier could catch it — the IR records the wrong bead
  self-consistently. This changes the default op stream on every published surface
  (`resolve_tpms_gcode` / `tpms_ops_json` on wasm, `resolve_tpms_gcode` on PyO3, `tpms()` / `tpmsOps()`
  in `sdk/ts`, and `tpms_ops` / `tpms_design` / `try_tpms_ops` / `try_tpms_design` in Rust): a clamped
  job now emits one additional `Op::Geometry`, and the G-code it produces deposits less material on
  its top layer.

  `beadHeight` is now preserved as a **ratio** (`gap × beadHeight / layerHeight`) rather than
  discarded. Declaring the raw gap overrode the option from the second layer onward: measured
  `layerHeight 0.4, beadHeight 0.5, adaptive: true, adaptiveMinLayerHeight 0.2` emitted declared
  heights `[0.5, 0.2]`, silently turning a deliberate 1.25× squish into 0.5× on every layer after the
  first. A nominal-height layer therefore declares exactly the configured `beadHeight`, which is also
  what the first layer gets — no longer a special case, just the same rule applied to its nominal gap.
  `beadHeight` defaults to `layerHeight`, so a job that does not set it is unaffected by this part.

  **A layer that follows one or more layers which traced no contour declares the nominal bead, not
  the Z it spans.** A layer with no contours emits nothing and is not the layer the next bead rests
  on, so the next depositing layer's gap spans every skipped layer — under `adaptive` that was
  already the case, and ungating the declaration made it the default-path behaviour. Measured at
  `neovius, isoLevel 1.0, layerHeight 0.2`, the layer at `z = 7.8` follows fifteen empty ones, spans
  3.2 mm and declared 3.2: a **16× bead**, worth +20% of filament through `resolve_checked`
  (47.2735 → 56.7330 mm). `neovius, isoLevel ±0.8, layerHeight 0.28` alternated 0.28/0.56 (2×) and
  `schwarz-p, isoLevel 1.0, layerHeight 0.28` declared up to 1.4 (5×). The gap is only a bead height
  when it is material actually stacked beneath: across the skipped layers nothing was deposited, so
  the nozzle lays one ordinary bead onto whatever is below rather than a 3.2 mm column into air.
  Declaring the span would be a self-consistent lie of exactly the kind this change removes, and a
  larger one than the defect it fixes. No verifier catches either version — no rule relates deposited
  material to geometry (H1.3).

  `DEGENERATE_TOP_LAYER_FRACTION` is **kept** and now pinned from both sides by a boundary test (a
  0.9% remainder merges, a 1.1% remainder stacks). An honest declaration does not make a degenerate
  layer emittable: the remainder has no lower bound, and when it is smaller than half the coordinate
  *step* (`1e-6 mm`, so 5e-7 mm) the appended top Z rounds onto the Z of the layer below, the gap
  becomes `0.0`, and the declaration is a zero height that `resolve` refuses outright. Reaching that
  needs a block height off the layer grid: with the constant deleted, `cellSize 12.0000003,
  layerHeight 2.0` emits `[2.0, 0.0]` and is refused. A *layer height* with a sub-step remainder is
  not a trigger — `layerHeight 1.99999995` on a 12 mm block emits `[1.99999995, 2.0]` and resolves,
  because every intermediate Z is rounded as it is pushed, so `zs.last()` already equals the height
  and the clamp branch never runs. Redistributing the remainder across all layers — which would make
  the constant unnecessary — is a slicing-policy change, not a declaration fix, and was declined for
  this slice.

  **Op-stream delta, measured across 28 option sets by diffing the serialized op list against the
  previous commit:** with a **grid-aligned** `layerHeight`, every clamped case is **exactly +1 op**
  (default 21634 → 21635; `small_cell`, `perimeter`, a flow/phase variant, a `layerHeight 0.37`
  block, the `0.5997` worst case, and all ten surfaces likewise +1). A `layerHeight` that is *not* a
  multiple of the 1e-6 mm coordinate step is not +1: the quantized gap alternates, so the
  declaration re-emits on most layers — `layerHeight = 1/3` on a 12 mm block goes **2463 → 2488 ops
  (+25)**, 26 declarations across 37 layers alternating `0.333333`/`0.333334`. That is honest (the
  emitted Z really does step by that amount) and is left unsuppressed: a tolerance would reintroduce
  the declared-vs-actual divergence this change removes. The adaptive fixture is **byte-identical**,
  as are a job whose height is an exact multiple of its layer height and a non-adaptive `beadHeight`
  job. The `beadHeight`-under-adaptive fixture keeps its op count and changes only the declared value
  (`0.2` → `0.25`). The four skipped-layer fixtures end at **+1 or +0** against the pre-change stream
  (e.g. `neovius, isoLevel 1.0, layerHeight 0.2` is 2852 → 2852 and byte-identical). With
  `Op::Geometry` filtered out, **all 28 streams are byte-identical before and after** — no move, path
  ordering, or layer set moved. `conformance/`, `proofs/`, `spec/` and `formal/` are untouched: there
  is no TPMS generator fixture in the conformance corpus (`gallery/gyroid_infill.json` is
  FullControl-oracle output, not generator output).

  **Known extreme-value gaps, recorded not closed** (outside physical ranges, all three the generator
  emitting IR its own `resolve` refuses — the class H1.1/H1.2 closed — while `tpms_ops_json` returns
  the stream with no refusal at all): the ratio can round a declared height to `0.0`
  (`layerHeight 0.5997, beadHeight 0.00004` → `[4e-5, 0.0]`, refused downstream; it validated OK
  before this change); `DEGENERATE_TOP_LAYER_FRACTION` does not close that hole for
  `layerHeight < ~5e-5` (`cellSize 0.1000003, layerHeight 1e-5` → refused); and `round()` overflows
  to `inf` for `beadHeight 1e307`. Tracked under H1.6 in `docs/04-tasks.md` for a later slice to
  close in the `reject_vacuous` idiom (ADR 0002 §4).
- **Adaptive TPMS layers now declare the bead height they actually occupy.** `Op::Geometry` was
  pushed once, before any slice, carrying `beadHeight` (which defaults to `layerHeight`), and was
  never updated. `resolve` reads that height as deposited volume (`length × width × height × flow`),
  so with `layerHeight: 0.4, adaptive: true, adaptiveMinLayerHeight: 0.05` a single
  `Op::Geometry { height: 0.4 }` stood against measured layer gaps of `[0.05, 0.1, 0.2, 0.4]` — **8×
  over-extrusion on the thinnest layer**, and the defect that adaptive slicing exists to avoid. No
  verifier could catch it: the IR faithfully records the wrong bead, so `bead`, `max-flow` and every
  other rule saw a self-consistent lie. The generator now emits a fresh `Op::Geometry` whenever the
  gap to the layer below changes. The first layer keeps the configured `beadHeight`: it has no layer
  beneath it to measure a gap against, and `resolve` has no first-layer convention of its own to
  match. A layer that traces no contour deposits nothing, so the next layer's gap is measured from
  the last layer that did.

  Separately, `base_layer_zs` unconditionally appended a final layer at exactly the block height.
  With `cellSize: 12, cellsZ: 1, layerHeight: 1.9999` that put two layers **0.6 µm apart**, each
  extruding a full 1.9999 mm bead; the sliver is now merged into the layer below, which keeps the
  block's full height without inventing a second bead for it.

  **Output changes for adaptive jobs and for that degenerate top-layer case only.** Verified by
  diffing the op stream against the previous commit across 15 option sets: the default options, all
  ten surfaces, `perimeter`, and a flow/phase/`z0`/`beadHeight` variant are **byte-identical**. The
  adaptive fixture gains 29 `Op::Geometry` ops (6539 → 6568) and **no move changes at all**; the
  sliver fixture drops from 518 to 454 ops, and the top layer keeps the same 55-point geometry
  (only the nearest-neighbour path ordering shifts, since its cursor now comes from the layer
  below). `conformance/gallery/gyroid_infill.json` is unaffected and byte-identical — it is a
  FullControl-oracle fixture with uniform 0.3 mm layers and no `adaptive`, and it is not produced by
  this generator.
- **BREAKING (wasm, Python, the TS SDK and the Rust API): the TPMS generator refuses option sets
  that would deposit no material.** TPMS is the only generator exposed on all three published surfaces
  (`resolve_tpms_gcode` / `tpms_ops_json` on wasm, `resolve_tpms_gcode` on PyO3, `tpms()` in
  `sdk/ts`), so this narrows acceptance on each of them. The panicking Rust wrappers `tpms_ops` /
  `tpms_design` (re-exported from `lib.rs`) now panic for these classes where they previously
  returned a four-op program; `try_tpms_ops` / `try_tpms_design` return the error. Following ADR 0002 §4 — refuse, do not
  clamp, and do not silently emit nothing — three input classes that previously returned `Ok` now
  return a `TpmsError`:
  - **`isoLevel` outside the surface's field range.** It was checked only for finiteness. The gyroid
    saturates at ±1.5, Schwarz-P at ±3, and the others differ; the valid range is surface-dependent
    and was documented nowhere. `{"isoLevel": 1.5}` produced a **4-op program with zero moves** that
    resolved, verified with **zero findings**, and simulated to **zero extruded volume** — a file
    that heats the nozzle and prints nothing. No verifier could catch it: the IR faithfully records
    an empty program. The check is computed from the sliced result rather than a per-surface table,
    so it holds for every surface and every phase/cell combination.
  - **`minPathLength` above the contour scale**, which filtered away every stitched contour. The
    rejection distinguishes this from the `isoLevel` case by the *pre-filter* contour count, and
    names the option that actually emptied the program plus the longest contour that was dropped —
    a message that blamed the wrong option would be worse than none.
  - **`perimeterInset` at or beyond half the block width or depth**, which was silently **clamped**
    to `width/2 - 1e-9`, producing a rectangle spanning 2e-9 mm and 44 zero-length extrusions
    presented as a perimeter wall. The clamp is removed; the inset is only read when `perimeter` is
    on, so it is only gated there. **This narrows the class rather than closing it:** the gate is an
    exact `2·inset >= width` boundary, so an inset one epsilon below it still yields a rectangle
    below the 1e-6 emission quantum — measured at `perimeterInset: 5.9999999` on a 12 mm block, 176
    coincident extruding moves with zero extruded length that `verify` reports clean. The vacuity
    check cannot catch it either, because a `perimeter: true` job is exempt from that check
    unconditionally. Requiring the rectangle to survive emission rounding is tracked as a follow-up.

  A program whose only material is its perimeter is still accepted — a perimeter wall is real
  material. Emitted output for every option set that already deposited material is **unchanged**,
  and `conformance/gallery/gyroid_infill.json` is byte-identical (it is a FullControl-oracle
  fixture and is not produced by this generator).
- **BREAKING (wasm, Python, the `dry` CLI, `containers/verify-runner` and `crates/cloud`): the
  ingress paths now refuse the values `emit` refuses.** H1.1 made the emitter the last gate before a
  machine; it was also the *only* one. Five paths fed non-finite or nonsensical quantities into the
  IR behind it, and each is now closed where the number enters. `verify-runner` and `cloud` are named
  explicitly because both call `import_gcode_reader_with_map`, so both gain the G-code rejections:
  - **Binary codec.** `Reader::f64` was a bare `from_le_bytes` with no validation, so a `.dryc`
    carrying `00 00 00 00 00 00 F8 7F` in any column decoded to `Length(NaN)` — `DecodeLimits`
    bounds sizes, never values, though hostile input is explicitly in the decoder's threat model.
    Both binary forms (`DRY0` and `DRY1`, which share the reader) now fail with the new
    `CodecError::NonFinite`. The JSON codec was never exposed: `serde_json` rejects the bare
    `NaN`/`Infinity` literals, so JSON round-trips were always safe. Note the encode/decode
    asymmetry this creates: `encode` is not tightened in this release, but an existing `.dryc`
    written by an older version from a toolpath holding non-finite values is now **undecodable** —
    the only producer of such a file was a defect, so the archive was never faithfully readable, but
    the failure now surfaces at decode instead of downstream.
  - **G-code import.** The word scanner deliberately admits exponent notation, so `M221 S1e400`
    parsed to `inf`; `flow_ratio_from_percent` detected the non-finite value and returned it
    anyway, and one `0.0 * inf = NaN` later the following move emitted `E NaN`. `G1 Xnan` reached
    the IR by the same route without any exponent. Every numeric word (X/Y/Z/E/F/S/P/I/J/K) is now
    checked finite at the scanner (`GcodeParseError`), and both ratio helpers are total. A negative
    `F` is refused when the motion is lifted (`GcodeImportError`); motion *before* the first `F` is
    still accepted, since a program that inherits the machine's modal feedrate is valid. Checking the
    *parsed word* is not sufficient on its own, so the arithmetic between the scanner and the IR is
    checked too: `G1 X1e308 Y1e308` overflows in `point_dist`, `G20` scales every coordinate,
    feedrate, extrusion and `G92` origin by 25.4, and an `M221` flow ratio scales the deposit before
    it meets the filament cross-section. Each of those built a quantity from a computed value and
    put `Length(inf)` into the IR of a release build (and panicked `Length::mm`'s `debug_assert` in a
    debug one) from a file of a few dozen bytes. Every such value now goes through `Length::try_mm`
    or an explicit finiteness check and reports a `GcodeImportError` naming the source line. A
    `filament_diameter` that is finite but too large to square into a finite cross-section is
    likewise refused (`GcodeImportParams` is caller JSON on wasm and PyO3).
  - **`ResolveParams`.** `retraction_distance` / `retraction_speed` were never validated, although
    the per-op `Retract`/`Unretract` fields they stand in for were checked positive — the guard was
    bypassed by omitting the op field. `retraction_distance: Some(-2.0)` made
    `filament: Length::mm(-dist)` *positive*, so `verify` classified the retract as an unretract and
    `max_retraction_distance` never applied, while `simulate` subtracted a negative duration. Both
    are now required finite and positive. This is live on the bindings: wasm and PyO3 deserialize
    `ResolveParams` from raw caller JSON, so `resolve_*` now errors where it used to return a
    mis-modelled toolpath. Validating the *inputs* is again not sufficient on its own, so
    `resolve_checked` now also checks the toolpath it produced: `validate_design` bounds coordinates
    only by `is_finite`, and two ops 1e200 apart square to `Area(inf)` inside `dist`, which
    `Area::sqrt` returns as `Some(Length(inf))` because `inf >= 0.0` — schema-valid JSON put a
    non-finite length straight into the IR. `resolve_checked` refuses any lowered toolpath carrying
    a non-finite quantity, naming the segment and field; the check is a postcondition, so it holds
    however the lowering computes and for ops added later. Separately, `dia` must now give a finite
    non-zero bead cross-section: `π·(dia/2)²` underflows to zero below `dia ≈ 4e-162`, and every
    extruding op divides by it — `Op::Deposit` yielded `Length(inf)` filament and a travel's
    `0.0 / 0.0` yielded `Length(NaN)`, which `simulate` then read back through `Length::mm`.
  - **3MF import.** A present-but-non-finite attribute (`x="nan"`, `feedrate="inf"`) went straight
    into the IR, a negative `feedrate` was accepted, and a *missing* one made a moving segment
    zero-speed — invisible to every metric. All three are now `ThreeMfError`s, as is a segment
    length that overflows to `inf` after parsing (`x="1e308"` against an origin of zero — the
    attribute is finite, the squared delta is not). **`export_3mf_xml` changes with it:** it now
    writes `feedrate="0.0"` for a moving zero-speed segment, where it previously wrote the attribute
    only when `speed > 0`. That combination is not hypothetical and dry itself produces it — a
    G-code program with motion before its first `F` imports to exactly such a segment — so without
    this the importer's new rejection would have refused dry's own export. The guard mirrors the
    importer's own running-position delta rather than `Segment.length`, because the two disagree on
    the first segment of a G-code import: its start is undefined, so its IR length is zero even
    though it moves. Round-trip is restored, including for a program whose first motion is away from
    the origin.
  - **Negative feedrate in `simulate`.** It passed the `speed == ZERO` check entirely and produced a
    negative duration that was subtracted from `total_time_s`; such a move is now un-timeable
    instead. A **non-finite** speed is un-timeable for the same reason, and that is a second
    accounting change worth stating plainly: `inf` previously divided to a zero duration and showed
    up as `max_flow_rate = inf`, which `verify`'s max-flow rule failed, while `NaN` poisoned
    `total_time_s`; such a segment is now invisible to the metrics and no longer trips that rule.
    Nothing in ingress can produce one any more, so reaching that arm means hand-built IR.
    Zero-speed accounting is deliberately **unchanged**: it is the branch
    `Dry.Semantics.SimulateMetrics.segmentMotionTime` models, pinned by
    `proofs/fixtures/simulate-metrics-refinement-v0.json`.

  Emitted g-code for valid input is byte-identical; every golden and conformance vector is
  unchanged. Only inputs that were already invalid change outcome.
- **BREAKING (library): `Area::sqrt` returns `Option<Length>`.** It returned `Length(NaN)` for a
  negative area — trivially constructible, and a non-finite quantity manufactured inside the unit
  system itself. `Length::mm` now carries `debug_assert!(value.is_finite())` and `Length::try_mm` is
  the checked constructor for boundary code; deliberate construction of hostile IR (as in the emit
  rejection tests) uses the raw `Length(..)` tuple constructor.
- **BREAKING (wasm and Python bindings): `emit` now refuses IR it cannot faithfully represent.**
  `dry emit` never runs the verifier, so the emitter is the last gate before a machine, and it
  validated nothing: a non-finite quantity left as a syntactically well-formed word (`G1 FNaN Xinf
  YNaN Z0.2`), an un-normalised five-axis toolframe moved the linear axes to the wrong point, a
  `CncFrame` reaching the `pub`/`Deserialize` path unvalidated emitted a bare `G0` where `G54`
  belongs or `S0 M3` before a cutting move, and an arc with no explicit endpoint emitted a full 360°
  circle on RS-274. All four are refused. On the bindings this is a **behaviour change on a published
  surface**: `dry.resolve_gcode` / `resolve_tpms_gcode` (wasm, TS SDK) and `resolve_gcode` /
  `resolve_tpms_gcode` (Python) now raise instead of returning an empty array/list. The empty return
  was reachable from ordinary JSON — `validate_design` checks only finiteness for an arc op, so
  `[geometry, extruder on, {"op":"arc","cx":10,"cy":0}]` resolved cleanly and emitted nothing — and
  in-tree consumers (`web/viewer.js`, `sdk/ts/src/engine.ts`) read that empty result as a successful
  zero-line program. `dry emit` on refused IR exits 2 and now leaves **no new** output file: the
  program is streamed to a temporary path and renamed into place only once it is complete, so a
  mid-program refusal no longer *truncates* a `.gcode` at `--out` (and, under RS-274, one missing its
  `M9`/`M5`/`M30` postamble) — a stale file already at that path is left as it was, since the rename
  never happens. `dry emit --step-nc` gates the sidecar the same way and stages it to a temp path
  before the g-code emits, committing both only once the program is known to be emittable, so the
  `.stpnc` gets the same atomicity guarantee; `dry_core::emit_step_nc` returns `Result<String,
  CodecError>` accordingly.
- **RS-274 / GRBL / KRL span rewrites no longer carry filament-axis modals.** `dry rewrite-gcode`
  targeting a non-FFF flavor previously spliced `M83` / `M82` / `G92 E0` / `M221 S100` into every
  rewritten motion span — words addressing an axis a CNC, laser or robot controller does not have,
  and an unknown M-code aborts the program on LinuxCNC/Fanuc. Output for those three flavors changes;
  Marlin/Klipper/Duet output is byte-identical. Source lines *outside* a motion span are still echoed
  through verbatim by contract, so a Marlin source's own `M104`/`M106`/`M221` still reaches the
  rewrite — filtering that echo is a separate decision.

### Deprecated
- `dry_core::emit` — use `emit_stream`, which reports the refusals above. `emit` keeps its infallible
  signature and its refuse-the-whole-program behaviour (debug builds panic on the `debug_assert`,
  release builds return no lines) as a transitional guard for in-tree callers that build their own
  IR; any caller handling IR it did not construct must migrate.

## [0.4.0] - 2026-07-28

Post-0.3.0 work — additive features plus the licensing/distribution change below.

### Changed
- Re-license Dry-authored work prospectively as proprietary, keep source and installable artifacts on
  authenticated private distribution surfaces, remove public PyPI/npm publishing, and require a private
  repository at release time.
- Keep product documentation public through a sanitized build that excludes SDK implementation code,
  WebAssembly, interactive gallery assets, packages, and release downloads.
- Raise the supported Rust toolchain to 1.88 so the pinned wasm-bindgen CLI can build in hosted CI.

### Added
- **Production safety hardening:** binary decode resource budgets (`DecodeLimits`) reject hostile
  lengths before allocation/decompression; imported firmware commands outside Dry's semantic model
  produce source-located `unmodeled-gcode` warnings; Moonraker auto-print requires a profile and a clean
  gate unless explicitly forced, treats negative API responses as failures, validates multipart
  filenames and enforces network timeouts. CI now runs untrusted PRs on isolated hosted runners, audits
  dependencies, tests all feature combinations, and release publication is locked, smoke-tested and
  sequenced behind a complete GitHub Release.
- **Machine-model v2 (kinematics, end-to-end):** a `peak-acceleration` verifier rule (arc centripetal,
  Error) + `junction-velocity` rule (Δv, Warning) gated on a profile's `machine.kinematics`; a new
  `dry import-printer-cfg` that derives a profile from a Klipper printer.cfg; and `machine.kinematics`
  exposed on the wasm/PyO3/TS SDKs (`resolve_balanced_ir` + `kinematics_json` on `resolve_verify`).
  PA / input-shaper modeling remains deferred.
- `dry explain --llm --model <id>`: online path that calls the Claude Messages API and closes the loop
  — applies executable recommendations (rewrite modes / contract overrides), re-traces + re-verifies, and
  reports measured before/after with a gate verdict; advisory (re-slice-only) suggestions are marked
  unverified. New feature-gated `dry-llm` crate is the only network code; `dry-core` stays pure.
- **Native typed contracts (Python, TypeScript & wasm)** — the `verify()` boundary now accepts
  structured `bounds` (`[[x0,x1],[y0,y1],[z0,z1]]`), `speed_range` and first-layer ranges as native typed
  values instead of CSV strings, and exposes the previously-hidden retraction / first-layer contract
  fields. The PyO3 binding takes typed Python lists; the wasm/TypeScript path crosses them as flat
  `Float64Array`s (the TS SDK keeps a fully typed surface). Legacy CSV strings are still accepted
  (normalized in the SDK layer); no wire or behavioral change for existing callers.
- **TPMS infill generator in the Rust engine core** — a new `generate` tier ports the
  triply-periodic-minimal-surface generators from the TypeScript SDK into `dry-core` (marching-squares
  slicing, contour stitching, nearest-neighbour ordering, adaptive-Z, sample-budget guard), exposed
  through a new `resolve_tpms_gcode` wasm entry point. All ten surfaces are supported (gyroid, schwarz-p,
  schwarz-d, iwp, neovius, fischer-koch-s/y, frd, lidinoid, split-p) via a typed `Surface` selector;
  unknown names are a clean deserialize error. Reachable from every front-end — `dry.tpms_gcode()`
  (Python) and the `resolve_tpms_gcode` / `tpms_ops_json` wasm entries — and the TypeScript SDK now
  **delegates** its TPMS generation to the compiled Rust engine, so all SDKs are byte-identical
  (cross-SDK identity, P4). The engine uses `libm` for native/wasm determinism.
- **Profile-gated optimization modes (`safe`/`balanced`/`max`)** — `rewrite-gcode --mode` runs an
  escalating pass set — `safe` (collinear merge + arc fit), `balanced` (+ adaptive junction/curvature
  speed shaping), `max` (+ coasting, travel reorder, z-hop) — and accepts the rewrite per motion span
  only when it introduces no new error-severity verifier finding under the active profile's contracts;
  rejected spans pass through verbatim (e.g. `max` is rejected under a `monotonic_z` contract because
  z-hop lowers Z). Adds a schema-validated `--json` `RewriteReport` envelope. The legacy `--optimize` /
  `--reorder-travel` behavior is unchanged.
- **Kinematic-limits machine model** — profiles gain an optional `machine.kinematics` block
  (`max_acceleration_mm_s2`, `max_junction_velocity_mm_s`). `balanced` mode reads it to shape cornering
  speed to the printer's real dynamics — the arc/junction limiter uses the profile's acceleration and an
  absolute square-corner-velocity cap instead of hardcoded defaults. Deterministic and firmware-neutral
  (read straight from a Klipper `printer.cfg`); pressure-advance / input-shaper remain deferred.
- **`dry explain` — offline LLM-explanation bundle (Direction 4 v1)** — a new command assembles the
  deterministic `trace` + `forensics` + `verify` reports plus a curated prompt into one self-contained
  briefing (Markdown by default; `--json` → a schema-validated `ExplainBundle`) to hand to an LLM. The
  engine never calls a model, so the bundle is reproducible and golden-tested; the prompt's hard rule is
  that any suggested change is a hypothesis that must be re-verified with `dry verify` / `review-gcode`
  before it's trusted. Recommends Claude Opus 4.8. The online `dry explain --llm` path is deferred.
- `dry compare <a> <b>`: deterministic two-file forensic delta (slicer/settings, time/flow, findings
  added/removed), drift-gated; optional `--llm --model <id>` adds a model narrative ("what changed, why,
  which is better") reusing the `dry-llm` client. New pure `dry-core::compare`; no new crate.
- `dry upload <file> --moonraker <url>`: verify gate (accept/warn/reject) then upload the (optionally
  `--rewrite`-cleaned) g-code to a Moonraker host, with optional `--print`; `--force` overrides the gate.
  New feature-gated `dry-moonraker` crate is the only network code; `dry-core` stays pure.
- **Product workflows & pilot guides** — a run-verified CLI cookbook (`docs/15`), three pilot guides
  (`docs/pilots/`: authoring, post-slicer review, SDK integration) and runnable `examples/`. IR commands
  handed raw g-code now fail with an actionable hint (use `import-gcode`/`review-gcode`).
- **Governance & support** — `CONTRIBUTING.md`, `SECURITY.md`, a support matrix (`docs/16`) and an
  auditable provenance + dependency-license ledger (`docs/17`).
- **Typed contract input** — the Python/TypeScript SDK `verify()` now accepts structured `bounds` /
  `speed_range` (lists) in addition to the legacy comma-strings.
- **G-code forensics** — `dry forensics-gcode` and a `ForensicsReport`: slicer detection, feature
  attribution from `;TYPE:`/`;FEATURE:` markers, layer model, line-width / declared-settings / infill-angle
  / infill-spacing / extrusion-multiplier estimates, and seam- and travel-strategy hints. Every derived
  fact carries a confidence tag (`from-comment` / `measured` / `inferred`); marker-less files degrade
  gracefully. Drift-gated goldens, independently schema-validated.
- **Supported firmware/printer profile matrix** — six curated clean-room profiles (Marlin/Klipper/Duet ×
  PLA/PETG/ABS) under `conformance/profile-matrix/`, each schema-valid and drift-gated through the review
  pipeline.

## [0.3.0] - 2026-06-29

The production-transition program: the public IR contract, the safety/profile contract, a release
pipeline, scale gates, and a known-limitations page. Includes a behavioral change to `verify` (hence the
minor bump).

### Added
- **Dry IR v0 public contract** — a normative spec (`docs/10-dry-ir-v0-spec.md`) for the JSON wire form
  and the `DRY0`/`DRY1` binary encodings, a draft-2020-12 JSON Schema, a curated public vector set under
  `conformance/vectors/`, and an independent (no `dry-core`) Python validator. Conformance is semantic,
  not cross-language byte-identity.
- **Profile + report contracts** — `docs/11-profiles-and-reports.md`, JSON Schemas for the profile input
  and the verify/review/trace report outputs, a closed verification **rule catalog** (stable kebab-case
  ids + per-rule severities), example profiles, and drift-gated golden reports.
- **Release pipeline** — a tag-triggered `release.yml` producing CLI binaries (macOS/Linux/Windows) with
  checksums, Python wheels (maturin) and an npm package, attached to the GitHub Release; PyPI/npm
  publishing activates when registry secrets are present (`docs/12-releasing.md`).
- **Performance & scale gates** — a deterministic bounded-memory gate proving `DRY1` streaming stays
  bounded while JSON/`DRY0` materialize, criterion benchmarks over the codecs and passes, and a CI
  bench-compile gate (`docs/13-performance-and-scale.md`).
- **Known-limitations page** — an honest account of current scope boundaries and sharp edges
  (`docs/14-known-limitations.md`).

### Changed
- **Verification severities** — `travel-without-retraction`, `first-layer-height` and `first-layer-speed`
  are now **warnings** rather than errors. A toolpath whose only findings are these no longer fails
  `verify`/`review-gcode` on those alone (`error_count` excludes warnings; the exit code is `0`). All
  other rules remain errors.
- The `review-gcode` and `trace-gcode` JSON outputs are now backed by typed report envelopes; the wire
  shape is unchanged.

## [0.2.0] - 2026-06-22

### Added
- **Core Engine & IR (`dry-core`)**:
  - Implemented first-layer speed and height safety verification contracts.
  - Implemented retraction safety verification contracts checking excessive speed/distance and travel runs without retraction.
  - Preserved negative extrusion E-axis changes (retractions/unretractions) in the toolpath IR for contract validation.
- **G-code Parsing & Round-Trip Gate**:
  - Implemented modal parser state initialization (like relative/absolute extrusion mode) to support flavor-aware parsing.
  - Implemented a G-code parser round-trip validation gate ensuring re-emitted G-code is byte-for-byte identical to the original across Marlin, Klipper, and Duet flavors.
  - Added support for G1 E0 travel format and dialect-specific dwell commands round-tripping.
- **Conformance Suite (`conformance/`)**:
  - Created a repeatable Python exporter pipeline (`conformance/export.py`) that exports golden, base G-code, simulate, profiles, and round-trip fixtures from the sibling `fullcontrol` repository.
- **Python & TypeScript Gallery Conformance (Phase 2.5)**:
  - Reimplemented all 26 gallery authoring designs in both the Python SDK (`py/`) and TypeScript SDK (`sdk/ts/`) to serve as the authoring conformance suite.
  - Extended the Python fluent `Design` builder and TypeScript `Design`/`ops` builders with `retract()`, `unretract()`, and `deposit()` methods.
  - Added support for stationary deposition (`Op::Deposit`) and retraction (`Op::Retract`, `Op::Unretract`) in the Rust core, Resolve pass, and binary columnar codec.
  - Resolved floating-point inequality and axis coordinate emission format requirements to match oracle G-code output.

## [0.1.0] - 2026-06-22

### Added
- **Core Engine & IR (`dry-core`)**:
  - Implemented core intermediate representation (Dry IR) for toolpath serialization.
  - Added physical simulation metric calculations (`time`, `distance`, `material`, `peak-flow`).
  - Added G-code emitter with Marlin, Klipper, and Duet dialect support.
  - Implemented firmware flavor-specific dwell semantics (e.g. `G4 P` for Klipper, `G4 S` for Marlin/Duet).
  - Versioned profile model supporting build volume limits, speed ranges, nozzle temperature, and flow limit validations.
  - Custom safety verification contracts (out of bounds, excessive flow, cold extrusion, orientation correctness, monotonic-Z checks).
- **L2 Optimizations**:
  - Added collinear segment merging optimization pass to clean redundant vertices.
  - Added native arc fitting (`G2`/`G3`) optimization pass to compress line sequences.
  - Added travel path reordering optimization pass to reduce travel time and length.
  - Added adaptive speed scaling pass based on junction angle and curvature.
  - Added coasting optimization pass to reduce extrusion before travel moves.
  - Added Z-hop optimization pass to lift nozzle over travel runs.
- **Language Bindings & SDKs**:
  - Created PyO3 native Python extension module and a pythonic SDK (`dry-py`).
  - Created WebAssembly adapter (`dry-wasm`) enabling compiler execution inside browsers.
  - Created TypeScript authoring SDK (`@dry/sdk`) mirroring the Python design APIs.
- **Visual Authoring & Playground**:
  - Interactive HTML5 authoring surface with Blockly-based compiler pipeline.
  - Live 3D path visualization, sync'd G-code syntax highlighting, and simulation reports.
