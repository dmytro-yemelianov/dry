# Known limitations

An honest, current account of what Dry does **not** do, and the sharp edges in what it does. This is the
counterpart to `docs/08-production-transition.md` §"What not to claim yet" — it exists so users and pilots
size Dry correctly. Capabilities are tracked in the per-area docs (`10`–`13`); this page is the
**caveats**.

## Scope — what Dry is not (yet)

Do not rely on Dry for any of these today:

- **A slicer replacement.** Dry has no mesh import/repair, slicing, supports, infill, placement or cooling
  generation. It compiles *authored* or *imported* toolpaths; it does not turn a mesh into one.
- **Turnkey industrial certification.** No process qualification, traceability or certification claims.
- **Production CNC / laser / robot output.** Production readiness is still **FFF-first**: CNC/laser/robot
  targets are not yet production-ready, although RS-274 output and prototype STEP-NC intent export are now
  available via `--format rs274` and `--step-nc`.
  - **`--format krl` has never been run on a KUKA controller or simulator.** It emits a real
    `DEF`/`END` module and `tools/krl_check.sh` parses **the goldens** with an external KRL grammar
    (CI job `krl`), but that is a syntax check over a fixed corpus, not an execution and not a check
    of the program you just emitted: nothing here establishes that a KRC will load it, that the poses
    are reachable, or that the motion is what was intended. No free KRL execution environment exists
    to test against. `PTP` velocity (`$VEL_AXIS[]`) is not set, no `INI`/`BAS(#INITMOV,0)` is written
    so acceleration and orientation-interpolation mode are whatever the last program left behind,
    extrusion is not carried at all, and the default identity `$TOOL` puts the TCP at the flange, so
    the emitted coordinates ignore tool length until a real `$TOOL` is supplied. Full boundary:
    [`22-krl-emit.md`](22-krl-emit.md).
  - **The Phase 8 industrial dialects have had no controller contact at all.** Siemens Sinumerik
    840D/ONE, Haas NextGen and Heidenhain TNC are covered by tests over their own output. That is
    weaker evidence than KRL has, since KRL is at least parsed by an external grammar. None of the
    three has been loaded on a control. ABB RAPID output is [disabled](#disabled-outputs). Only RS-274
    is gated by a genuine external interpreter (LinuxCNC `rs274`, CI job `linuxcnc`).
- **A production robot kinematics solver.** `Robot6AxisModel::solve_ik` is a **five**-degree-of-freedom
  solve returned in a six-joint shape: `J6` is never determined and always reads `0.0`, because a TCP
  point plus a tool *direction* does not fix the roll about the tool axis and the signature takes no
  roll reference. It produces only the elbow-up branch, so it cannot follow a path requiring
  reconfiguration, and it checks reach but neither joint travel limits nor self-collision — an
  accepted solve is not a claim that the pose is attainable.
- **The digital-twin physics simulator is analytic, not validated.** Cutting force, tool deflection,
  shear-zone temperature, Taylor tool life and chatter boundaries are closed-form estimates from
  textbook models with published coefficients. Nothing in this repo compares them against a
  dynamometer, a thermocouple or a real cut. Treat the numbers as indicative, not as a process
  guarantee. Two of them are also **clamped** — the shear-zone rise at 1200 °C and Taylor tool life to
  `[0.1, 10000]` minutes — and a clamped value is indistinguishable from a computed one by inspection:
  titanium at ~251 m/min pegs both at once. `PhysicsAnalysisReport.model_saturated` reports when that
  has happened, and should be checked before reading either field as a prediction.
- **A complete non-planar / 5-axis workflow.** The toolframe orientation is a first-class IR property and
  5-axis rotary emission exists, but there is no kinematics validation, collision/singularity handling, or
  real-machine gating. G-code with rotary words is wrong and [disabled](#disabled-outputs).
  The `rotary-travel` and `orientation-reachability` rules of `verify` use the same wrong
  coordinates and the same wrong sign of `A`, for all three models. Do not rely on them: they can fail a good
  toolpath and pass a bad one.
- **A frozen external IR standard.** Dry IR v0 is published and conformance-gated
  (`docs/10-dry-ir-v0-spec.md`), but it is **v0** — expect evolution under the documented compatibility
  policy, not an immutable standard.
- **Safety guarantees beyond the documented rules.** `verify` enforces exactly the rule catalog in
  `docs/11-profiles-and-reports.md` — nothing more. A clean report means "none of these rules fired", not
  "safe to print unattended".

## Disabled outputs

These outputs were unsafe and are switched off until they are properly fixed. Every route to them, in the
CLI, the SDKs and the browser build, refuses with an error and writes nothing. Do not run programs that
earlier versions made with them.

- **ABB RAPID** (`emit --format robot-rapid`, the `rapid` / `robot-rapid` flavor names in the SDKs and
  in a profile's `firmware.flavor`). Every route refuses with an error and writes nothing. The emitter
  wrote mm/min feedrates as mm/s `speeddata`, so programs ran 60 times too fast. A move without an
  orientation got a tool-up pose, and splines and manual g-code were dropped without an error. Do not
  run RAPID modules emitted by earlier versions. `robot-krl` is a separate emitter, not a
  replacement for an ABB controller, and has its own limits above.
- **Arc fitting** in `optimize` and `rewrite-gcode` (`--optimize` and every `--mode`), and in the SDKs'
  optimized and balanced IR. The pass checked only that the vertices of a run lie on one circle, never
  how far each chord lies from the arc, so a 20 mm square became a full circle that bulged 4.1 mm past
  each side. Check any `G2`/`G3` in files rewritten by earlier versions against the original. Curves
  authored or imported as arcs are unaffected; curves made of short lines now stay lines.

- **Lathe facing and turning** (`dry generate lathe-facing`, `lathe-turning`, and the SDK functions). Every
  cut was output as a `G0` rapid through the stock: `G0 Z-45` for a 45 mm pass. Dry has no other lathe
  output (#386).
- **Helical pocket entry** (`dry generate pocket --helical-entry true`, `helicalEntry` in the SDKs). The helix
  could leave the pocket: with a 6 mm tool in a 20 mm square it cut 3 mm into the wall. Leave the option out
  for the plain entry, a straight plunge at the plunge feed (#386).
- **5-axis G-code** (`emit --five-axis`, `five_axis` / `fiveAxis` in the SDKs), for all three rotary models.
  With `bc`, the default of the CLI, a tool tilted by 37 degrees at X10 Y0 Z5 was sent to a place where its
  tip is at X7.6 Z-8.2 of the part. `ac` also tilts the tool in the wrong direction. `ab`, the default of the
  SDKs, wrote `A` with the opposite sign of the right-hand rule (ISO 841), so a tilt towards +Y became one
  towards -Y. What remains is 3-axis output (without `--five-axis`), which leaves the tilt out. KRL, APT,
  IRBCAM and OpenToolpath output has no rotary words and is not affected (#386).
- **Rewriting a CNC program with `--mode max`**, `--optimize --reorder-travel` or `upload --rewrite max`. Use
  `--mode safe`; the [next section](#rewriting-an-existing-program) has the details (#382).

### Outside the CLI and core

Also off since #402. Each refuses with an error or says what it did not check.

- **STEP slicing** (`dry generate brep`, `slice_step_solid`, `sliceStepSolid` and the assembly and CSG functions).
  Every surface was placed at the origin with a made-up size, and a file that is not STEP was sliced as a
  cylinder at X50 Y50. Use a slicer and check its G-code with `dry review-gcode`. The Rust API
  (`dry_core::BrepSolid`) still has the defect.
- **Studio:** "Download Optimized G-Code" held the original lines. The "G-code + macros" export refuses to put
  `M82` before relative E values; tick "Relative E". It also refuses a loaded file that declares neither `M82`
  nor `M83`. A G-code export with a Macros panel macro is refused when a move would be read in another E mode than it was
  written for: `G90` of the purge line, prime blob and timelapse macros turns relative E off on Marlin. A macro that
  touches E cannot be joined to the start of a loaded file at all, and the purge line and prime blob cannot be put at
  the end, where they would drive the head over the finished part. The coasting
  seam wipe and the laser lead-in of the Macros panel wrote relative moves in absolute mode and are off.
- **`/api/macros` and the MCP macro tool:** the purge line retracted 28.8 mm in absolute mode or pushed 16 mm
  over a 0.6 mm move in relative mode; it and the macros that produced only a comment now fail.
- **MCP server:** `dry_generate_pocket` cut outside the pocket. `dry_verify_safety` reads only part of G-code,
  so it answers `is_machine_safe: false` or `null`, never `true`.
- **Fusion 360 post:** helical arcs, and arcs outside the XY plane, lost their Z motion. Use Autodesk's
  LinuxCNC post for them.
- **FreeCAD module:** arcs carried the absolute centre as `I` and `J`, and splines and clothoids were
  dropped. Use `dry emit`.

## Writing a complete file

`dry compile` writes a file with the start and the end of the profile for Klipper, Marlin and RepRapFirmware, and reads it
back before it writes it. What it does not do yet:

- **It writes the nozzle temperature and the fan, and no more.** The bed is for the start of the profile: a design has no bed
  temperature. `dry emit` writes none of them.
- **It writes no tool change** (F34) and refuses a design that states another tool than the active one, so the start has
  to select it. On Klipper the design may change it with a verbatim `ACTIVATE_EXTRUDER EXTRUDER=extruder1`. Once the
  design has printed, put `M109 S215` behind it: the `M104` that Dry writes there itself does not wait. A verbatim `T1`
  is refused: on Marlin and RepRapFirmware it leaves the offsets unknown, and to Klipper it is a macro.
- **It refuses an orientation that is not exactly (0, 0, 1)**, for the file has three axes: a tilted one, and also (0, 0, 2).
  `dry emit` and other 3-axis output leave the orientation out.
- **It refuses a start that does not home X, Y and Z**, unless verbatim lines of the design do so before its first move. It
  looks for the `G28` and not for what comes after it: motors that are turned off again lose the homing, and Dry does not
  see that (F122). It does not know a delta, which homes all three at any `G28`: a start that homes one with `G28 Z0` is
  refused, and `G28` works.
- **It warns, and writes the file,** where the design has arcs on Klipper or Marlin, where the nozzle or the bed is known to
  stay hot after the last line, and where the design was resolved for another filament diameter than that of the profile.
- **It refuses a file that it does not know to heat the nozzle** where filament moves: at the first print, prime or
  retraction of the design, and at every later print or prime. A retraction after the design turned the nozzle off is
  allowed. State the temperature in the design, or heat in the start with a command whose effect is known. On
  RepRapFirmware `T0` leaves the target unknown, for the tool change files may set it. Behind it `M109 S210`, `G10 P0
  S210` and `M568 P0 S210` leave it known, and `M568` with `A` leaves it unknown.
- **It does not write a temperature or a fan that the design states after its last move, dwell or verbatim line.** The Dry
  IR keeps them with those, so none carries them. `compile` names each such operation on stderr. The end of the profile owns cooling down and stopping the fan: without `M107` there (`M106
  S0` on all three firmwares does the same) the fan goes on after the print.
- **A temperature that changes after the first printed move does not wait.** It is written as `M104`, so a design that
  cools the nozzle and heats it again prints on before it is hot.
- **It knows one way to wait for the nozzle, `M109`.** Until the design has printed, Dry writes it itself before the
  segments that move filament, if none has waited for the target: behind a start with `M104 S220` the first print or prime
  has `M109 S220` before it. So it has behind `M116`, `TEMPERATURE_WAIT` or an `M109` below `if`, where the nozzle may be
  hot already and the line waits for nothing. Whether anything waits for the bed it does not look at: use `M190` in the
  start.
- **Before a verbatim line of the design it waits only for a temperature that the design changes there.** Commands that move
  filament by themselves (`M701`, `M600`, a Klipper macro) may get a file, and Dry does not say that the nozzle may be cold:
  behind a start with `M104 S220`, in a design that states 220 or nothing, a verbatim `M701 L20` stands before the `M109 S220`
  that Dry writes. Put an `M109` of your own before such a command, in the same text.
- **It refuses a temperature or a fan that the firmware would take for another one:** 215.5 °C on Marlin, which reads whole
  degrees, and a fan of 1/255 on RepRapFirmware, where `M106 S1` is full speed.
- **Its picture is of the moves, not of the print.** It is drawn from the moves that were read back, as lines without the
  width or the height of the bead, so it shows neither gaps nor overlap between beads that lie side by side. It has two
  views, from above and along Y; what stands behind something else in a view is not told apart from it. A move with an end
  or a centre that the machine state does not know is not drawn, such as the first move of a design, whose start nobody
  knows; the picture says how many there are. A move in place, such as a retraction, has no length and does not show.
  Homing and whatever else the start does without a move are not in it. Without `--picture` it goes to `OUT` with the
  extension `svg`, where it replaces only a picture that `dry compile` drew. It knows one by the comment in it, and one that
  you edited still has the comment and is replaced: keep it under another name.
- **It verifies the design, not the start and the end of the profile.** The limits of the profile, such as the build volume,
  judge the moves of the design; a move of the start or the end that leaves the volume is not reported. The time it states
  is that of `dry simulate`, without acceleration, heating, the start or the end. `dry verify` with the same profile does not
  know its start: a design that prints or primes before its first `temperature` is a `cold-extrusion` error there, though
  `dry compile` writes its file behind a start that heats.
- **It refuses a start that it cannot follow** (F109): one that calls a Klipper macro such as `START_PRINT`, or that selects
  no tool on RepRapFirmware. Write the start in plain commands, and on RepRapFirmware put `T0` before `G28`. After a
  Klipper macro these state everything again: `SET_GCODE_OFFSET X=0 Y=0 Z=0`, `G28`, `M220 S100`, `M221 S100`. The first of
  them also clears a `Z` offset that you tuned on the printer, and a start that sets one is refused. Save it in
  `printer.cfg` before.
- **It refuses a design that retracts or primes before its first move** (F111): after `G28` it does not know where the head
  is. Move first, then retract.
- **It refuses an arc whose ends are written as the same point** but that is no whole circle in the design (F110). `dry emit`
  writes such an arc, and a printer drives the whole circle.
- **It refuses a design whose verbatim G-code leaves a mode, an offset or a factor changed** (`G91`, `G92 X5`, `M220 S50`) or
  unknown, as a Klipper macro does. The end of the profile relies on them, so take the change back in the design. What is unknown
  has no command that surely brings it back (`G17` on Marlin, `M900` or `G29` on Klipper): remove it, or move it to the profile.
  A move in a verbatim line (`G1 X50 E10`) that the design does not have gets no file either, so write a purge as operations,
  or in the start of the profile.
- **It runs the end of the profile with absolute `E`** (`M82`) unless the start is known to leave `E` relative, and
  always from 0 (`G92 E0`). A start that states neither `M82` nor `M83` counts as absolute, for the profiles of slicers
  are written so. An end that is meant as relative and moves filament more than once then moves another amount, so it
  should state `M82` or `M83` itself.

What the file takes for granted, because Dry cannot see it:

- **The printer runs arcs.** Klipper needs a `[gcode_arcs]` section in `printer.cfg`, and Marlin has to be built with
  `ARC_SUPPORT`. Without them the arcs are missing from the print. `compile` warns of this if the design has arcs.
- **No built-in command is replaced,** for example by a Klipper macro with `rename_existing`, or by `[homing_override]`.
- **The speed and flow factors and the offsets have their power-on values when the print starts.** What the print before, a
  macro or the printer's screen changed is still there. `M220 S100` and `M221 S100` in the start take back the factors.

The full list is under "Assumed" in the [README of the machine model](../conformance/machine-model/README.md#assumed).

## Rewriting an existing program

`rewrite-gcode` and `upload --rewrite` replace plain motion and copy every other line. A line is
rewritten only if all of its words are motion words Dry models (`G0`-`G3`, `X Y Z E F`, `I J` on an
arc), it runs in a mode Dry models, and it starts from a state the file itself establishes. The CLI
reports how many motion lines it kept.

- **Copied, not rewritten:** a move with any other word on its line (`M8`, `S`, rotary words, `G90 X10`),
  every line of a canned cycle, arcs outside `G17` or with absolute centres (`G90.1`), all motion under
  `G93`/`G95` or `G70`/`G71`, dwells, `G0` with an `E` word, relative moves and arcs from an unknown
  position, beads from a partly unknown one, motion under cutter compensation (`G41`/`G42`), and all motion after a `G` code that is not on
  Dry's list.
- **Subprograms and jumps are not followed.** After `M96`-`M99`, `M198`, `M47` or a Siemens `L` call, and at
  every `N` or `O` label of a file that has one, position, units, distance mode, extruder mode, plane and
  the active motion command are unknown until the file states them again. Labelled lines in such a file
  are copied, because a jump may name them. Import reads the file from top to bottom, so its IR holds a
  subprogram once, where it is written, however often it is called.
- **Words after a file name command are ambiguous.** Import reads the rest of `M16`, `M20`, `M23`, `M28`,
  `M30`, `M32`, `M36`, `M38`, `M550`, `M810`-`M819` and `M928` as text, and lists the line. A mill may read
  `M38 G91` as a mode change, so after such a line with words on it, and after a line that scans only in
  part and names a `G` or `M` word (`G28 X G91`), every mode and position is unknown to the rewrite until
  the file states it again. That includes `G94` and `G40`, which few files repeat.
- **Comments in parentheses are recognised in part.** `M30 (END)` and `M8 (SEE G54)` hide nothing, so the
  rewrite goes on after them. A program that uses an extruder or a heater is taken for a printer's, whose
  firmware may not know such comments, and there the text still counts as words. So does everything after a
  parenthesis that is not closed or has another one inside. A line that starts with a comment, and a move
  with one, are still refused at import.
- **Fanuc lathe dialects are not supported.** With G-code system A, `G90`, `G92` and `G94` are cutting
  cycles and `X` is a diameter. Dry reads them as modes and an origin reset. Do not rewrite such files.
- **A copied line makes unknown what it may change.** `G28` (with or without axes), `G30`, `G53`-`G59`,
  tool-length offsets, `G92`, and moves with other words on the line make every position unknown. Tool
  changes and unknown commands also make the extruder coordinate, flow and feedrate unknown. The next
  rewritten move states its axes again instead of leaving them out.
- **Copied lines run in their own units and modes.** `G20`, `G91`, `M82`/`M83`, the extruder coordinate,
  the flow factor, the feedrate and the motion command are put back after each rewritten span.
- **A file that changes from `M83` to `M82` without `G92 E` means two amounts.** RepRapFirmware does not count relative `E` in the
  coordinate, Klipper and Marlin do. Import reports the first absolute `E`, and the lines are copied. The CLI
  checks limits for the firmware in the profile, or for each if none is named. Otherwise metrics, and `verify` on the imported
  IR, have the amount of Klipper and Marlin (F85).
- **Modes changed inside a macro or subprogram stay unknown.** After an unknown `M` or `T` command Dry
  forgets positions but still assumes the units, distance mode and plane the file last stated. The same
  holds for a called subprogram in another file that changes `G93`, `G68`, `G90.1` or `G41`. Macros
  with named parameters (`PRINT_START BED=60`) are refused at import.
- **An `M83` outside the file is not seen.** All three firmwares have absolute `E` from power-on, so a file
  that never states `M82` or `M83` is read that way, with any profile. An `M83` in `config.g`, in a start macro
  or, on Klipper, of the job before stays in force. Where that would change the filament, the commands that read
  G-code print a `note:` with the first such line on stderr, and `upload --print` does not start the file
  without `--force`. Limits are checked for absolute `E` only. The note is no finding, so reports and exit codes
  do not show it, and JSON reports, the SDKs and the verify runner do not carry it (F102): the verify runner may
  pass a file that breaks a limit on a printer in `M83`. Until the file states `M82` or `M83`, `rewrite-gcode`
  copies the moves with `E`, and before a `G90` every move, which is right in both modes but optimises none of them.
  Once the mode of `E` is stated, a missing `G90` is taken for granted: on a printer still in `G91` such a rewrite is
  wrong. A program in which no `G0` to `G3` has an `E` is rewritten as if it had stated both modes. If your printer has `M83` in force, write
  `M83` at the top of the file. `dry emit` writes relative `E` without stating it (F43), so its output needs that too.
- **`G90`/`G91` are read as not affecting `E`.** Marlin 2 lets them switch the extruder mode too. A file
  that relies on that, stating `G90` after `M83` and then absolute `E` values, is misread.
- **`--mode max` and `--optimize --reorder-travel` refuse CNC programs.** Their z-hop pass raises every
  straight move that deposits nothing by 0.4 mm, which on a mill is every cut, and the safety gate accepts
  the result. Use `safe` there; `balanced` and `--optimize` give the same output as `safe` on a CNC program.
  `--reorder-travel` without `--optimize` or a mode has no effect: moves are written again, but not merged.
- **How a program is recognised.** Two things speak for a mill: a profile whose firmware has no extruder
  (`rs274`, `grbl`, `haas`, ...), and a command for a spindle, coolant or tool change (`M3`-`M9`, `M13`,
  `M14`), `G40`, `G41`, `G43`, `G49`, `G64`, `G93`-`G97`, or a canned cycle with `Z` and `R`. Two speak for a
  printer: an `E` word outside threading (`G32`, `G33`, `G76`), and an extruder mode or heater command (`M82`,
  `M83`, `M104`, `M109`, `M140`, `M190`). The last does not count in a file that starts a spindle, because Haas
  uses some of these codes for other things. A program is refused only if something speaks for a mill,
  nothing for a printer, and the profile's firmware is not a printer's (`marlin`, `klipper`, `duet`).
- **Some programs do not say what they are for.** A file with neither kind of evidence, or with both, is
  **not refused**: `max` rewrites it and warns on stderr that moves without extrusion are raised. If any of
  them cuts, do not run the result. A mill program rewritten with a printer's profile always gets this
  warning instead of the refusal, because mills run printer firmware too. `explain
  --llm` does not try `max` on it. `dry optimize --reorder-travel` cannot tell at all, because the IR does
  not keep spindle commands, so it warns whenever feed moves deposit nothing.
- **`M221` scales extrusion but not retraction.** Import applies the flow factor to positive `E` only, so
  under `M221 S90` a rewrite retracts 0.8 mm for `E-0.8` and primes 0.72 mm for `E0.8`. Firmware may well
  scale both; this has not been tested on a machine. Compare the primes in a rewritten file that uses
  `M221` and retracts with `E` words.
- **Merging allows for rounding.** Moves in one straight line become one only if each keeps its `E` per
  millimetre, to within 0.00001 mm of `E` and 0.001 mm of length, the steps in which programs are
  written. A move that extrudes, one that takes filament back and one without extrusion are never merged
  with each other. `E` stated to fewer than five decimals can leave straight moves unmerged.
- **Dry cannot tell whether tools share a nozzle.** Until a heater command names its tool (`M104 T1 S210`),
  a tool change keeps the temperature, which is right for several filaments in one nozzle. With separate
  nozzles it hides that the new one was never heated. After a heater command has named a tool, each tool has
  only the temperature it was itself given, and a tool that was given none counts as cold in `--min-temp`.
  If the tools are filaments that share the nozzle, that can be a false error, and it can also hide cold
  extrusion: after `T1` and `M104 S20`, a return to `T0` shows the temperature T0 was given earlier. To avoid
  both, leave the tool number out of every heater command, start and end G-code included. Tool numbers from
  255 on (Bambu's `T255`, `T1000`, `T1100`) never change the temperature.
- **Before the first tool change, temperatures are those of tool 0**, the tool Marlin and Klipper start with.
  RepRapFirmware selects tool 1 on `M109 T1 S210` if no tool is active; Dry does not.
- **A `T` on some commands is still read as a tool change.** On a mill `T` selects a tool on any line, so
  after a command that Dry does not know to take a `T` parameter (`G28 T3`, `G33 T3`, `M5 T3`) it selects, and
  the line is reported. The factor of `M221 S90 T1` is not applied, and is reported.

A `G1`/`G2`/`G3` without an `E` word is a non-depositing travel in the IR, for slicer files and mills
alike. It carries `at_feed`, and no output turns it into a rapid. Two consequences remain:

- **`verify` does not judge such a move against a machine feedrate range.** Speed and flow rules cover
  depositing moves only, so a clean report says nothing about CNC feeds.
- **Some outputs refuse it.** Plasma and laser output need to know whether the beam is on, which import
  does not recover, and `reverse` has no design operation for it. A version of Dry older than the marker
  refuses it in `DRY0` and `DRY1` and reads a feed move in `DRY2` and 3MF, but ignores the marker in
  JSON, where it would output a rapid again.

## Emitting an imported program

`import-gcode` followed by `emit` is not a copy. **The IR has no place for some commands, and the emitted
program lacks them**: spindle and coolant words, canned cycles and the holes that follow them, arcs
outside `G17`, tool-length and work offsets, and every command Dry does not know. `import-gcode` lists
the affected lines on stderr and `review-gcode` reports them as `unmodeled-gcode`. The library and SDK
import functions return only the toolpath, without that list; in Rust, `import_gcode_with_map` has it.
**Nozzle temperature, fan and tool are in the IR but not in emitted G-code**, and neither `import-gcode` nor
`emit` warns about that. The start G-code of the printer has to heat every tool that prints.
A dwell whose time is in `X` or `U` (`G4 X2`) is listed too. A left-out arc also leaves a gap that `verify` reports as `continuity`. Feedrates under `G93`/`G95` are
read as mm/min, coordinates under `G70` as the units last stated, and `G4 P` always as milliseconds. To
change a program and keep its other commands, use `rewrite-gcode`.

## Cross-target parity is not uniform

Dry's SDKs do **not** all expose the same engine. The Python, wasm and TypeScript bindings carry the
FFF authoring surface, the generators, B-Rep slicing and dexel simulation — but the Phase 7/8
additions are reachable only from `dry-core` and, in part, the CLI:

| Capability | `dry-core` | CLI | Python | wasm | TS |
|---|---|---|---|---|---|
| TPMS lattice infill | yes | yes | yes | yes | yes |
| Pocket / profile milling | yes | yes | yes | yes | yes |
| STEP single-solid slicing | yes (wrong) | **disabled** | **disabled** | **disabled** | **disabled** |
| Mesh heightfield 5-axis drape | yes | yes | yes | yes | yes |
| Lathe turning / facing | **disabled** | **disabled** | **disabled** | **disabled** | **disabled** |
| Siemens / Haas / Heidenhain emit | yes | `--format` | yes | yes | yes |
| ABB RAPID emit | **disabled** | **disabled** | **disabled** | **disabled** | **disabled** |
| CNC machine preamble (`cnc_frame`) | yes | profile | yes | yes | yes |
| 5-axis jerk-limited lookahead | yes | **no** | yes | yes | yes |
| Machining physics | yes | **no** | yes | yes | yes |
| STEP multi-solid assembly + CSG | yes (wrong) | **no** | **disabled** | **disabled** | **disabled** |
| Dexel stock simulation | yes | **no** | yes | yes | yes |
| Tool holder collision | yes | **no** | yes | yes | yes |

**This table is no longer hand-maintained.** It mirrors
[`conformance/capability-parity.toml`](../conformance/capability-parity.toml), which
`tools/check_capability_parity.py` checks against the source **in both directions** on every CI run:
a cell recorded reachable whose symbol is gone fails, and a surface that *gains* a capability recorded
absent fails too. Every absent cell carries a note saying why it is a reviewed gap rather than an
oversight. That gate exists because this table was previously a snapshot and was wrong in two cells
the first time it was written — and the manifest's first run caught three more.

**The binding gap is closed.** The lookahead optimiser, the physics simulator and the three
Phase 8 CNC dialects reach Python, wasm and TypeScript. They accept `cnc_frame` for their machine
preamble. The fourth, ABB RAPID, is [disabled](#disabled-outputs) on every surface. Python and
TypeScript are cross-checked against *each other*:
`py/tests/test_physics_and_lookahead.py` and `sdk/ts/test/physics_and_lookahead.test.ts` assert the
same physics numbers through two different FFI paths (native PyO3 and wasm), and they agree bit for
bit.

**Every generator now has a CLI surface.** `dry generate` carries `pocket`, `tpms`, `brep`, `drape`,
`lathe-facing` and `lathe-turning`; those two and `brep` are [disabled](#disabled-outputs). TPMS was the notable gap — H1.4 called it "the most-exposed
generator (wasm + PyO3 + TS)" while it was absent from the product that actually ships. Facing and
turning are separate subcommands because their parameters genuinely differ (turning is specified by
raw/target diameter, cut length and depth of cut; facing by a target Z and pass count), so a merged
flag set would describe neither engine call.

**Every binding now carries every capability.** Mesh drape was the last gap, and the reason recorded
for it — that a browser cannot read a mesh from disk — was a rationalisation of an absence rather than
a real constraint: the Python binding already takes the mesh as JSON, and a browser gets OBJ text from
a file input or a fetch just as easily. `drapeOps` and `parseObjMesh` close it.

Still absent from the **CLI**, and these are analyses rather than generators: the lookahead optimiser,
the physics simulator, dexel stock simulation and tool-holder collision. STEP **multi-solid** assembly
slicing with CSG void subtraction is also CLI-absent. STEP slicing is [disabled](#disabled-outputs) on
every surface outside the Rust API.

## Sharp edges in what Dry does do

- **Only `DRY1` streaming is bounded-memory.** Reading JSON or `DRY0`, or calling the non-streaming
  `simulate`/`verify`/`emit` on a materialized `Toolpath`, is O(N) in segments. Bounded memory requires the
  `DRY1` archive read through the `*_stream` passes (`docs/13-performance-and-scale.md`). JSON
  materialization must not be presented as streaming. Binary decoders enforce default resource limits
  before allocation/decompression; applications with a different trusted-file budget can supply explicit
  `DecodeLimits`.
- **Cross-implementation byte-identity is not guaranteed.** Conformance is **semantic** (exact f64
  bit-equality, structural equality), not identical bytes — DEFLATE output and float formatting are
  implementation-defined (`docs/10-dry-ir-v0-spec.md` §9). The reference encoder is byte-stable against its
  own goldens; a second implementation need not produce the same bytes.
- **`ManualGcode` is encoded three ways.** JSON `manualgcode`, `DRY0` dictionary `manual_gcode`, `DRY1` tag
  `7`. This asymmetry is frozen and documented for v0 (`docs/10` §10); an external reader must map all three
  to one kind. Unifying it is a future major bump.
- **Verification is FFF-centered and contract-gated.** Most rules only fire when a contract/profile supplies
  the relevant limit; with no profile, only the structural rules run. The rule set targets FFF concerns
  (bounds, flow, temperature, retraction, first layer). `travel-extrudes`, `travel-without-retraction`,
  `first-layer-height` and `first-layer-speed` are **warnings**, not errors — a report with only these
  passes `verify`.
- **`not-checked` means not checked.** A rule that needs an unknown value judges nothing and says so once, with the
  number of moves (`docs/11` §2). It is a warning, so `verify` still exits `0`: read the report before
  trusting a clean exit. It covers only what the IR knows to be unknown. After `G28`, a tool change or a
  command Dry does not know, import still keeps the old position, so the rules judge from it without notice
  (F32, F57 in [findings](findings.md)). After verbatim G-code in a design, `continuity` is not checked, and
  the `unmodeled-gcode` warning there is the notice. An axis that a program never states is reported only once it
  moves filament without it, so for a laser or a mill it is not reported at all.
- **`F0` counts as no feedrate.** The IR writes a feedrate that the program does not state as 0, so `verify` cannot
  tell `G1 X10 F0` from a move before the first `F`. The rules that need it say `not-checked`, and `speed`
  gives a warning there, not an error.
- **A depositing travel is reported, not refused.** `travel-extrudes` is always-on but a **warning**, so
  IR whose `travel` flag disagrees with its own `volume` still passes `verify` and still exits `0`. The
  finding is located and counted; it just does not gate. The reason is that `travel` is a *classification*
  and, for imported G-code, an *inferred* one — "`G0`, or no `E` word" (`at_feed` tells the two apart) — while Marlin, Klipper and
  RepRapFirmware all execute `G0` as an ordinary move that honours an `E` word, which is exactly how
  OrcaSlicer's stock start G-code writes purge/prime lines (Bambu X1C and Prusa MK4 profiles alike). As an
  error the rule failed `dry review-gcode` on every stock file tried while nothing unsafe was commanded. What is genuinely lost is
  narrower than it looks: no Dry producer can emit a depositing travel (`resolve` and `optimize` set
  `volume = 0` on every travel), so error severity only ever gated imported and hand-authored IR. The cost
  is that travel-derived accounting silently mis-attributes such a move — `simulate`'s travel time and
  distance, and `travel-without-retraction` — and that the rewrite gate (`docs/11` §3.4) can no longer
  reject a span on it. Severity is **not** scoped to provenance, though the IR header does record
  `imported-from-gcode`: `verify_stream` cannot see the header, so the same bytes would verify differently
  through `dry verify` than through `dry review-gcode`; `Report` echoes `contracts` but not `meta`, so the
  difference would be invisible in the report; and a producer-declared field must not pick the severity
  the verifier assigns it.
- **`simulate`'s `max_flow_rate` metric still scores an E-only retract/prime move as a deposition rate.**
  The `max-flow` *rule* no longer does — it requires a path to deposit along, which is what removed
  1,722 of 1,810 corpus findings and all 813 on the first real user file (`docs/11` §2, "A pure filament
  move is not a deposition"). The descriptive metric was deliberately left alone, so
  `dry review-gcode` on a healthy Ender-3 file reports `max_flow_rate: 96.21` mm³/s (a `G1 E1 F2400`
  prime) beside zero `max-flow` findings. Two reasons it is a separate slice: the metric is timed
  correctly — a prime really does take 1/40 s and dropping it would understate every program that primes
  — so the fix is to report the peak *deposition* rate under a new name rather than to narrow this one;
  and the metric's segment domain is what `formal/Dry/Semantics/SimulateMetrics.lean` and
  `proofs/fixtures/simulate-metrics-refinement-v0.json` model, so narrowing it is a formal-artifact
  change. Until then, treat `max_flow_rate` on imported G-code as "peak filament throughput", not
  "peak deposition rate".
- **Neither retraction rule can see a retraction that happens while the tool moves.** Both require a
  stationary filament move, because that is the only case in which the commanded feedrate *is* the
  filament's speed. Two real patterns therefore go unjudged. (a) A **wipe-while-retracting**
  (`G1 X90.672 Y98.376 E-.11401` under a modal `F3000`): OrcaSlicer's `retract_before_wipe = 70%` splits
  one 1 mm retraction into a stationary part and a wipe remainder, so `retraction-distance` measures 0.7 mm
  of a 1 mm retraction, and a slicer configured to retract entirely inside a wipe would never be
  distance-checked at all. (b) A **retract combined with a Z lift** (`G1 Z0.6 E-1 F3600`), where the true
  filament speed is not `F` but `F·|ΔE|/|ΔXYZ|` and can be several times higher — so the honest rule is
  one that computes the filament's own speed from the E-to-motion ratio, not a reinterpretation of these
  two. The pilot file contains 684 of pattern (a) and none of (b); both are recorded rather than
  guessed at.
- **An imported de-retraction is not speed-judged.** `retraction-speed` covers a pure *unretract* only
  when it deposits nothing, and `gcode::lift` recovers a volume from any positive `E` — which makes an
  imported `G1 E1 F6000` byte-identical in IR shape to a legitimate stationary L1 `deposit` (material laid
  in place). The rule is an **error**, so the ambiguity is resolved toward not gating a legal program.
  Closing it needs the importer to record which act the `E` word performed; pinned as
  `retraction_speed_cannot_see_an_imported_unretract` in `crates/core/tests/verify_rule_scope.rs`.
- **`junction-velocity` is high-volume on real slicer output at any defensible square-corner velocity,
  and that is a property of the print, not of the rule.** The rule now measures the right quantity — the
  direction change at the junction, turned into an allowed corner velocity by the junction-deviation
  relation, calibrated so a 90° corner is allowed exactly `scv` (`docs/11` §1). On the first real user
  file (108,533 segments, Ender-3 S1, `scv = 8`, the vendor's own `machine_max_jerk_x = 8`) that took the
  count from 41,112 to 33,539 warnings. It does **not** make it small, and raising `scv` will not either:
  measured on the same file, `scv = 4` → 42,119, `scv = 8` → 33,539, `scv = 10` → 29,719,
  `scv = 20` → 18,830. The reason is in the geometry: 33,236 of that file's 90,897 printing junctions turn
  by more than 20°, and at the commanded 40–60 mm/s every one of them is above its cornering limit. (The
  sweep predates the #277 junction-history fix — a stationary filament move no longer carries a junction
  across the stop — so files that prime between contiguous prints would count somewhat lower today; the
  corpus re-measurement in `docs/25` found no such pattern in OrcaSlicer output, where a travel always
  separates the prime from the previous print.) Every
  firmware planner slows down at each, which is why the print is healthy. So a per-junction finding is a
  **plan-fidelity advisory** (the same character as `rotary-feed`: the controller obeys, the plan was
  optimistic), it is a Warning and never gates, and its useful form is aggregate — "this program commands
  N corners above the machine's cornering limit, costing an estimated T seconds" — which is a reporting
  change, not a rule change. Do not read a large `junction-velocity` count as a defect in the g-code.
- **No rule asks whether a velocity change along a straight line is achievable.** `junction-velocity`
  used to fire on a collinear speed step (its old measure was a scalar Δv), which read as coverage but was
  a cornering limit reporting an acceleration question. It no longer does. `peak-acceleration` evaluates
  arcs only, so a collinear 10 → 100 mm/s step in a distance too short to accelerate through is currently
  unchecked. Closing it needs a trapezoidal-planning predicate over consecutive segments, which is a new
  rule rather than a widening of either existing one.
- **No rule flags a beam lit during a travel.** `travel-extrudes` states the material analogue (a travel
  that deposits), but nothing says the equivalent about `power`: a travel carrying `power: 600` verifies
  clean — not even as a warning, which is the remaining asymmetry now that the material rule is one. It is
  deliberately not in the always-on structural set, because that set may only hold properties
  every producer satisfies and `resolve` does not: the channel is sticky like `temperature`, so a design
  that says `power 600` and then repositions resolves to a lit rapid, and an always-on error rule would
  refuse IR Dry itself produced from a legal design. The frozen corpora cannot settle it either — one of
  50 fixtures carries the channel at all, and it has no travel segments. Closing this needs a decision
  about whether `resolve` should force travels dark, not just a rule. Until then the property is held by
  the optimiser's own tests (`crates/core/tests/channels.rs`), which is why it has had to be fixed twice.
- **Profiles are intentionally small.** The v1 profile schema (`docs/11`) carries the limits the verifier
  can enforce plus import defaults — not a full slicer/material database. `firmware.flavor` is recognized
  for `marlin` / `klipper` / `duet` / `rs274` / `linuxcnc`; others fall back to Marlin-style behavior.
- **Kinematic verification is deliberately approximate.** `machine.kinematics` feeds the `balanced`
  optimisation pass and the `peak-acceleration` / `junction-velocity` rules. These are deterministic,
  firmware-neutral envelope checks, not a reproduction of firmware motion planning. There is no
  pressure-advance, input-shaper or firmware-specific calibration model.
- **Imported G-code recovers only what the text encodes.** Bead width/height, layer height and flow are
  recovered from import defaults/profile, not measured; reviewing G-code without those defaults yields
  `bead`/flow findings driven by the missing geometry, not the print. A missing bead width or height is a `bead`
  error, not `not-checked` (F69 in [findings](findings.md)).
- **The importer does not semantically model every firmware command.** Unsupported `G`/`M`/`T` commands
  are preserved byte-for-byte and reported as `unmodeled-gcode` warnings; they are never silently
  reinterpreted as modal motion. That covers an unmodeled command's *parameters* as well as its code:
  they need not be `LETTER value` G-code words at all, so Bambu's `M1002 <name> : <value>` macros,
  Prusa's quoted `M862.3 P "MK4"` firmware checks, version strings and base64 payloads are preserved
  lines rather than a refused file. What still fails loudly, by design: a **modeled motion** line whose
  words are missing or unreadable (`G1 X`, `G1 Xnope`), a modeled command carrying an unreadable number
  (`M221 Snope`), and a word value that is not a finite number, on any command. Review the preserved
  lines manually. Auto-print fails closed on these warnings unless `--force` is explicit. See
  [`docs/25-slicer-corpus-baseline.md`](25-slicer-corpus-baseline.md) for what this looks like at
  real-world volume against genuine OrcaSlicer output (`unmodeled-gcode` and `travel-extrudes` counts
  across the committed `conformance/slicer-corpus/` files).
- **Several commands on one line are read both ways that printers do.** After `G90 M104 S20` RepRapFirmware heats to
  20 °C, and Marlin and Klipper do not, because they run only the first command. Import does not know the firmware.
  It reports the line as `unmodeled-gcode` and takes the temperature, tool or fan as not set from there on, until the
  file states it again. So `--min-temp` fails the moves after `G90 M104 S210` although they may be hot: put each command
  on its own line. Moves, modes, position, `E`, feedrate and flow cannot be unset yet. A line that begins with a move is
  read as Marlin and Klipper read it, so a second move that only RepRapFirmware makes (`G1 X500 G1 X30`) is not checked;
  the modes are those of a machine that runs every command. `G21 G90`, `T1 G90` and others that end the same on all
  give no report. A lone `G28 T1` still selects tool 1 (F73 in [findings](findings.md)). This holds for programs that
  use an extruder or a heater and no command of a mill. All others are read as a mill's (F78).
- **`Q`, `L` and `W` are ambiguous with the legacy KRL import dialect.** They are the `PTP`/`LIN`/`WAIT`
  markers of the g-code-shaped KRL Dry wrote before #181, and also real RS-274 word letters
  (`crates/core/src/gcode.rs`). A line that states its own `G`/`M`/`T` command is read as that command,
  so Bambu's `M1006 A0 B10 L100 C37 …` is the macro it is and not a `LIN` move with a rotary pose; but a
  bare `L100` line with nothing else on it is still read as a KRL `LIN`.

## Support boundary

Supported today: **FFF-centered** authoring (Python/TypeScript/Rust), `DRY0`/`DRY1`/JSON IR round-trips,
`simulate`/`verify`/`optimize`/`emit`, and post-slicer `review`/`trace`/`rewrite` for Marlin/Klipper/Duet
`g-code`, plus experimental RS-274 output and STEP-NC intent sidecars. Everything outside that — mesh slicing,
non-FFF targets, certified/unattended safety, production 5-axis — is out of scope for the current releases.

See also: `docs/08-production-transition.md` (the path to widening this boundary) and
`docs/09-customer-readiness.md` (which segments are ready now).
