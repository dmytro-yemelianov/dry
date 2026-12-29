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
| F6 | unknown | Whether `M221` flow applies to retractions; needs a real printer | [limitations](14-known-limitations.md) | not decided | open, #391 |
| F7 | unknown | `balanced` can write `F0` | `optimize/adaptive_speed.rs` | tried, not reproduced | open |
| F8 | test | Fewer programs are reordered in the generated-print test (126 of 1000, was 166 of 600) | `crates/core/tests/gcode_feed_and_homing.rs` | measured | open, #391 |
| F9 | test | No test covers the run-wide filament limit when merging | `optimize/merge.rs` | shown by mutation | open, #391 |
| F10 | gap | Lines such as `G21 G90 G17 (SETUP)` or a move with a comment are refused or stop rewriting | [limitations](14-known-limitations.md) | reproduced | open, #391 |
| F11 | defect | `max` and `--optimize --reorder-travel` lift CNC cuts by 0.4 mm; `balanced` and `--optimize` do not | `optimize/` | reproduced | refused for CNC programs in #403; repair deferred, #382 |
| F12 | defect | Tool holder collision checks only the ends of a move | `verify/collision.rs:133` | read in code | deferred |
| F13 | defect | Helical pocket entry cuts 3 mm into the wall | `generate/pocket.rs` | reproduced | disabled in #403 |
| F14 | defect | Lathe cuts are emitted as `G0` | `generate/lathe.rs` | reproduced | disabled in #403 |
| F15 | defect | 5-axis coordinates are wrong for B/C and A/C; A/C also tilts the wrong way | `emit/kinematics.rs` | reproduced | disabled in #403 |
| F16 | defect | ABB RAPID: wrong speed unit, lost splines, tool direction | `emit/rapid.rs` | speed reproduced | disabled in #367 |
| F17 | defect | Studio downloads the original lines as "optimized" | `OptimizerDiffs.tsx:40` | read in code | frozen, #402 |
| F18 | defect | Studio export mixes absolute mode with relative extrusion | `web/src/data/exporters.ts` | reported | frozen, #402 |
| F19 | defect | Four of six `/api/macros` succeed without any motion | `functions/api/macros.ts` | reproduced | frozen, #402 |
| F20 | defect | STEP slicing ignores part placement and accepts other files |  | reported | frozen, #402 |
| F21 | defect | MCP server: safety check passes unsafe code, pocket tool leaves the pocket | `sdk/mcp` | reported | frozen, #402 |
| F22 | defect | Fusion post drops Z on helical arcs; FreeCAD arc centres are wrong | `integrations/` | reported | frozen, #402 |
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
| F38 | defect | 5-axis A/B output has the wrong sign of `A` under the right-hand rule (ISO 841): a tilt towards +Y comes out towards -Y. The `five_axis` vectors fix it as it is | `emit/kinematics.rs` | reproduced | disabled in #403 |
| F39 | defect | The rotary envelope and travel rules of `verify` use the wrong B/C and A/C coordinates and the wrong sign of `A` for A/B: for the tool (0.6, 0, 0.8) at X10 Y0 Z5, B/C is judged at machine Z-2 instead of Z10, so an envelope of Z 0 to 50 fails and one of -5 to 0 passes; for A/B, (0, 0.6, 0.8) is judged at `A` +36.87 instead of -36.87, so a travel of -90 to 0 fails and one of 0 to 90 passes | `verify.rs`, `emit/kinematics.rs` | reproduced | frozen; the rules still run, [limitations](14-known-limitations.md) |
| F40 | not a defect | `optimize --reorder-travel` on a generated pocket seemed to leave the last 0.3 mm of a ring uncut. Coasting only splits the move: `G1 Y3.3` is followed by `G1 Y3` | `optimize/coasting.rs` | every cut point is reached, tested in #403 | closed |
