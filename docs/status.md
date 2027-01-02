# Status

At most 60 lines. How to work: [workflow.md](workflow.md).

**Milestone:** stage 1: one design, one complete file, one real print. Latest release: v0.13.0 (2026-12-28).

**Product (owner, 2027-01-01):** a toolpath compiler: a design written as code becomes the program for one machine.
[00-vision-and-scope.md](00-vision-and-scope.md) says what it is and what comes first.

**Goal:** the six points of stage 1 there, each computed by a script in CI. `dry compile` checks a design against the
limits of the profile, writes start, motion, nozzle temperature, fan and end, reads them back, and draws a picture from
the file. The state of stage 1, gate by gate, is on top of [plan.md](plan.md), as the CI run on main had it that was the
latest at the last `tools/metrics.py collect`; `python3 tools/stage1_gates.py target/debug/dry` says it for a local build,
and gate 2 needs `--klipper`.

| Card | What | State |
|---|---|---|
| #424 | F93: a rewrite with a firmware profile keeps the filament of a file that states no `E` mode | done, #430 |
| #432 | The product is a check of printer G-code before printing; ADR 0004 accepted | done, #433 |
| #431 | Import forgets what a command may change (F32, F56, part of F57). Reviewed and not merged: its repair comes with the move of import | waits |
| #434 | One machine state: `read` and `step`, compared with the machine model after every line (ADR 0004, step 4) | done, #435 |
| #391 | Follow-ups from the rewrite review | waits |
| #436 | The machine state carries what import and verify need (ADR 0004, step 4) | waits |
| #437 | The accepted text lands: Dry is the toolpath compiler again; stage 1 and its plan | done, #444 |
| #438 | A complete file: `dry compile` | done, #445 |
| #439 | Klipper executes what `compile` wrote | done, #446 |
| #440 | Nozzle temperature and fan are written (F34) | done, #448 |
| #441 | `compile` checks a design against the profile | done, #451 |
| #442 | A picture drawn from the file | done, #452 |
| #443 | The gates of stage 1 are computed | done, #453 |
| #449 | The plan page shows stage 1 and what waits | done, #454 |
| #450 | The card tools stop guessing: the pull request number, and a machine that is not ready | done |
| #455 | The edges of `dry compile`: homing, the end sequence, arcs, the tool, and your own files | done, #457 |
| #458 | Before the first print: the printer waits for the nozzle, a cold unretract is an error (F33), and the end never pulls back the print | done, #459 |
| #460 | L3: `dry compile` lowers to a typed program of one machine ([ADR 0005](adr/0005-target-program.md)); every file as it was | done |

No card is next. The order of [ADR 0005](adr/0005-target-program.md) goes on with a refusal that names the origin of a line;
it has no card yet.

**The order of the work** (owner, 2027-01-01): stage 1, by [the plan for a complete
file](superpowers/plans/2027-01-01-complete-file.md) (#438 to #443; gates 1, 2, 3 and 5; then #449 and #450, which the
owner added on 2027-01-02, #455, the repair of its final review, #458, which the owner approved on 2027-01-02, before the
first print, and #460, the first card of L3, which the owner ordered that day). All its cards are done. Beside it, step
0: a trial file on the X1C; if the printer takes it, the plan for its start and end (gate 4). Gate 6 is the print. Then
stage 2. The order of 2026-12-30 and the repairs P2 to P9 are suspended; #431, #391 and #436 wait.

**Frozen:** CNC, laser, plasma, robots, 5 axes, lathe, TPMS, Studio, the hosted service, the licence issuer, new proofs.

## Waiting on the owner

- The maker's file, exported from his slicer for the X1C (step 0), expected on 2027-01-04.
