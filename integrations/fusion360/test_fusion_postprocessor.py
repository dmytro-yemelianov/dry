"""The post refuses the arcs it would write without Z (#402)."""
import json
import subprocess
from pathlib import Path

import pytest

HARNESS = Path(__file__).parent / "post_harness.js"
XY, ZX, YZ = 0, 1, 2


def circular(start, arc, plane=XY, helical=False):
    call = {"start": dict(zip("xyz", start)), "arc": arc, "plane": plane, "helical": helical}
    out = subprocess.run(["node", str(HARNESS), json.dumps(call)], capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


@pytest.mark.parametrize(
    "start, arc, plane, helical",
    [
        ((10, 0, 0), [False, 0, 0, 0, -10, 0, -3, 500], XY, True),
        ((0, 0, 0), [True, 5, 0, 0, 10, 0, 0, 500], ZX, False),
        ((0, 0, 0), [True, 0, 5, 0, 0, 10, 0, 500], YZ, False),
    ],
)
def test_refuses_helical_and_vertical_plane_arcs(start, arc, plane, helical):
    result = circular(start, arc, plane, helical)
    assert result["lines"] == []
    assert "#402" in result["error"]
    assert "LinuxCNC post" in result["error"]


def test_still_writes_a_flat_xy_arc():
    result = circular((10, 0, -1), [False, 0, 0, -1, -10, 0, -1, 500])
    assert result["error"] is None
    assert result["lines"] == ["G3 X-10.0000 Y0.0000 I-10.0000 J0.0000 F500.0"]
