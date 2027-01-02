# The system

What Dry consists of, which machine state it keeps, and the rules it has to hold, for 3-axis printing. Where
another document says something else about the current system, this one counts. The plan for one shared state is
[ADR 0004](adr/0004-program-ir.md); open defects are in [findings.md](findings.md).

`tools/check_system.py` checks the tables in CI: every row can be read, every named test exists and runs, every
named finding is open, no row is missing. It cannot tell whether a test really covers its rule; the reviewer has to. A cell with `-` means none.

Rows: 25 SYS, 17 ST, 49 REQ.

## Parts

Paths without a folder are in `crates/core/src`.

| ID | Part | Input | Output | Source | Status |
|---|---|---|---|---|---|
| SYS-01 | G-code reader | text | one record a line, with the units and modes in force before and after it | `gcode.rs` | supported |
| SYS-02 | Import | records, import parameters (no firmware among them) | Dry IR, source line of each segment, list of commands left out | `gcode/lift.rs` | supported |
| SYS-03 | Resolver of authored designs | design operations | Dry IR | `resolve.rs` | supported |
| SYS-04 | Dry IR v0 and its codecs | JSON, `DRY0`, `DRY1`, `DRY2` | the same | `ir.rs`, `codec` | supported |
| SYS-05 | Simulation | IR | time, filament, flow | `engine.rs` | supported |
| SYS-06 | Verify | IR, contracts | findings, and which rules were in force | `verify.rs` | supported |
| SYS-07 | Optimise, with a gate that verifies again | IR, contracts | IR (arc fitting is disabled) | `optimize` | supported |
| SYS-08 | Emit | IR, emit parameters | G-code for Marlin, Klipper or RepRapFirmware (Duet) | `emit/gcode.rs` | supported |
| SYS-09 | Rewrite | the source lines, their IR, the optimised IR | G-code: motion replaced, every other line copied | `gcode/rewrite.rs` | supported |
| SYS-10 | Profiles | profile JSON, Klipper `printer.cfg` | contracts, import and emit parameters | `profile` | supported |
| SYS-11 | Review report and analysis | findings, IR, source lines | report by source line, trace, comparison | `report.rs`, `trace.rs`, `compare.rs`, `forensics.rs` | supported |
| SYS-12 | CLI, with upload to Moonraker | files, flags | files, exit codes | `crates/cli/src/main.rs`, `crates/moonraker` | supported |
| SYS-13 | SDKs | calls from Python, TypeScript, wasm | the same engine | `py`, `sdk/ts`, `crates/wasm` | supported |
| SYS-14 | Comparison with Klipper | corpus files before and after `--mode safe` | pass or the first difference | `tools/klipper_motion_diff.py`, `tools/klipper` | supported |
| SYS-15 | CNC: RS-274, GRBL, pockets | - | - | `generate/pocket.rs`, `tools/linuxcnc_motion_diff.py` | deferred |
| SYS-16 | Robots: KRL, RAPID, APT, IRBCAM | - | - | `emit/krl.rs`, `emit/rapid.rs`, `apt.rs`, `emit/irbcam.rs` | frozen |
| SYS-17 | 5-axis | - | - | `emit/kinematics.rs` | frozen |
| SYS-18 | Lathe | - | - | `generate/lathe.rs` | frozen |
| SYS-19 | TPMS infill | - | - | `generate/tpms.rs` | frozen |
| SYS-20 | Studio | - | - | `web` | frozen |
| SYS-21 | Hosted service | - | - | `services/cloud`, `containers/verify-runner` | frozen |
| SYS-22 | Licence issuer | - | - | `tools/license-issuer` | frozen |
| SYS-23 | Machine state ([ADR 0004](adr/0004-program-ir.md), step 4): built and compared with the machine model, used by SYS-24 only | a line of G-code; the firmware, or none named | its events; the fields ST-01 to ST-07 and ST-09 to ST-16, each known or unknown with a reason; the moves | `machine/mod.rs` | supported |
| SYS-24 | Complete file: `dry compile` | IR, profile | G-code for Klipper, Marlin or RepRapFirmware with the nozzle temperature and the fan of the design, its moves, length, filament and extents as SYS-23 reads them, the findings of verify and the time of simulate | `complete.rs`, `crates/cli/src/main.rs` | supported |
| SYS-25 | Comparison of a complete file with Klipper: path, filament, speed, nozzle target and fan of the design's moves, and no move of any other line; not homing, whether Klipper waits for a temperature, or what else the start and the end do | the designs of `conformance/stage1/cases.json`, compiled by SYS-24 | pass or the first difference from the IR | `tools/klipper_emit_diff.py`, `tools/klipper`, `conformance/stage1` | supported |

## State

What sets a field, what makes it unknown and its value at power-on stand in the effects table,
[`conformance/machine-model/effects.toml`](../conformance/machine-model/README.md), for Klipper 57330fa, Marlin 2.1.2.5 and
RepRapFirmware 3.5.4, each with its place in the source. It is compared with the real Klipper after every line. The
table below says which entries of it belong to a field, and what Dry does.

- The state at the start of a *job* is what the last one left: a reset was found only for `E` and the plane on
  RepRapFirmware.
- **Tracked today** names the parts with their start value. A part that is not named does not have the field.

