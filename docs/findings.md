# Findings

One log of every known defect, gap and open question. How it is used: [workflow.md](workflow.md).

- **Evidence:** `reproduced` means a wrong output was seen. `reported` means a review found it and nobody has
  reproduced it yet; reproduce it before fixing it.
- **State:** `open`, `deferred` or `frozen` (not worked on until the owner reopens the area), `disabled`,
  `fixed` with its pull request.
- Security problems are not listed here. They go to private security advisories.

Paths without a folder are in `crates/core/src`.

| ID | Kind | What | Where | Evidence | State |
|---|---|---|---|---|---|
| F1 | defect | `G0` with extrusion below the minimum temperature gives only a warning | `verify.rs:1320` | reproduced | fixed, #399 |
| F2 | defect | Flow limit not checked when the start position or feedrate is unknown, and the report does not say so | `verify.rs:1285` | reproduced | fixed, #399; not after homing, see F32 |
| F3 | defect | `--monotonic-z` compares only the ends of a move, so a spline can dip | `verify.rs:1308` | reproduced | fixed, #401 |
| F4 | defect | `M104 S200 T1` changes the active tool; it also hides cold extrusion after `M104 T1 S20` / `T1` | `gcode.rs:699` | reproduced | fixed, #400 |
| F5 | gap | No independent program checked rewritten printer G-code | `tools/klipper_motion_diff.py` | Klipper | fixed for `--mode safe`, #398 |
| F6 | unknown | Whether `M221` flow applies to retractions; needs a real printer | [limitations](14-known-limitations.md) | not decided; the source of Klipper (57330fa), Marlin 2.1.2.5 and RepRapFirmware 3.5.4 scales every `E` move, retractions too, while import scales only positive ones | open, #391 |
| F7 | unknown | `balanced` can write `F0` | `optimize/adaptive_speed.rs` | tried, not reproduced | open |
| F8 | test | Fewer programs are reordered in the generated-print test (126 of 1000, was 166 of 600) | `crates/core/tests/gcode_feed_and_homing.rs` | measured | open, #391 |
| F9 | test | No test covers the run-wide filament limit when merging | `optimize/merge.rs` | shown by mutation | open, #391 |
| F10 | gap | Lines such as `G21 G90 G17 (SETUP)` or a move with a comment are refused or stop rewriting | [limitations](14-known-limitations.md) | reproduced | open, #391 |
| F11 | defect | `max` and `--optimize --reorder-travel` lift CNC cuts by 0.4 mm; `balanced` and `--optimize` do not | `optimize/` | reproduced | disabled for CNC programs in #405; repair deferred, #382 |
| F12 | defect | Tool holder collision checks only the ends of a move | `verify/collision.rs:133` | read in code | deferred |
| F13 | defect | Helical pocket entry cuts 3 mm into the wall | `generate/pocket.rs` | reproduced | disabled in #405 |
| F14 | defect | Lathe cuts are emitted as `G0` | `generate/lathe.rs` | reproduced | disabled in #405 |
| F15 | defect | 5-axis coordinates are wrong for B/C and A/C; A/C also tilts the wrong way | `emit/kinematics.rs` | reproduced | disabled in #405 |
| F16 | defect | ABB RAPID: wrong speed unit, lost splines, tool direction | `emit/rapid.rs` | speed reproduced | disabled in #367 |
| F17 | defect | Studio downloads the original lines as "optimized" | `OptimizerDiffs.tsx` | reproduced: in the built Studio the download for the default vase had the same 121 lines as the plain export under an "Optimized" header | disabled in #406 |
| F18 | defect | Studio export mixes absolute mode with relative extrusion | `web/src/data/exporters.ts` | reproduced: the default "G-code + macros" export wrote `M82`, then `G1 F1000 X30 E0.748353`, `G1 Y30 E0.748353` | disabled in #406 |
| F19 | defect | Four of six `/api/macros` succeed without any motion; the MCP macro tool did the same, for `nozzle_prime_blob` too | `functions/api/macros.ts`, `sdk/mcp` | reproduced: 200, `success: true`, a comment only, also for an unknown id | disabled in #406 |
| F20 | defect | STEP slicing ignores part placement and accepts other files | `generate/brep.rs` | reproduced: a cylinder of radius 5 placed at X150 Y120 was sliced around X0 Y0; a text file "shopping list: eggs" was sliced as a circle of radius 20 at X50 Y50 | disabled in #406 outside the Rust API |
| F21 | defect | MCP server: safety check passes unsafe code, pocket tool leaves the pocket | `sdk/mcp` | reproduced: `G1X300 Y10`, `G01 X300`, `N1 G1 X300`, `G91` with two `X200`, `M104S999` and empty input were "100% Machine Safe"; a 20 mm pocket with a 6 mm tool went to X0.25, cutting 2.75 mm outside | disabled in #406 |
| F22 | defect | Fusion post drops Z on helical arcs; FreeCAD arc centres are wrong | `integrations/` | reproduced with stubbed Fusion calls: a helix to Z-3 came out as `G3 X-10 Y0 I-10 J0`, a ZX arc as `G2 ... I J`; FreeCAD wrote `I20 J20` for a centre 10 mm from the start, which `dry import-gcode` rejects | disabled in #406 |
| F23 | defect | Licence renewals and failed emails | `tools/license-issuer` | reported | frozen, #387 |
| F24 | defect | Feed moves became rapids; moves after homing were lost | `gcode/`, `emit/` | LinuxCNC | fixed, #392 |
| F25 | defect | Coasting, reordering and merging lost retractions or changed the bead | `optimize/` | reproduced | fixed, #392 |
| F26 | defect | Safety hooks passed files they could not check | `integrations/` | reproduced | fixed, #367 |
| F27 | defect | Arc fitting turned corners into arcs | `optimize/arc.rs` | reproduced | disabled in #367 |
| F28 | defect | `speed` and `first-layer-speed` are skipped without notice when the start position is unknown | `verify.rs` | reproduced | open |
| F29 | defect | `bead`, `bead-volume`, `first-layer-height`, `monotonic-z` and the distance in `travel-without-retraction` are skipped the same way | `verify.rs` | read in code | open |
| F30 | defect | Flow is overstated when only some start axes are unknown, so `max-flow` can fail a harmless move | `gcode/lift.rs`, `verify.rs` | reproduced | open |
| F31 | defect | A wipe from an unknown start is judged as a stationary retraction and can fail its limits | `verify.rs` | reproduced | open |
| F32 | defect | The importer keeps the old position across `G28`, so `M83`, `M104 S200`, `G1 X200 Y0 Z0.2 F6000`, `G28`, `G1 X200 E50` passes `verify --max-flow 10` as a prime | `gcode/lift.rs`, `Other` branch | reproduced | open |
| F33 | defect | An authored unretract has volume 0, so `--min-temp` does not see that it is cold, while its emitted G-code fails | `verify.rs`, cold-extrusion | reproduced | open |
| F34 | defect | `emit` writes no nozzle temperature, fan or tool change, and does not say so | `emit/gcode.rs` | reproduced | open |
| F35 | defect | One of two commands on one line can be lost without notice, a heater or tool change included: after `M104 S200`, both `G90 M104 S20` and `M104 S20 M106 S255` leave 200 °C, so cold extrusion passes `--min-temp`; `G90 T1` and `M6 T1 M104 S20` lose the tool | `gcode.rs`, `classify_record` | reproduced | open |
| F36 | gap | The new use of the 1e-6 mm tolerance, in `monotonic-z` for splines, has no entry of its own in `proofs/verify-numeric-boundaries-v0.toml`, whose header still counts four predicates | `verify.rs` | read in code | open |
| F37 | defect | In hand-edited IR, a spline whose last control point differs from its end (0.5 against 0.4) emits `Z0.5` and then `Z0.4` on the next line, and `verify` reports nothing; `resolve` cannot produce this | `verify.rs`, `emit/spline.rs` | reproduced | open |
| F38 | defect | 5-axis A/B output has the wrong sign of `A` under the right-hand rule (ISO 841): a tilt towards +Y comes out towards -Y. The `five_axis` vectors fix it as it is | `emit/kinematics.rs` | reproduced | disabled in #405 |
| F39 | defect | The rotary envelope and travel rules of `verify` use the wrong B/C and A/C coordinates and the wrong sign of `A` for A/B: for the tool (0.6, 0, 0.8) at X10 Y0 Z5, B/C is judged at machine Z-2 instead of Z10, so an envelope of Z 0 to 50 fails and one of -5 to 0 passes; for A/B, (0, 0.6, 0.8) is judged at `A` +36.87 instead of -36.87, so a travel of -90 to 0 fails and one of 0 to 90 passes | `verify.rs`, `emit/kinematics.rs` | reproduced | frozen; the rules still run, [limitations](14-known-limitations.md) |
| F40 | test | `a_clothoid_is_bit_identical_on_wasm` failed once: the two tests of the file build the same wasm output at the same time | `crates/core/tests/wasm_native_math.rs` | seen once | open |
| F41 | defect | The Studio Macros panel wrote relative moves in absolute mode: the coasting wipe `G1 X+2` drives to X2, the laser lead-in `G3 X+3 Y+3` ends at X3 Y3 and failed to import on a test square. Every Klipper form, the default target, fails to load with only a console error (still so) | `web/src/data/macros.ts` | reproduced | disabled in #406; the Klipper form is not changed |
| F42 | defect | The Studio optimizer panel shows figures it did not compute (print time times 0.88) and lists passes as "Verified", an S-curve shaper among them | `OptimizerDiffs.tsx` | read in code | frozen |
| F43 | defect | Studio "G-code" export and `dry emit` write relative E values without `M83` | `emit/gcode.rs`, `web/src/data/exporters.ts` | reproduced | open |
| F44 | defect | MCP `dry_generate_toolpath` ignores `pattern` (`tpms_gyroid` gives a cylinder); `dry_generate_macro` ignores `params` | `sdk/mcp` | reproduced | frozen |
| F45 | unknown | MCP `dry_generate_lathe` still writes lathe G-code, while Dry refuses its own lathe output; not checked against a controller | `sdk/mcp` | output seen, not judged | frozen |
| F46 | defect | The Fusion post ends with `G0 Z25.0` whatever the height of the part, and its 5-axis setting does nothing | `integrations/fusion360` | read in code | frozen |
| F47 | defect | The FreeCAD module turns every move into `G1 F1200`, travels and the requested feed included | `integrations/freecad` | reproduced | frozen |
| F48 | defect | The purge line writes `E15`, `E16`, `E28`, `E-0.8` with no reset between: 28.8 mm of retraction in absolute mode, 16 mm over a 0.6 mm move in relative mode. In the Studio, which resets E, its absolute values could be exported among relative ones | `functions/api/macros.ts`, `sdk/mcp`, `web/src/data/macros.ts` | reproduced (output, both copies) | disabled in #406; the Studio export is refused |
| F49 | defect | The FreeCAD module dropped `spline`, `clothoid`, `bezier` and `polyline` ops without notice; `retract`, `unretract`, `deposit` and manual g-code are still dropped | `integrations/freecad` | reproduced | disabled in #406; the other ops are still dropped |
| F50 | defect | A Studio Panel macro changes what a program extrudes: with the prime blob at the start, a design's relative moves were read as absolute on Marlin (the timelapse macro too), and a loaded `M82` file's first move pulled 2 mm back instead of pushing 1 | `web/src/data/macros.ts`, `web/src/data/exporters.ts` | reproduced | disabled in #406: such exports are refused; the macros are unchanged |
| F51 | defect | The Studio purge line and prime blob at the end of a program drive the head to Z5 and Z0.4 over the finished part | `web/src/data/macros.ts` | reproduced (output) | disabled in #406 |
| F52 | defect | Studio does not recognise its macro markers in a file whose line endings became CRLF, so an exported design with the prime blob at the start, loaded again for Marlin, gets round the export check (-2.2516 and 0.2495 mm of filament instead of 0.7484 and 0.9978) | `web/src/data/exporters.ts` | reproduced | frozen |
| F53 | defect | `card.py wait` ends with exit 2 when `gh` cannot reach the network once, instead of trying again until its time is up | `tools/card.py` | reproduced with a `gh` that fails to connect | open |
| F54 | defect | After verbatim G-code `emit` still leaves out what did not change before it: a move to X10, `manual_gcode` with `G28` and `G1 F300`, then a move to X10 Y20 at F6000 comes out as `G0 Y20`, without X, Z and the feedrate | `emit/gcode.rs`, `ManualGcode` branch | reproduced | open |
| F55 | defect | `emit` writes `F0` for a move whose feedrate the source file never stated; Klipper stops at it with "Invalid speed" (its source) | `emit/gcode.rs` | reproduced (output); not run on Klipper | open |
| F56 | defect | A relative move from an unknown position is imported as if from 0: `G91`, `G1 X-5` gives X-5 and a false `bounds` error; `G28`, `G91`, `G1 X150`, `G90`, `G1 X150 E50` at F6000 passes `--max-flow 10` as a prime, also on a printer whose home is not X0 | `gcode/lift.rs`, `apply_axis` | reproduced | open |
| F57 | defect | F32 also holds for a tool change and for commands Dry does not know: with `T1`, `G29` or `M600` in place of `G28` the same file passes, and `T1` is not even reported. The `E` coordinate, feedrate and flow are kept too, while `rewrite` forgets them all | `gcode/lift.rs` | reproduced | open |
| F58 | defect | Import reads commands one way for every firmware and says nothing: `G90` after `M83` (absolute `E` on Marlin), `M109 R210` (target 0 on Klipper), `G4 S2` (no wait on Klipper), `G92` alone (zeroes all axes on Klipper), `M106 S1` (1 of 255 on Marlin and Klipper, read as full), `M106 P2 S255` (another fan on Marlin, read as the part fan). For the first, `rewrite` states `M83` again after `G90`: `E5`, `E10`, `E15` then push 30 mm on Marlin instead of 15 | `gcode.rs`, `gcode/lift.rs`, `gcode/rewrite.rs` | import reproduced; firmware read in its source | open |
| F59 | defect | After `G92 X0` import goes on in the new coordinates and `bounds` takes them for the machine's: `G1 X190`, `G92 X0`, `G91`, `G1 X100` ends at machine X290 with no `bounds` error in a 200 mm volume, but with a `continuity` error over a gap of 190 mm that does not exist | `gcode/lift.rs`, `apply_g92` | reproduced | open |
| F60 | gap | `bounds` checks only the axes that are known and does not name the ones it left out (`G28`, `G1 X10`: Y and Z) | `verify.rs` | reproduced | open |
| F61 | gap | `emit --profile` does not write the profile's `start_gcode` and `end_gcode`, and does not say so | `emit/gcode.rs`, `profile/mod.rs` | reproduced | open |
| F62 | gap | The list of what import left out does not reach every caller: SDK import returns only the toolpath, and `dry verify` on imported IR says "no findings" for a file with `G28` in it | `gcode/lift.rs`, `ir.rs` | reproduced for the CLI; SDK in [limitations](14-known-limitations.md) | open |
| F63 | gap | After a tool change or a command it does not know, `rewrite` takes units, distance mode, `E` mode and plane to be as before: after `T1` it writes `G21`, `G90`, `M83` itself, so if the macro behind `T1` left `G91`, the moves that follow differ from the source | `gcode/rewrite.rs`, `effect_of` | rewrite reproduced; no such macro was run; in [limitations](14-known-limitations.md) | open |
