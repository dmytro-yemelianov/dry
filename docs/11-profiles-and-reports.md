# Dry profiles and reports — reference

This is the **normative** reference for Dry's safety workflow contract: the machine/material **profile**
schema, the **verification rule catalog** (stable ids + severities), and the **report output** shapes
for `verify`, `review-gcode`, `trace-gcode`, `forensics-gcode`, `rewrite-gcode`, `explain` and
`compare` (§3). The machine-readable schemas are
[`../spec/dry-profile-v1.schema.json`](../spec/dry-profile-v1.schema.json) and
[`../spec/dry-reports-v1.schema.json`](../spec/dry-reports-v1.schema.json); worked examples are under
[`../spec/examples/profiles/`](../spec/examples/profiles) and the golden reports under
[`../conformance/reports/`](../conformance/reports).

The rule ids and severities here are generated from one source of truth — the `RuleId` registry in the
engine (`crates/core/src/verify.rs`) — and the report shapes from the typed envelopes in
`crates/core/src/report.rs`. Goldens are drift-gated against the engine and re-validated against the
schemas by an independent Python validator (`tools/validate_reports.py`), the same discipline as the IR
vectors in [`10-dry-ir-v0-spec.md`](10-dry-ir-v0-spec.md).

---

<!-- docs-gen:start profiles-reports-core -->
## 1. Profile schema (v1)

A profile is a small JSON document of the **factual limits** a toolpath is checked against plus the
import defaults needed to lift slicer G-code. `version` MUST be `1`. Unknown keys are ignored
(forward-compatibility). Several fields accept deserialization **aliases** (kept for ergonomics); the
schema validates the canonical names.

