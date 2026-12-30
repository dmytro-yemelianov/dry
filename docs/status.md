# Status

At most 60 lines. How to work: [workflow.md](workflow.md).

**Milestone:** core re-verification, for 3-axis printing. Latest release: v0.13.0 (2026-12-28).

**Goal:** Dry can be trusted to check, import and rewrite printer G-code, and a program we did not write
confirms it. Reached when [metrics.md](metrics.md) shows no known, reproduced, open defect and at least 20
slicer files from 3 slicers.

| Card | What | State |
|---|---|---|
| #396 | This process, and CNC deferred in the plan | done, #397 |
| #395 | Klipper reads printer G-code before and after a rewrite, in CI | done, #398 |
| #383 | Verifier: cold extrusion on `G0`, flow on the first move | done, #399 |
| #385 | Import: `M104 S200 T1` changes the active tool | done, #400 |
| #384 | Verifier: `--monotonic-z` looks only at end points | done, #401 |
| #403 | Metrics of the work, and one tool that runs a card | done, #404 |
| #386 | Frozen and deferred features say so, or refuse to run | done, #405 |
| #402 | The same for Studio, the MCP server and the posts | done, #406 |
| #407 | Metrics follow the latest cards and show the trend of open defects | done, #409 |
| #408 | The system in `docs/system.md`: parts, state, requirements, and the `Program` IR | done, #410 |
| #411 | Verifier: says what it cannot check, and judges nothing from a half-known move | done, #412 |
| #414 | Fewer wasted full checks; defects found, fixed and brought in by each card | done, #415 |
| #413 | Import: loses no command when a line holds several | done, #416 |
| #417 | A machine model: what each command does on three firmwares, checked against Klipper | done, #418 |
| #419 | F80: a rewritten file with absolute `E` pushes the right amount on RepRapFirmware too | done, #420 |
| #421 | Import and rewrite run against the machine model on three firmwares | done, #422 |
| #423 | Verify runs against the machine model on three firmwares | done, #427 |
| #424 | F93: a rewrite with a firmware profile keeps the filament of a file that states no `E` mode | next |
| #391 | Follow-ups from the rewrite review | waits |

**Next, decided by the owner (2026-12-29), in this order; issues not opened yet:**

1. Emit runs against the [machine model](../conformance/machine-model/README.md), after #424.
2. The position in import: F32, the position part of F57, and F56, see [ADR 0004](adr/0004-program-ir.md).
3. F69: a bead without a width or height is "not checked". The golden `structural` may change for it.
4. Slicer files from Cura and PrusaSlicer.
5. The steps to `Program` of ADR 0004.

#391 waits.

**Deferred by the owner (2026-12-29):** CNC. The LinuxCNC comparison stays in CI, nothing new is built.

**Frozen:** robots, 5-axis, lathe, TPMS, Studio, the hosted service, the licence issuer.

## Waiting on the owner

- Five people who run someone else's or generated G-code, to try the before/after comparison.
