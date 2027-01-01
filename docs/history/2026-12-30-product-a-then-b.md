> Accepted by the owner on 2026-12-30 (#432, pull request #433), replaced on 2027-01-01 by
> [what Dry is](../00-vision-and-scope.md). Only the relative links are adjusted for this folder.

# Dry: what it is

Accepted by the owner on 2026-12-30 (#432). Until then this file held the vision of a toolpath compiler for many
machines; its history has that text. Where the work stands: [status.md](../status.md) and [plan.md](../plan.md).

## The product now (A): a check of printer G-code before it is printed

- **For whom.** Someone who prints a file they cannot read through: from a slicer with custom start code or post-processing,
  downloaded, or written by a script or an AI.
- **Input.** The G-code file and the printer: a profile with the firmware, volume and limits, which
  `dry import-printer-cfg` makes from a Klipper `printer.cfg`.
- **Output.** For every rule one of three answers: holds; broken at line N, with the reason; not checked, because a value
  is unknown since line N. Dry never says "ok" about what it could not know.
- **Rules.** The print stays inside the volume; speed, flow, acceleration and temperature stay inside the limits; nothing
  is extruded through a cold nozzle; the first layer and retractions are as the profile demands.
- **Firmwares.** Klipper, Marlin 2.1, RepRapFirmware 3.5. Only Klipper is run for comparison; the other two rest on their
  source, and every report is to say so (none does yet, F104).
- **Second, on the same base:** `rewrite-gcode --mode safe` rewrites the moves it fully understands, copies every other
  line and keeps the print the same. It is meant to make the file shorter; today it gives every slicer file of the
  corpus more lines, and more bytes in six of seven (F103). Whether it stays in the product is the owner's decision when
  import and verify have moved; the figure for it is the size of the rewritten slicer files.
- **How it is used.** `dry review-gcode`; a post-processing script in OrcaSlicer, PrusaSlicer and Cura (disabled today);
  `dry upload --print`, which does not start a file with a reported error or open answer.

This is the aim. What Dry does not do yet is in [findings.md](../findings.md) and [14-known-limitations.md](../14-known-limitations.md).

## Later (B): toolpaths written as code

Python and TypeScript designs lowered to Dry IR and emitted as G-code. No work on it until A is done. It will use the
same machine state for emit. Until then `dry emit` is kept from getting worse and its known defects are listed.
Dry stays a clean-room work: [CLEANROOM.md](../CLEANROOM.md).

## Not the product

A slicer, CAD, firmware. CNC, robots, 5-axis, lathe, TPMS infill, Studio, the hosted service and the licence issuer:
their code stays frozen and promises nothing. Whether it leaves the repository is decided before the next release.

## The rule of the design

**One machine state.** One `read(line, firmware)` and one `step(state, event)`. Every value is `Known` or
`Unknown(reason)`. Import, verify, rewrite and emit keep no state of their own. The effects table of the
[machine model](../../conformance/machine-model/README.md) says what a command does; the real Klipper is the referee. This is
[ADR 0004](../adr/0004-program-ir.md), accepted with two answers:

- Without a known firmware Dry compares the three, reports the lines they read differently and assumes none.
- After a tool change with absolute `E` Dry keeps the number and reports the line.

## Done when

Points 1 to 3 are computed by `tools/metrics.py`, typed by nobody. A figure that does not exist yet enters
[metrics.md](../metrics.md) with the card that first produces it. Point 4 is the owner's word.

1. **The state is right.** After every line of the generated programs of the machine model, on three firmwares, it equals
   the model: 0 differences. On the slicer files it equals the real Klipper.
2. **The engine is right.** No wrong answer of import, verify or rewrite is left (132,077 on 2026-12-30), and no known,
   reproduced defect is open in them (29 then; four more are in emit alone and wait for B).
3. **Real files.** At least 20 files from OrcaSlicer, PrusaSlicer and Cura for 3 printers. A clean file gets no error.
   A defect planted in it (out of the volume, cold nozzle, too fast, too much flow) is found every time.
4. **People.** Five people have checked their own files with it.

## Order of the work

1. Finish the card that is next on the board (issue #431) if its figures hold. They did not: it was reviewed and not
   merged on 2026-12-30, and its repair comes with the move of import in point 5.
2. This text and ADR 0004 are accepted. The plan keeps its steps, findings and counts; only the cards change.
3. The new state, compared line by line with the model. It lowers no wrong answer yet; its figure is point 1.
4. Real files from three slicers through the new state and the real Klipper.
5. Import and verify move to the state, then rewrite, by the steps of ADR 0004. The move of import with verify and the
   move of rewrite must each lower the wrong answers of their part and raise none.
6. The slicer script is enabled, and five people try it.
7. With B: emit moves to the state, and the old state of the four parts is deleted.
