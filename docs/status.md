# Status

At most 60 lines. How to work: [workflow.md](workflow.md).

**Milestone:** core re-verification, for 3-axis printing. Latest release: v0.13.0 (2026-12-28).

**Product (owner, 2026-12-30):** a check of printer G-code before it is printed; toolpaths written as code come
later. [00-vision-and-scope.md](00-vision-and-scope.md) says what it is and when it is done.

**Goal:** Dry can be trusted to check, import and rewrite printer G-code, and a program we did not write
confirms it. Reached when the four points of "Done when" there hold. [metrics.md](metrics.md) and [plan.md](plan.md)
show parts of points 2 and 3 today: the open defects, the wrong answers and the slicer files.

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
| #428 | A plan of the repairs by cause, whose progress is computed | done, #429 |
| #424 | F93: a rewrite with a firmware profile keeps the filament of a file that states no `E` mode | done, #430 |
| #432 | The product is a check of printer G-code before printing; ADR 0004 accepted | done, #433 |
| #431 | Import forgets what a command may change (F32, F56, part of F57). Reviewed and not merged: its repair comes with the move of import | waits |
| #434 | One machine state: `read` and `step`, compared with the machine model after every line (ADR 0004, step 4) | done, #435 |
| #391 | Follow-ups from the rewrite review | waits |

**The order of the work** (owner, 2026-12-30): the machine state of [ADR 0004](adr/0004-program-ir.md), compared with the
machine model (#434); then slicer files from three slicers; then import and verify move to that state, then rewrite; then
the slicer script and five people; emit moves with the later product. [plan.md](plan.md) keeps counting the same findings
by cause and shows what each card has repaired. No new hunt for defects in generated programs until import and verify run
on the new state. #391 waits.

**Deferred by the owner (2026-12-29):** CNC. The LinuxCNC comparison stays in CI, nothing new is built.

**Frozen:** robots, 5-axis, lathe, TPMS, Studio, the hosted service, the licence issuer.

## Waiting on the owner

- Five people who run someone else's or generated G-code, to try the before/after comparison.
