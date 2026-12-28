#!/usr/bin/env python3
"""Dry Slicer Post-Processing hook for OrcaSlicer, PrusaSlicer, BambuStudio & SuperSlicer.

DISABLED: the dry Python package has no G-code verifier yet, so this hook refuses every file
(exit 1, input left untouched). Use `dry review-gcode <file>` to check G-code.

Usage as a Slicer Post-Processing Script:
    In Slicer -> Print Settings -> Output options -> Post-processing scripts:
    /path/to/python3 /path/to/dry_slicer_postprocess.py ;
"""

import argparse
import html
import json
import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

try:
    import dry
except Exception:
    # Fall back to the in-tree package; a broken install means "not verified", not a crash.
    try:
        sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "py" / "python"))
        import dry
    except Exception:
        dry = None

REVIEW_HINT = (
    "Use `dry review-gcode <file>` instead (add --profile, --max-flow or --bounds for limits)."
)


class NotVerified(Exception):
    """No trustworthy verification result exists for the file."""


def _run_verifier(content: str, contracts: Dict[str, Any]) -> List[Dict[str, Any]]:
    """Return the verifier's findings; raise NotVerified for anything short of a sound report."""
    verify = getattr(getattr(dry, "_native", None), "verify_gcode_to_report_wasm", None)
    if verify is None:
        reason = "the dry Python package is not importable" if dry is None else (
            "the installed dry Python package has no G-code verifier"
        )
        raise NotVerified(f"{reason}. {REVIEW_HINT}")
    try:
        report = json.loads(verify(content, json.dumps(contracts)))
        findings = report["findings"]
        if not isinstance(findings, list) or any(
            f["severity"] not in ("error", "warning") for f in findings
        ):
            raise ValueError("unexpected findings")
        if report.get("segments_inspected", 1) == 0:
            raise ValueError("no segments were inspected")
    except Exception as e:
        raise NotVerified(f"verification failed ({type(e).__name__}: {e}). {REVIEW_HINT}") from e
    return findings


def parse_slicer_comments(gcode_text: str) -> Dict[str, Any]:
    """Extract slicer metadata comments (e.g. filament type, layer count, printer model)."""
    meta: Dict[str, Any] = {}
    lines = gcode_text.splitlines()
    for line in lines[:100]:
        line_str = line.strip()
        if line_str.startswith(";"):
            clean = line_str.lstrip(";").strip()
            if "=" in clean:
                k, v = clean.split("=", 1)
                meta[k.strip()] = v.strip()
            elif ":" in clean:
                k, v = clean.split(":", 1)
                meta[k.strip()] = v.strip()
    return meta


def _atomic_write(target: str, data: bytes, mode_from: str) -> None:
    """Replace `target` with `data` in one step, keeping the permissions of the file it replaces."""
    target = os.path.realpath(target)
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(target), prefix=".dry-")
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(data)
        shutil.copymode(target if os.path.exists(target) else mode_from, tmp)
        os.replace(tmp, target)
    finally:
        if os.path.exists(tmp):
            os.unlink(tmp)


