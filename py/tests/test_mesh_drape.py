"""Test mesh BVH 5-axis draping Python API (E1.3)."""

import pytest
import dry


def test_obj_parser_and_mesh_drape():
    obj_data = """
    v 0.0 0.0 0.0
    v 20.0 0.0 5.0
    v 20.0 20.0 5.0
    v 0.0 20.0 0.0
    f 1 2 3
    f 1 3 4
    """
    mesh = dry.parse_obj_mesh(obj_data)
    assert "triangles" in mesh
    assert len(mesh["triangles"]) == 2

    options = {
        "mesh": mesh,
        "stepover": 2.0,
        "resolution": 1.0,
        "standoffOffset": 0.5,
        "pattern": "zigzag-x",
    }

    ops = dry.drape_ops(options)
    assert len(ops) > 0

    d = dry.Design()
    d.ops = [dry.Op.from_dict(op) if hasattr(dry.Op, 'from_dict') else op for op in ops]

    # The normals of the mesh reach the IR. G-code is 3-axis: rotary output is refused (#386).
    tilted = [s for s in d.ir()["segments"] if s.get("orientation") not in (None, [0.0, 0.0, 1.0])]
    assert tilted, "the drape must carry tilted orientations"
    assert len(d.gcode()) > 0
    with pytest.raises(ValueError, match="#386"):
        d.gcode(five_axis=True)
