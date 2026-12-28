"""Unit and end-to-end tests for the Moonraker hook."""

import json
import os
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

sys.path.insert(0, str(Path(__file__).parent))
import dry_moonraker_hook as hook

SCRIPT = Path(hook.__file__)
UNSAFE = b"G21\nG90\nM83\nG1 X9000 E500 F1800\n"
ERROR = {"rule": "bounds", "severity": "error", "message": "out of bounds"}


def fake_dry(report=None, raises=None):
    def verify(text, contracts):
        if raises:
            raise raises
        return json.dumps(report)

    return SimpleNamespace(_native=SimpleNamespace(verify_gcode_to_report_wasm=verify))


def run(*args, pythonpath=None):
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
    env.pop("PYTHONPATH", None)
    if pythonpath:
        env["PYTHONPATH"] = pythonpath
    return subprocess.run(
        [sys.executable, str(SCRIPT), *map(str, args)], capture_output=True, text=True, env=env
    )


@pytest.fixture
def gcode(tmp_path):
    path = tmp_path / "part.gcode"
    path.write_bytes(UNSAFE)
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
    result = hook.inspect_klipper_gcode(str(gcode))
    assert result["passed"] is False and result["verified"] is False
    assert "dry review-gcode" in result["reason"]


def test_missing_file():
    result = hook.inspect_klipper_gcode("/nonexistent.gcode")
    assert result["passed"] is False
    assert "dry review-gcode" in result["reason"]


@pytest.mark.parametrize("findings, passed", [([], True), ([ERROR], False)])
def test_verifier_result(gcode, monkeypatch, findings, passed):
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": findings}))
    result = hook.inspect_klipper_gcode(str(gcode))
    assert result["passed"] is passed and result["verified"] is True
    assert result["error_count"] == len(findings)


def test_cli_missing_verifier(gcode):
    proc = run(gcode)
    assert proc.returncode == 1
    assert json.loads(proc.stdout)["passed"] is False
    assert "dry review-gcode" in proc.stdout
    assert gcode.read_bytes() == UNSAFE


def test_cli_passed(gcode, tmp_path):
    pkg = tmp_path / "fake" / "dry"
    pkg.mkdir(parents=True)
    (pkg / "__init__.py").write_text(
        "class _native:\n"
        "    verify_gcode_to_report_wasm = staticmethod(lambda t, c: '{\"findings\": []}')\n"
    )
    assert run(gcode, pythonpath=str(pkg.parent)).returncode == 0
    assert gcode.read_bytes() == UNSAFE


def test_cli_missing_argument():
    proc = run()
    assert proc.returncode != 0
    assert "Usage" in proc.stderr


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__]))
