"""Unit and end-to-end tests for the Dry Slicer Post-Processor."""

import json
import os
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

sys.path.insert(0, str(Path(__file__).parent))
import dry_slicer_postprocess as hook

SCRIPT = Path(hook.__file__)
UNSAFE = b"G21\nG90\nM83\nG1 X9000 E500 F1800\n"
# A non-UTF-8 byte in a comment must survive a rewrite.
SAFE = b"; filament_type = PLA\r\n; note = \xb0C\nG21\nG90\nM83\nG1 X10 Y10 E0.5 F1800\n"
ERROR = {"rule": "bounds", "severity": "error", "message": "X out of <bounds>"}


def fake_dry(report=None, raises=None):
    def verify(text, contracts):
        if raises:
            raise raises
        return report if isinstance(report, str) else json.dumps(report)

    return SimpleNamespace(_native=SimpleNamespace(verify_gcode_to_report_wasm=verify))


def fake_package(tmp_path, body):
    pkg = tmp_path / "fake" / "dry"
    pkg.mkdir(parents=True)
    (pkg / "__init__.py").write_text(body)
    return str(pkg.parent)


def fake_verifier_source(findings):
    report = json.dumps({"findings": findings})
    return (
        "class _native:\n"
        "    @staticmethod\n"
        "    def verify_gcode_to_report_wasm(text, contracts):\n"
        f"        return {report!r}\n"
    )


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


def assert_refused(path, result, content=UNSAFE):
    assert result["passed"] is False
    assert path.read_bytes() == content
    html = path.with_suffix(".dry.html").read_text(encoding="utf-8")
    assert "NOT VERIFIED" in html or "REJECTED" in html
    assert "VERIFIED SAFE" not in html
    assert "No safety contract violations" not in html


def test_parse_slicer_comments():
    meta = hook.parse_slicer_comments("; filament_type = PLA\n; total_layer_count: 10\n")
    assert meta == {"filament_type": "PLA", "total_layer_count": "10"}


@pytest.mark.parametrize(
    "dry",
    [
        None,
        SimpleNamespace(),
        SimpleNamespace(_native=SimpleNamespace()),
        fake_dry(raises=RuntimeError("boom")),
        fake_dry("not json"),
        fake_dry([]),
        fake_dry({}),
        fake_dry({"findings": None}),
        fake_dry({"findings": ["x"]}),
        fake_dry({"findings": [{"severity": "fatal"}]}),
        fake_dry({"findings": [], "segments_inspected": 0}),
    ],
)
def test_unverified_is_refused(gcode, monkeypatch, dry):
    monkeypatch.setattr(hook, "dry", dry)
    result = hook.process_gcode_file(str(gcode))
    assert result["verified"] is False
    assert "dry review-gcode" in result["reason"]
    assert_refused(gcode, result)
    assert "NOT VERIFIED" in gcode.with_suffix(".dry.html").read_text(encoding="utf-8")


def test_error_finding_is_rejected(gcode, monkeypatch):
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": [ERROR]}))
    result = hook.process_gcode_file(str(gcode))
    assert result["verified"] is True
    assert_refused(gcode, result)
    html = gcode.with_suffix(".dry.html").read_text(encoding="utf-8")
    assert "REJECTED" in html
    assert "X out of &lt;bounds&gt;" in html


def test_clean_report_passes_and_preserves_bytes(gcode, monkeypatch):
    gcode.write_bytes(SAFE)
    gcode.chmod(0o755)
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": [], "segments_inspected": 1}))
    result = hook.process_gcode_file(str(gcode))
    assert result["passed"] is True
    written = gcode.read_bytes()
    assert written.endswith(SAFE)
    assert b"; Verified: PASSED (0 Errors)" in written
    assert gcode.stat().st_mode & 0o777 == 0o755
    assert "VERIFIED SAFE" in gcode.with_suffix(".dry.html").read_text(encoding="utf-8")


def test_failed_replace_leaves_input_and_no_temp_file(gcode, monkeypatch):
    monkeypatch.setattr(hook, "dry", fake_dry({"findings": []}))

    def fail(src, dst):
        raise OSError("disk full")

    monkeypatch.setattr(hook.os, "replace", fail)
    with pytest.raises(OSError):
        hook.process_gcode_file(str(gcode), generate_report=False)
    assert gcode.read_bytes() == UNSAFE
    assert list(gcode.parent.iterdir()) == [gcode]


def test_arc_fit_refused(gcode):
    with pytest.raises(ValueError, match="not implemented"):
        hook.process_gcode_file(str(gcode), optimize_arcs=True)
    assert gcode.read_bytes() == UNSAFE


def test_cli_missing_verifier(gcode):
    proc = run(gcode)
    assert proc.returncode == 1
    assert "NOT VERIFIED" in proc.stderr
    assert "dry review-gcode" in proc.stderr
    assert "PASSED" not in proc.stdout + proc.stderr
    assert gcode.read_bytes() == UNSAFE


def test_cli_dry_not_importable(gcode, tmp_path):
    proc = run(gcode, pythonpath=fake_package(tmp_path, "raise ImportError('no dry')\n"))
    assert proc.returncode == 1
    assert "NOT VERIFIED" in proc.stderr
    assert gcode.read_bytes() == UNSAFE


def test_cli_output_not_created_when_unverified(gcode, tmp_path):
    out = tmp_path / "out.gcode"
    assert run(gcode, "-o", out).returncode == 1
    assert not out.exists()


def test_cli_rejected(gcode, tmp_path):
    proc = run(gcode, pythonpath=fake_package(tmp_path, fake_verifier_source([ERROR])))
    assert proc.returncode == 1
    assert "REJECTED" in proc.stderr
    assert gcode.read_bytes() == UNSAFE


def test_cli_passed(gcode, tmp_path):
    proc = run(gcode, "--no-report", pythonpath=fake_package(tmp_path, fake_verifier_source([])))
    assert proc.returncode == 0, proc.stderr
    assert "PASSED" in proc.stdout
    assert gcode.read_bytes().endswith(UNSAFE)


def test_cli_no_verify(gcode, tmp_path):
    out = tmp_path / "out.gcode"
    for args in ([], ["-o", out]):
        proc = run(gcode, "--no-verify", *args)
        assert proc.returncode == 0, proc.stderr
        assert "skipped" in proc.stdout
        assert "PASSED" not in proc.stdout + proc.stderr
        assert gcode.read_bytes() == UNSAFE
    assert out.read_bytes() == UNSAFE
    html = gcode.with_suffix(".dry.html").read_text(encoding="utf-8")
    assert "NOT VERIFIED" in html and "VERIFIED SAFE" not in html


def test_cli_arc_fit(gcode):
    proc = run(gcode, "--arc-fit", "--no-verify")
    assert proc.returncode != 0
    assert "arc" in proc.stderr.lower() and "not implemented" in proc.stderr
    assert gcode.read_bytes() == UNSAFE


if __name__ == "__main__":
    raise SystemExit(pytest.main([__file__]))
