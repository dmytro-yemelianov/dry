# Support matrix

> What is shown for printers today is what [`tools/stage1_gates.py`](../tools/stage1_gates.py) prints: of the six gates of
> stage 1, 1, 2, 3 and 5 hold for the files that `dry compile` writes, and 4 and 6 are not built. Nothing has been printed
> yet. Most of the matrix below predates this.

What Dry supports today and at what level. This is the "what you can rely on" companion to
[`14-known-limitations.md`](14-known-limitations.md) (the caveats) and
[`09-customer-readiness.md`](09-customer-readiness.md) (the segment fit).

**Levels:** **Supported** = covered by conformance gates / tests and intended for use · **Experimental** =
present and usable, but not gated for production · **Out of scope** = not provided · **Disabled** = refuses to
run, because its output was wrong.

**Frozen** areas get no work until the owner reopens them, so known defects stay
([`findings.md`](findings.md)). Frozen: CNC, laser, plasma, robots, 5-axis, lathe, TPMS, Studio, the hosted
service, the licence issuer.

## Firmware / dialects (g-code emission & import)

| Flavor | Emit | Import / review / trace / rewrite | Level |
|---|---|---|---|
| Marlin | ✅ | ✅ | Supported |
| Klipper | ✅ | ✅ | Supported |
| Duet | ✅ | ✅ | Supported |
| Other firmware | falls back to Marlin-style | best-effort | Experimental |

“Supported” import means the documented motion/state subset is modeled and conformance-tested.
Firmware commands outside that subset are preserved and surfaced as `unmodeled-gcode` warnings for
manual review; they are not silently treated as motion. This holds for vendor commands whose
parameters are not g-code words at all — barewords, quoted strings, base64 — so stock Bambu Lab and
Prusa start g-code imports (`docs/14-known-limitations.md` states what still fails loudly).

## File formats

| Format | Read | Write | Level |
|---|---|---|---|
| Dry IR JSON | ✅ | ✅ | Supported (spec: [`10`](10-dry-ir-v0-spec.md)) |
| `DRY0` (columnar binary) | ✅ | ✅ | Supported |
| `DRY1` (chunked streaming binary) | ✅ | ✅ | Supported (the bounded-memory path) |
| Slicer g-code | ✅ (import) | ✅ (emit / rewrite) | Supported (Marlin/Klipper/Duet) |
| Profiles (v1 JSON) | ✅ | — | Supported (spec: [`11`](11-profiles-and-reports.md)) |
| 3MF Toolpath (XML) | ✅ (import) | ✅ (export) | Experimental (core API only; documented lossiness) |
| STEP-NC (XML sidecar) | — | ✅ (`emit --step-nc`) | Experimental (schema-light; no XSD validation; motion transcription, not machining intent) |
| Mesh | — | — | Out of scope |

## Targets

