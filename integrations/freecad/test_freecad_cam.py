"""Unit test for FreeCAD CAM integration."""

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent))
import dry_freecad_cam
from dry_freecad_cam import convert_dry_ops_to_path_commands, generate_freecad_pocket


def test_convert_dry_ops_to_path_commands():
    ops = [
        {"op": "move", "x": 10.0, "y": 20.0, "z": 5.0, "speed": 1500.0},
        {"op": "dwell", "seconds": 2.0},
    ]
    cmds = convert_dry_ops_to_path_commands(ops)
    assert len(cmds) == 2
    assert cmds[0]["name"] == "G1"
    assert cmds[0]["parameters"]["X"] == 10.0
    assert cmds[1]["name"] == "G4"


def test_arcs_are_refused():
    ops = [
        {"op": "move", "x": 10.0, "y": 20.0, "z": 5.0},
        {"op": "arc", "x": 30.0, "y": 20.0, "cx": 20.0, "cy": 20.0, "clockwise": False},
    ]
    with pytest.raises(ValueError, match="#402.*dry emit"):
        convert_dry_ops_to_path_commands(ops)


@pytest.mark.parametrize("kind", ["spline", "clothoid", "bezier", "polyline"])
def test_curves_are_refused_rather_than_dropped(kind):
    with pytest.raises(ValueError, match=f"{kind}.*#402"):
        convert_dry_ops_to_path_commands([{"op": "move", "x": 1.0}, {"op": kind}])


def test_step_slicing_is_refused_without_the_dry_package(monkeypatch):
    monkeypatch.setattr(dry_freecad_cam, "dry", None)
    with pytest.raises(ValueError, match="STEP slicing is disabled.*#402"):
        dry_freecad_cam.slice_freecad_shape_with_dry("ISO-10303-21;")


def test_generate_freecad_pocket():
    ops = generate_freecad_pocket(
        width=40.0,
        height=30.0,
        depth=4.0,
        tool_diameter=5.0,
        stepover=0.5,
        stepdown=2.0,
        feedrate=1000.0,
    )
    assert len(ops) > 0
    cmds = convert_dry_ops_to_path_commands(ops)
    assert len(cmds) > 0


if __name__ == "__main__":
    test_convert_dry_ops_to_path_commands()
    test_arcs_are_refused()
    test_generate_freecad_pocket()
    print("FreeCAD CAM integration tests passed!")
