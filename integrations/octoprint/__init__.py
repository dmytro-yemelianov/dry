# Dry G-code Verifier — OctoPrint Plugin
#
# DISABLED: the dry Python package has no G-code verifier yet, so every upload is logged as not
# verified. This plugin only writes to the log; it does not block prints.

import json
import sys
from pathlib import Path
from typing import Any, Dict, List

# Try importing OctoPrint types
try:
    import octoprint.plugin
    IN_OCTOPRINT = True
except ImportError:
    IN_OCTOPRINT = False

# Try importing Dry SDK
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


def verify_uploaded_gcode(file_path: str, contracts: Dict[str, Any] = None) -> Dict[str, Any]:
    """Verify one G-code file. `passed` is True only if the verifier ran and found no errors."""
    result = {"passed": False, "verified": False, "findings": []}
    path = Path(file_path)
    if not path.exists():
        result["error"] = "File not found"
        result["reason"] = f"File not found: {file_path}. {REVIEW_HINT}"
        return result

    try:
        content = path.read_text(encoding="utf-8", errors="replace")
        findings = _run_verifier(content, contracts or {})
    except (OSError, NotVerified) as e:
        result["reason"] = str(e)
        return result

    errors = [f for f in findings if f["severity"] == "error"]
    result.update(
        passed=not errors,
        verified=True,
        findings=findings,
        error_count=len(errors),
        warning_count=len(findings) - len(errors),
    )
    return result


def log_verification(logger: Any, file_path: str, result: Dict[str, Any]) -> None:
    """Log the outcome. Nothing here stops a print."""
    if result["passed"]:
        logger.info(f"{file_path}: verifier reported no errors.")
    elif result["verified"]:
        logger.error(
            f"{file_path}: REJECTED with {result['error_count']} error(s). Printing is not blocked."
        )
    else:
        logger.error(f"{file_path}: NOT VERIFIED: {result['reason']} Printing is not blocked.")


if IN_OCTOPRINT:
    class DryVerifierPlugin(
        octoprint.plugin.StartupPlugin,
        octoprint.plugin.TemplatePlugin,
        octoprint.plugin.SettingsPlugin,
        octoprint.plugin.EventHandlerPlugin,
    ):
        def on_after_startup(self):
            self._logger.info("Dry G-code Verifier loaded. It does not block prints.")

        def get_settings_defaults(self):
            return dict(
                auto_verify_on_upload=True,
                max_flow_mm3_s=25.0,
            )

        def get_template_configs(self):
            return [
                dict(type="tab", name="Dry Safety", custom_bindings=False),
                dict(type="settings", custom_bindings=False),
            ]

        def on_event(self, event, payload):
            if event == "FileAdded" and self._settings.get_boolean(["auto_verify_on_upload"]):
                name = payload.get("path")
                if name and name.lower().endswith(".gcode"):
                    try:
                        file_path = self._file_manager.path_on_disk(payload.get("storage"), name)
                    except Exception:
                        file_path = name  # e.g. SD-card storage; reported as not verified
                    res = verify_uploaded_gcode(
                        file_path,
                        {"max_flow": self._settings.get_float(["max_flow_mm3_s"])}
                    )
                    log_verification(self._logger, name, res)

    __plugin_name__ = "Dry Safety Verifier"
    __plugin_description__ = "Logs G-code verification results. Does not block prints."
    __plugin_pythoncompat__ = ">=3.8,<4"
    __plugin_implementation__ = DryVerifierPlugin()