def process_gcode_file(
    gcode_path: str,
    verify_contracts: bool = True,
    optimize_arcs: bool = False,
    generate_report: bool = True,
    output_path: Optional[str] = None,
    max_flow_mm3_s: Optional[float] = None,
    max_accel_mm_s2: Optional[float] = None,
    bounds: Optional[Tuple[float, float, float, float, float, float]] = None,
) -> Dict[str, Any]:
    """Verify a G-code file and, only if it passed, prepend the verification header.

    `passed` is True only when the verifier ran and returned no errors. Otherwise the input is not
    modified and no output is written, except that `verify_contracts=False` copies it unchanged to
    `output_path`.
    """
    if optimize_arcs:
        raise ValueError("--arc-fit is not implemented: this hook does not fit arcs. Remove the flag.")

    path = Path(gcode_path)
    if not path.exists():
        raise FileNotFoundError(f"G-code file not found: {gcode_path}")

    raw = path.read_bytes()
    text = raw.decode("utf-8", errors="replace")
    result: Dict[str, Any] = {
        "file": str(path),
        "size_bytes": len(raw),
        "metadata": parse_slicer_comments(text),
        "findings": [],
        "passed": False,
        "verified": False,
        "skipped": not verify_contracts,
    }

    contracts: Dict[str, Any] = {}
    if max_flow_mm3_s is not None:
        contracts["max_flow"] = max_flow_mm3_s
    if bounds is not None:
        contracts["bounds"] = list(bounds)
    if max_accel_mm_s2 is not None:
        contracts["kinematics"] = {"max_acceleration_mm_s2": max_accel_mm_s2}

    if not verify_contracts:
        result["reason"] = "verification was skipped (--no-verify)."
        if output_path and os.path.realpath(output_path) != os.path.realpath(gcode_path):
            _atomic_write(output_path, raw, gcode_path)
    else:
        try:
            result["findings"] = _run_verifier(text, contracts)
            result["verified"] = True
            result["passed"] = not any(f["severity"] == "error" for f in result["findings"])
        except NotVerified as e:
            result["reason"] = str(e)

    if result["passed"]:
        header = "\n".join(
            [
                "; ====================================================================",
                "; [Dry Slicer Post-Processor v0.7.0]",
                "; Verified: PASSED (0 Errors)",
                f"; Total Findings: {len(result['findings'])}",
                "; Engine: DryMachina Deterministic Rust Wasm / Native (BUSL-1.1)",
                "; ====================================================================\n",
            ]
        )
        _atomic_write(output_path or gcode_path, header.encode("utf-8") + raw, gcode_path)

    if generate_report:
        report_html_path = path.with_suffix(".dry.html")
        generate_html_report(result, str(report_html_path))
        result["report_path"] = str(report_html_path)

    return result


def generate_html_report(result: Dict[str, Any], output_html: str) -> None:
    """Generate standalone self-contained HTML verification report."""
    findings = result.get("findings", [])
    verified = result.get("verified", False)
    errors = sum(f.get("severity") == "error" for f in findings) if verified else "n/a"
    warnings = sum(f.get("severity") == "warning" for f in findings) if verified else "n/a"

    if result["passed"]:
        badge = "✓ VERIFIED SAFE"
    elif verified:
        badge = "⚠ REJECTED (ERRORS)"
    else:
        badge = "⚠ NOT VERIFIED"

    if not verified:
        body = f"<p>NOT VERIFIED: {html.escape(result.get('reason', ''))}</p>"
    elif not findings:
        body = '<p style="color:#8b949e;">The verifier reported no findings.</p>'
    else:
        body = "".join(
            f'''<div class="finding {html.escape(f['severity'])}">
      <div class="finding-rule">{html.escape(str(f.get('rule', 'Rule')))} ({f['severity'].upper()})</div>
      <div class="finding-msg">{html.escape(str(f.get('message', '')))}</div>
    </div>'''
            for f in findings
        )

    page = f"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<title>Dry Slicer Verification Report — {html.escape(Path(result['file']).name)}</title>
