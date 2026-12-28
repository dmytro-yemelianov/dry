"""Unit and end-to-end tests for the LinuxCNC filter."""

import json
import os
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

sys.path.insert(0, str(Path(__file__).parent))
import dry_linuxcnc_filter as hook

SCRIPT = Path(hook.__file__)
UNSAFE = b"G21\nG90\nM83\nG1 X9000 E500 F1800\n"
ERROR = {"rule": "bounds", "severity": "error", "message": "out of bounds"}


def fake_dry(report=None, raises=None):
    def verify(text, contracts):
        if raises:
            raise raises
        text.encode("utf-8")  # the real binding only accepts valid UTF-8
        return json.dumps(report)

    return SimpleNamespace(_native=SimpleNamespace(verify_gcode_to_report_wasm=verify))


def run(*args, pythonpath=None, stdin=None):
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
    env.pop("PYTHONPATH", None)
    if pythonpath:
        env["PYTHONPATH"] = pythonpath
    return subprocess.run(
        [sys.executable, str(SCRIPT), *map(str, args)], capture_output=True, input=stdin, env=env
    )


def fake_package(tmp_path, findings):
    pkg = tmp_path / "fake" / "dry"
    pkg.mkdir(parents=True)
    report = json.dumps({"findings": findings})
    (pkg / "__init__.py").write_text(
        "class _native:\n"
        f"    verify_gcode_to_report_wasm = staticmethod(lambda t, c: {report!r})\n"
    )
    return str(pkg.parent)


@pytest.fixture
def ngc(tmp_path):
    path = tmp_path / "part.ngc"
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
def test_unverified_raises(monkeypatch, dry):
    monkeypatch.setattr(hook, "dry", dry)
    with pytest.raises(hook.VerificationError, match="NOT VERIFIED.*dry review-gcode"):
        hook.filter_linuxcnc_gcode(UNSAFE.decode())


def test_error_raises(monkeypatch):
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": [ERROR]}))
    with pytest.raises(hook.VerificationError, match="REJECTED.*out of bounds"):
        hook.filter_linuxcnc_gcode(UNSAFE.decode())


def test_clean_passes(monkeypatch):
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": []}))
    out = hook.filter_linuxcnc_gcode("G1 X1 (caf\udcb0)\n")
    assert out.startswith("(Filtered with Dry")
    assert out.endswith("G1 X1 (caf\udcb0)\n")


@pytest.mark.parametrize("use_stdin", [False, True])
def test_cli_missing_verifier_emits_nothing(ngc, use_stdin):
    proc = run(stdin=UNSAFE) if use_stdin else run(ngc)
    assert proc.returncode == 1
    assert proc.stdout == b""
    assert b"NOT VERIFIED" in proc.stderr and b"dry review-gcode" in proc.stderr
    assert ngc.read_bytes() == UNSAFE


def test_cli_rejected_emits_nothing(ngc, tmp_path):
    proc = run(ngc, pythonpath=fake_package(tmp_path, [ERROR]))
    assert proc.returncode == 1
    assert proc.stdout == b""
    assert b"REJECTED" in proc.stderr
    assert ngc.read_bytes() == UNSAFE


def test_cli_passed_preserves_bytes(ngc, tmp_path):
    content = b"G1 X1 (\xb0)\r\nM30\r\n"
    ngc.write_bytes(content)
    proc = run(ngc, pythonpath=fake_package(tmp_path, []))
    assert proc.returncode == 0, proc.stderr
    assert proc.stdout.endswith(content)
    assert ngc.read_bytes() == content


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__]))