| ID | Field | Values | Fields in the effects table | Rules in the effects table | Tracked today |
|---|---|---|---|---|---|
| ST-01 | Position X, Y, Z | mm | `x`, `y`, `z` | - | import, rewrite, verify and emit: unknown on each axis |
| ST-02 | Offset between the file's coordinates and the machine's | mm | `ox`, `oy`, `oz`; `hx`, `hy`, `hz` for the part that homing keeps | - | nobody. After `G92 X0` rewrite knows X in the file's coordinates, and leaves the other axes as they were; `G92` alone makes all unknown |
| ST-03 | Units | mm or inches | `units` | - | reader: mm; rewrite: mm, assumed until stated; emit: always mm |
| ST-04 | Distance mode of X, Y, Z | absolute, relative | `distance` | - | reader: absolute; rewrite: absolute, assumed until stated; emit: always absolute |
| ST-05 | Mode of `E`: the `E` flag, and whether the distance mode governs `E` too | absolute, relative | `e_mode` | `e_relative` | reader: absolute, or as the import parameters say; rewrite: the same, and whether `G90` came later; emit: relative unless told otherwise |
| ST-06 | `E` coordinate | mm | `e` | `relative_e_counts` | import: 0, never unknown, kept both ways a relative `E` may count; rewrite: 0, the same, and can be unknown; emit: 0 |
| ST-07 | Feedrate | mm/min | `feedrate` | - | import: unknown, written to the IR as 0; rewrite: unknown; emit: unknown; authored designs: print 1000, travel 8000 |
| ST-08 | Motion command in force | none, `G0` to `G3` | - | `motion` | reader: none; rewrite: none |
| ST-09 | Plane of arcs | XY, XZ, YZ | `plane` | - | rewrite: XY; import takes no arc outside XY |
| ST-10 | Target temperature of each nozzle | °C | `nozzle` | - | import: unknown, per tool; authored designs: unknown. Whether anything waited for it is not kept |
| ST-11 | Target temperature of the bed | °C | `bed` | - | nobody; import reports the command |
| ST-12 | Part fan | 0 to 1 | `fan` | - | import: unknown; authored designs: unknown |
| ST-13 | Flow factor | share | `flow` | `flow_per_tool`, `factors` | import: 100 %, never unknown; rewrite: 100 %, can be unknown; authored designs: 100 % |
| ST-14 | Speed factor | share | `speed` | `factors` | nobody; import reports the command |
| ST-15 | Active tool | number, none | `tool` | `no_tool` | import: 0 for heaters, unknown in the IR; authored designs: unknown |
| ST-16 | Filament is retracted | mm still withdrawn | `retracted` | - | verify: retracted |
| ST-17 | First layer height, last printed direction and speed, filament cross-section per tool | several | - (verify derives it from printed moves) | - | verify: none |

Acceleration, jerk and pressure advance (`M204`, `M205`, `M900`) are tracked by nobody; import reports them.

### Easily missed

Until 2026-12-29 this page had the first four otherwise or not at all; the effects table is right.

- A macro file of RepRapFirmware runs on its own copy of units, modes, plane and feedrate, so it cannot change those of
  the print. `config.g` is the exception: its modes, units and feedrate are in force when a job starts. Position, `E`, heaters, fan, factors and tool it can. On Klipper a macro can change all but the units.
- Homing does not end every offset: Klipper keeps `SET_GCODE_OFFSET` and Marlin `M206`; only that of `G92` goes.
- A relative `E` does not move the `E` coordinate on RepRapFirmware: `M83`, `G1 X10 E5`, `M82`, `G1 X20 E6` pushes 6 mm in the
  last move there, and 1 mm on Klipper and Marlin. Import reports the line and keeps both amounts. The CLI
  takes that of the firmware that the profile names, and of Klipper for `upload`. Without a name a review checks both, and an
  error of only one firmware is `not-checked` unless the other has an error too. The toolpath then has the amount of Klipper
  and Marlin. Rewrite copies the line, and the relative moves before it. Nothing is reported if `G92 E` comes between, or if the relative moves add up
  to 0.00001 mm or less.
- Rewrite writes moves in `M83` also in a file with absolute `E`. It states the coordinate of the source (`G92 E`) before
  a copied line counts from it, because RepRapFirmware is still at the one before those moves. A copied line counts from it
  if any firmware may read an `E` on it as absolute: `G1 E5 M83` on all, `M106 S5 G1 E5` on RepRapFirmware.
- Rewrite relies on `E` after a command only if every firmware has the command and it leaves `E` alone there. The `M` commands
  that slicers write between moves are the exception (F84).
- No printer firmware here repeats the last motion command for a line that has only words.
- After an unknown command, which on Klipper includes `M201`, `M203`, `M205`, `M900` and `T1`, a macro may have changed
  everything but the units.

### Where the parts disagree

- **After `G28`, a tool change or an unknown command** rewrite forgets the position, import keeps it (F32, F57). A plain tool
  change keeps it on Klipper and Marlin, but the file does not show whether a macro, parking or an offset is behind it.
  After a tool change or an unknown command rewrite also forgets `E`, feedrate and flow, and import keeps them.
- **Units and modes after an unknown command** stay as they were in every part (F63). Rewrite forgets them only
  after jumps, labels, and commands with text that may hide a mode.
