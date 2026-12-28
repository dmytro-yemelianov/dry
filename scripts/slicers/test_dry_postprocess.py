"""The disabled shell hook must refuse and leave its input alone, with or without `dry` on PATH."""

import os
import subprocess
from pathlib import Path

import pytest

HOOK = Path(__file__).with_name("dry_postprocess.sh")


@pytest.mark.parametrize("dry_on_path", [False, True])
def test_hook_refuses_and_leaves_input_untouched(tmp_path, dry_on_path):
    program = tmp_path / "part.gcode"
    program.write_bytes(b"G90\r\nG1 X10 ; \xff\n")
    program.chmod(0o600)
    link = tmp_path / "link.gcode"
    link.symlink_to(program)
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    if dry_on_path:
        fake = bin_dir / "dry"
        fake.write_text("#!/bin/sh\nexit 0\n")
        fake.chmod(0o755)

    run = subprocess.run(
        ["bash", str(HOOK), str(link)],
        env={**os.environ, "PATH": f"{bin_dir}:/usr/bin:/bin"},
        capture_output=True,
        text=True,
    )

    assert run.returncode == 1
    assert run.stdout == ""
    assert "NOT processed" in run.stderr
    assert link.is_symlink()
    assert program.read_bytes() == b"G90\r\nG1 X10 ; \xff\n"
    assert program.stat().st_mode & 0o777 == 0o600
