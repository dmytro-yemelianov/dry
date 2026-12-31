# Machine model

What each G-code command does to the state of a printer, on Klipper 57330fa, Marlin 2.1.2.5 and RepRapFirmware 3.5.4.
The state is `ST-01` to `ST-16` of [docs/system.md](../../docs/system.md). Nothing here is written by Dry's engine or
derived from it, so the engine can be checked against it.

| File | What it is |
|---|---|
| `effects.toml` | the table, with a file and line of the firmware for every cell |
| `expected.toml` | what single lines do on Marlin and RepRapFirmware, written by hand from their sources |
| `interpreter.py` | runs a program by the table: the state before and after each line, and the moves |
| `cases.py` | makes the programs that the table implies, always the same ones |
| `commands.txt` | every command known, and from where; written by `command_list.py` |
| `check.py` | is the table well formed and complete? |
| `rust_table.py` | writes the table as Rust, `crates/core/src/machine/table.rs`, for the machine state of the engine (ADR 0004) |

```
python3 conformance/machine-model/check.py [SOURCES [-v]]       # with SOURCES it also looks up every cited line
python3 conformance/machine-model/interpreter.py marlin FILE.gcode
python3 conformance/machine-model/cases.py                      # how many programs; with a name, that program
tools/engine_model_diff.py target/release/examples/run_programs target/debug/dry   # import, rewrite and verify against the table
python3 conformance/machine-model/rust_table.py --write         # after every change of effects.toml; without --write it only checks
tools/state_model_diff.py target/release/examples/run_programs  # the machine state of the engine against the table, after every line
tools/klipper_state_diff.py                                     # against the real Klipper; Linux only
tools/klipper_state_diff.py --local KLIPPER_SOURCE              # against Klipper's files with stand-ins for the machine
```

`SOURCES` is a folder with `klipper`, `marlin` and `rrf`, the three sources at the versions above. They are GPL and not
part of this repository.

## When the table is complete

Every command of `commands.txt` and of the slicer corpus is in exactly one of `[[row]]` (touches the state), `[neutral]`
(does not, with the place in the source) and `[[left_out]]` (not for printing, or from a firmware we do not support, with
the reason). `commands.txt` has the commands in the source of the three firmwares, in the corpus, and in the profiles of
OrcaSlicer and Cura. A new command in the corpus fails the check until it is in one of the three, also behind another
command on a line, and so does a line of the corpus that cannot be read. A group of `[[left_out]]` with `row = "left out"`
has commands that a firmware may have: after one of them everything is unknown. The others count as unknown commands.

## Two readings

- **The normal one** is for a file whose printer nobody asked. What was never stated is unknown, also absolute or
  relative: the file `config.g` of RepRapFirmware gives its modes to every job (`GCodes.cpp:357`, so an `M83` there is in
  force), and on Klipper and Marlin those of the job before stay. After a line, whatever a macro, a build option or
  the configuration may change is unknown too (`may`).
- **`bare=True`** is the firmware alone from power-on, without `may`. It exists to be compared with a real firmware.

## The notation

A cell has `do`, what the command does, in order; `may`, what it may do besides; and `src`. `"unknown"` in place of a
cell means the firmware does not have the command, so the row `unknown command` counts.

| Text | Meaning |
|---|---|
| `fan = share_of_255(S) \| 1` | the first of the values whose word is there; without any of them nothing changes |
| `nozzle[T \| tool] = S` | the value of one tool; `every` for all |
| `when COND: ACTION` | only if the condition holds; if nobody can say, what differs with and without the action is unknown |
| `forget FIELDS: reason` | unknown from here on. If `x`, `y` or `z` is forgotten the head may also have moved; no move is listed |
| `lose FIELDS: reason` | the same, also after the other commands of the line, and its moves have no known place |
| `place x = X` | the coordinate gets another number, the machine stays |
| `shift x to X`, `shift x by X` | the same, by an offset that homing keeps |
| `move`, `arc`, `home`, `firmware retraction` | with the words of the command, and the rules of the line |
| `ignore`, `stop` | the rest of the cell does not count; the firmware ends the print. If nobody can say whether it stops, all is unknown |

Capitals are words of the command, small letters are fields, `#` is the number of a `T` and `NAME` the command itself.
A word in a condition means that it is there with a number, `letter A` that it is there at all. `whole` names words that
must be whole numbers, or Klipper stops. `WORD` is the first word of a line of control flow. `examples` are lines for the
generator; `forms` are more of them, for the conditions of a cell; `not_in_harness` says why the Klipper harness cannot
read one. The `[[rule]]` entries are for a whole line or move: which command runs, which letter counts, the checksum.
`check.py` knows every key, word and value that may stand here, so a misspelt one is an error.

RepRapFirmware may skip the lines indented below `if`, `elif`, `else` and `while`. After such a line, what it changes is
unknown, and after `while` everything is. A value in `{ }` is unknown. What is known holds if the print goes on.

## Programs