<style>
  body {{ font-family: ui-sans-serif, system-ui, sans-serif; background: #0d1117; color: #e6edf3; margin: 0; padding: 24px; }}
  .container {{ max-width: 900px; margin: 0 auto; }}
  .card {{ background: #161b22; border: 1px solid #30363d; border-radius: 8px; padding: 20px; margin-bottom: 20px; }}
  h1 {{ font-size: 20px; margin-top: 0; }}
  .status-badge {{ display: inline-block; padding: 6px 14px; border-radius: 20px; font-weight: 700; font-size: 13px; }}
  .pass {{ background: rgba(63, 185, 80, 0.2); color: #3fb950; border: 1px solid #3fb950; }}
  .fail {{ background: rgba(248, 81, 73, 0.2); color: #f85149; border: 1px solid #f85149; }}
  .grid {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; margin-top: 16px; }}
  .stat {{ background: #0d1117; padding: 12px; border-radius: 6px; border: 1px solid #30363d; }}
  .stat-label {{ font-size: 11px; color: #8b949e; text-transform: uppercase; }}
  .stat-val {{ font-size: 18px; font-weight: 700; margin-top: 4px; }}
  .finding {{ background: #0d1117; border-left: 4px solid #d29922; padding: 10px 14px; margin-top: 8px; border-radius: 4px; }}
  .finding.error {{ border-left-color: #f85149; }}
  .finding-rule {{ font-weight: 700; color: #58a6ff; font-size: 13px; }}
  .finding-msg {{ font-size: 13px; margin-top: 4px; }}
</style>
</head>
<body>
<div class="container">
  <div class="card">
    <div style="display:flex; justify-content:space-between; align-items:center;">
      <h1>Dry Pre-Flight Safety Verification</h1>
      <span class="status-badge {'pass' if result['passed'] else 'fail'}">
        {badge}
      </span>
    </div>
    <div class="grid">
      <div class="stat">
        <div class="stat-label">File Size</div>
        <div class="stat-val">{result['size_bytes'] / 1024:.1f} KB</div>
      </div>
      <div class="stat">
        <div class="stat-label">Errors</div>
        <div class="stat-val">{errors}</div>
      </div>
      <div class="stat">
        <div class="stat-label">Warnings</div>
        <div class="stat-val">{warnings}</div>
      </div>
    </div>
  </div>

  <div class="card">
    <h2>Verification Findings</h2>
    {body}
  </div>
</div>
</body>
</html>"""
    with open(output_html, "w", encoding="utf-8") as f:
        f.write(page)


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Dry Slicer Post-Processor (disabled until a Python verifier exists)"
    )
    parser.add_argument("gcode_file", help="Path to input G-code file passed by slicer")
    parser.add_argument("--no-verify", action="store_true", help="Skip verification and exit 0")
    parser.add_argument("--arc-fit", action="store_true", help="Not implemented; refused")
    parser.add_argument("--no-report", action="store_true", help="Disable HTML report generation")
    parser.add_argument("--output", "-o", help="Optional output path (defaults to in-place)")
    parser.add_argument("--max-flow", type=float, help="Max volumetric flow ceiling (mm³/s)")
    parser.add_argument("--max-accel", type=float, help="Peak acceleration ceiling (mm/s²)")

    args = parser.parse_args()

    try:
        result = process_gcode_file(
            gcode_path=args.gcode_file,
            verify_contracts=not args.no_verify,
            optimize_arcs=args.arc_fit,
            generate_report=not args.no_report,
            output_path=args.output,
            max_flow_mm3_s=args.max_flow,
            max_accel_mm_s2=args.max_accel,
        )
    except ValueError as e:
        parser.error(str(e))

    if result["skipped"]:
        print("[Dry Post-Processor] Verification skipped (--no-verify). The file was not checked.")
    elif result["passed"]:
        print(f"[Dry Post-Processor] PASSED: {len(result['findings'])} findings.")
    elif result["verified"]:
        print(
            f"[Dry Post-Processor] REJECTED: {len(result['findings'])} findings. File not modified.",
            file=sys.stderr,
        )
        for f in result["findings"]:
            print(f"  {f['severity']}: {f.get('rule')}: {f.get('message')}", file=sys.stderr)
    else:
        print(f"[Dry Post-Processor] NOT VERIFIED: {result['reason']}", file=sys.stderr)
    if result.get("report_path"):
        print(f"[Dry Post-Processor] Report generated at: {result['report_path']}")

    if not (result["passed"] or result["skipped"]):
        sys.exit(1)


if __name__ == "__main__":
    main()
