#!/usr/bin/env python3
"""Moonraker / Klipper pre-print check script for one G-code file.

DISABLED: the dry Python package has no G-code verifier yet, so every file is reported as not
verified (exit 1). Use `dry review-gcode <file>` to check G-code. This script does not subscribe to
Moonraker or block prints.
"""

import json
import sys
from pathlib import Path
from typing import Any, Dict, List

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


def inspect_klipper_gcode(gcode_path: str, max_flow_mm3_s: float = 25.0) -> Dict[str, Any]:
    """Verify one G-code file. `passed` is True only if the verifier ran and found no errors."""
    path = Path(gcode_path)
    result = {"passed": False, "verified": False, "findings": [], "file": str(path)}
    if not path.exists():
        result["error"] = f"File {gcode_path} not found"
        result["reason"] = f"File {gcode_path} not found. {REVIEW_HINT}"
        return result

    try:
        content = path.read_text(encoding="utf-8", errors="replace")
        findings = _run_verifier(content, {"max_flow": max_flow_mm3_s})
    except (OSError, NotVerified) as e:
        result["reason"] = str(e)
        return result

    errors = [f for f in findings if f["severity"] == "error"]
    result.update(passed=not errors, verified=True, findings=findings, error_count=len(errors))
    return result


if __name__ == "__main__":
    if len(sys.argv) < 2:
        print("Usage: python3 dry_moonraker_hook.py <path/to/file.gcode>", file=sys.stderr)
        sys.exit(2)
    res = inspect_klipper_gcode(sys.argv[1])
    print(json.dumps(res, indent=2))
    sys.exit(0 if res["passed"] else 1)
