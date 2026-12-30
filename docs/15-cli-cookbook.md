# Dry CLI cookbook

Copy-pasteable recipes for every `dry` command, each run against a committed input so you can reproduce
it from a fresh checkout. Two inputs are used throughout:

- **`conformance/gcode/square.json`** — a Dry IR file (the `inspect`/`simulate`/`emit`/`optimize`/`verify`/`pack` group operate on IR).
- **`examples/part.gcode`** — a small slicer-style g-code file (the `import-gcode`/`review-gcode`/`trace-gcode`/`rewrite-gcode` group operate on g-code).

Build the CLI once: `cargo build --release -p dry-cli` (binary at `target/release/dry`), or use a
released binary from the [v0.x GitHub Releases](https://github.com/dmytro-yemelianov/dry/releases).

> Handed raw g-code to an IR command by mistake? Dry tells you:
> `dry emit part.gcode` → *"… looks like raw G-code … use `dry import-gcode` / `review-gcode` instead."*

## Working on Dry IR

### `inspect` — quick summary
```sh
dry inspect conformance/gcode/square.json
#   segments:  5 (4 moves with length)
#   time:      2.4s (print 2.4s, travel 0.0s)
#   material:  1.9956mm filament, 4.800mm^3 deposited
```

### `simulate` — metrics (human or `--json`)
```sh
dry simulate conformance/gcode/square.json --json
# { "total_time_s": 2.4, "print_time_s": 2.4, … "segment_count": 4, "max_flow_rate": … }
```

### `emit` — motion g-code
```sh
dry emit conformance/gcode/square.json
# G1 F1000 X0 Y0 Z0.2 E0
# G1 X10 E0.498902
# G1 Y10 E0.498902
# …
```
Flags: `--absolute-e`, `-o FILE`. The output is 3-axis; `--five-axis` is
[disabled](14-known-limitations.md#disabled-outputs) for G-code.

### `optimize` — merge collinear moves
```sh
dry optimize conformance/gcode/square.json
# optimize: … 5 → 5 segments (+0); … volume 4.8000mm^3 (Δ0.00e0) …
```
A square has no collinear moves to merge, so it comes back unchanged.
Add `--reorder-travel` to also reorder independent extrusion runs, but not on the IR of a CNC program: it raises
the cuts by 0.4 mm. `-o FILE` writes the optimized IR.

### `verify` — machine-safety contracts (exit 1 on errors)
```sh
dry verify conformance/gcode/square.json --bounds 0,5,0,5,0,5
#   [Error] bounds seg 1: X = 10 is outside the build volume [0, 5]
```
Flags: `--profile P.json`, `--max-flow`, `--monotonic-z`, `--min-temp`, `--speed-range min,max`, `--json`.
The rule catalog + severities are in [`11-profiles-and-reports.md`](11-profiles-and-reports.md).

### `pack` / `unpack` — IR ⇆ `DRY1` binary (lossless)
```sh
dry pack conformance/gcode/square.json -o square.dry   # → square.dry (125 bytes)
dry unpack square.dry                                   # → {"version":0,"segments":[…]}
```

## Generating CAM toolpaths (CNC)

### `generate pocket` — CNC pocket → RS-274

Contour-parallel clearing of a rectangular or circular pocket (`--cut-mode pocket`), or a single boundary
contour (`--cut-mode profile`), written as resolved Dry IR — then verified and emitted as a framed RS-274
program. The program frame (units/plane/distance mode, WCS, tool change, spindle, program end) comes
from the profile's `machine.cnc` block; without a profile carrying it, `emit --format rs274` emits bare
motion, which a controller will happily run under whatever modal state it is already in — units, work
offset, plane and spindle are then whatever the previous program left behind.

`cnc.json` (the minimum; the committed
[`spec/examples/profiles/mill-3axis-rs274.json`](../spec/examples/profiles/mill-3axis-rs274.json) adds a
build volume, a feedrate range and `coolant`, and the field table is in
[`11-profiles-and-reports.md`](11-profiles-and-reports.md) §1):
```json
{
  "version": 1,
  "firmware": { "flavor": "rs274" },
  "machine": { "cnc": { "wcs": 54, "tool": 1, "spindle_rpm": 10000 } }
}
```

```sh
dry generate pocket --shape rect --x 0 --y 0 --width 60 --height 40 \
  --tool-diameter 6 --depth 5 --depth-per-pass 2.5 -o pocket.json
dry verify pocket.json
#   verify: pocket.json — OK (no findings)
dry emit pocket.json --format rs274 --profile cnc.json
# G21 G17 G90
# G54
# T1 M6
# S10000 M3
# G0 F8000 Z5
# G0 X21 Y20
# G1 F100 Z-2.5
# G1 F300 X39
# …
# G0 F8000 Z5
# M5
# M30
```

Flags: `--shape rect|circle` (with `--x/--y/--width/--height` or `--cx/--cy/--radius`), `--cut-mode
pocket|profile`, `--tool-diameter`, `--stepover` (fraction of the tool diameter in (0, 1], default
`0.5`; rectangular pockets clamp the resulting ring inset to ≈`0.854·d`, the largest inset that
still clears the corners), `--depth`, `--depth-per-pass`, `--z-top`, `--safe-z`, `--cut-feed`, `--plunge-feed`,
`--profile P.json`, `-o FILE`.

Safety limits: a job is bounded to 100,000 total passes (depth passes × rings for a pocket, depth
passes for a profile), so a tool diameter or depth-per-pass small enough to run away is rejected
rather than generated. Degenerate fits are rejected too — a tool that exactly fills the pocket in
both directions, or leaves a cutting region below the emission resolution, would otherwise produce a
program that plunges and retracts without cutting. A tool that fills exactly one direction is a
slot, and is cut normally.

That exact program is frozen as `conformance/reports/cnc/pocket-rect-rs274.ngc` and drift-gated by
`crates/core/tests/cnc_pocket_e2e.rs` (regenerate with `UPDATE_GOLDEN=1 cargo test -p dry-core --test
cnc_pocket_e2e`). It has **not** been validated against a physical controller — see
[`16-support-matrix.md`](16-support-matrix.md).

## Working with Klipper configurations

### `import-printer-cfg` — Klipper `printer.cfg` → Dry profile

```sh
dry import-printer-cfg ~/.config/klipper/printer.cfg --name voron24-abs
# warning: machine.kinematics.max_acceleration_mm_s2 — … (optional; OK to omit if not in config)
# { "version": 1, "name": "voron24-abs", "firmware": { "flavor": "klipper" }, … }
```

Use `--out PROFILE.json` to write the derived profile to a file instead of stdout. The importer maps
Klipper fields to a Dry profile: `max_accel` and `square_corner_velocity` → `machine.kinematics`,
`position_max` (all three axes required) → `machine.build_volume`, `filament_diameter` /
`min_extrude_temp` / `firmware_retraction` / `nozzle_diameter` → material and process defaults. Warnings
(to stderr) flag every omitted or lossy field: `feedrate_range` is absent; `max_volumetric_flow` can be
added manually from hotend calibration; `input_shaper` and `pressure_advance` are deferred.

**Typical workflow** — import the config, then review and optimize existing G-code with the new profile:

```sh
dry import-printer-cfg printer.cfg --out voron.json
dry review-gcode sliced.gcode --profile voron.json          # diagnose
dry rewrite-gcode sliced.gcode --profile voron.json --mode balanced -o rewritten.gcode  # optimize for the printer's dynamics
```

## Working with the hosted printer graph

### `printer search` — filter compatible printers

```sh
dry printer search voron \
  --firmware klipper --kinematics corexy \
  --material ABS --nozzle 0.4 \
  --build-x 300 --build-y 300 --build-z 250
```

Repeat `--vendor`, `--firmware`, `--kinematics`, `--material`, `--macro`, or
`--hardware-category` to add accepted values. Add `--json` for the full paginated GraphQL result.

### `printer inspect` — traverse capabilities and artifacts

```sh
dry printer inspect voron-2.4-350-klipper --version 0.1.0
dry printer inspect voron-2.4-350-klipper --json
```

### `printer resolve` — download a verified runtime profile

```sh
dry printer resolve voron-2.4-350-klipper \
  --version 0.1.0 \
  --material dry:material/abs \
  --nozzle 0.4 \
  --out voron-abs-0.4.json

dry review-gcode sliced.gcode --profile voron-abs-0.4.json
```

The download is accepted only when its SHA-256 matches the graph response. All three commands use
`https://api.dry.yemelianov.dev` by default; `--source` selects a local or private compatible registry.

## Working on slicer g-code

### `import-gcode` — g-code → Dry IR JSON
```sh
dry import-gcode examples/part.gcode --line-width 0.45 --layer-height 0.2
# {"version":0,"meta":{"generator":"dry gcode importer",…},"segments":[ … ]}
```
Pass `--profile P.json` to supply import defaults; `-o FILE` to write. Commands the IR has no place for
(`M8`, a canned cycle, a tool offset) are listed on stderr: a program emitted from the IR
[lacks them](14-known-limitations.md#emitting-an-imported-program). A `note:` there names the first line whose
filament rests on a [mode of `E` that the file does not state](14-known-limitations.md#rewriting-an-existing-program).

### `review-gcode` — metrics + safety findings with source lines
```sh
dry review-gcode examples/part.gcode --bounds 0,250,0,250,0,250 --max-flow 15
#   segments:  7 (5 moves with length)
#   peak flow: 1.92mm^3/s
#   verify:    OK (no findings)
```
Add `--json` for a structured `ReviewReport` (findings carry `source_line`); `--profile P.json` to load
limits + import defaults.

### `trace-gcode` — windowed motion/time-series JSON
```sh
dry trace-gcode examples/part.gcode --window-s 5
# { "file":"examples/part.gcode", "trace": { "window_s":5.0, "segment_count":7, … "windows":[…] } }
```
Each window carries its segment range and source-line range — see [`13`](13-performance-and-scale.md) for the streaming model.

Add `--analytics` for layer linkage (`trace.layers`) plus higher-level statistics (`trace.analytics`):
percentiles over segment/window/layer populations, `travel_time_ratio`, and a flow-outlier window list
(an observation, never a gate — see [`11`](11-profiles-and-reports.md#33-trace-gcode--tracereport)):
```sh
dry trace-gcode examples/sliced-sample.gcode --window-s 1 --analytics
dry trace-gcode examples/sliced-sample.gcode --analytics --flow-outlier-k 3.0   # default k is 2.0
```
`--format csv` / `--format layers-csv` print the two tabular relations instead of JSON — one row per
window, or one row per layer (`layers-csv` implies `--analytics`, since analytics is the only producer of
layer rows):
```sh
dry trace-gcode examples/sliced-sample.gcode --format csv > windows.csv
dry trace-gcode examples/sliced-sample.gcode --format layers-csv > layers.csv
```
`--flow-outlier-k` without `--analytics` (or `--format layers-csv`) is a usage error (exit 2).

### `review-batch` — batch review with a per-file + aggregate report
```sh
dry review-batch a.gcode b.gcode c.gcode --profile voron24-abs.json
#   PASS   a.gcode     ...
#   FAIL   b.gcode     ... 2 error(s), 1 warning(s)
#   ERROR  c.gcode     cannot import: unsupported word at line 12
#   --
#   3 file(s): 1 passed, 1 failed, 1 errored
#   by rule: max-flow 2 error(s) in 1 file(s)
```
`--json` emits the `ReviewBatch` envelope (each entry nests an unmodified `ReviewReport` — the same
document `review-gcode --json` prints for one file); `--out FILE` writes the report to a file instead of
stdout. A 50k-file farm exceeds `ARG_MAX`, so paths can also come from a file (`-` for stdin), appended
after any positional paths:
```sh
find . -name '*.gcode' > files.txt
dry review-batch --files-from files.txt --profile voron24-abs.json --json
```
Unlike `review-gcode`, an unreadable/unimportable file does **not** abort the run — it becomes an
`errored` result and every other file is still reviewed. Exit `0` if every file passed, `1` if every file
was inspected and at least one has an error-severity finding, `2` if at least one file could not be
inspected at all (or on a usage error) — `2` outranks `1`, because an incomplete batch is neither a pass
nor a trustworthy gate. There are no per-flag contract overrides (a fleet gates against a `--profile`;
one-off limit tweaks are `review-gcode`'s job).

### `forensics-gcode` — infer slicer behavior (explainable)

```sh
dry forensics-gcode examples/sliced-sample.gcode
#   slicer:    Cura
#   layers:    2 (height ~0.200mm)
#   line width: ~0.481mm (inferred)
#   features:
#     outer-wall      8 segs, 160.0mm, 1200-1200 mm/min, peak 1.92 mm³/s [from-comment]
#     infill          2 segs, 45.3mm, 1800-1800 mm/min, peak 1.91 mm³/s [from-comment]
#   travel:    6 moves, 31.3mm, 0 retractions
```

Add `--json` for the full `ForensicsReport`. Every derived fact carries a **confidence** tag —
`from-comment` (a slicer marker / config value), `measured`, or `inferred` (a geometry estimate) — so a
guess is never presented as a measurement. When a PrusaSlicer-family **config block** is present, Dry also
reports the **declared settings** (`layer_height`, `extrusion_width`, `fill_angle`, density), an inferred
**infill angle** (from the geometry), and a recovered **extrusion multiplier**:

```sh
dry forensics-gcode examples/sliced-prusa-sample.gcode
#   slicer:    PrusaSlicer
#   extrusion×: ~1.101 (inferred)
#   infill angle: 45° (inferred)
#   declared:  width Some(0.45)mm, infill Some(45.0)°, density Some("20%") (from-comment)
```

It also infers, from geometry, the **infill spacing** (perpendicular gap between parallel lines, with a
regularity note), a **seam-strategy hint** (clustering of outer-wall loop starts → `aligned` /
`clustered` / `scattered`), and a **travel-strategy hint** (z-hop usage + retraction discipline →
`retract-on-travel` / `combing-likely` / `mixed`, with `+ z-hop`). Slicer feature markers (`;TYPE:` /
`; FEATURE:`) are used when present; marker-less files degrade gracefully. See
[`16-support-matrix.md`](16-support-matrix.md).

### `rewrite-gcode` — re-emit motion, preserve non-motion lines
```sh
dry rewrite-gcode examples/part.gcode -o normalized.gcode
dry rewrite-gcode examples/part.gcode --optimize -o optimized.gcode
```
Comments, temperature and other non-motion lines are kept in place; only motion is re-emitted. A
`G1`/`G2`/`G3` stays a feed move. After a line that may move the machine (`G28`, `G92`, a tool change, an
unknown command) every axis is stated again, and units and modes are put back for the lines that are
kept. A move that is not plain motion (`Z-1 M8`, a hole of a canned cycle, a `G18` arc) or starts from a
position the file does not establish is copied as it is, and the command prints how many
([details](14-known-limitations.md#rewriting-an-existing-program)). Add
`--reorder-travel` to `--optimize` to reorder extrusion runs (changes print order). For CNC programs use
`--mode safe`: `--mode max` and `--optimize --reorder-travel` refuse them, because they would raise the cuts.
No mode fits arcs: that pass is
[disabled](14-known-limitations.md#disabled-outputs).

### `explain` — an offline LLM-explanation bundle
```sh
dry explain examples/sliced-prusa-sample.gcode                      # Markdown briefing to stdout
dry explain examples/part.gcode \
  --profile spec/examples/profiles/voron-abs-klipper.json               # gate verify with a profile
dry explain examples/part.gcode --json --out bundle.json            # structured ExplainBundle
```
`explain` runs `trace`, `forensics` and `verify` internally and assembles the facts plus a curated
prompt into a single, self-contained bundle you paste into Claude (or hand to an agent / MCP). The
engine never calls an LLM — the bundle is deterministic and reproducible. The prompt asks the model to
explain *what the print is, why it's slow, and what's risky*, and to propose changes — under a hard
guardrail that **any** suggested change is a hypothesis that must be re-checked with `dry verify` /
`dry review-gcode` before it's trusted. Markdown by default; `--json` emits the `ExplainBundle`
(`docs/11` §3.5). Works best with a frontier model — Claude Opus 4.8 (`claude-opus-4-8`).

### `explain --llm` — online closed loop
```sh
ANTHROPIC_API_KEY=… dry explain examples/part.gcode --llm --model claude-sonnet-4-6 \
  --profile spec/examples/profiles/voron-abs-klipper.json
```
The online `--llm` path calls Claude directly: assembles the bundle, gets recommendations, classifies
them (executable vs advisory), **applies** the executable ones to the imported g-code, re-traces and
re-verifies, and reports the measured before/after improvements with a gate verdict. Requires
`ANTHROPIC_API_KEY` and `--model <id>` (e.g. `--model claude-sonnet-4-6`). Cost estimate prints to
stderr. Add `--max-applies <N>` (default 4) to cap how many executable recommendations are applied
(highest priority first). Advisory suggestions (re-slice-only, not verifiable without the slicer) are
marked unverified and reported for manual application in your slicer.

To produce the improved g-code as a file, use `dry rewrite-gcode --mode <winner>` after reviewing
the recommendations. `explain` is an **analyst** — it measures and recommends; `rewrite-gcode` is the
**producer** that materializes the winner. Markdown by default; `--json` emits a structured envelope
(`docs/11` §3.6) with `{meta, analysis, recommendations, results, usage, cost_usd}` that is **not**
drift-gated (model output is non-deterministic), unlike the deterministic offline `ExplainBundle`.

### `compare` — forensic delta between two G-code files
```sh
dry compare examples/sliced-sample.gcode examples/sliced-prusa-sample.gcode         # Markdown delta (A → B)
dry compare examples/sliced-sample.gcode examples/sliced-prusa-sample.gcode --json  # structured CompareDelta
```
`compare` runs `trace`, `forensics` and `verify` on both files and reports the side-by-side
differences: time/flow metrics (with deltas and percent changes), slicer detection, declared and
inferred settings that changed, and safety findings added/removed. The delta is deterministic,
reproducible and golden-tested (`conformance/reports/compare/`). Supports the same import flags as
`explain` (`--profile`, `--filament-diameter`, `--line-width`, `--layer-height`, `--window-s`). Markdown by default;
`--json` emits the structured `CompareDelta` schema (`docs/11` §3.7).

Add `--llm --model <id>` to call Claude directly and get a narrative analysis:
```sh
ANTHROPIC_API_KEY=… dry compare examples/sliced-sample.gcode examples/sliced-prusa-sample.gcode \
  --llm --model claude-sonnet-4-6
```
The online path assembles the offline delta, calls Claude for a narrative ("what changed, why it
matters, which is better"), and reports token usage and cost estimate to stderr. Requires
`ANTHROPIC_API_KEY` and `--model <id>`. The narrative is advisory and non-deterministic; the delta
itself stays gated. Use `--json` to emit the full envelope (`docs/11` §3.8) with
`{delta, narrative, usage, cost_usd}` (not drift-gated, unlike the deterministic offline delta).

### `upload` — verify gate then upload to Moonraker
```sh
dry review-gcode examples/part.gcode --profile spec/examples/profiles/voron-abs-klipper.json
dry upload examples/part.gcode --moonraker http://voron.local \
  --api-key-env MOONRAKER_API_KEY \
  --profile spec/examples/profiles/voron-abs-klipper.json
```

Dry runs its verify gate on the file before upload:

- **Accept** (0 errors, 0 warnings) → upload the g-code, optionally start the print.
- **Warn** (0 errors, ≥1 warning) → an upload-only request may proceed; an `--print` request is rejected
  before upload unless `--force` overrides. So is one for a file whose filament rests on a
  [mode of `E` that it does not state](14-known-limitations.md#rewriting-an-existing-program).
- **Reject** (≥1 error) → no upload, exit 1, unless `--force` overrides.

Upload requires a Moonraker host (`--moonraker <url>`), an optional API key (default env var
`MOONRAKER_API_KEY`; may be empty for trusted-client setups), and optional post-upload actions. Every
request has a 120-second timeout by default; change it with `--timeout-s`.

```sh
# Review first, then upload under a profile
dry upload examples/part.gcode --moonraker http://voron.local \
  --profile spec/examples/profiles/voron-abs-klipper.json

# Rewrite (safe/balanced/max) the g-code before uploading
dry upload examples/part.gcode --moonraker http://voron.local --rewrite balanced

# Upload and start the print immediately (a profile and a clean gate are required)
dry upload examples/part.gcode --moonraker http://voron.local \
  --profile profiles/voron.json --print

# Override the gate (warn → upload, reject → upload)
dry upload examples/part.gcode --moonraker http://voron.local --force

# Rewrite + profile + print workflow
dry upload examples/part.gcode --moonraker http://voron.local \
  --profile spec/examples/profiles/voron-abs-klipper.json \
  --rewrite balanced --print
```

The `--rewrite` mode works as in `rewrite-gcode --mode`: `safe` (collinear merge), `balanced`
(+ adaptive junction/curvature speed), `max` (+ coasting, travel reorder, z-hop). Rewritten bytes are
uploaded under the source filename.

Gate severity and contract flags follow the profile and CLI overrides from `review-gcode` and
`verify`:

```sh
dry upload examples/part.gcode --moonraker http://voron.local \
  --profile spec/examples/profiles/voron-abs-klipper.json \
  --bounds 0,250,0,250,0,250 \
  --max-flow 15 \
  --monotonic-z \
  --min-temp 190 \
  --speed-range 10,300
```

Use `--json` to emit a structured upload response (host status, file path, print start outcome if
requested). Use `--print` without `--force` only with a profile and when the gate accepts (0 errors, 0
warnings). The check happens before upload, so a rejected auto-print request does not leave an
unreviewed file on the printer. `--force --print` is an explicit override. The `dry-moonraker` crate is
the only printer-network code; `dry-core` stays pure.

## Working with the SDKs (Python, TypeScript, Wasm)

### Kinematic limits in the SDKs

The Python (`dry.verify()`), TypeScript (`verify()`), and Wasm (`verify_json()`) SDKs accept an
optional kinematic-limits parameter: a JSON string of `{"max_acceleration_mm_s2": 3000,
"max_junction_velocity_mm_s": 10}` (empty string or `null` → no kinematic checks). When supplied, the
verifier fires the `peak-acceleration` and `junction-velocity` rules (see `docs/11` §2).

Similarly, `resolve_balanced_ir()` and `resolve_verify()` (both on Python, TypeScript, and Wasm) accept a
trailing `kinematics_json` parameter that shapes the `balanced` rewrite mode to respect the printer's
motion envelope: arc/junction speed limiting based on the acceleration and square-corner velocity.

Example (TypeScript):

```ts
const kinematics = JSON.stringify({
  max_acceleration_mm_s2: 3000,
  max_junction_velocity_mm_s: 10
});
const balanced_ir = dry.resolveBalancedIr(ops, resolve_params, kinematics);
const report = dry.verify(balanced_ir, kinematics);
```