- **After verbatim G-code in a design** verify forgets the position; emit keeps position, feedrate and `E` (F54).
- **A relative move from an unknown position** starts at 0 for import (F56). Rewrite copies the line.
- **Unknown feedrate** is a state of its own in rewrite. In the IR it is 0, which emit writes as `F0` (F55).
- **`G92` without words** does nothing in import and makes position and `E` unknown in rewrite. Klipper zeroes all
  axes, Marlin does nothing.
- **Mode of `E`:** import assumes absolute, emit writes relative and does not state it (F43). On Marlin `G90` and
  `G91` set it, on Klipper `G91` makes `E` relative until `G90`, on RepRapFirmware neither touches it. Import always
  reads it as RepRapFirmware does (F58). The profile does not change what an unstated mode
  means; the CLI names the first line whose filament rests on it. Rewrite copies moves with `E` until the
  file states the mode.
- **Several commands on one line:** RepRapFirmware runs each, up to the next `G` or `M`, and takes the first of a letter
  given twice. Marlin and Klipper run the first command, read the words of the rest as its parameters, and take the
  last of a letter. A `T` selects a tool only at the start of a line on all three, and anywhere on a mill. In a program
  that is a printer's beyond doubt, import reads the line both ways. Temperature, tool and fan stay set only where all
  agree, and not if a word of their command cannot be read. The rest has no unset state: a line that begins with a move
  is that move as Marlin and Klipper make it, and sets position, `E` and feedrate; otherwise these are RepRapFirmware's.
  Modes are always RepRapFirmware's, and the larger flow counts. The line is reported unless both ways give the same.
  A rewrite copies it and takes what differs as unknown. All other programs are read as RS-274, with one command
  besides the modes and the move (F78).
- **Nozzle temperature, fan and tool** are read by import, judged by verify (the temperature only) and never written
  by emit (F34). `dry compile` writes the temperature and the fan (REQ-48); nothing writes the tool.

## Requirements

`tools/engine_model_diff.py` holds import to REQ-01, REQ-05 to REQ-12 and the import side of REQ-41, and rewrite to REQ-12
and REQ-25 to REQ-29, on Klipper, Marlin and RepRapFirmware, with and without a profile, for the programs of the
[machine model](../conformance/machine-model/README.md): every difference must belong to an open finding, with an exact number.
For REQ-01 a line must be reported unless it has nothing but commands and words that a list says import applies. For REQ-29
every line that is not plain motion must be there once, unchanged and in its place, and no line that rewrite does not write itself. What it leaves out
stands in `tools/import_model_diff.py`.

It holds verify to REQ-14 to REQ-19, REQ-21, REQ-22 and REQ-45 for the same programs, with one profile that has a limit for each
rule. For each line and rule the machine model says whether the limit is broken, and a limit that is broken and passes is
counted apart. A move that the review names, or a check it leaves open, is not an error. `tools/verify_model_diff.py` lists
every rule and says of those that G-code cannot break why they are not compared. Emit is not compared yet.

REQ-46 and REQ-47 rest on these rows of the [machine model](../conformance/machine-model/README.md), on all three firmwares:
`G90`, `G21`, `M82` and `M83`, `G0` and `G1`, `G2` and `G3`. REQ-48 rests on `M104`, `M109` and `M106`, and on
RepRapFirmware also on `T`, `G10` and `M568`. What the start and end of a profile do rests on the rows of
their commands, and a command without one leaves values unknown.

A rule is met when it names a test and no open finding. Test paths start in `crates/`. Verify is held to the state it is
given: a wrong state from import counts under the rule for import.