| Section | Field (canonical) | Type | Aliases | Notes |
|---|---|---|---|---|
| — | `version` | `1` | — | profile schema version |
| — | `name` | string | — | human-readable, for reports |
| `firmware` | `flavor` | string | — | `marlin` / `klipper` / `duet` / `rs274` / `grbl` / `robot-krl` (`krl`) |
| `machine` | `build_volume` | `[[x_lo,x_hi],[y_lo,y_hi],[z_lo,z_hi]]` mm | `bounds` | |
| `machine` | `feedrate_range` | `[min,max]` mm/min | `speed_range` | extruding moves |
| `machine` | `kinematics.max_acceleration_mm_s2` | mm/s² > 0 | — | drives the `balanced` arc centripetal limit |
| `machine` | `kinematics.max_junction_velocity_mm_s` | mm/s > 0 | — | square-corner velocity: caps the `balanced` per-junction feedrate and drives `junction-velocity` |
| `machine` | `five_axis` | `"ab"` / `"ac"` / `"bc"`, or an object with `type` + `pivot_offset` + `rotary_offset` | — | how a toolframe orientation maps onto two rotary words; absent ⇒ the reference B/C machine. Used by import and `verify`; G-code for all three is [refused](14-known-limitations.md#disabled-outputs) |
| `machine` | `rotary.travel_deg` | `{a?,b?,c?}` of `[min,max]` degrees | — | per-axis rotary travel; an absent axis is unconstrained |
| `machine` | `rotary.max_feed_deg_min` | deg/min > 0 | — | maximum rate for any rotary axis |
| `machine` | `rotary.envelope_mm` | `[[x_lo,x_hi],[y_lo,y_hi],[z_lo,z_hi]]` mm | — | reachable workspace in **machine** coordinates (not the build volume) |
| `machine` | `cnc.wcs` | integer 54–59 | — | work offset, emitted as `G54`…`G59`; absent ⇒ `G54` |
| `machine` | `cnc.tool` | integer ≥ 0 | — | emits `T<n> M6`; absent ⇒ no tool change |
| `machine` | `cnc.spindle_rpm` | RPM > 0 | — | emits `S<rpm> M3`, and `M5` at program end; absent ⇒ neither |
| `machine` | `cnc.coolant` | bool | — | `true` emits `M8` / `M9`; `false` and absent emit neither |
| `material` | `filament_diameter` | mm > 0 | — | |
| `material` | `max_volumetric_flow_mm3_s` | mm³/s > 0 | `max_flow`, `max_volumetric_flow` | |
| `material` | `min_nozzle_temperature_c` | °C > 0 | `min_temp`, `min_nozzle_temp` | cold-extrusion guard |
| `process` | `line_width` | mm > 0 | — | import/review default |
| `process` | `layer_height` | mm > 0 | — | import/review default |
| `process` | `monotonic_z` | bool | — | require non-decreasing Z |
| `process` | `max_retraction_distance` | mm > 0 | — | |
| `process` | `max_retraction_speed` | mm/min > 0 | — | |
| `process` | `max_travel_without_retraction` | mm > 0 | — | |
| `process` | `first_layer_height_range` | `[min,max]` mm ≥ 0 | — | |
| `process` | `first_layer_speed_range` | `[min,max]` mm/min ≥ 0 | — | |
| `process` | `travel_must_be_dark` | bool | — | beam-based process: require zero spindle/laser power on every travel |
| — | `start_gcode` / `end_gcode` | string \| `[string]` | — | a multi-line string or a list of command lines |

Validation rules (enforced by `Profile::validate`): `version == 1`; every range has `lo ≤ hi`; positive
fields are finite and `> 0`; range fields are finite with a non-negative lower bound; when present, both
`machine.kinematics` fields are finite and `> 0`; when present, every `machine.rotary` range is finite
with `lo ≤ hi` and `max_feed_deg_min` is finite and `> 0`; when present, `machine.cnc.wcs` is in `54..=59`
and `machine.cnc.spindle_rpm` is finite and `> 0`. A profile maps to verifier **contracts** (§2), import
params, resolve params and emit params.

**`machine.kinematics`** is a small, optional, **firmware-agnostic** motion model: a max acceleration and a
max junction / square-corner velocity. It has two optional numeric fields:

- `max_acceleration_mm_s2` — the toolhead's maximum acceleration in mm/s². When set, the `peak-acceleration`
  verifier rule (§2) flags arcs whose centripetal acceleration `v²/r` exceeds this value, and the `balanced`
  rewrite mode (§3.4) caps arc speed to respect it.
- `max_junction_velocity_mm_s` — the machine's **square-corner velocity**: the speed at which it can take
  a 90° corner, in mm/s. When set, the `junction-velocity` verifier rule (§2, **warning** severity) turns
  the direction change at each contiguous printing junction into an allowed corner velocity and fires when
  the junction is entered faster than that, and `balanced` mode (§3.4) caps per-junction speed to respect
  it. With `t̂ₐ` the exit tangent of the incoming segment, `t̂_b` the outgoing entry tangent and
  `f = cos(φ/2) = sqrt((1 + t̂ₐ·t̂_b)/2)`:

  ```
  fire iff  min(v_a, v_b) > scv · sqrt((√2 − 1)·f / (1 − f))
  ```

  This is the junction-deviation relation, calibrated so a 90° corner is allowed exactly `scv` (which is
  what the field's name means), a straight junction is allowed any speed, and a full reversal none. Two
  consequences worth stating: a large velocity change **along a straight line** is *not* a junction
  finding (`f = 1`, unbounded allowance) — that is an acceleration question, and `docs/14` records that
  no rule currently asks it; and the rule still fires on tens of thousands of junctions in a real slicer
  file, because a healthy print genuinely contains tens of thousands of corners commanded above their
  cornering limit and the firmware planner slows down at each. It is a Warning, never a gate; see
  `docs/14-known-limitations.md` for the measurement and why raising `scv` does not fix the volume.
  (The `peak-acceleration` rule, by contrast, evaluates every arc — including travel arcs — against the
  acceleration limit.)

Kinematic limits feed the `balanced` optimisation pipeline but are *not* enforced by the core verifier
(they are gated in the rewrite process). Pressure-advance and input-shaper models are deliberately out of
scope for v1.

**`machine.rotary`** is what the 5-axis machine named by `machine.five_axis` can actually *do*, as opposed
to how it maps an orientation onto words. It is optional and additive, and it is what the three rotary
rules (§2) are gated on — a 5-axis model with no stated limits can judge nothing, so absent leaves all
three unevaluated rather than silently passing.

- `travel_deg` — per-axis travel `[min, max]` in degrees, keyed by axis letter (`a`/`b`/`c`), matching the
  letters the chosen model emits. An axis with no range is unconstrained: an axis that turns continuously
  has no travel limit to state, and a range wide enough that it can never fire would be a vacuous limit.
  A limit is only meaningful when it is tighter than the mapping's own image — under `bc`, for instance,
  the tilt word is `acos(k)`, which already lands in `[0, 180]`.
- `max_feed_deg_min` — the maximum rate for any rotary axis. The rotary words are written on the same line
  as the linear endpoint, so a reorientation and the move it rides on share one duration; this is the
  limit that duration is checked against.
- `envelope_mm` — the reachable workspace in **machine** coordinates, i.e. after the orientation has been
  resolved into rotary motion. This is *not* `build_volume`: `bounds` checks the programmed workpiece
  coordinates, `orientation-reachability` checks where the rotation actually puts the tool.

The orientations are resolved through the profile's own `five_axis` model, falling back to the same
reference B/C machine `emit_params` falls back to — so verify and emit cannot disagree about which angles
a toolframe produces. `dry_core::REFERENCE_FIVE_AXIS_LIMITS` is a worked set of limits for that machine;
its numbers are illustrative rather than any real machine's datasheet, and nothing applies them
implicitly.

**`machine.cnc`** is the optional RS-274 **program frame** — the work offset, tool change, spindle and
coolant state that a controller needs around the motion. It flows verbatim into `EmitParams::cnc_frame`
and is read *only* by the RS-274 renderer: without it, and under every other firmware flavor, emitted
g-code is byte-identical to a profile that omits the block. When present, `emit --format rs274` brackets
the program with a preamble (`G21 G17 G90`, then `G5x`, `T<n> M6`, `S<rpm> M3`, `M8`) and a postamble
(`M9`, `M5`, `M30`); each optional word appears only when its key is set (see the field table above).
All four keys are optional — an empty `"cnc": {}` still frames the program with `G21 G17 G90` / `G54` /
`M30`, the smallest frame Dry emits; it does not set tool-length offset (`G43`), cutter compensation
(`G40`) or feed-rate mode (`G94`).

**`spindle_rpm` versus `Segment.power`.** There are two ways to command a spindle or a beam, and they
are mutually exclusive by construction:

- `machine.cnc.spindle_rpm` is a **per-program** constant. It is rendered only by RS-274, as one
  `S<rpm> M3` in the preamble and one `M5` in the postamble.
- `Segment.power` (`docs/10` §3.3) is a **per-operation** IR channel carrying the same `S` word. It is
  rendered only by the `grbl` flavor, as a modal `S`, an `M3` on the first nonzero level and an `M5`
  on a commanded zero (and again at end of program if the beam is still on).

No flavor renders both. RS-274 **refuses** a toolpath whose segments carry `power` — merging a
per-segment `S` into a program framed by its own `S… M3`/`M5` would take a guess at which one the
machinist meant, and dropping it would run the job at the frame's RPM while the program asked for
another (ADR 0002 §4: refuse, never emit vacuously). The printer flavors (`marlin`, `klipper`, `duet`)
and `robot_krl` refuse it for the same reason: they have no rendering for it at all. A toolpath that
carries the channel is a `grbl` program; a profile that sets `spindle_rpm` is an RS-274 one.

**Versioning:** profile `version` is independent of the IR schema version. Additive optional fields are a
minor change; removing/renaming/retyping a field or changing a default is a major change (a new
`version`).

## 2. Verification rule catalog

`verify` returns a `Report` of located **findings**. Each finding carries a stable kebab-case **rule id**
and a **severity**. A rule with an "enabling contract" only fires when that contract is supplied (via a
profile or CLI flag); structural rules always run.

A rule is an **error** (a machine-safety, geometric-validity or contract violation) unless it is a
**process/quality advisory** — `Report::ok()` is true and the CLI exit code is `0` when the only findings
are warnings.

| Rule id | Severity | Triggers when… | Enabled by |
|---|---|---|---|
| `finite` | error | a quantity is NaN or infinite | always |
| `travel-extrudes` | **warning** | a travel (non-printing) move deposits material | always |
| `bead` | error | an extruding move has a non-positive bead width or height | always |
| `orientation-not-unit` | error | the toolframe orientation vector is not unit length | always |
| `arc-radius` | error | an arc's endpoint radius disagrees with its start radius | always |
| `bounds` | error | a move leaves the build volume | `machine.build_volume` |
| `max-flow` | error | volumetric flow exceeds the ceiling, on a move that deposits along a path | `material.max_volumetric_flow_mm3_s` |
| `speed` | error | an extruding feedrate is outside the allowed range | `machine.feedrate_range` |
| `monotonic-z` | error | Z decreases where it must be non-decreasing, at the end of a move or anywhere along a spline | `process.monotonic_z` |
| `cold-extrusion` | error | pushing filament below the minimum nozzle temperature, in a `G0` or an authored `unretract` as well | `material.min_nozzle_temperature_c` |
| `retraction-distance` | error | a **pure** (stationary) retraction distance exceeds the limit | `process.max_retraction_distance` |
| `retraction-speed` | error | a **pure** (stationary) retraction/unretraction speed exceeds the limit | `process.max_retraction_speed` |
| `travel-without-retraction` | **warning** | a travel run exceeds the allowed distance without a retraction | `process.max_travel_without_retraction` |
| `first-layer-height` | **warning** | the first-layer height of a bead laid along a path is outside the allowed range | `process.first_layer_height_range` |
| `first-layer-speed` | **warning** | the first-layer speed of a bead laid along a path is outside the allowed range | `process.first_layer_speed_range` |
| `peak-acceleration` | error | an arc's centripetal acceleration exceeds the machine's max acceleration | `machine.kinematics.max_acceleration_mm_s2` |
| `junction-velocity` | **warning** | a junction is entered faster than its direction change allows | `machine.kinematics.max_junction_velocity_mm_s` |
| `unmodeled-gcode` | **warning** | imported/manual G-code is preserved but is outside the verifier's semantic model | always active when present |
| `continuity` | error | a segment starts somewhere other than where the previous one ended | always active |
| `negative-quantity` | error | a length, volume, speed or commanded spindle/laser power is negative, or a bead dimension is not positive | always active |
| `segment-length` | error | a straight or stationary segment's length disagrees with its own endpoints | always active |
| `arc-length` | error | an arc's length disagrees with its radius and swept angle | always active |
| `filament-consistency` | **warning** | the volume-to-filament ratio changes within a single tool | always active |
| `bead-volume` | error | deposited volume disagrees with `length × width × height × flow` | `process.bead_volume_tolerance` |
| `rotary-travel` | error | a rotary axis is commanded outside its travel range | `machine.rotary.travel_deg` |
| `rotary-feed` | **warning** | a rotary axis would have to turn faster than its rate limit to keep up with the move | `machine.rotary.max_feed_deg_min` |
| `orientation-reachability` | error | an orientation puts the tool outside the machine's reachable envelope | `machine.rotary.envelope_mm` |
| `laser-power-during-travel` | error | the spindle/laser power channel is non-zero on a travel move | `process.travel_must_be_dark` |
| `not-checked` | **warning** | a rule in force could not judge some moves, because a value it needs is unknown | always active |

The rule set is **closed**: a reader MAY treat an unknown rule id as a forward-compatible addition, but
the engine only emits ids from this table. Adding a rule is a minor change; removing or re-typing one, or
changing a rule's default severity, is a notable change called out in release notes.

### Structural rules and what "clean" means

The six rules marked *always active* are **structural**: they state properties no Dry producer can
violate, so no contract can make a violation acceptable. `resolve`, the G-code lifter and the codec all
thread position exactly and derive `length` from geometry, so a toolpath that trips one of these did not
come from Dry intact — and the emitted program will not describe the IR's own geometry. `continuity` is
the sharpest of them: the emitter writes endpoints only, so a gap produces **no repositioning move** and
the machine cuts a straight line across it, along a path no other rule inspects.

`bead-volume` is opt-in instead, because two `optimize` passes break `volume = length × width × height ×
flow` by design (`coasting` zeroes volume on the tail of an extrusion run; the currently disabled
`arc_fit` sums chord volumes against an arc length), and imported IR takes `volume` from `E` while the
bead comes from a user-supplied constant.

The three **rotary** rules are contract-gated for the same reason the kinematic pair is: each states a
property of a *machine*, not of the IR. A toolpath that tilts the tool 180° or reaches 400 mm out is
perfectly well-formed — it is unreachable only on a machine that cannot do it, and no Dry producer can
emit IR that violates a limit the IR does not carry. They resolve each segment's toolframe orientation
through the profile's own rotary model, so the angles they judge are the angles the emitter will write; a
segment with no orientation is the identity (+Z), exactly as the emitter reads it. Known limits, recorded
rather than hidden: `orientation-reachability` maps segment **endpoints** only (an arc's swept interior is
not mapped, so it under-reports rather than over-reports), and `rotary-feed` skips a segment Dry cannot
time — a zero-length reorientation states no duration to divide by, which is a modelling gap rather than a
machine-limit violation. `rotary-feed` is a **warning** because a controller does not refuse a rotary axis
it cannot drive fast enough: it slows the whole synchronised move down, so what is wrong is the plan, not
the geometry.

**`monotonic-z`** compares the two ends of every move exactly. Z is linear in a straight move or an arc, so
nothing more is needed there; a spline is also followed along its whole curve. A spline can dip or overshoot between control points that never go down:
starting at Z 0.2, the points 0.2 and 0.4 dip by 0.015 mm before the climb. The turning points of the curve
are calculated, not sampled, so a dip shorter than the emitter's steps is reported too, even when the
emitted lines do not show it. A fall inside a spline that does not end below its start is measured from the
highest Z reached so far in the move, and one of 0.000001 mm or less, the last digit the emitter writes, is
not reported. Because output is rounded, such a fall can still appear as one 0.000001 mm step in the G-code.
A move that sets Z from an unknown height is reported as `not-checked`, except for a fall inside a spline that shows
without its start.

**`laser-power-during-travel`** is contract-gated by the same test, and it is worth stating why, because
it shipped always-on first and that was wrong in both directions. `Op::Power` is a single channel with two
meanings — "the target controller's `S` word value: RPM for a spindle, PWM counts for a laser" — and the
two disagree about travel. A lit beam crossing a travel burns a line the design never asked for; a spindle
turning through a rapid is not a hazard but mandatory practice, and stopping it between passes would be
wrong. Nothing in `Segment.power` distinguishes them, so an always-on rule errored on an ordinary milling
rapid at `S8000` *and* on Dry's own resolved laser output — the power channel is sticky and no in-tree
producer forces travels dark, which is precisely the "a Dry producer can violate it" test for not
always-on. Only a profile knows which process it describes, so only `process.travel_must_be_dark` may turn
it on. There is deliberately **no CLI flag**, matching `process.bead_volume_tolerance`: a flag would let a
caller assert "this is a laser" about a file it knows nothing about, which is the same
producer-picks-its-own-severity hazard recorded for `travel-extrudes` below. Under the contract the rule
is an **error**, and the authoring pattern it enforces is an explicit `power(0.0)` before the travel.

Note what this does *not* settle: whether `resolve` should force travels dark on its own, so that a lit
travel could never reach the IR in the first place. That remains open (`docs/04-tasks.md`); gating the
rule makes it correct for what it checks without deciding the producer's semantics.

`travel-extrudes` stays always-on but is a **warning**, because it states a disagreement inside the IR
rather than an unsafe program. `travel` is a *classification*: every travel `resolve` and `optimize`
produce carries `volume = 0`, so from a Dry design the flag is an assertion the producer cannot break —
error severity only ever gated **imported and hand-authored** IR, where the flag is *inferred*. For
imported G-code the inference is "`G0`, or no `E` word", and `G0` is not a "do not extrude" command on the
firmware these programs run: Marlin, Klipper and RepRapFirmware execute `G0` as an ordinary coordinated
move and honour an `E` word in it. OrcaSlicer's stock start G-code writes its purge/prime lines that way
in the Bambu X1C and Prusa MK4 profiles alike, so stock output trips the rule 4–21 times per file while
commanding exactly what its author intended — and as an error it failed `dry review-gcode` on every one
of them. What the finding does state
is still worth reporting: a move counted as travel while depositing corrupts travel-derived accounting
(travel time and distance in `simulate`, and `travel-without-retraction`, itself a warning). Severity is
**not** scoped to provenance even though the IR header records `imported-from-gcode`, because
`verify_stream` cannot see the header — the same bytes would verify differently through `dry verify` than
through `dry review-gcode`, the report echoes `contracts` but not `meta` so the difference would be
invisible, and a producer-declared field must not choose the severity the verifier assigns it.

`filament-consistency` ships at **warning** for one minor release before being promoted to error.
Multi-diameter or multi-material IR is unusual but not ill-formed, and no in-tree producer emits any, so
the release buys evidence rather than assuming it.

### What a rule does with a value it does not know

A move can leave values open: an axis that nothing has set yet, a feedrate before the first `F` (0 in the
IR), a bead. A rule asks for the values its answer depends on. If one is unknown, the rule judges nothing
there, and the report has one `not-checked` finding for each rule and missing value. Its message starts with
the id of the rule, then gives the number of moves and the value; `segment` is the first of them:

```
[Error] bounds seg 2: X = 500 is outside the build volume [0, 200]
[Warning] not-checked seg 2: bounds was not checked on 1 move: its Z position is unknown
[Warning] not-checked seg 7: max-flow was not checked on 12 moves, this is the first: its start X is unknown
```

In a review of G-code there is one more case. After a change from `M83` to `M82` without `G92 E`, RepRapFirmware pushes another
amount than Klipper and Marlin. If the profile names one of these firmwares, its amount is checked and no other; `upload`
always checks Klipper's, because it sends to Moonraker, and says so if the profile names another firmware. Without a named
firmware both are checked. An error that only one firmware has is then `not-checked`, and the message says which and what. If each
firmware has an error, but not the same one, these errors stay, because no firmware runs the program within its limits.

It is a warning, because it says nothing against the program: `ok` and the exit code stay as they are. As with
any warning, `upload --print` stops on it.

Every program begins with axes that it has not stated yet: `G1 Z5` after homing says nothing about X. While the
machine only travels, or primes in place, that is not reported, so a clean file has no `not-checked` finding. It is
reported for a move that turns the filament on its way, and for every move after the first one that deposits
along a path. An axis that was stated once and is unknown later is reported at once, on a travel too. A cut with
a laser or a tool turns no filament, so an axis that such a program never states is not reported.

| Rule | Asks for |
|---|---|
| `bounds` | the end on each axis, every axis judged on its own; for an arc also its start in X and Y |
| `max-flow`, `bead-volume` | the whole length, so the start on every axis that moves; the feedrate, or the bead |
| `speed`, `first-layer-speed` | the feedrate; if it is outside the range, also whether the move has a path |
| `first-layer-height` | the bead height, or else Z; if it is outside the range, also Z and whether the move has a path |
| `bead` | whether the move has a path, if the bead is not positive |
| `monotonic-z` | Z before and after a move that sets Z, and nothing else |
| `retraction-distance`, `retraction-speed` | the feedrate (speed only); above the limit, also whether the move stays in place |
| `travel-without-retraction` | the whole length; a run that is too long on the known axes alone, an arc along its curve, is reported all the same |
| `peak-acceleration` | the radius, so the start in X and Y; the feedrate |
| `junction-velocity` | direction and feedrate of both moves, and that they touch |
| `rotary-feed`, `orientation-reachability` | the length and the feedrate; the end on all axes |
| `continuity` | where the machine stands and where this move starts, if it moves the axis; a move that states no position leaves the machine where it was, so a gap is found across it |

"Whether the move has a path" is unknown only if no known axis moves: `G1 X10 E1` from an unknown X may be a
bead or a prime at X10. If such a move is lower than the first known layer, it is open which layer is the
lowest, and the first-layer rules say so. A missing check of the first layer is dropped only when a lower layer
turns up. Two rules do not ask, on purpose. `segment-length` and `arc-length` compare two things
the IR says; from an unknown start it states no length, no rule uses the number that stands there, and the first
move of every program is such a move. `cold-extrusion` and `bead` require that a temperature and a bead are
stated, so a missing one is an error, not an unknown value.

### A pure filament move is not a deposition, and not a wipe

Several rules name a physical act, and which segments they apply to is part of the rule rather than an
implementation detail. Imported G-code is where this bites, because two very different acts arrive as
nearly the same segment:

| The G-code | What it is | `travel` | `volume` | geometric length |
|---|---|---|---|---|
| `G1 X110 Y92 E0.63 F2400` | a bead laid along a path | false | > 0 | > 0 |
| `G1 E1 F2400` | a prime: filament staged into the nozzle | false (no `G0`, has `E`) | > 0 *(recovered from `E`)* | **0** |
| `G1 E-1 F3600` | a pure retraction | false | 0 | **0** |
| `G1 X90.6 Y98.3 E-0.114 F3000` | a wipe that retracts while traversing | false | 0 | > 0 |

`travel` is *inferred* on import ("`G0`, or no `E` word") and `volume` is recovered from any positive `E`,
so neither distinguishes rows 1 and 2. The **geometric length** does, and the rules are scoped on it:

- **Deposition rules** (`max-flow`, `bead-volume`, `first-layer-height`, `first-layer-speed`) require a
  path. A prime move deposits nothing on the part; scoring it as a deposition rate reports the whole
  filament cross-section times the feedrate — 96.2 mm³/s for 1.75 mm filament at `F2400`, above every real
  ceiling — and scoring it as a bead compares its volume against `length × width × height = 0`.
  `max-flow` deliberately does *not* also require `travel: false`: OrcaSlicer writes its purge lines as
  `G0` with an `E` word, and material pushed out that fast is a real flow event whatever the producer
  called the move. `cold-extrusion` does not require it either: a `G0` pushes cold filament like a `G1`. Nor does it
  require a volume: an authored `unretract` has none and pushes filament all the same.
- **A move from an unknown position** (`G1 X10 Y0 Z0.2 E50` as the first line of a file) has a path, but
  its length is unknown; a move before the first `F` has no known feedrate. The rules that need them report
  `not-checked`, see above. A prime or a retraction in place needs no position and gets no such warning.
- **Retraction rules** (`retraction-speed`, `retraction-distance`) require the *absence* of a path. The
  commanded feedrate is only a retraction speed when the tool is stationary; on a wipe it is the wipe
  speed, and the `E` delta is a fraction of one retraction that OrcaSlicer's `retract_before_wipe` split
  across two moves. A wipe-while-retracting is a different act and wants its own rule; what these two
  therefore *cannot* see is recorded in `docs/14-known-limitations.md`.
- **`filament-consistency`** is deliberately *not* scoped this way: `volume/filament` is the feedstock
  cross-section, and it is exactly as valid on a prime move as on a bead.

### A clean report states its own coverage

`findings: []` alone cannot distinguish a clean program from one that was never inspected, or one checked
against no limits. A report therefore also carries:

| Field | Meaning |
|---|---|
| `segments_inspected` | how many segments the pass saw; `0` is a vacuous pass |
| `rules_evaluated` | the rule ids in force, in catalog order — clean under 12 is a weaker claim than clean under 29 |
| `contracts` | the limits checked against, so "`max_flow` was checked" is distinguishable from "checked against 1e9" |

With no contracts supplied, 12 of the 29 rules are evaluated and 8 of those can produce an error. All
three fields are optional in `spec/dry-reports-v1.schema.json`, so reports written by older engines
remain valid; consumers pinned to the *previous* schema text will reject newer reports, which is recorded
as a breaking change in the changelog.

## 3. Report outputs

Every deterministic envelope below is a stable JSON contract with a `$def` of its own in
`spec/dry-reports-v1.schema.json`: `VerifyReport`, `ReviewReport`, `ReviewBatch`, `TraceReport`,
`ForensicsReport`, `RewriteReport`, `ExplainBundle` and `CompareDelta`. The two `--llm` envelopes (§3.6,
§3.8) are not in the schema and not drift-gated — model output is non-deterministic, so there is no
golden to gate it.

### 3.1 `verify --json` → `VerifyReport`

```json
{ "findings": [ { "rule": "bounds", "severity": "error", "segment": 3, "message": "…" } ] }
```

`segment` is the offending segment index or `null` for a whole-toolpath finding.

### 3.2 `review-gcode --json` → `ReviewReport`

```json
{
  "file": "part.gcode",
  "profile": "voron24-abs",
  "segments": 1234,
  "metrics": { "total_time_s": …, "segment_count": 1234, "max_flow_rate": … },
  "findings": [ { "rule": "max-flow", "severity": "error", "segment": 42, "source_line": 991, "message": "…" } ],
  "error_count": 1
}
```

`findings` here are **located** — each adds `source_line`, the original G-code line (or `null`).
`error_count` counts only `error`-severity findings. `file` / `profile` are `null` when not supplied.

### 3.3 `trace-gcode` → `TraceReport`

```json
{ "file": "part.gcode", "profile": null, "trace": { "window_s": 5.0, "segment_count": …, "windows": [ … ] } }
```

`trace` is a `TraceSummary`: totals plus fixed-duration `windows`, each carrying its segment range and —
for imported G-code — its source-line range (`source_line_start`/`source_line_end`, omitted when absent).

**Layer linkage and analytics are opt-in** (`dry_core::trace_summary_with_analytics`, CLI
`dry trace-gcode FILE --analytics`). Without them `layers` is `[]` and the `analytics` key is **absent**
(not `null`) — which is what keeps every committed `trace.json` golden byte-identical. With them the same
document gains:

- `layers` — one entry per layer, with the field set a `TraceWindow` has minus the time bounds, plus a
  half-open `[segment_start, segment_end)` range. The layers **partition** the segment range:
  `layers[0].segment_start == 0` (a prime prologue is attributed, not orphaned), each layer's
  `segment_end` is the next one's `segment_start`, the last ends at `segment_count` (so is a wipe
  epilogue), and `Σ layer.print_time_s` agrees with `trace.print_time_s` — up to floating-point
  summation reordering, since grouping the same addends by layer changes the order and f64 addition is
  not associative. That is what the tests assert (`1e-9` relative, in
  `crates/core/src/trace.rs::layers_partition_the_segment_range` and the golden test), so it is what the
  document promises: agreement to that tolerance, not bit equality. A break is keyed on the first
  *extruding* move whose Z differs by more than the echoed `analytics.layer_z_epsilon_mm` (default
  1 nm), and the run of non-extruding moves before it (the Z lift and the approach travel) belongs to the
  layer being **entered** — where a slicer's own `;LAYER:` marker puts them.
- `analytics` — phase-split time-weighted statistics (`print` / `travel`), order statistics over
  per-window *peaks*, per-layer aggregates, `travel_time_ratio`, and a `flow_outliers` list of windows
  whose peak flow exceeds `k ×` the published `window_flow_mm3_s.p50`. Every percentile uses one
  nearest-rank (inverse-CDF, lower) definition, so each is a value that actually occurred; `p50` is the
  median under that definition, which **differs from `ForensicsReport`'s `median`** (that one averages
  the two middle values on an even count). `windows_considered` / `segments_considered` are published so
  a statistic over almost nothing is not indistinguishable from one over a whole print.
  `flow_outliers` is an **observation, never a gate**: no rule id, no severity, no effect on any exit
  code. Both tolerances are echoed in the output — `flow_outliers.k` and `layer_z_epsilon_mm` — so a
  consumer never has to know which defaults the producer compiled in; `layer_z_epsilon_mm` sits on the
  envelope rather than inside `layer_stats` because it is echoed even when it produced no layers.