| Target | Level |
|---|---|
| FFF g-code (3-axis) | Supported |
| Complete printer file (`dry compile`) for Klipper, Marlin and Duet: the start of the profile, modes, nozzle temperature, fan, motion, the end of the profile, and a picture | Experimental (read back before it is written, and run through Klipper in CI; not printed yet. What it refuses and takes for granted: [`14`](14-known-limitations.md#writing-a-complete-file)) |
| 5-axis G-code (rotary words) | Disabled, frozen (B/C and A/C: X, Y and Z are wrong wherever the tool is tilted; A/B: the sign of `A` is wrong; use 3-axis output, #386) |
| Non-planar toolframe in the IR | Experimental, frozen (no kinematics/collision validation) |
| Lathe facing and turning (`dry generate lathe-facing`, `lathe-turning`) | Disabled, frozen (every cut came out as a `G0` rapid, #386) |
| Pocket with `--helical-entry true` | Disabled, frozen (the helix cuts into the wall; use the plain entry, #386) |
| TPMS infill (`dry generate tpms`) | Experimental, frozen |
| CNC RS-274 (`emit --format rs274`) | Experimental, frozen (rect/circle pocket+profile via `dry generate pocket`; RS-274 program frame from `machine.cnc`, which is the *only* way it commands the spindle — a per-segment `power` channel is refused, not merged; not validated against a physical controller) |
| GRBL (`emit --format grbl`) | Experimental, frozen (dialect scaffolding: word emission + Dry-parser round-trip only; `dry generate pocket` output emits as bare motion with no program frame. The one flavor that renders the per-segment spindle/laser `power` channel, as modal `S` with `M3`/`M5`; never validated against a real controller) |
| KRL robot (`emit --format robot-krl`) | Experimental, frozen (dialect scaffolding: word emission + Dry-parser round-trip only; no program frame, and no rendering for the spindle/laser `power` channel — a toolpath carrying it is refused; never validated against a real controller) |
| GRBL laser mode (`emit_grbl_laser`, core API) | Prototype (renders `M3`/`M4`/`M5` and scaled `S`; core API only — no CLI flag, no emit flavor, no conformance golden, never on a controller) |
| Plasma / waterjet (`emit_plasma_waterjet`, core API) | Prototype (pierce dwell, torch on/off, tangential lead-in/lead-out; core API only — no CLI flag, no emit flavor, no conformance golden, never on a controller) |
| RS-274 canned cycles (`DrillCycle`, `PeckDrillCycle`, core API) | Prototype (`G81`/`G83` blocks; core API only — not reachable from `emit --format rs274`, no conformance golden) |

## Platforms (release artifacts)

| Artifact | Platforms | Level |
|---|---|---|
| CLI binaries | linux x86_64, macOS aarch64 + x86_64, Windows x86_64 | Supported |
| Python wheels | manylinux x86_64, macOS arm64, Windows amd64 (cp39-abi3); sdist elsewhere | Supported |
| npm package (`@dry/sdk`, not published: build from source) | any Node 18+ (wasm engine) | Supported |
| Browser / wasm demo | modern browsers | Experimental |
| Studio (web app) | modern browsers | Experimental, frozen |
| Local MCP server (`@dry/mcp`, not published: build from source) | Node | Experimental; its safety check and pocket tool are limited or disabled, see below |

See [`12-releasing.md`](12-releasing.md) for install-without-source instructions.

## Outside the CLI and core

| Feature | Level |
|---|---|
| Studio "Download Optimized G-Code" | Disabled, frozen (it held the original lines, #402) |
| Studio export "G-code + macros" | Refused when it would mix M82 with relative E values, or when a loaded file declares neither M82 nor M83 (#402) |
| Studio G-code export of a program with a Panel macro | Refused when a move would be read in another E mode than it was written for, and always for a macro that touches E before a loaded file's moves (#402) |
| Studio purge line and prime blob at the end of a program | Disabled (they drive over the finished part, #402) |
| Studio Macros panel: coasting seam wipe, laser lead-in | Disabled, frozen (relative moves written in absolute mode, #402) |
| Studio Macros panel: Klipper output, the default | Does not load into the program; only the browser console says so |
| `/api/macros` `nozzle_prime_blob` | Experimental |
| `/api/macros` `adaptive_purge_line` | Disabled (retracts 28.8 mm or floods 0.6 mm of travel, depending on the E mode; answers 501, #402) |
| `/api/macros` `coasting_seam_wipe`, `chamber_heatsoak`, `timelapse_park_shutter`, `laser_ramp_leadin` | Disabled (nothing was generated; answers 501, #402) |
| STEP slicing (`dry generate brep`, `slice_step_solid` / `sliceStepSolid`, assemblies and CSG) | Disabled (part placement ignored; other files accepted, #402). Rust callers of `dry_core::BrepSolid` are not covered |
| MCP `dry_verify_safety` | Rejects what it sees; never reports a file as safe (#402) |
| MCP `dry_generate_pocket` | Disabled (cut outside the pocket, #402) |
| MCP `dry_generate_macro` | Disabled (wrong E values or no motion, #402) |
| Fusion 360 post: helical arcs and arcs outside the XY plane | Disabled, frozen (written without Z, #402) |
| FreeCAD module: arc conversion | Disabled, frozen (absolute centres as I and J, #402) |
| FreeCAD module: `spline`, `clothoid`, `bezier`, `polyline` | Disabled, frozen (were dropped, #402) |

## Commercial licensing

The software behavior below is separate from the BUSL-1.1 legal boundary. Evaluation mode is fully
functional for evaluation and for production use that qualifies for the Additional Use Grant; use
beyond one User, one Production Machine, or as a Competing Service requires a commercial license.
The binary does not meter that cap or phone home.

| Feature | Level |
|---|---|
| `dry license activate` / `dry license status`, offline Ed25519 token verification | Supported |
| Eval mode (no license / expired past grace: full functionality, stderr banner, report stamps) | Supported |
| `LicenseStamp` on report envelopes (`verify`, `review-gcode`, `compare`, `explain`, `rewrite-gcode`) | Supported (golden-stable: absent unless a license is active) |
| `dry upload` license gate (refuses without a Valid/Grace license, before any network call) | Supported |
| License-issuer Cloudflare Worker (Lemon Squeezy webhook → signed token → email + D1 audit log) | Experimental (test-mode only; no production key ceremony or live deploy yet) |

## Workflows

| Workflow | Level | Guide |
|---|---|---|
| Authoring: generate → verify → emit (Python/TS) | Supported | [`pilots/authoring.md`](pilots/authoring.md) |
| Post-slicer: review → trace → rewrite (CLI) | Supported | [`pilots/post-slicer-review.md`](pilots/post-slicer-review.md) |
| SDK integration: reproduce a vector | Supported | [`pilots/sdk-integration.md`](pilots/sdk-integration.md) |
| Rewrite a CNC program: `safe`, `balanced`, `--optimize` | Experimental, frozen | [`14-known-limitations.md`](14-known-limitations.md#rewriting-an-existing-program) |
| Rewrite a CNC program: `max`, `--optimize --reorder-travel` | Disabled, frozen (raises every cut by 0.4 mm; use `safe`, #382) | [`14-known-limitations.md`](14-known-limitations.md#rewriting-an-existing-program) |
| Optimize (merge collinear / travel-reorder) | Supported | [`15-cli-cookbook.md`](15-cli-cookbook.md) |
| Arc fitting; ABB RAPID emit | Disabled (unsafe output) | [`14-known-limitations.md`](14-known-limitations.md#disabled-outputs) |
| G-code forensics: slicer detection, feature attribution, layer/estimate | Experimental (first cut) | [`15-cli-cookbook.md`](15-cli-cookbook.md) |
| Forensics: infill angle/spacing, extrusion-multiplier recovery, resonance | Out of scope (planned) | — |

<!-- docs-gen:start supported-profile-matrix -->
## Supported profile matrix

A small, curated set of **supported** machine/material/firmware profiles (authored clean-room — see the
provenance ledger, [`17`](17-provenance-and-licensing.md)) lives under
[`../conformance/profile-matrix/`](../conformance/profile-matrix). Each is schema-valid and drift-gated
through the review pipeline (`crates/core/tests/profile_matrix.rs`), with a committed golden `review.json`.

| Entry | Firmware | Material | Envelope (mm) | Min nozzle |
|---|---|---|---|---|
| `marlin-pla-i3` | Marlin | PLA | 220×220×250 | 190 °C |
| `marlin-petg-i3` | Marlin | PETG | 220×220×250 | 220 °C |
| `klipper-pla-corexy` | Klipper | PLA | 350×350×250 | 190 °C |
| `klipper-abs-corexy` | Klipper | ABS | 350×350×250 | 230 °C |
| `duet-petg-cartesian` | Duet | PETG | 300×300×300 | 220 °C |
| `duet-abs-corexy` | Duet | ABS | 256×256×256 | 230 °C |

The goldens double as a demonstration: reviewing the same 210 °C sample (`examples/part.gcode`) is clean
under the PLA profiles but correctly raises `cold-extrusion` under the PETG/ABS profiles — the
material-temperature contract at work. Use these as starting points; copy and tune for your machine.

<!-- docs-gen:end supported-profile-matrix -->
## Support expectations

Pre-1.0: fixes target the latest release and `main`. Report bugs via GitHub issues; security/safety issues
privately ([`SECURITY.md`](../SECURITY.md)). There is no SLA — pilots should validate output on real
hardware (`verify` enforces only the documented rule catalog).
