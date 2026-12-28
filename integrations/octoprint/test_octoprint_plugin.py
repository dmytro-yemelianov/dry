"""Unit tests for the OctoPrint verification hook."""

import importlib.util
import json
import sys
from pathlib import Path
from types import ModuleType, SimpleNamespace

import pytest

PLUGIN = Path(__file__).parent / "__init__.py"
UNSAFE = "G21\nG90\nM83\nG1 X9000 E500 F1800\n"
ERROR = {"rule": "bounds", "severity": "error", "message": "out of bounds"}


def load(name="dry_octoprint_plugin"):
    spec = importlib.util.spec_from_file_location(name, PLUGIN)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


hook = load()


def fake_dry(report=None, raises=None):
    def verify(text, contracts):
        if raises:
            raise raises
        return json.dumps(report)

    return SimpleNamespace(_native=SimpleNamespace(verify_gcode_to_report_wasm=verify))


class Logger:
    def __init__(self):
        self.records = []

    def info(self, message):
        self.records.append(("info", message))

    def error(self, message):
        self.records.append(("error", message))


@pytest.fixture
def gcode(tmp_path):
    path = tmp_path / "part.gcode"
    path.write_text(UNSAFE)
    return path


@pytest.mark.parametrize(
    "dry",
    [
        None,
        SimpleNamespace(_native=SimpleNamespace()),
        fake_dry(raises=RuntimeError("boom")),
        fake_dry({}),
    ],
)
def test_unverified(gcode, monkeypatch, dry):
    monkeypatch.setattr(hook, "dry", dry)
    result = hook.verify_uploaded_gcode(str(gcode))
    assert result["passed"] is False and result["verified"] is False
    assert "dry review-gcode" in result["reason"]


def test_missing_file():
    result = hook.verify_uploaded_gcode("/nonexistent.gcode")
    assert result["passed"] is False
    assert "dry review-gcode" in result["reason"]


@pytest.mark.parametrize("findings, passed", [([], True), ([ERROR], False)])
def test_verifier_result(gcode, monkeypatch, findings, passed):
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": findings}))
    result = hook.verify_uploaded_gcode(str(gcode))
    assert result["passed"] is passed and result["verified"] is True
    assert result["error_count"] == len(findings)


def test_upload_event_logs_unverified_at_error_level(gcode, monkeypatch):
    plugin_module = ModuleType("octoprint.plugin")
    for name in ("StartupPlugin", "TemplatePlugin", "SettingsPlugin", "EventHandlerPlugin"):
        setattr(plugin_module, name, type(name, (), {}))
    package = ModuleType("octoprint")
    package.plugin = plugin_module
    monkeypatch.setitem(sys.modules, "octoprint", package)
    monkeypatch.setitem(sys.modules, "octoprint.plugin", plugin_module)
    module = load("dry_octoprint_plugin_hosted")

    plugin = module.__plugin_implementation__
    plugin._logger = Logger()
    plugin._settings = SimpleNamespace(get_boolean=lambda key: True, get_float=lambda key: 25.0)
    plugin._file_manager = SimpleNamespace(path_on_disk=lambda storage, path: str(gcode))
    plugin.on_event("FileAdded", {"storage": "local", "path": "part.gcode"})

    level, message = plugin._logger.records[-1]
    assert level == "error"
    assert "NOT VERIFIED" in message and "dry review-gcode" in message
    assert "not blocked" in message
    assert "block_print_on_error" not in plugin.get_settings_defaults()


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__]))