- A `PhaseStats` block excludes a segment whose feedrate or flow was non-finite from its totals, its
  means, and the affected percentile channel, and counts it in `nonfinite_samples`. This is a wire-format
  requirement: JSON has no NaN, so a non-finite total would serialise as `null` against a schema
  `number`. Only `segments` counts those segments — so `print.segments + travel.segments` is still
  `moving_segment_count`, while the phase totals can fall short of the `trace` totals beside them, which
  keep propagating non-finite values unchanged.

**An empty `layers` means "no Z-keyed layers", not "no data".** Layers are keyed on the Z of *extruding*
moves (`!travel` and depositing volume), so three populations legitimately produce `[]`: a summary from a
plain `trace_summary*` entry point (no `--analytics`); a toolpath with no extruding move at all —
travel-only, and equally **subtractive or laser** work, where cutting moves deposit nothing; and an
**XY-only** toolpath whose extruding moves never carry a Z (2D laser/CNC, where the importer leaves Z
undefined until a `Z` word appears). In every one of those cases the windows, totals and maxima are fully
populated and only the layer relation (and `analytics.layer_stats`) is absent.

**`trace.layers` and `forensics.layers.layer_count` count different things, deliberately.** A trace layer
is a *pass* in execution order, so a re-visited Z (an ironing pass, a non-monotonic vase) is a second
entry; forensics counts *distinct Z levels*. Hence `trace.layers.len() >= forensics.layers.layer_count`,
with equality when Z is non-decreasing and each level is one contiguous run
(`crates/core/tests/trace_analytics.rs` pins both directions). Trace publishes no layer *height* —
forensics owns that estimate, and the two reports sit side by side in one `explain` bundle.

