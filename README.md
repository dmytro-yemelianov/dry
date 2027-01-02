# DryMachina (`dry`)

[![Version](https://img.shields.io/badge/version-0.13.0-blue.svg)](Cargo.toml)
[![License: BUSL-1.1](https://img.shields.io/badge/License-BUSL--1.1-blue.svg)](LICENSE)
[![Rust: 1.88+](https://img.shields.io/badge/rust-1.88+-orange.svg)](https://www.rust-lang.org/)
[![Python: 3.9+](https://img.shields.io/badge/python-3.9+-green.svg)](https://www.python.org/)
[![TypeScript: 5.6+](https://img.shields.io/badge/typescript-5.6+-blue.svg)](https://www.typescriptlang.org/)
[![Formal: Lean 4](https://img.shields.io/badge/formal-Lean%204-purple.svg)](formal/)

**Dry is a toolpath compiler.** A design is a program written as code. Dry lowers it to the Dry IR, a resolved toolpath
in physical units, checks and simulates it, and writes the program for one machine. Reading G-code that Dry did not
write is one front end of it, and checking that G-code is one pass. A Rust engine with a CLI and Python, TypeScript and
WebAssembly bindings.

It is for people who write toolpaths as code because a slicer cannot make the print they want. The first is a maker the
owner knows, who has a Bambu Lab X1C.

> **State (2027-01-02).** `dry compile` writes a complete file for Klipper, Marlin and RepRapFirmware from a design and a
> printer profile: start, modes, temperature, fan, motion, end. It reads the file back before it writes it, and draws a
> picture from it. Of the six gates of stage 1, [computed in CI](docs/plan.md), 1, 2, 3 and 5 hold; the start and end of a
> printer with closed firmware (4) and a real print (6) are not there. **No file of it has been printed yet.** The engine
> also still gives wrong answers about G-code that Dry did not write; [`docs/plan.md`](docs/plan.md) counts them. Read
> [`docs/14-known-limitations.md`](docs/14-known-limitations.md#writing-a-complete-file) before you rely on a result.

---

## 1. What it is

[`docs/00-vision-and-scope.md`](docs/00-vision-and-scope.md) is the full statement. In short:

- **Stage 1.** `dry` takes a design and a machine profile and writes a file a printer can run from cold: start sequence,
  units and modes, temperatures, fan, the design's motion, end sequence, with a picture drawn from the file. `dry compile`
  does this with a profile whose start and end are plain commands. It is not done: nothing has been printed, and the start
  and end of a Bambu Lab printer are not made yet. `dry emit` writes the motion of a resolved IR alone.
- **Stage 2.** The 28 gallery designs become complete files for Klipper, Marlin and RepRapFirmware (Duet).
- **Reading other G-code.** `review-gcode` says for every rule of the printer's profile that it holds, that it is broken
  at line N, or that it could not be checked because a value is unknown from line N on. `dry import-printer-cfg` makes a
  profile from a Klipper `printer.cfg`. Only Klipper is run for comparison in CI; Marlin and RepRapFirmware rest on their
  source.
- **Rewrite.** `rewrite-gcode --mode safe` rewrites the moves it fully understands, copies every other line and keeps
  the print the same. Today it gives the slicer files of the corpus more lines, not fewer ([F103](docs/findings.md)).
- **Not.** Dry does not slice meshes and does not replace a slicer.

---

## 2. What is in the repository

| Part | State |
|---|---|
| Designs written as code (Python, TypeScript, Rust), the Dry IR, emit of printer G-code | The compiler. `dry compile` writes the complete file of a printer; none has been printed yet |
| Check, import and safe rewrite of printer G-code for Klipper, Marlin and RepRapFirmware | A front end and a pass of the compiler. It still gives wrong answers |
| CNC: RS-274, GRBL, pockets | Frozen. Experimental, with some outputs disabled |
| Robots, 5-axis, lathe, TPMS infill, Studio, the hosted service with its verify container, the licence issuer | Frozen. They promise nothing, and many outputs known to be wrong are [disabled](docs/14-known-limitations.md#disabled-outputs) |

Levels by feature: [`docs/16-support-matrix.md`](docs/16-support-matrix.md).

---

## 3. Quickstart

### A. Rust CLI (`dry-cli`)
```bash
# Build the CLI
cargo build -p dry-cli --release

# Write a complete printer file for a design, and a picture of it (square.svg)
cargo run -p dry-cli --bin dry -- compile conformance/gcode/square.json --profile conformance/stage1/klipper.profile.json -o square.gcode

# Check a G-code file against the limits of the printer
cargo run -p dry-cli --bin dry -- review-gcode examples/part.gcode --bounds 0,250,0,210,0,220 --speed-range 1,18000

# Rewrite the moves Dry fully understands; the print stays the same
cargo run -p dry-cli --bin dry -- rewrite-gcode examples/part.gcode --mode safe -o rewritten.gcode

# Inspect & simulate a design
cargo run -p dry-cli --bin dry -- inspect conformance/gcode/square.json
cargo run -p dry-cli --bin dry -- simulate conformance/gcode/square.json
```

### B. Python SDK (`py/`)
```python
import dry

# Build a parametric toolpath with arc-native moves
design = (
    dry.Design()
    .geometry(width=0.6, height=0.2)
    .extruder(True)
    .point(0, 0, 0.2)
    .point(50, 0, 0.2)
    .arc(cx=50, cy=25, x=50, y=50) # G3 arc
    .point(0, 50, 0.2)
)

# Simulate physics and kinematic cycle time
metrics = design.simulate()
print(f"Machining Time: {metrics['total_time_s']:.1f}s, Segments: {metrics['segment_count']}")

# Verify safety contracts
report = design.verify(bounds=[[0, 200], [0, 200], [0, 200]], speed_range=[1, 18000])
print(f"Safety Violations: {len(report['findings'])}")

# The design's moves as G-code, without a start, an end or temperatures
gcode_lines = design.gcode(flavor="klipper")

# The design as a file for `dry compile`, which writes the complete printer file
import json
with open("part.json", "w") as file:
    json.dump({"ops": design.ops}, file)
```
```bash
cargo run -p dry-cli --bin dry -- compile part.json --profile conformance/stage1/klipper.profile.json -o part.gcode
```
The profile holds the start and the end of your printer: copy `conformance/stage1/klipper.profile.json`, put your own in, and
read the warnings that `compile` prints.

### C. TypeScript & In-Browser WebAssembly SDK (`sdk/ts/` & `web/`)
```typescript
import { Design } from '@dry/sdk';

const design = new Design()
  .geometry(0.6, 0.2)
  .extruder(true)
  .point(10, 0, 0.2)
  .arc({ cx: 0, cy: 0, x: 0, y: 10 })
  .point(0, 20, 0.2);

// Client-side simulation & verification via WebAssembly
const report = design.verify({ bounds: [[0, 200], [0, 200], [0, 200]] });
console.log(design.gcode().join('\n'));
```

### D. Docker Container Verification Daemon (`containers/verify-runner`)
Part of the hosted service, which is frozen: it is built and tested, and promises nothing.
```bash
# Build multi-arch container image
docker build -f containers/verify-runner/Dockerfile -t dry-verify-runner .

# Run high-throughput streaming verification daemon
docker run -p 8080:8080 dry-verify-runner

# Verify G-code payload via HTTP API
curl -X POST http://localhost:8080/verify \
  -H "Content-Type: text/plain" \
  -H "X-Dry-Contracts: {\"bounds\":[[0,250],[0,210],[0,220]],\"max_feedrate\":18000}" \
  --data-binary @examples/part.gcode
```

### E. AI Model Context Protocol (MCP) Server (`sdk/mcp/`)
Build the server first (`cd sdk/mcp && npm ci && npm run build`; the package is not published). Connect Claude
Desktop, Cursor, or autonomous AI agents to it. Its safety check never reports a file as
safe and its pocket tool is [disabled](docs/14-known-limitations.md#disabled-outputs):
```json
{
  "mcpServers": {
    "dry": {
      "command": "node",
      "args": ["/path/to/dry/sdk/mcp/dist/index.js"]
    }
  }
}
```

---

## 4. Documentation Index

| Guide / Specification | Topic & Scope |
|---|---|
| [`docs/00-vision-and-scope.md`](docs/00-vision-and-scope.md) | What Dry is, for whom first, where the code stands, stage 1 and stage 2, and what it is not |
| [`docs/01-architecture.md`](docs/01-architecture.md) | Detailed IR dialect specifications (L0–L3), toolframe, and units |
| [`docs/02-roadmap.md`](docs/02-roadmap.md) | Multi-phase development roadmap and milestone gates |
| [`docs/03-conformance.md`](docs/03-conformance.md) | Conformance oracle testing and parity gates |
| [`docs/06-lattice-research-codegen.md`](docs/06-lattice-research-codegen.md) | Star-polygon architectured planar lattice generators |
| [`docs/07-tpms-codegen.md`](docs/07-tpms-codegen.md) | TPMS minimal surface implicit-field contour generators |
| [`docs/10-dry-ir-v0-spec.md`](docs/10-dry-ir-v0-spec.md) | Normative Dry IR v0 specification (JSON + DRY0/DRY1 binary) |
| [`docs/11-profiles-and-reports.md`](docs/11-profiles-and-reports.md) | Machine profiles and verification report schemas |
| [`docs/13-performance-and-scale.md`](docs/13-performance-and-scale.md) | Memory model, streaming codecs, and benchmarks |
| [`docs/17-provenance-and-licensing.md`](docs/17-provenance-and-licensing.md) | Auditable corpus-provenance ledger & dependency audit |
| [`docs/22-krl-emit.md`](docs/22-krl-emit.md) | KUKA Robot Language (KRL) kinematics and emission |
| [`docs/26-industrial-certification-and-standards.md`](docs/26-industrial-certification-and-standards.md) | Industrial compliance evidence kits (DO-178C, ISO 26262, IEC 62304) |
| [`docs/27-verification-deployment-architecture.md`](docs/27-verification-deployment-architecture.md) | 3-Tier Multi-Modal Verification Architecture (Wasm, Edge, Container) |
| [`docs/CLEANROOM.md`](docs/CLEANROOM.md) | Clean-room provenance policy and oracle quarantine rules |
| [`AUTHORS.md`](AUTHORS.md) | Authors, maintainers, academic research citations, and DCO 1.1 |

---

## 5. Clean-Room Provenance & Oracle Isolation

Dry is an **independent, clean-room implementation** authored from specification and first principles. FullControl (GPLv3) is used solely as an external dev/CI-time test oracle generating reference outputs for regression verification. No FullControl source code is copied into or shipped with Dry. See [`docs/CLEANROOM.md`](docs/CLEANROOM.md) and [`docs/17-provenance-and-licensing.md`](docs/17-provenance-and-licensing.md).

---

## 6. License & Commercial Terms

Beginning with version 0.10.0, DryMachina is licensed under the **Business Source License 1.1
(BUSL-1.1)**. Earlier releases retain the terms distributed with them.

- **Non-production use:** BUSL-1.1 permits copying, modification, redistribution, and
  non-production use.
- **Basic production grant:** Production use is permitted for one natural-person User and one
  physical Production Machine, provided it is not a Competing Service. Use beyond any of those
  limits requires a commercial license.
- **No telemetry enforcement:** The cap is a legal, self-assessed condition. DryMachina does not
  meter it or phone home.
- **Rolling MIT conversion:** Version 0.11.0 converts to the standard permissive **MIT License** on
  2030-09-06. Version 0.10.0 retains its own 2030-09-05 Change Date.

See [`LICENSE`](LICENSE), [`NOTICE`](NOTICE), [`AUTHORS.md`](AUTHORS.md), and [`TRADEMARKS.md`](TRADEMARKS.md) for full terms.
