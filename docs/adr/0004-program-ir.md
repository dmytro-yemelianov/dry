# ADR 0004 — one internal program IR and one machine state

- **Status:** Proposed
- **Date:** 2026-12-29
- **Workstream:** Core re-verification, 3-axis printing (#408)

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

1. **Firmware belongs to `read`, not to `step`.** The proposal was `step(state, event, firmware)`. But already the
   split of a line depends on it: `M104 S20 M106 S255` is two commands on RepRapFirmware and one on Marlin and Klipper.
   So does the meaning: `G90` sets the `E` mode on Marlin, `G92` alone zeroes all axes on Klipper, `M109 R210` is
   target 0 there. If `read` puts that into the event (`SetMode{xyz, e}`, `SetPosition{all: 0}`), `step` needs no firmware,
   and the differences stand in one table instead of in four consumers.
2. **Without a known firmware** `read` compares the three. Where they agree there is no question; where they differ the
   field becomes `Unknown(firmwares differ)` and the line is reported. Import has no firmware parameter today; the CLI
   takes it from the profile, the SDKs need an optional one.
3. **`Opaque` does not always make everything unknown.** Rewrite has a tested list of harmless commands and of those that
   change only the position (`effect_of`). That list becomes the field set. A list of what is harmless fails safe.
4. **The start state is an assumption, and is said once.** The firmware sources give power-on values, not a reset at the
   start of a job. Starting with everything unknown would reject files that never state `G90`. So `start()` uses the
   power-on modes, `E` 0 and flow 100 %, as rewrite does today, and the report names the fields that were never stated.
   Position, feedrate and temperatures start unknown.
5. **`Program` is a stream of events, not a list.** See Memory.

### Designs authored in Dry

They need no second lowering. `events_of` reads segments in order and gives an event for each change of temperature, fan,
flow and tool, and `Opaque` for `ManualGcode`. The same adapter serves IR from JSON, `DRY1` and the SDKs, so `verify` and
`emit` have one route. Emit compares the state the machine has with the state the next move needs, and writes
the difference; units, `G90` and `M83` or `M82` are then differences to an unknown start (F43), and heaters, fan and tool
to the last value (F34).

Two things the IR does not say, and `events_of` cannot invent: whether a temperature is waited for, and the bed. The wait
needs a rule (proposed: wait before the first extrusion with a tool, do not wait after), the bed stays with the start G-code.

**Emitting this by default changes the output that the conformance vectors and `emit_reproduces_the_fixture_gcode` fix.** So
it starts as an option, and changing the default is a contract decision of the owner, with new vectors, not a part of step 5.

### Memory

The proposal said that streaming import and `DRY1` promise bounded memory. **For import this does not hold today:** it
collects every line, keeps them all, and scans the whole file for jumps and labels before it lifts the first
(`import_parsed_gcode_with_map`, `ControlFlow::scan`). [ADR 0003](0003-hosted-verification-service.md) measured 43 to 50
times the size of the input. The promise ([13](../13-performance-and-scale.md)) is for `DRY1` through the stream functions.

- `events_of` and `step` hold one state, bounded by the number of tools, so the `DRY1` promise (REQ-40) stays.
- Import must not need more than now: events are consumed as they are made, never stored next to lines and segments.
- Import with bounded memory would need two passes over the file. That is another card.

## Migration

One card each. No step starts before the one before it is merged. Way back: until step 6 the old code is there, so
each step is undone by reverting its merge.

| Step | What | Accepted when | Findings it can close |
|---|---|---|---|
| 1 | This text and system.md | the owner accepts it | none |
| 2 | Types, `read`, `step`, `events_of`; used by nothing | on the corpus and on written cases for F32, F35, F56 to F59 the state after each line equals Klipper's, for every command Klipper has | none |
| 3 | Import through `read` and `step`, the old import beside it in CI | bit-identical `Toolpath` and the same reported lines on corpus, vectors and generated programs, except for listed lines, each with its finding | F32, F35, F56, F57, F58 |
| 4 | Verify through `step`, on `Program` for G-code and on `events_of` for IR | the same findings as before, except for listed ones; REQ-14 and REQ-15 have a test for every rule; REQ-40 unchanged | F28, F29, F30, F31, F59, F60 |
| 5 | Emit through `step` | vectors byte-identical without the new option; with it, import of the output gives the same state for each move | F54, F55; with the option F34, F43, F61 |
| 6 | Rewrite through `step`; then delete `LiftState`, `SourceState`, `Known`, `Effect`, `ModalState` | the tests of `gcode_feed_and_homing.rs` and the comparison with Klipper pass unchanged; no other code keeps a field of ST-01 to ST-15 | F63, but then motion after `T1` is copied until the file states its modes again |

**Not closed by this:** F33 (the resolver gives an unretract volume 0), F37 (IR that contradicts itself; needs a check of
the IR), F6 (whether flow scales retractions is a fact about firmware, though the sources now agree), F62 (the IR has no place
for commands left out), F10 (parsing of comments), F8 and F9 (tests), F36, F40 and F53. F7 may go with F55, but was never reproduced.

**Step 2 needs more than the harness has.** `tools/klipper` records positions, filament, speed and the command lines. It does
not record modes, `E` base, flow, heater targets or fan, has one extruder, and runs on Linux only. It shows nothing
about Marlin or RepRapFirmware; for those `read` rests on their source, line by line, until there is a program to ask.

## Alternatives considered

- **Repair each finding in its part.** Least work for each, and F32 and F35 could be closed sooner. It keeps four models, and
  #383 and #385 showed that each repair uncovers the next difference. Still right for a defect that cannot wait, see below.
- **Put unknown values and commands into Dry IR (v1).** One type for all, but it changes the schema, the SDKs and the
  vectors before the model has proved itself. Possible later, from a working `Program`.
- **A side table from segment to "why unknown".** Smaller, but commands between moves still have no place, so emit gains nothing.
- **Give every part `SourceState` from rewrite.** The closest existing code, but it has no heaters, fan or tool, and it is
  tied to what may be copied. Its rules are taken over (`effect_of`), not its type.
- **Let Klipper read the file.** Exact for Klipper only, GPL, Python and Linux. It stays an independent check.

## Consequences

- An unknown command costs the checks after it until the file states its values again. Verify will report more. How often on
  slicer files with macros is not measured; step 3 has to, before step 4 makes it visible to users.
- `Toolpath` has no place for the reason. A caller that has only IR gets "not in the IR" as the reason.
- Bit-identical output in step 3 needs the arithmetic of today's import in the same order.

## Open decisions for the owner

1. F32, F35 and F57 let a file pass that should not, and step 3 is two cards away. Repair them in today's import first?
2. When emitted programs start to state modes and heaters by default (new vectors).
3. Whether an unknown firmware is reported as proposed, or an import without a profile assumes one.