The summary also serialises to **two CSV relations** at two grains — `to_csv()` (one row per window) and
`layers_to_csv()` (one row per layer), reachable from the CLI as `dry trace-gcode FILE --format csv` /
`--format layers-csv` (`--format layers-csv` implies `--analytics`, since the analytics pass is the only
producer of layer rows). Each relation carries every measure of its grain — including `filament_mm`, so
the two are comparable column for column — and neither varies with the source map or the analytics flag;
aggregate analytics stay JSON-only, because denormalising an aggregate across every row (or varying the
columns with a flag) breaks the one thing a tabular consumer needs. Plain `--format csv` shows nothing
the analytics pass produces, so the CLI skips that pass there: the window CSV is byte-identical with and
without `--analytics`. Supplying `--flow-outlier-k` without `--analytics` (or `--format layers-csv`) is a
usage error (exit 2).

### 3.4 `rewrite-gcode --json` → `RewriteReport`

`rewrite-gcode` re-emits imported motion while preserving the non-motion source lines in place. The
`--mode safe|balanced|max` flag turns on a **gated** optimisation pass and `--json` reports its outcome
(`mode` echoes the chosen mode):

```json
{
  "file": "part.gcode",
  "profile": "voron24-abs",
  "mode": "safe",
  "spans_total": 12,
  "spans_accepted": 11,
  "spans_rejected": 1,
  "segment_count_before": 4096,
  "segment_count_after": 3120,
  "metrics_before": { "total_time_s": …, "segment_count": 4096, … },
  "metrics_after": { "total_time_s": …, "segment_count": 3120, … },
  "spans": [
    { "span_index": 7, "accepted": false, "segment_count_before": 240, "segment_count_after": 240, "new_error_rules": ["bounds"] }
  ]
}
```

