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
# 1. Emit G-code from Dry IR
dry emit model.dry.json -o output.gcode

# 2. Inspect & Simulate cycle metrics
dry inspect model.dry.json
dry simulate model.dry.json

# 3. Post-slicer G-code Review & Safety Verification
dry review-gcode slicer_output.gcode --bounds 0,250,0,210,0,220 --speed-range 1,18000

# 4. G-code Normalization & Optimization (merge collinear moves)
dry rewrite-gcode raw.gcode --optimize -o optimized.gcode

# 5. Machine Profile Resolution
dry printer inspect bambu-x1c-pla
dry printer resolve bambu-x1c-pla --material dry:material/pla --nozzle 0.4 -o profile.json

# 6. Commercial License Activation (offline Ed25519 token)
dry license activate 'DRY-LICENSE-V1.eyJpZCI6Ii4uLiJ9...'
dry license status
```

---

## License

Licensed under the **Business Source License 1.1 (BUSL-1.1)**. The DryMachina v0.11.0
terms convert to MIT on 2030-09-06; see [LICENSE](../../LICENSE).
