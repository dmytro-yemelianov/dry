#!/usr/bin/env python3
"""LinuxCNC & Machinekit RS-274 G-Code Pre-Filter.

DISABLED: the dry Python package has no G-code verifier yet, so this filter refuses every program
(exit 1, nothing on stdout). Use `dry review-gcode <file>` to check G-code.

Configured in LinuxCNC INI file under [FILTER] section:
    [FILTER]
    PROGRAM_EXTENSION = .ngc, .nc, .tap Dry Safety Filter
    ngc = /usr/bin/python3 /path/to/dry_linuxcnc_filter.py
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


class VerificationError(Exception):
    """The program must not be loaded: it was rejected or could not be verified."""


def filter_linuxcnc_gcode(
    gcode_text: str,
    max_feedrate: float = 5000.0,
) -> str:
    """Return the program with a header if it passed verification, else raise VerificationError."""
    # Bytes that are not UTF-8 survive in the output; the verifier sees replacement characters.
    checked = gcode_text.encode("utf-8", "surrogateescape").decode("utf-8", "replace")
    try:
        findings = _run_verifier(checked, {"speed_range": [0.0, max_feedrate]})
    except NotVerified as e:
        raise VerificationError(f"NOT VERIFIED: {e}") from e

    errors = [f for f in findings if f["severity"] == "error"]
    if errors:
        raise VerificationError(f"REJECTED: {errors[0].get('message', 'Contract violation')}")

    header = "(Filtered with Dry LinuxCNC Safety Filter v0.7.0)\n"
    return header + gcode_text


def main() -> None:
    if len(sys.argv) < 2:
        # Read from stdin
        data = sys.stdin.buffer.read()
    else:
        data = Path(sys.argv[1]).read_bytes()

    try:
        output = filter_linuxcnc_gcode(data.decode("utf-8", "surrogateescape"))
    except VerificationError as e:
        print(f"[Dry LinuxCNC Filter] {e}", file=sys.stderr)
        sys.exit(1)
    sys.stdout.buffer.write(output.encode("utf-8", "surrogateescape"))


if __name__ == "__main__":
    main()