`metrics_before`/`metrics_after` are whole-file `Metrics` (§3.2) simulated before and after the rewrite.
Each entry of `spans` is the per-span ledger: its `span_index` (source order), whether the rewrite was
`accepted`, the segment count before/after, and `new_error_rules` — the error rule ids the rewrite would
have **introduced** (empty when accepted). `file`/`profile` are `null` when not supplied. Motion
lines that are copied rather than rewritten belong to no span; stderr says how many there are.

When `--json` is set the `RewriteReport` goes to stdout and the rewritten G-code goes to the (required)
`--out` file. Without `--json`, the rewritten G-code is emitted as before and a one-line accept/reject
summary plus each rejected span's new rules is printed to stderr.

#### The optimisation gate

`--mode` selects how aggressive the per-span rewrite is; all three modes share the **same gate** and
differ only in the IR→IR pipeline they run:

| mode | pipeline | what it does |
| --- | --- | --- |
| `safe` | `merge_collinear` | geometry canonicalisation only (no metric or order change). Moves are joined only if each keeps its filament per millimetre, to within the rounding of the file |
| `balanced` | `safe` + `adaptive_speed` | also shapes feedrate at sharp junctions / tight arcs; no reordering. Consumes the profile's `machine.kinematics` (§1) when present — its max acceleration sets the arc centripetal limit and its max junction velocity caps the per-junction feedrate; absent, it uses the built-in 500 mm/s² default with no junction cap |
| `max` | `balanced` + `coasting` + `travel_reorder` + `z_hop` | the full order-changing pipeline: trims ooze, reorders independent extrusion runs within a layer to cut travel (the first and last run of a span keep their places, and so do runs next to a change between retracted and unretracted travels), and lifts the nozzle on travels |

