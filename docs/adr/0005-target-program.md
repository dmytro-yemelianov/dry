# ADR 0005 — L3: the program of one machine

- **Status:** Accepted: the owner ordered L3 on 2027-01-02
- **Date:** 2027-01-02
- **Extends:** [ADR 0004](0004-program-ir.md). Its events say what a firmware makes of a line; the program here says what Dry tells
  the printer. It is L3 of [01-architecture](../01-architecture.md), for printing on 3 axes

## Context

The Dry IR (L2) says what has to happen, for any machine. The machine state (ADR 0004) says what a firmware makes of a text.
Between them there is only text: `complete.rs` glues the lines of the profile, modes, `M109`, `M106`, `G92 E0` and the motion
together, and follows the heat and the homing in two small side accounts. Each rule is a condition somewhere in one
function. The next thing to add, the start and the end of a Bambu printer, depends on the finished design (height, area
of the first layer), and has no place to stand in.

## Decision

A typed program between the IR and the text, internal to the core: `crates/core/src/program.rs`, `pub(crate)`.

    IR (L2) + lines of the profile ── lower ──> Program (L3) ── write ──> lines ── read, step ──> machine state ── compare ──> IR

**`Program`**: the firmware, an ordered list of steps, and which of them are the design. A step is an operation and its
origin.

| Operation | What it means |
|---|---|
| `Verbatim(line)` | one line that somebody else wrote: the profile or `manual_gcode`. What it does, only `read` says |
| `Units`, `Distance`, `ExtruderMode`, `ExtruderAt(mm)` | the modes, and the number that `E` counts from |
| `Nozzle { celsius, wait }` | the target of the active nozzle, and whether the printer waits |
| `Fan(share)` | the part fan, 0 to 1 |
| `Motion(first..last)` | these moves and dwells of the IR. Needs mm, absolute X, Y, Z and relative `E` |
| `Note(text)` | a comment |

An operation holds only numbers that are known. What has no operation stays `Verbatim`, so the list can hold any program.

**Origin**: line n of the start, segment n of the design, line n of the end, or a rule of Dry, by name.

**An operation is not an event.** An event of ADR 0004 is what one firmware makes of a line; it carries questions about the state and
cannot be written back: Marlin reads `S205.5` as 205. They meet at the line: `read` gives the events of a step's lines when
they are needed, and nobody stores them. When import and rewrite move (ADR 0004, steps 7 and 8), each source line is a
`Verbatim` and each replaced span a `Motion`.

**`lower`** is one walk. It adds the start, the modes, the design and the end in order. Each step is written and read at once,
so the machine state stands behind it. Before each run of segments with the same temperature and fan, the walk asks its rules
in a fixed order: heat with its wait, then fan. A rule gets the state before the run, whether the nozzle was waited for,
whether the design has printed, and the run. It gives one operation or none, and sees no text. A purge in the start is not
"the design has printed".

**`write`** is the only place that writes words of G-code, with `emit/gcode.rs` for the motion. It works step by step and
remembers what it wrote, because a motion leaves out what did not change. In the code it is `Writer::step`, which the walk calls
once for each step: the lines that the machine state has read are the file, and nothing writes the program a second time.

**The check stays outside.** `read_back` reads the text and not the program, so a fault in L3 or in `write` cannot hide itself.
It sees moves, heat and fan only. Dwells, verbatim lines and the lines of the profile are held by invariants 1 and 2.

### Invariants

1. Every move and dwell of the IR is in exactly one motion, in order, and the lines of every verbatim segment are its steps, in
   order.
2. Every line of the start and the end stands in the program once, unchanged and in order.
3. Every line of the file belongs to one step, and the steps' lines follow each other.
4. A step of Dry's own moves neither the head nor the filament, and changes only the fields that it names. Known exceptions:
   `G90` on Marlin also sets the mode of `E`; `M109` on RepRapFirmware may select tool 0. A number that the firmware takes
   otherwise (205.5 on Marlin, `M106 S1` on RepRapFirmware) gets no file.
5. Between two motions stand only `Nozzle`, `Fan`, `Note` and verbatim lines of the design. Whoever adds another makes the writer
   forget first (F54).
6. The state at the end of the walk is the state after the written file.
7. The same IR and profile give the same program and the same bytes.

### What it is not

Not public, not serialised, no schema. `dry emit` stays as it is. Nothing for CNC, laser or robots (frozen). Import, rewrite and
verify do not move.

## The order

1. **The layer.** `compile` goes through `lower` and `write`. Every file and every refusal is what it was: over the tests, and over
   the 662 profiles without their limits, each as Klipper, Marlin and RepRapFirmware.
2. **A refusal names the origin** of a line: "line 3 of the start of the profile" and not only "line 41 of the file".
3. **Homing and waiting become fields of the machine state** (ST-18, ST-19), in the machine model first. Waiting is yes or no for
   each tool, and a new target resets it. The two side accounts go, and `M84` behind `G28` is seen (F122).
4. **A procedure with inputs and a stated outcome.** The start and the end are filled before `lower`, from the IR (height, area
   of the first layer) and from settings of the profile. What was put in is compared with what the file reads back. What a start
   for a firmware that is not modelled leaves behind cannot be read; how it is stated is a decision of the owner. It is what
   gate 4 needs, and waits for the exported file.

## Alternatives

- **One type for operations and events.** The first draft of this page. An event has no written form, so a writer could not use it.
- **Separate passes, each adding steps.** The heat and the wait are one line and not two, and the state behind a step is known only
  once it is written and read. So it is one walk that asks rules.
- **Lines with an origin, no operations.** Smaller, but every rule still has to read text to know what stands there.
- **The whole of ADR 0004 at once:** emit, import and verify through one stream of events. Right in the end; it is weeks of work
  on parts that the first print does not use.
- **Keep `complete.rs`.** Works for plain firmwares; a start that depends on the design would be string edits after the fact.
