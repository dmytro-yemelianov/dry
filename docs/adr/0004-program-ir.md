# ADR 0004 — one internal program IR and one machine state

- **Status:** Accepted by the owner on 2026-12-30 (#432). The order of steps decided that day is suspended since
  2027-01-01
- **Date:** 2026-12-29
- **Workstream:** Core re-verification, 3-axis printing (#408)
- **Extended by:** [ADR 0005](0005-target-program.md), the program of operations that `dry compile` writes (L3). It is not the
  `Program` of events below

## Decisions of the owner

**Decided on 2027-01-01: the order of steps of 2026-12-30 is suspended.** Dry is a toolpath compiler again
([what Dry is](../00-vision-and-scope.md)). The writer of complete files is the first user of the state: stage 1 moves
only that writer and the reading of Dry's own files onto it. Reading other programs' files stays as it is. Where the text
below says that the parts that read G-code move first, it records the order that is suspended.

**Decided on 2026-12-29: the order.** First verify learns to handle unknown values (F28 to F31, F60), then today's import is
repaired: F35 (done, #416), then the machine model, F80, and the engine run against the model, then F32, F56 and the position part of
F57 in one card. Then F69, where a bead without a width
or height becomes "not checked" and the golden `structural` may change for it, then slicer files from Cura and
PrusaSlicer, then the move to `Program` begins. The other order gives false errors, see [Migration](#migration).

**Decided on 2026-12-29: the import card also repairs F56.** Without it that card makes results worse, see step 3.

**Decided on 2026-12-30: accepted, and the order from step 4 on** (suspended since 2027-01-01, above). Dry is first a
check of printer G-code ([what it was then](../history/2026-12-30-product-a-then-b.md)), so the parts that read G-code
move first: after step 4 come steps 5, 7 and 8,
then 6, then 9. Emit (step 6) serves designs written in Dry, which come later, and neither step 7 nor step 8 needs it.
The slicer files from Cura and PrusaSlicer come after step 4 and before step 5, so that they are read through the new
state and compared with Klipper there. This replaces the end of the order of 2026-12-29, which had F69 and the slicer
files before the move to `Program`. F69 stays in its step of the [plan](../plan.md), and the leave to change the golden
`structural` for it stands. After the card that was next on that day (issue #431), a finding that comes from a part's own
state is repaired by these steps. Only a finding that does not come from a part's own state (F33 and F37, for example) is
repaired where it is.

**Decided on 2026-12-30: questions 2 and 4** below, as recommended.

**2026-12-30: the rest of step 3 was tried and not merged** (#431). Today's import forgot the position and feedrate there,
and F32 and F56 were 0. But a move that import leaves out has no place in `Toolpath`, so nothing about it was judged any
more: 2,411 correct alarms of the generated programs became a warning, routes that judge only the toolpath lost them
without a word, and the firmware reached import only through a second import. F32, F56 and the position part of F57 are
therefore repaired with step 7. Step 4 is taken in two cards: `read` and `step` first (#434), `events_of` with step 5.

**2026-12-30: #434 built `read` and `step`.** The decisions below are unchanged. What they do stands in the effects table of the
machine model, and the state is equal to that of the model after every line, for each firmware and for none named.

*As built.* The events are those [below](#decision), with these changes:

- `SetHeater` is two events, `SetNozzle` and `SetBed`, because only the nozzle has a value for each tool. Neither says whether
  the printer waits: the table does not have it.
- `Dwell` is left out, because the table has no times: a pause changes no field of the state.
- Added for fields that had no event: `SetFeedrate` and `SetSpeed` (`F`, `M220`), `SetE` (`G92 E`, which moves no offset).
- Added for the offset that homing keeps (`M206`, `SET_GCODE_OFFSET`): `SetOffset` to a value, `ShiftOffset` by one.
- Added for the end of a command or of the print: `Ignore` (the rest of the command does not count), `Stop` (the firmware ends
  the print) and `Fault` (a word that it cannot read). Whether they happen may depend on the state, so `read` cannot apply them.
- Added: `Retract`, firmware retraction, whose length and speed only the configuration knows.
- Added: `OpaqueLine`, an `Opaque` that also holds for the other commands of its line: with `G1 H1` on RepRapFirmware nobody
  knows where they move.
- An event may carry questions about the state (is `F` a time, is there a tool). `step` answers them; if nobody can, only
  what holds with and without the event stays known.
- `step` takes a whole line, `State::step(&Line)`, and not one event as written [below](#decision) and in
  [what Dry was on 2026-12-30](../history/2026-12-30-product-a-then-b.md): a line may change what its other commands did
  (`OpaqueLine`), and what it does in an
  `if` block is joined with the state before it. So there is a state before and after each line, not each event.
- A state holds the values of at most 99 tools, so that a file cannot make every line dearer than the last. Beyond that
  the values of all tools are unknown.

*Left for the card before any part uses the state:*

- `start()` with the power-on modes of [change 4](#changes-to-the-design-as-first-proposed). #434 starts as the machine model
  does, with nothing stated, so that the two can be compared. With the power-on modes the start is no longer the normal
  reading of the model. That card says which start is compared with the model for point 1 of "Done when" in
  [what Dry was on 2026-12-30](../history/2026-12-30-product-a-then-b.md).
- Whether import and rewrite need the state between two commands of a line, and if they do, that `step` gives it.
- A move that only may have happened. Today it looks like a certain move with unknown values.
- The line since which a value is unknown, and for a move the field and the line behind an unknown value. The reason "changed
  by line N" stands; today a reason is a text without a line.
- The place of an event in its line, the text of an opaque command and the name of a command. Import needs them.
- The centre, radius and direction of an arc, `G0` against `G1`, and the time of a dwell.
- Numbers that are not finite, such as `F1E999`. They count as known today.

**Open:**

1. **When do emitted programs state modes and heaters by default?** Both need new vectors. Recommended: units and modes
   first, after step 6 is checked; heaters, fan and tool later, because a wait in the wrong place is a new risk.
2. Closed: without a known firmware Dry compares the three, reports the lines they read differently and assumes none.
   The slicer files show how much becomes unknown that way. If clean files drown in reports, the owner sees the numbers
   before step 7 is released.
3. Closed: F56 is repaired in the card with F32, see above.
4. Closed: after a tool change with absolute `E` import keeps the number and reports the line, see [below](#migration).

## Context

Import, rewrite, verify and emit each keep their own idea of the machine. [system.md](../system.md) lists the
fields (`ST-*`), who tracks them, and where they disagree. The same mistake is therefore made and repaired once per
part: rewrite knows that `G28` makes the position unknown, import does not (F32), and emit does not after verbatim
G-code (F54). `Toolpath` cannot settle it. It holds moves, not commands, and has no place for "unknown, because".

## Decision

An internal `Program` between text or design and every consumer, and one function that moves the state.

```
G-code ── read(line, firmware) ──┐
                                 ├─> events ── step(state, event) ──> state before and after each event
Toolpath ── events_of(segments) ─┘                    │
                                                      └─> Toolpath, findings, G-code, rewritten lines
```

**Events.** `Move`, `Home`, `SetPosition`, `SetMode`, `SetHeater` (tool or bed, wait or not), `SetFan`, `SetFlow`,
`SelectTool`, `Dwell`, `Opaque`. Each has its source line and its position in the line; a line gives none, one or
several. `Opaque` keeps the text and a set of the fields it may change.

**Values.** `Known(v)` or `Unknown(reason)`. Reasons: not stated yet, changed by line N, firmwares differ, not in the
IR. Arithmetic with an unknown value gives an unknown value with the first reason.

**State.** ST-01 to ST-15 of system.md. Position is kept in the file's coordinates, with a separate offset to the
machine's (ST-02), because `bounds` needs the latter (F59). What verify derives from moves (ST-16, ST-17) stays there.

**Public contracts.** `Toolpath` is a projection of `Program`. Dry IR v0, `DRY*`, schemas, SDKs and conformance vectors
do not change. `Program` stays `pub(crate)` until all four parts use it; making it public is another decision.

### Changes to the design as first proposed

1. **Firmware belongs to `read`, with one exception.** The proposal was `step(state, event, firmware)`. But already the
   split of a line depends on it: `M104 S20 M106 S255` is two commands on RepRapFirmware and one on Marlin and Klipper.
   So does the meaning, see the [table](#commands-that-firmwares-read-differently). `read` puts that into the event.
   The exception is the mode of `E`: on Klipper `E` is relative if *either* `M83` or `G91` holds, and `G90` brings `M82`
   back. No single event can say that. So the state keeps the distance flag, the `E` flag, and whether distance governs
   `E`, which the firmware sets once at the start; `SetMode` changes the flags its command changes.
2. **Without a known firmware** `read` compares the three. Where they agree there is no question; where they differ the
   field becomes `Unknown(firmwares differ)` and the line is reported. Import has no firmware parameter today; the CLI
   takes it from the profile, the SDKs need an optional one.
3. **`Opaque` does not always make everything unknown.** Rewrite has a tested list of harmless commands and of those that
   change only the position (`effect_of`). That list becomes the field set. A list of what is harmless fails safe, with one
   limit: a Klipper macro may replace a known command (`rename_existing`), and the file does not show it. `printer.cfg` does.
4. **The start state is an assumption, and is said once.** The firmware sources give power-on values, not a reset at the
   start of a job. Starting with everything unknown would reject files that never state `G90`. So `start()` uses the
   power-on modes, `E` 0 and flow 100 %, as rewrite does today, and the report names the fields that were never stated.
   Position, feedrate and temperatures start unknown.
5. **`Program` is a stream of events, not a list.** See Memory.

### Commands that firmwares read differently

The best known differences. All of them, with their sources, are in the effects table of the
[machine model](../../conformance/machine-model/README.md), which also says what it does not cover; step 4 reads from it.

| Command | Klipper | Marlin | RepRapFirmware |
|---|---|---|---|
| `G90`, `G91` | distance; `E` is relative while `G91` holds | distance and the mode of `E`; the last of `G90`, `G91`, `M82`, `M83` counts | distance only |
| `G92` alone | `SetPosition` 0 on all axes | nothing | nothing |
| `M109 R210` | `SetHeater` 0, no wait | `SetHeater` 210, wait | `SetHeater` 210, wait |
| `G4 S2` | `Dwell` 0 | `Dwell` 2 s | `Dwell` 2 s |
| `M106 S1` | `SetFan` 1/255 | `SetFan` 1/255 | `SetFan` 1: up to 1 it is a share |
| `M83`, `G1 E5`, `M82`, `G1 E6` | last move pushes 1 | last move pushes 1 | last move pushes 6 |
| `M106 P2 S255` | part fan | fan 2 | fan 2 |
| `M221`, then a retraction in place | scaled | scaled | not scaled |
| `T1` | nothing built in; a macro gives `Opaque` | `SelectTool`, position kept by default | `SelectTool` and its macros, `Opaque` |
| `M104 S20 M106 S255` | first command only | first command only | both |
| a letter twice, `G1 X1 X2` | the last | the last | the first |

### Designs authored in Dry

They need no second lowering. `events_of` reads segments in order and gives an event for each change of temperature, fan,
flow and tool, and `Opaque` for `ManualGcode`. The same adapter serves IR from JSON, `DRY1` and the SDKs, so `verify` and
`emit` have one route. Emit compares the state the machine has with the state the next move needs, and writes
the difference; units, `G90` and `M83` or `M82` are then differences to an unknown start (F43), and heaters, fan and tool
to the last value (F34).

Two things the IR does not say, and `events_of` cannot invent: whether a temperature is waited for, and the bed. The wait
needs a rule (proposed: wait before the first extrusion with a tool, do not wait after), the bed stays with the start G-code.

**Emitting this by default changes the output that the conformance vectors and `emit_reproduces_the_fixture_gcode` fix.** So
it starts as an option, and changing the default is a contract decision of the owner, with new vectors, not a part of step 6.

### Memory

The proposal said that streaming import and `DRY1` promise bounded memory. **For import this does not hold today:** it
collects every line, keeps them all, and scans the whole file for jumps and labels before it lifts the first
(`import_parsed_gcode_with_map`, `ControlFlow::scan`). [ADR 0003](0003-hosted-verification-service.md) measured 43 to 50
times the size of the input. The promise ([13](../13-performance-and-scale.md)) is for `DRY1` through the stream functions.

- `events_of` and `step` hold one state, bounded by the number of tools, so the `DRY1` promise (REQ-40) stays.
- Import must not need more than now: events are consumed as they are made, never stored next to lines and segments.
- Import with bounded memory would need two passes over the file. That is another card.

## Migration

One card each, in this order, except that the owner changed the order from step 4 on (2026-12-30, above); that order is suspended since 2027-01-01.
A step may start when the one before it is merged. A step can be undone alone, by reverting
its merge, only while it is the latest; after that the later ones go first.

Unknown values must be understood by verify before import produces more of them. In a copy where import only forgets the
position at `T1`, `G28` and unknown commands, `M83`, `G1 X10 Y10 Z0.2 F6000`, `T1`, `G1 X11 F1200`, `G1 X11.5 Y100 E3` fails
`max-flow` with 289 mm³/s (F30), and the Bambu cube loses 106 of 293 `monotonic-z` findings without a word (F29).

| Step | What | Accepted when | Closes | May it be released alone? |
|---|---|---|---|---|
| 1 | This text and system.md | the owner accepts it | none | yes, text only |
| 2 (decided) | Today's verify reports what it cannot check and judges each check only from the values that check needs: after `G28`, `G1 X500` stays a `bounds` error | REQ-14 and REQ-15 have a test for every rule | F28, F29, F30, F31, F60 | yes: files with unknown values already exist |
| 3 (decided) | Today's import forgets the position where rewrite does, and loses no command (done, #416). A relative move from an unknown position is left out and reported (F56) | the example above gives "not checked", no error; every finding that goes is replaced by a report; the rewrite of the corpus stays the same in every mode | F32, F35, F56, F57 for the position | only after step 2 or with it, and only with F56: see below |
| 4 | Types, `read`, `step`, `events_of`; used by nothing | on the corpus and on written cases for F32, F35, F56 to F59 the state after each line equals Klipper's, for every command Klipper has | none | yes: nothing changes |
| 5 | Verify through `step`, fed by `events_of` | the same findings as after step 3; REQ-40 unchanged | none | yes: same findings |
| 6 | Emit through `step` | vectors byte-identical without the new option; with it, import of the output gives the same state for each move | F54, F55; with the option F34, F43, F61 | yes; the option stays off until open decision 1 |
| 7 | Import through `read` and `step`, the old import beside it in CI; verify reads its `Program` for G-code | the same `Toolpath` and reported lines on corpus, vectors and generated programs, except for listed lines, each with its finding; the rewrite of the corpus stays the same in every mode | F58; F59 for G-code; F57 for filament as below | only with verify on `Program` in the same release: before that, `bounds` has no offset and nothing says "filament not known" |
| 8 | Rewrite through `step` | the tests of `gcode_feed_and_homing.rs` and the comparison with Klipper pass unchanged | F63, F58 for the rewrite | yes, but motion after `T1` is then copied until the file states its modes again |
| 9 | Delete `LiftState`, `SourceState`, `Known`, `Effect`, `ModalState` | no other code keeps a field of ST-01 to ST-15 | none | yes; it is the end of the way back |

**Filament after a tool change with absolute `E` (F57).** It concerns the first absolute `E` after the change; relative `E` only
through the flow factor. Dry IR v0 has no unknown `filament` or `volume`, so import can

- refuse the file: safe, but it refuses files that print well;
- guess, as Klipper does it: a wrong number for another firmware or macro, without notice;
- keep today's number and report the line as "filament not known". Decided by the owner on 2026-12-30. Verify reads "unknown" from `Program`;
  a caller that has only the IR still sees a plain number, so for it this part of F57 stays open, with F62.

**Step 3 needs F56.** `M83`, `G90`, `G1 X100 Y100 Z10 F6000`, `T1`, `G91`, `G1 X-5`, `G90`, `G1 X95 Y120 E1 F1200` gives no
finding today, and emit writes `G1 X95`. If import only forgets the position at `T1`, it takes `G1 X-5` as a move from 0: two
false `bounds` errors, and emit sends the machine to X-5.

**A move with unknown ends (F56)** has no form in the IR: with all three ends `null`, emit writes only `G1 F4800`, and that
is also how a line with nothing but a feedrate looks. So step 3 leaves such a move out and reports its line, and the CLI does not
emit from an import with such a line. An SDK caller does not see the report before F62 is repaired.

**An offset (F59)** exists only in G-code. Imported IR has no `G92`, so whoever has only the IR still sees
the file's coordinates, and emit from it sends the machine to them. Step 7 has to report the line for them too.

**Not closed by this:** F33 (the resolver gives an unretract volume 0), F37 (IR that contradicts itself; needs a check of
the IR), F6 (the firmwares disagree; needs the firmware and a printer), F62 (the IR has no place for commands left out), F10
(parsing of comments), F64 (line ends), the missing tests (F65 to F68), F36, F40 and F53. F7 may go with F55, but was never
reproduced.

**What step 4 is checked against.** The interpreter of the machine model, after every line of the programs its generator makes.
It agrees with the real Klipper in modes, offsets, `E`, feedrate, factors, heater targets, fan and tool. It shows
nothing about Marlin or RepRapFirmware; for those the table rests on their source, line by line, until there is a program
to ask.

## Alternatives considered

- **Repair each finding in its part.** Least work for each, and F32 and F35 could be closed sooner. It keeps four models, and
  #383 and #385 showed that each repair uncovers the next difference. Right for defects that cannot wait: steps 2 and 3.
- **Put unknown values and commands into Dry IR (v1).** One type for all, but it changes the schema, the SDKs and the
  vectors before the model has proved itself. Possible later, from a working `Program`.
- **A side table from segment to "why unknown".** Smaller, but commands between moves still have no place, so emit gains nothing.
- **Give every part `SourceState` from rewrite.** The closest existing code, but it has no heaters, fan or tool, and it is
  tied to what may be copied. Its rules are taken over (`effect_of`), not its type.
- **Let Klipper read the file.** Exact for Klipper only, GPL, Python and Linux. It stays an independent check.

## Consequences

- An unknown command costs the checks after it until the file states its values again, and verify will report more. On the
  seven slicer files, forgetting the position alone changed no rewrite in any mode; the reports are to be counted in step 3.
- `Toolpath` has no place for the reason. A caller that has only IR gets "not in the IR" as the reason.
- Bit-identical output in step 7 needs the arithmetic of today's import in the same order.
