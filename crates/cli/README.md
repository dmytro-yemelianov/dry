# `dry-cli` (`dry`) — Command-Line Compiler Interface

[![License: BUSL-1.1](https://img.shields.io/badge/License-BUSL--1.1-blue.svg)](../../LICENSE)

The command-line tool of Dry, a toolpath compiler. A design is a program written as code. Dry lowers it to the Dry IR (a resolved toolpath in physical units), checks and simulates it, and writes the program for one machine.

---

## 1. Quickstart

### Build
```bash
cargo build -p dry-cli --release
```

### Common Commands
```bash
# 1. Write a complete printer file for a design, and a picture of it (square.svg)
dry compile conformance/gcode/square.json --profile conformance/stage1/klipper.profile.json -o square.gcode

# 2. Emit the motion of a Dry IR, without a start, an end or temperatures
dry emit model.dry.json -o output.gcode

# 3. Inspect & Simulate cycle metrics
dry inspect model.dry.json
dry simulate model.dry.json

# 4. Post-slicer G-code Review & Safety Verification
dry review-gcode slicer_output.gcode --bounds 0,250,0,210,0,220 --speed-range 1,18000

# 5. G-code Normalization & Optimization (merge collinear moves)
dry rewrite-gcode raw.gcode --optimize -o optimized.gcode

# 6. Machine Profile Resolution
dry printer inspect bambu-x1c-pla
dry printer resolve bambu-x1c-pla --material dry:material/pla --nozzle 0.4 -o profile.json

# 7. Commercial License Activation (offline Ed25519 token)
dry license activate 'DRY-LICENSE-V1.eyJpZCI6Ii4uLiJ9...'
dry license status
```

### What `dry compile` does today
It takes a design (JSON with its operations at `ops`; of a design of the Python SDK that is
`json.dump({"ops": design.ops}, file)`) and a profile with `firmware.flavor`, `start_gcode` and `end_gcode`, and writes one
file for Klipper, Marlin or RepRapFirmware: start, modes, nozzle temperature, fan, motion, end. The file is read back first,
and if a move of it is not that of the design, nothing is written. The command above runs from the root of the repository.

Of the six gates of stage 1, which [CI computes](../../docs/plan.md), 1, 2, 3 and 5 hold: the file is complete, Klipper makes
the moves of the design from it, Dry reads back its length, filament and extents, and the picture is drawn from it. Gate 4,
the start and end of a printer with closed firmware, and gate 6, a real print, are not built. Nothing has been printed yet.
What it refuses, warns of and takes for granted: [known limitations](../../docs/14-known-limitations.md#writing-a-complete-file).

---

## License

Licensed under the **Business Source License 1.1 (BUSL-1.1)**. The DryMachina v0.11.0
terms convert to MIT on 2030-09-06; see [LICENSE](../../LICENSE).