| ID | Requirement | Part | State | Tests | Open findings |
|---|---|---|---|---|---|
| REQ-01 | Every command on a line is applied to the state or reported. | import | - | `core/tests/gcode_import_tools.rs::what_a_command_with_a_tool_number_does_is_reported_if_import_leaves_it_out`, `core/tests/gcode_import_slicer_dialects.rs::a_bambu_x1c_header_imports_with_its_macros_reported_not_executed`, `core/tests/gcode_import_slicer_dialects.rs::a_prusa_mk4_header_imports_with_its_quoted_firmware_checks_reported`, `core/tests/gcode_commands_on_a_line.rs::every_pair_of_commands_is_applied_or_reported`, `core/tests/gcode_commands_on_a_line.rs::a_tool_number_behind_another_command`, `core/tests/gcode_commands_on_a_line.rs::every_move_of_a_line_is_lifted`, `core/tests/gcode_commands_on_a_line.rs::readings_that_agree_are_applied_without_a_report`, `core/tests/gcode_commands_on_a_line.rs::a_program_of_a_mill_is_read_as_before`, `core/tests/gcode_commands_on_a_line.rs::the_output_of_every_cnc_emitter_is_read_as_before`, `core/tests/gcode_commands_on_a_line.rs::a_move_that_begins_a_line_has_all_its_words`, `cli/tests/cli.rs::a_command_behind_another_one_is_named_and_cannot_hide_cold_extrusion` | F75, F77, F78, F81, F82, F94 |
| REQ-02 | What import left out reaches every caller: CLI, SDK, and `verify` on the imported IR. | import, CLI, SDK | - | `cli/tests/cli.rs::import_gcode_names_what_the_ir_does_not_carry`, `cli/tests/cli.rs::review_gcode_reports_unmodeled_commands_in_json` | F62 |
| REQ-03 | A move, arc or dwell that Dry models (`G0`-`G4`), or a macro called by name, that cannot be read refuses the file; nothing is guessed. Other commands that cannot be read are kept and reported (REQ-01). | import | ST-01 | `core/tests/gcode_feed_and_homing.rs::a_named_macro_is_refused_rather_than_rewritten_around`, `core/src/gcode.rs::motion_words_are_still_refused_when_they_are_not_numbers`, `core/tests/ingress_validation.rs::gcode_import_rejects_non_finite_word_values`, `core/tests/gcode_commands_on_a_line.rs::a_line_with_several_commands_does_not_refuse_the_file` | F74 |
| REQ-04 | A comment on a line that firmware can read does not make import refuse the file. | import | - | - | F10 |
| REQ-05 | After a command that may change a value (homing, unknown command, a tool change that may run a macro, park or apply an offset), the value is unknown until the file states it again. | import | ST-01, ST-06, ST-07, ST-13 | - | F32, F57, F90, F91 |
| REQ-06 | A relative move from an unknown position ends at an unknown position. | import | ST-01, ST-04 | - | F56 |
| REQ-07 | The file's coordinates and the machine's are kept apart after `G92 X Y Z`, in verify and in emitted G-code. | import, verify, emit | ST-01, ST-02 | - | F59 |
| REQ-08 | A command that firmwares read differently is read as the profile's firmware reads it, or reported. | import | ST-05, ST-10, ST-12 | `cli/tests/cli.rs::an_unstated_mode_of_e_is_absolute_and_said_once_in_every_command` | F58, F81, F82, F83, F87, F90, F92, F94 |
| REQ-09 | Lengths, feedrates and `E` are converted to mm by the units in force, and coordinates are read in the distance mode in force. | import | ST-03, ST-04 | `core/src/gcode.rs::tracks_units_and_distance_modes`, `core/src/gcode/lift.rs::converts_inches_to_mm`, `core/tests/gcode_feed_and_homing.rs::preserved_lines_run_in_the_units_and_modes_they_were_written_in`, `cli/tests/cli.rs::rewrite_gcode_normalizes_relative_xyz_before_rewritten_motion` | F89 |
| REQ-10 | The same print gives the same filament with relative `E`, absolute `E` and `G92 E` resets, also while `G91` holds. | import | ST-05, ST-06 | `core/src/gcode/lift.rs::imports_linear_moves_with_relative_extrusion`, `core/src/gcode/lift.rs::imports_absolute_extrusion_and_g92`, `core/src/gcode/lift.rs::source_preserving_absolute_e_realigns_after_g92`, `core/src/gcode/lift.rs::an_absolute_e_after_a_relative_one_is_reported`, `core/src/gcode/lift.rs::a_mode_beside_an_extruding_move_is_reported`, `core/src/profile/mod.rs::no_firmware_makes_an_unstated_mode_of_e_relative`, `core/src/gcode/lift.rs::a_file_whose_filament_rests_on_an_unstated_mode_of_e_says_where`, `cli/tests/cli.rs::an_unstated_mode_of_e_is_absolute_and_said_once_in_every_command` | F58, F90 |
| REQ-11 | A heater command sets only the tool it names, and a move has the temperature of the tool that prints it, or none. | import | ST-10, ST-15 | `core/tests/gcode_import_tools.rs::a_heater_command_does_not_select_the_tool_it_names`, `core/tests/gcode_import_tools.rs::heating_one_tool_leaves_the_temperature_of_the_printing_one`, `core/tests/gcode_import_tools.rs::a_tool_set_cold_before_its_change_extrudes_cold`, `core/tests/gcode_import_tools.rs::a_tool_that_a_file_with_named_heaters_never_heats_has_no_temperature`, `core/tests/gcode_commands_on_a_line.rs::a_command_that_not_every_firmware_runs_cannot_hide_cold_extrusion`, `core/tests/gcode_commands_on_a_line.rs::a_temperature_set_while_the_tool_is_unknown` | F73, F91 |
| REQ-12 | The flow factor scales the same `E` moves as in the firmware. | import, rewrite | ST-13 | `cli/tests/cli.rs::rewrite_gcode_resets_preserved_flow_multiplier` | F6 |
| REQ-13 | A feed move without `E` stays a feed move and never becomes `G0`. | import, emit | - | `core/tests/gcode_feed_and_homing.rs::a_printer_travel_written_as_g1_is_still_a_travel_and_still_g1` | - |
| REQ-14 | A check that cannot be made because a value is unknown is reported, never passed silently. An axis never stated counts from the first deposit. | verify | ST-01, ST-07 | `core/tests/verify_rule_scope.rs::an_unknown_start_is_reported_as_flow_not_checked`, `core/tests/verify_rule_scope.rs::flow_not_checked_names_the_unknown_axis`, `core/tests/verify_rule_scope.rs::a_missing_feedrate_is_reported_as_flow_not_checked`, `core/tests/verify_unknowns.rs::bounds_judges_the_known_axis_and_names_the_others`, `core/tests/verify_unknowns.rs::speed_out_of_range_from_an_unknown_start_is_not_checked`, `core/tests/verify_unknowns.rs::bead_volume_needs_the_length_and_the_bead`, `core/tests/verify_unknowns.rs::a_bead_of_zero_from_an_unknown_start_is_not_checked`, `core/tests/verify_unknowns.rs::monotonic_z_needs_z_and_nothing_else`, `core/tests/verify_unknowns.rs::first_layer_rules_name_what_is_missing`, `core/tests/verify_unknowns.rs::peak_acceleration_needs_the_radius_and_the_feedrate`, `core/tests/verify_unknowns.rs::a_junction_needs_both_directions_and_both_speeds`, `core/tests/verify_unknowns.rs::rotary_rules_need_the_time_and_the_place`, `core/tests/verify_unknowns.rs::a_forgotten_position_is_no_gap`, `core/tests/verify_unknowns.rs::an_axis_never_stated_is_reported_when_the_program_prints_without_it`, `core/tests/verify_unknowns.rs::an_axis_that_was_lost_is_reported_at_once`, `core/tests/verify_unknowns.rs::an_open_first_layer_check_is_dropped_only_for_a_lower_layer`, `core/tests/verify_unknowns.rs::a_clean_file_has_no_unchecked_rule`, `core/tests/verify_unknowns.rs::many_moves_give_one_finding`, `core/tests/verify_unknowns.rs::only_rules_in_force_are_reported` | F71, F72, F76, F98 |
| REQ-15 | No error is raised from a value that is only partly known. | verify | ST-01, ST-07 | `core/src/report.rs::a_limit_that_only_one_firmware_breaks_is_not_checked`, `core/tests/gcode_two_amounts.rs::each_firmware_gets_its_own_errors_and_no_firmware_an_excuse_for_none`, `cli/tests/cli.rs::a_review_judges_the_filament_of_the_firmware_in_the_profile`, `core/tests/verify_unknowns.rs::flow_is_not_judged_from_a_length_of_some_axes`, `core/tests/verify_unknowns.rs::flow_and_speed_without_a_feedrate_are_not_judged`, `core/tests/verify_unknowns.rs::a_wipe_from_an_unknown_start_is_not_a_retraction_in_place`, `core/tests/verify_unknowns.rs::a_travel_run_with_an_unknown_part`, `core/tests/verify_unknowns.rs::bounds_of_a_spline_from_an_unknown_start`, `core/tests/verify_unknowns.rs::a_length_from_an_unknown_start_is_neither_judged_nor_reported` | F69, F99 |
| REQ-16 | Extrusion below the minimum temperature is an error, whichever command or operation pushes the filament. | verify | ST-10 | `core/tests/verify_rule_scope.rs::cold_extrusion_catches_an_extruding_g0`, `core/tests/channels.rs::cold_extrusion_is_flagged_below_min_temp`, `core/tests/gcode_import_tools.rs::a_tool_number_on_another_command_cannot_hide_cold_extrusion` | F33 |
| REQ-17 | A move outside the build volume is an error, also where only the curve between its ends leaves it. | verify | ST-01 | `core/tests/verify_contracts.rs::out_of_bounds_moves_are_flagged`, `core/tests/verify_contracts.rs::arc_bounds_check_the_curve_not_just_the_endpoint`, `core/tests/verify_unknowns.rs::bounds_judges_the_known_axis_and_names_the_others`, `core/tests/verify_unknowns.rs::bounds_of_an_arc_from_an_unknown_start` | F59 |
| REQ-18 | Flow above the ceiling is an error for every move that deposits along a path, and for no other. | verify | ST-07 | `core/tests/verify_contracts.rs::excessive_flow_is_flagged`, `core/tests/verify_rule_scope.rs::max_flow_still_fires_on_a_real_over_flowing_move`, `core/tests/verify_rule_scope.rs::max_flow_ignores_an_e_only_unretract` | F66 |
| REQ-19 | With `--monotonic-z`, a fall of Z anywhere in a move is an error. | verify | ST-01 | `core/tests/verify_contracts.rs::z_decrease_is_flagged_when_monotonic_required`, `core/tests/verify_contracts.rs::a_spline_that_dips_and_returns_is_not_monotonic`, `core/tests/verify_unknowns.rs::a_spline_from_an_unknown_z_still_shows_its_own_fall` | - |
| REQ-20 | The path that verify judges is the path that emit writes. | verify, emit | ST-01 | - | F37 |
| REQ-21 | Retraction limits judge a retraction in place, not a wipe. | verify | ST-16 | `core/tests/verify_rule_scope.rs::retraction_rules_ignore_a_wipe_while_retracting`, `core/tests/verify_rule_scope.rs::retraction_rules_still_fire_on_a_pure_retract`, `core/tests/verify_contracts.rs::excessive_retraction_distance_is_flagged`, `core/tests/verify_contracts.rs::excessive_retraction_speed_is_flagged`, `core/tests/verify_unknowns.rs::a_wipe_from_an_unknown_start_is_not_a_retraction_in_place` | - |
| REQ-22 | First-layer limits judge the lowest printed layer, wherever it stands in the file. | verify | ST-17 | `core/src/verify.rs::later_lower_layer_replaces_provisional_first_layer_findings`, `core/tests/verify_contracts.rs::first_layer_height_out_of_range_is_flagged`, `core/tests/verify_contracts.rs::first_layer_speed_out_of_range_is_flagged` | - |
| REQ-23 | Verbatim G-code in a design is always reported as not checked. | verify | - | `core/src/verify.rs::manual_gcode_is_always_reported_as_unmodeled` | - |
| REQ-24 | A finding about an imported file names the line of the file. | verify, CLI | - | `cli/tests/cli.rs::review_gcode_reports_findings_with_source_lines` | - |
| REQ-25 | A rewrite in mode `safe` makes the same moves with the same filament and speed as its source. | rewrite | ST-01, ST-06, ST-07 | `core/tests/gcode_feed_and_homing.rs::the_slicer_corpus_survives_a_safe_rewrite`, `core/tests/gcode_feed_and_homing.rs::generated_programs_survive_a_safe_rewrite`, `cli/tests/cli.rs::an_unstated_mode_of_e_is_absolute_and_said_once_in_every_command` | F58, F81, F92, F94 |
| REQ-26 | After a line that may have moved the machine, the rewrite relies on no earlier position. | rewrite | ST-01, ST-02 | `core/tests/gcode_feed_and_homing.rs::homing_forgets_every_axis`, `core/tests/gcode_feed_and_homing.rs::an_origin_reset_is_not_a_known_position`, `core/tests/gcode_feed_and_homing.rs::machine_frame_moves_offsets_and_tool_changes_are_not_guessed_at` | - |
| REQ-27 | After a line that may have changed `E` or a mode, the rewrite does not restate the old one. | rewrite | ST-03, ST-04, ST-05, ST-06 | `core/tests/gcode_feed_and_homing.rs::an_unknown_extruder_coordinate_is_not_restated`, `core/tests/gcode_feed_and_homing.rs::modes_hidden_in_the_text_of_a_command_are_unknown` | F63 |
| REQ-28 | A copied line runs in the units, modes, `E` coordinate, flow and feedrate it was written for. | rewrite | ST-03, ST-04, ST-05, ST-06, ST-07, ST-13 | `core/tests/gcode_feed_and_homing.rs::preserved_lines_run_in_the_units_and_modes_they_were_written_in`, `core/tests/gcode_feed_and_homing.rs::generated_prints_survive_every_mode`, `core/tests/gcode_feed_and_homing.rs::a_copied_absolute_e_finds_the_coordinate_of_the_source`, `core/tests/gcode_feed_and_homing.rs::the_coordinate_is_stated_only_where_a_copied_line_needs_it`, `core/tests/gcode_feed_and_homing.rs::a_file_that_mixes_the_modes_of_e_keeps_both_amounts`, `core/tests/gcode_feed_and_homing.rs::a_copied_e_that_any_firmware_counts_as_absolute_finds_the_coordinate`, `core/tests/gcode_feed_and_homing.rs::the_e_coordinate_is_unknown_after_a_command_that_some_firmware_does_not_have`, `cli/tests/cli.rs::an_unstated_mode_of_e_is_absolute_and_said_once_in_every_command`, `core/tests/gcode_feed_and_homing.rs::moves_with_e_are_copied_until_the_file_states_its_mode` | F82, F83, F84, F86, F87 |
| REQ-29 | Every line that is not plain motion is copied unchanged, in its place. | rewrite | - | `cli/tests/cli.rs::rewrite_gcode_preserves_non_motion_source_lines`, `cli/tests/cli.rs::rewrite_gcode_sees_moves_beside_other_commands`, `core/tests/gcode_commands_on_a_line.rs::a_rewrite_copies_such_a_line_and_does_not_rely_on_it` | F64, F94 |
| REQ-30 | Optimising keeps every retraction and its prime, and prints no layer before one below it. | optimise | ST-16 | `core/tests/gcode_feed_and_homing.rs::a_retraction_before_a_travel_survives_coasting_and_reordering`, `core/tests/gcode_feed_and_homing.rs::a_higher_layer_is_not_printed_before_a_lower_one`, `core/tests/gcode_feed_and_homing.rs::generated_prints_survive_every_mode` | F8 |
| REQ-31 | Moves are merged only if the filament for each millimetre stays the same. | optimise | - | `core/tests/gcode_feed_and_homing.rs::a_bead_is_not_mixed_with_the_wipe_or_the_thinner_bead_after_it` | F9 |
| REQ-32 | Optimising does not change the shape of the part. | optimise | ST-01 | `core/tests/disabled_outputs.rs::a_square_survives_every_optimisation_pipeline`, `core/tests/disabled_outputs.rs::a_square_survives_every_gated_mode`, `core/tests/gcode_feed_and_homing.rs::generated_prints_survive_every_mode` | F67 |
| REQ-33 | An optimised span that breaks a rule its source kept is thrown away. | optimise, verify | - | `core/tests/rewrite_balanced_max_gate.rs::balanced_rejected_when_adaptive_speed_drops_below_min`, `core/tests/rewrite_balanced_max_gate.rs::max_rejected_under_monotonic_z`, `core/tests/verify_unknowns.rs::the_gate_does_not_count_checks_that_the_input_did_not_allow`, `core/tests/verify_unknowns.rs::the_gate_refuses_a_check_that_the_rewrite_makes_impossible`, `core/tests/verify_unknowns.rs::the_gate_compares_moves_from_an_unknown_start_by_their_declared_length` | - |
| REQ-34 | An emitted program states the units, the distance mode and the mode of `E` its numbers are written in. | emit | ST-03, ST-04, ST-05 | - | F43 |
| REQ-35 | What emit cannot or does not write (temperature, fan, tool, start and end G-code of the profile) it reports. | emit | ST-10, ST-12, ST-15 | - | F34, F61 |
| REQ-36 | After verbatim G-code, emit states position, feedrate and `E` again. | emit | ST-01, ST-06, ST-07 | - | F54 |
| REQ-37 | An unknown value is never written as a number, so there is no `F0`. | emit, optimise | ST-07 | - | F7, F55 |
| REQ-38 | A value that is not finite, or an arc without an end, refuses the program and leaves no file. | emit, CLI | - | `core/tests/emit_rejects_unrepresentable.rs::no_emitted_word_ever_carries_nan_or_inf`, `core/tests/emit_rejects_unrepresentable.rs::arc_without_an_explicit_endpoint_is_refused`, `cli/tests/cli.rs::emit_leaves_no_file_behind_when_the_program_is_refused` | - |
| REQ-39 | A dwell is written in the words of the target firmware. | emit | - | `core/src/emit/tests.rs::test_dwell_firmware_flavors` | - |
| REQ-40 | Reading `DRY1` as a stream needs memory that does not grow with the file. | simulate, verify | - | `core/tests/memory_scale.rs::dry1_streaming_is_bounded_memory`, `core/tests/verify_unknowns.rs::many_moves_give_one_finding` | - |
| REQ-41 | An arc keeps its centre, direction and change of height through import and emit. | import, emit | ST-01, ST-09 | `core/src/gcode/lift.rs::imports_arcs_with_ij_offsets`, `core/tests/conformance_roundtrip.rs::roundtrip_conformance_byte_for_byte`, `core/src/emit/tests.rs::travel_arcs_emit_arc_commands_without_extrusion`, `core/tests/spec_vectors.rs::spec_vectors_match_or_update` | F68, F110 |
| REQ-42 | Importing what emit wrote gives the same moves and filament. | import, emit | ST-01, ST-06 | `core/tests/conformance_roundtrip.rs::roundtrip_conformance_byte_for_byte`, `core/tests/channels.rs::authored_retractions_emit_extruder_moves_and_have_time`, `core/tests/gcode_feed_and_homing.rs::generated_programs_survive_a_safe_rewrite` | F43 |
| REQ-43 | Simulated time, length and filament follow from the moves. A move without a feedrate has no time. | simulate | ST-07 | `core/tests/conformance_simulate.rs::simulate_matches_the_fullcontrol_oracle`, `core/tests/simulate_metrics_refinement.rs::native_simulate_refines_generated_lean_simulate_corpus` | - |
| REQ-44 | A file in which verify finds an error is not uploaded, unless forced. | CLI, verify | - | - | F65 |
| REQ-45 | The limits of speed, corners, the first layer and travel judge every move that the firmware makes, whichever command or words write it. | verify, import | - | - | F96, F97, F100 |
| REQ-46 | A complete file holds, in this order, the start of the profile, the modes `G90`, `G21` and `M83`, the motion of the design as emit writes it, with its nozzle temperature and fan between (REQ-48), and the end of the profile. Without a start or an end that holds a command, a move that prints, or Klipper, Marlin or RepRapFirmware as the firmware there is no file. | emit, CLI | ST-03, ST-04, ST-05 | `core/tests/complete_file.rs::a_complete_file_has_start_modes_motion_and_end`, `core/tests/complete_file.rs::an_entry_with_a_line_break_becomes_its_lines`, `core/tests/complete_file.rs::a_start_or_an_end_without_a_command_is_none`, `core/tests/complete_file.rs::what_cannot_be_a_complete_file_is_refused`, `cli/tests/compile.rs::compile_writes_a_file_from_a_design`, `cli/tests/compile.rs::compile_takes_a_bare_design_and_the_filament_of_the_profile`, `cli/tests/compile.rs::a_program_that_cannot_be_written_leaves_no_side_files`, `cli/tests/compile.rs::two_outputs_at_the_same_path_are_a_usage_error` | - |
| REQ-47 | A complete file is read back through the machine state before anyone gets it. Each move of the design has the ends, the filament, the feedrate, the direction and the centre of its segment, to the rounding of the writer (0.0000005 for each number), and an arc goes round only if it does so in the design. After the design the modes, the units, the plane, the offsets and the speed and flow factors are what they were before it. The firmware refuses no command of the file, and one that ends the print stands behind all others. Otherwise, or if the state does not know a value of such a move, nothing is written. Only the start of the first move may be unknown. | emit, CLI | ST-01, ST-02, ST-03, ST-04, ST-05, ST-06, ST-07, ST-09, ST-10, ST-13, ST-14, ST-15 | `core/tests/complete_file.rs::the_file_reads_back_as_the_ir_on_every_firmware`, `core/tests/complete_file.rs::a_printing_arc_reads_back`, `core/tests/complete_file.rs::the_extents_of_an_arc_are_those_of_its_curve`, `core/tests/complete_file.rs::a_file_without_m83_does_not_read_back`, `core/tests/complete_file.rs::a_verbatim_line_that_changes_a_mode_is_caught`, `core/tests/complete_file.rs::a_verbatim_line_that_moves_is_caught`, `core/tests/complete_file.rs::a_move_to_another_place_is_caught`, `core/tests/complete_file.rs::an_arc_that_turns_otherwise_than_in_the_design_is_caught`, `core/tests/complete_file.rs::an_arc_outside_the_plane_xy_is_refused`, `core/tests/complete_file.rs::a_start_that_leaves_the_filament_unknown_is_refused`, `core/tests/complete_file.rs::only_the_first_move_may_start_where_nobody_knows`, `core/tests/complete_file.rs::a_refused_command_is_named_wherever_it_stands`, `core/tests/complete_file.rs::another_speed_than_that_of_the_design_is_caught`, `core/tests/complete_file.rs::an_arc_is_a_whole_circle_in_the_file_only_if_it_is_one_in_the_design`, `core/tests/complete_file.rs::an_arc_from_where_nobody_knows_is_refused`, `core/tests/complete_file.rs::a_design_that_leaves_another_mode_behind_is_refused`, `core/tests/complete_file.rs::what_the_end_relies_on_is_left_as_the_design_found_it`, `core/tests/complete_file.rs::a_command_may_end_the_print_only_as_the_last_one`, `core/tests/complete_file.rs::the_advice_for_what_stays_unknown_is_not_to_take_it_back`, `core/tests/complete_file.rs::a_macro_in_the_start_is_refused_with_its_reason`, `cli/tests/compile.rs::a_refused_file_is_not_written_and_says_what_to_do` | F109, F111 |
| REQ-48 | A complete file sets the nozzle temperature and the fan that the design states, before the segment where the machine state holds another value or none, and nowhere else: `M109` until the design has printed, `M104` after that, `M106` with the fan in 255 parts. At each move of the design the firmware holds what its segment states, or there is no file. The first move of the design that pushes or pulls filament, and every later one that pushes it, has a known nozzle target above 0, from the design or from the start of the profile, or there is no file, and the refusal says that the target was never set, or since which line it is 0 or unknown. A later retraction may find the nozzle turned off. What is in effect for a segment without a temperature is the target that the file has there, and where there is no file there is no such answer. The bed is for the start. | emit, CLI | ST-10, ST-12, ST-15 | `core/tests/complete_file.rs::the_first_temperature_waits_and_a_later_one_does_not`, `core/tests/complete_file.rs::a_temperature_waits_until_the_design_has_printed`, `core/tests/complete_file.rs::the_fan_is_written_when_it_changes`, `core/tests/complete_file.rs::a_fan_that_already_turns_so_is_not_repeated`, `core/tests/complete_file.rs::a_start_that_heats_is_not_repeated`, `core/tests/complete_file.rs::a_start_that_does_not_heat_leaves_the_design_to_heat`, `core/tests/complete_file.rs::what_a_verbatim_line_set_is_set_back_before_the_next_segment`, `core/tests/complete_file.rs::the_motion_is_what_emit_writes_without_the_temperature_and_the_fan`, `core/tests/complete_file.rs::a_temperature_or_a_fan_at_another_move_is_caught`, `core/tests/complete_file.rs::a_temperature_that_the_firmware_takes_otherwise_is_refused`, `core/tests/complete_file.rs::a_fan_that_the_firmware_takes_otherwise_is_refused`, `core/tests/complete_file.rs::a_temperature_or_a_fan_that_cannot_be_written_is_refused`, `core/tests/complete_file.rs::nothing_that_heats_is_refused`, `core/tests/complete_file.rs::a_refusal_says_whether_the_target_is_zero_unset_or_lost`, `core/tests/complete_file.rs::a_duet_start_heats_behind_its_tool`, `core/tests/complete_file.rs::what_is_in_effect_is_what_the_start_leaves`, `core/tests/complete_file.rs::what_is_in_effect_needs_a_start_that_is_known_to_heat`, `core/tests/complete_file.rs::filament_does_not_move_before_something_heats`, `core/tests/complete_file.rs::filament_is_not_pushed_through_a_nozzle_that_went_cold`, `core/tests/complete_file.rs::a_print_may_end_with_a_retraction_from_a_nozzle_turned_off`, `cli/tests/compile.rs::a_design_that_goes_cold_before_it_prints_is_refused`, `core/tests/complete_file.rs::a_temperature_still_waits_behind_a_prime`, `core/tests/complete_file.rs::what_a_verbatim_line_heats_is_in_effect`, `core/tests/complete_file.rs::what_is_in_effect_has_no_other_answer_than_the_file`, `cli/tests/compile.rs::what_nothing_heats_is_refused_and_a_design_that_states_its_temperature_is_heated` | - |
| REQ-49 | `compile` verifies the design against the limits of the profile, with the temperatures that are in effect in the file, and writes nothing if verify finds an error; a warning is printed and the file is written. A design without a move that prints is refused. On success it states the printed length, the filament, the time that simulate gives and the extent. It names each `temperature` and `fan` operation behind the last move, dwell or verbatim line of the design, which is not written. Two outputs whose paths differ only in case are refused. | CLI, verify, simulate | ST-01, ST-10 | `cli/tests/compile.rs::compile_refuses_a_design_outside_the_build_volume`, `cli/tests/compile.rs::compile_refuses_a_design_without_moves`, `cli/tests/compile.rs::a_failed_compile_leaves_the_old_file`, `cli/tests/compile.rs::compile_states_the_facts`, `cli/tests/compile.rs::outputs_that_differ_only_in_case_are_refused`, `cli/tests/compile.rs::a_temperature_after_the_last_move_is_named`, `cli/tests/compile.rs::a_design_that_leaves_heating_to_the_start_passes`, `cli/tests/compile.rs::a_warning_is_printed_and_the_file_is_written` | F33 |