`cases.py` makes 44,935 programs, and Klipper reads 39,273 of them: each example and form in each of 19 starting states; each
two examples on two lines and on one line, in both orders; every three lines out of 14 that set a mode, a coordinate, a
factor or the tool; every three of 6 commands on one line; and every two of the 14 with a dozen ordinary lines between them.
Two moves at the end show what is in force. The kinds `print`, `e`, `beside` (a move that pushes next to other commands on its
line), `hidden` (a mode behind another command or in a text) and `neutral` (a command without effect on the state) go on with
a print instead, and `limits` are five prints by hand, for limits that no other program reaches.
`tools/engine_model_diff.py` puts all of them through import and verify, and those five kinds through rewrite. A test holds
that every statement of the table is reached, and every condition met and not met.
Not generated: more than three commands on a line, a tool above 5, and combinations of three commands other than those above.
**A missing case goes into the table or into `cases.py`, not into a script of one's own.**

`odd()` in `cases.py` makes 2,394 more, only for the machine state of the engine: lines that are hard to split into words, in
eight starting states, blocks, a tool that nobody knows, and every command of the table by its name alone. They are apart because
import and rewrite have open findings there, whose numbers would move.

## The machine state of the engine

`crates/core/src/machine` runs the same table, and no part of the engine uses it yet. `rust_table.py` translates every row,
rule, start value and name, and refuses what it does not understand; a test compares the file byte for byte, so it cannot drift, and
an entry too many fails like a missing one. `tools/state_model_diff.py`, a part of `tools/engine_model_diff.py`, holds its state to that of the
interpreter after every line: exact values, reasons, moves, and where the firmware stops or refuses. A difference
has no finding to belong to; the number has to be 0. For a file whose firmware nobody named it compares what the three
interpreters give together.

## How far it is confirmed

- **Klipper:** the real program, on Linux in the CI job `klipper`. After every line of the corpus and of the generated
  programs the interpreter has Klipper's values. `--local` does the same with Klipper's own files and stand-ins for the
  motors, heaters and clock. What the harness cannot read is named by `cases.py`.
- **Marlin and RepRapFirmware:** their source, read by us twice. `expected.toml` says separately what single lines do.
  `test_machine_model_expected.py` compares, and also takes away or changes every statement of a cell and every rule:
  a line must notice. No program confirms it yet. `check.py` counts cells marked `unconfirmed`.

## Assumed

- Marlin is built with the options of its `Configuration*.h`; RepRapFirmware runs in FFF mode without an attached computer.
- The configuration replaces no built-in command (`rename_existing`, `[homing_override]`), and Klipper has the sections
  `gcode_arcs`, `firmware_retraction` and `display_status`.
- A tool, heater or fan that the file names exists: `M104 T5` and `HEATER=foo` end the print on Klipper if they do not. Fan 0
  is the part fan. The axes are homed.
- Factors, offsets, `E` and the plane have their power-on values when a job starts. No firmware promises it, but for the plane
  and `E` on RepRapFirmware (`GCodes.cpp:3416`). The active tool is 0 on Klipper and Marlin.
- Numbers are millimetres and `F` is a rate when a job starts. `config.g` of RepRapFirmware could leave `G20` or `G93` in force,
  and a Marlin built with inches keeps those of the job before. ADR 0004 lets the engine start with the modes of power-on too.
- A job has a tool. RepRapFirmware pushes no filament without one, and the file may not show which one is active. After `T-1`
  there is none, and after `T-1` and an unknown command one is assumed again.
- The files of RepRapFirmware for homing, probing and tool changes do what their name says and nothing else. The scripts in
  Marlin's configuration (`EVENT_GCODE_*`, `G29_SUCCESS_COMMANDS`, `Z_PROBE_END_SCRIPT`) move nothing.

## Not covered

- Acceleration, jerk, pressure advance, input shaping; time, waits, and whether a temperature is reached.
- The contents of macros, conditions and expressions, and saved states (`RESTORE_GCODE_STATE`, `M121`, `M220 R`).
- Offsets between tools, mixing extruders, `E` as a volume (`M200` makes the flow unknown), standby temperatures.
- The flow and nozzle of a tool that nobody knows count as unknown, though every tool may have the same value.
- More than 99 tools named in one file: nothing is known of any of them. Klipper reads 99 extruders, RepRapFirmware has 50 tools.
- Limits: the size of the machine, homing before a move, cold or too long extrusion, clamped speeds and temperatures. Marlin
  drops a cold extrusion by default, and Klipper ends the print; here it is pushed.
- Bed levelling, skew, babystepping, workplaces, the path of an arc between its ends, cancelled objects.
- Words of neutral commands that end the print on Klipper, as in `G4 P`; `nan` and `inf`; temperatures in other units (`M149`).
- `G93` in force when `M120` keeps the state and `G94` before `M121`, and `G93` inside a `while`: the model goes on with a rate.
- An arc with `R` that no circle fits. Fractions where a firmware reads a whole number, but for the number of a tool.
- CRC checksums and line numbers sent by a host, lines above 255 characters on RepRapFirmware, negative values of `M106` on
  Marlin.

## New versions

`python3 -I command_list.py KLIPPER MARLIN RRF PROFILES...` writes `commands.txt` again. Then `check.py SOURCES -v` prints every
cited line, to be read again.