**Arc fitting is disabled in every mode.** The `arc_fit` pass checked only the vertices of a run against
the fitted circle, not how far each chord lies from the arc, so four sides of a square became one full
circle, and the gate accepted it. Arcs already in the source are kept as arcs.

The rewrite is applied **per source motion span** and is *gated* against the verifier (§2): a span's
rewrite is accepted only when it introduces **no new error rule** relative to the same span's input under
the active contracts. Pre-existing input errors do not block the rewrite, and new *warning*-only findings
do not block it. One warning does: if a rule that gives errors can no longer be checked because of a value that
the input did not need, an error could hide there, so the span is rejected with `not-checked`. If the input could
not be checked there either, the rewrite may still not make it worse: `max-flow` and `bead-volume` of a move from
an unknown start are compared by its declared length; a rejected span passes through verbatim while its neighbours are still rewritten.
Because `balanced`/`max` change feedrates, travel order and Z, the gate is what makes them safe to expose:
e.g. `balanced` is rejected on a span where `adaptive_speed` would scale a junction feedrate below a
`speed_range` minimum (a new `speed` error), and `max` is rejected on a span where `z_hop`'s lowering
move would violate a `monotonic_z` contract (a new `monotonic-z` error). Contracts come from the
`--profile` (a profile maps to contracts via §2); with no profile the gate has no machine contracts and
only the always-on structural invariants (`finite`, `bead`, `arc-radius`, `orientation-not-unit`) can
reject a span, so a stderr warning is printed. `travel-extrudes` left that list when it became a warning
(§2), which costs the gate nothing: no pipeline pass can turn a clean segment into a depositing travel
(`z_hop` inserts travels at `volume = 0`, `merge_collinear` only combines segments that agree on
the flag), and on imported G-code the rule already fires *before* the rewrite, so it was never a *new*
rule there either. The legacy ungated `--optimize` / `--optimize --reorder-travel` flags are unchanged and
run the geometry / aggressive pipelines without the gate. `max` and `--optimize --reorder-travel` refuse CNC
programs ([`14`](14-known-limitations.md#rewriting-an-existing-program)).

### 3.5 `explain --json` → `ExplainBundle`

`dry explain` assembles an **offline LLM-explanation bundle**: it runs `trace`, `forensics` and `verify`
internally and emits `{ file, profile, profiled, reports: { trace, forensics, verify }, prompt }`. The
three `reports` are the existing `TraceReport` / `ForensicsReport` / `ReviewReport` verbatim (so each
still validates against its own `$def`); `prompt` is a deterministic, curated instruction block. The
engine never calls an LLM — the bundle is the input you (or an agent/MCP) hand to one. The prompt's hard
rule: every suggested change is a hypothesis that must be re-verified with `dry verify` / `review-gcode`
before it is trusted. Markdown is the default output; `--json` emits this envelope. The schema `$def` is
`ExplainBundle`; the golden lives at `conformance/reports/explain/explain.json`.

### 3.6 `explain --llm --json` → online analysis response

`dry explain --llm --model <id>` calls Claude directly and closes the loop: it classifies the model's
recommendations as executable (re-check under verifier contracts) or advisory (human decision / slicer
rework), applies the executable ones, re-simulates and re-verifies, and reports measured before/after
results. The `--json` envelope is:

```json
{
  "meta": { "file": "part.gcode", "model": "claude-sonnet-4-6", "profiled": true },
  "analysis": {
    "summary": "…",
    "time_analysis": "…",
    "risks": "…"
  },
  "recommendations": [
    {
      "title": "…",
      "rationale": "…",
      "expected_effect": "…",
      "priority": 1,
      "action_kind": "rewrite",
      "mode": "balanced",
      "field": null,
      "value": null
    }
  ],
  "advisories": [{ "title": "…", "reason": "…" }],
  "results": [
    {
      "title": "…",
      "result": {
        "action": "rewrite-gcode --mode balanced",
        "before": { "total_time_s": 120.5, "max_flow_mm3_s": 8.2, "findings": 0, "error_count": 0 },
        "after":  { "total_time_s": 110.3, "max_flow_mm3_s": 7.9, "findings": 0, "error_count": 0 },
        "verdict": "improved",
        "note": "time 120.5s -> 110.3s, peak flow 8.20 -> 7.90 mm3/s"
      }
    }
  ],
  "usage": {
    "input_tokens": 1234,
    "output_tokens": 567
  },
  "cost_usd": 0.0042
}
```

**Key difference from `ExplainBundle`:** this envelope is **not drift-gated** — model output is
non-deterministic, so results are advisory and must be reviewed. The deterministic sub-parts (`trace`,
`forensics`, `verify` run inside `--llm`) stay gated; the verifier is the gate for any applied rewrite.
The cost readout (optional, per-model pricing tables in `dry-llm`) is informational only and prints to
stderr alongside token counts.

### 3.7 `compare --json` → `CompareDelta`

`dry compare` runs `trace`, `forensics` and `verify` on two G-code files and reports the forensic
delta: side-by-side metrics, changed settings, and added/removed safety findings. The output is
deterministic, reproducible and golden-tested (like `explain` offline). The schema is:

```json
{
  "slicer": { "before": "Cura", "after": "PrusaSlicer" },
  "time": {
    "total": { "before": 120.5, "after": 110.3, "abs": -10.2, "pct": -8.46 },
    "print": { "before": 110.2, "after": 100.0, "abs": -10.2, "pct": -9.26 },
    "travel": { "before": 10.3, "after": 10.3, "abs": 0.0, "pct": null }
  },
  "peak_flow_mm3_s": { "before": 8.2, "after": 7.9, "abs": -0.3, "pct": -3.66 },
  "layer_count": { "before": 100.0, "after": 100.0, "abs": 0.0, "pct": null },
  "travel_distance_mm": { "before": 2100.0, "after": 2050.0, "abs": -50.0, "pct": -2.38 },
  "retractions": { "before": 45.0, "after": 42.0, "abs": -3.0, "pct": -6.67 },
  "settings": [
    { "field": "declared.layer_height_mm", "before": "0.2", "after": "0.15" },
    { "field": "seam.strategy", "before": "aligned", "after": "scattered" }
  ],
  "findings": {
    "before_count": 2,
    "after_count": 1,
    "added": ["max-flow@2450"],
    "removed": ["speed@1020"]
  }
}
```

`slicer` is `null` when the slicer is unchanged. Each numeric metric is a `ScalarDelta` with
`before`, `after`, `abs` (absolute change), and `pct` (percent change, `null` when `before == 0`).
`settings` lists only the fields that changed (declared and inferred forensics settings). `findings`
keyed as `"<rule>@<source_line>"` so a finding that moved lines reads as removed+added rather than
silently unchanged. The delta itself is **drift-gated** — golden-tested against the engine. The schema
`$def` is `CompareDelta`; the golden lives at `conformance/reports/compare/expected.json`, generated
from the two committed fixtures beside it.

### 3.8 `compare --llm --json` → narrative over the delta

`dry compare --llm --model <id>` calls Claude directly to analyze the forensic delta and produce a
narrative. The `--json` envelope is:

```json
{
  "delta": { … },
  "narrative": {
    "summary": "Layer height reduced, flow optimized, retractions decreased.",
    "what_changed": "Layer height from 0.2mm to 0.15mm. Flow peak capped by retraction discipline. …",
    "why_it_matters": "Finer layers improve surface finish and geometric accuracy. Lower flow reduces nozzle …",
    "better": "b",
    "better_rationale": "B prints 8.5% faster with tighter geometry and lower risk of stringing."
  },
  "usage": {
    "input_tokens": 2048,
    "output_tokens": 512
  },
  "cost_usd": 0.0091
}
```

`delta` is the full `CompareDelta` from §3.7 (deterministic, drift-gated). `narrative` holds the
model's five-field analysis: a summary, what changed, why it matters, which file is better
(`better` is one of `"a"`, `"b"`, or `"either"`), and the
rationale for that judgment. Token usage and cost (optional, `null` for unknown-pricing models) are
informational. **This envelope is NOT drift-gated** — model output is non-deterministic, so it is
advisory only. Use it to understand the forensic delta qualitatively; apply any measured improvements
only after manual review.

### 3.9 `ReviewBatch` — one envelope over many files

The batch envelope is a committed wire shape (`$def` `ReviewBatch`, golden
`conformance/reports/review_batch/review-batch.json`) built by `dry_core::ReviewBatch::build` and emitted
by `dry review-batch FILES… [--files-from FILE|-] [--profile P] [--json] [--out FILE]` (see
[`15-cli-cookbook.md`](15-cli-cookbook.md)).

```json
{
  "files_total": 3,
  "files_passed": 1,
  "files_failed": 1,
  "files_errored": 1,
  "profile": "voron24-abs",
  "findings_by_rule": [ { "rule": "max-flow", "errors": 2, "warnings": 0, "files": 1 } ],
  "results": [
    { "file": "a.gcode", "status": "passed", "review": { … } },
    { "file": "c.gcode", "status": "errored", "error": "cannot import: unsupported word at line 12" }
  ]
}
```

- Each entry **nests an unmodified `ReviewReport`** (§3.2) — a batch entry and a single-file review are
  the same document, so no consumer needs a second shape.
- `status` is `passed` (inspected, `error_count == 0` — warnings do not fail a file, the same rule
  `review-gcode`'s exit code uses), `failed` (inspected, at least one error-severity finding) or
  `errored` (**could not be inspected at all**). Exactly one of `review` / `error` is present, and the
  pairing with `status` is enforced by the schema rather than only promised here: the `BatchFileResult`
  `$def` is a `oneOf` over *inspected* (`passed`/`failed` with a `review`, no `error`) and *not
  inspected* (`errored` with an `error`, no `review`), so a document carrying both, neither, or the
  wrong `status` for its payload fails validation.
- `errored` is a third verdict rather than a failure on purpose: an incomplete batch is neither a pass
  nor a trustworthy gate, and "do not trust this verdict" is a different fact from "this file is unsafe".
- `results` is in input order with no dedup; `findings_by_rule` is ascending by rule id (derived from a
  `BTreeMap`), so two runs over the same inputs diff cleanly. `files` counts files carrying the rule at
  least once — a rule twice in one file is one file and two findings.
- The licence is stamped **once**, on the envelope; nested reports carry no stamp.

**Exit codes:** `0` every file inspected and passed; `1` every file inspected, at least one `failed`;
`2` at least one file `errored` (or a usage error) — `2` outranks `1`, because an incomplete batch is
neither a pass nor a trustworthy gate. `--files-from FILE` reads newline-separated paths (`-` for
stdin), appended after any positional paths — the point being a fleet that exceeds `ARG_MAX`. No dedup
and no per-flag contract overrides: a fleet gates against a `--profile`; one-off limit tweaks are
`review-gcode`'s job.

<!-- docs-gen:end profiles-reports-core -->
## 4. Stability & conformance

- The profile schema, the rule catalog, and the report schemas are the public contract.
- Golden reports under `conformance/reports/` are generated from engine seeds that exercise **every** rule
  id and drift-gated by `crates/core/tests/report_goldens.rs`.
- `tools/validate_reports.py` independently re-validates every golden report and example profile against
  the published schemas (no `dry-core`), in the `spec-vectors` CI job.
