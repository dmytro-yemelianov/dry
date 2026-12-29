# Machine model

What each G-code command does to the state of a printer, on Klipper 57330fa, Marlin 2.1.2.5 and RepRapFirmware 3.5.4.
The state is `ST-01` to `ST-16` of [docs/system.md](../../docs/system.md). Nothing here is written by Dry's engine or
derived from it, so the engine can be checked against it.

| File | What it is |
|---|---|
| `effects.toml` | the table, with a file and line of the firmware for every cell |
| `interpreter.py` | runs a program by the table: the state before and after each line, and the moves |
| `cases.py` | makes the programs that the table implies, always the same ones |
| `commands.txt` | every command known, and from where; written by `command_list.py` |
| `check.py` | is the table well formed and complete? |

```
python3 conformance/machine-model/check.py [SOURCES [-v]]       # with SOURCES it also looks up every cited line
python3 conformance/machine-model/interpreter.py marlin FILE.gcode
python3 conformance/machine-model/cases.py                      # how many programs; with a name, that program
tools/rewrite_filament_diff.py target/debug/dry                 # does a rewrite push the filament of its source?
tools/klipper_state_diff.py                                     # against the real Klipper; Linux only
tools/klipper_state_diff.py --local KLIPPER_SOURCE              # against Klipper's files with stand-ins for the machine
```

`SOURCES` is a folder with `klipper`, `marlin` and `rrf`, the three sources at the versions above. They are GPL and not
part of this repository.

## When the table is complete

Every command of `commands.txt` and of the slicer corpus is in exactly one of `[[row]]` (touches the state), `[neutral]`
(does not, with the place in the source) and `[[left_out]]` (not for printing, or from a firmware we do not support, with
the reason). `commands.txt` has the commands in the source of the three firmwares, in the corpus, and in the profiles of
OrcaSlicer and Cura. A new command in the corpus fails the check until it is in one of the three.

## Two readings

- **The normal one** is for a file whose printer nobody asked. What was never stated is unknown, and so is, after a
  line, whatever a macro, a build option or the configuration may change (`may`).
- **`bare=True`** is the firmware alone from power-on, without `may`. It exists to be compared with a real firmware.

## The notation

A cell has `do`, what the command does, in order; `may`, what it may do besides; and `src`. `"unknown"` in place of a
cell means the firmware does not have the command, so the row `unknown command` counts.

| Text | Meaning |
|---|---|
| `fan = share_of_255(S) \| 1` | the first of the values whose word is there; without any of them nothing changes |
| `nozzle[T \| tool] = S` | the value of one tool; `every` for all |
| `when COND: ACTION` | only if the condition holds; if nobody can say, what the action changes is unknown |
| `forget FIELDS: reason` | unknown from here on. If `x`, `y` or `z` is forgotten the head may also have moved; no move is listed |
| `place x = X` | the coordinate gets another number, the machine stays |
| `shift x to X`, `shift x by X` | the same, by an offset that homing keeps |
| `move`, `arc`, `home`, `firmware retraction` | with the words of the command, and the rules of the line |
| `ignore`, `stop` | the rest of the cell does not count; the firmware ends the print |

Capitals are words of the command, small letters are fields, `#` is the number of a `T` and `NAME` the command itself.
A word in a condition means that it is there with a number, `letter A` that it is there at all. `examples` are lines for the
generator; `forms` are more of them, for the conditions of a cell; `not_in_harness` says why the Klipper harness cannot
read one. The `[[rule]]` entries are for a whole line or move: which command runs, which letter counts, the checksum.

## Programs

`cases.py` puts each example and form in each of 17 starting states, each two examples on two lines and on one line in both
orders, and makes every sequence of three lines that set a mode, a coordinate or a factor. Two moves at the end show
what is in force. `print` and `e` do the same in the middle of a print, for `tools/rewrite_filament_diff.py`: it runs
`dry rewrite-gcode` on them in every mode and compares the filament before and after on the three firmwares. A test holds that every statement of the table is reached, and every condition met and not met.
**A missing case goes into the table or into `cases.py`, not into a script of one's own.**

## How far it is confirmed

- **Klipper:** the program itself. After every line of the corpus and of the generated programs the interpreter has Klipper's
  values. What the harness cannot read is named by `cases.py`.
- **Marlin and RepRapFirmware:** their source, read by us, and the examples in `tools/tests/test_machine_model.py`. No
  program confirms it yet. `check.py` counts cells marked `unconfirmed`.

## Assumed

- Marlin is built with the options of its `Configuration*.h`; RepRapFirmware runs in FFF mode without an attached computer.
- The configuration replaces no built-in command (`rename_existing`, `[homing_override]`), and Klipper has the sections
  `gcode_arcs`, `firmware_retraction` and `display_status`.
- A tool, heater or fan that the file names exists. Fan 0 is the part fan. The axes are homed.
- Modes, factors, offsets and `E` have their power-on values when a job starts, as ADR 0004 decides. No firmware promises it.
- A job has a tool. RepRapFirmware pushes no filament without one, and the file may not show which one is active.
- The files of RepRapFirmware for homing, probing and tool changes do what their name says and nothing else.

## Not covered

- Acceleration, jerk, pressure advance, input shaping; time, waits, and whether a temperature is reached.
- The contents of macros, conditions and expressions, and saved states (`RESTORE_GCODE_STATE`, `M121`, `M220 R`).
- Offsets between tools, mixing extruders, `E` as a volume (`M200` makes the flow unknown), standby temperatures.
- Limits: the size of the machine, homing before a move, cold or too long extrusion, clamped speeds and temperatures. Marlin
  drops a cold extrusion by default, and Klipper ends the print; here it is pushed.
- Bed levelling, skew, babystepping, workplaces, the path of an arc between its ends, cancelled objects.
- CRC checksums and line numbers sent by a host, lines above 255 characters on RepRapFirmware, negative values of `M106` on
  Marlin.

## New versions

`python3 -I command_list.py KLIPPER MARLIN RRF PROFILES...` writes `commands.txt` again. Then `check.py SOURCES -v` prints every
cited line, to be read again.
