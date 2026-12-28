# Dry Slicer Post-Processing Hook

> **Disabled.** The dry Python package has no G-code verifier yet, so this hook refuses every file:
> it exits `1` and leaves the G-code untouched. Do not add it to a slicer profile expecting a
> safety check. To check a file, run `dry review-gcode <file>`.

For **OrcaSlicer**, **PrusaSlicer**, **BambuStudio**, and **SuperSlicer**.

---

## 1. Quickstart Configuration

### PrusaSlicer & SuperSlicer
1. Open **Print Settings** $\to$ **Output options**.
2. Under **Post-processing scripts**, add:
   ```bash
   /usr/bin/python3 /path/to/dry/integrations/slicers/dry_slicer_postprocess.py;
   ```
3. (Optional) Pass flags for specific safety contracts:
   ```bash
   /usr/bin/python3 /path/to/dry/integrations/slicers/dry_slicer_postprocess.py --max-flow 25.0 --max-accel 5000;
   ```

### OrcaSlicer & BambuStudio
1. Open **Process Settings** $\to$ **Others** $\to$ **Post-processing scripts**.
2. Add:
   ```bash
   /usr/bin/python3 /path/to/dry/integrations/slicers/dry_slicer_postprocess.py;
   ```

---

## 2. Behavior

| Situation | Exit | G-code | `[filename].dry.html` |
|---|---|---|---|
| Not verified (always, today) | 1 | untouched | NOT VERIFIED |
| Verifier ran, found errors | 1 | untouched | REJECTED |
| Verifier ran, no errors | 0 | header prepended, replaced atomically | VERIFIED SAFE |
| `--no-verify` | 0 | unchanged (copied as is with `--output`) | NOT VERIFIED |

`--no-report` suppresses the report. `--arc-fit` is not implemented and is refused.
