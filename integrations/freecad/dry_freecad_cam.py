"""FreeCAD Path & CAM Workbench Module for Dry.

Connects FreeCAD to Dry for:
1. STEP slicing (disabled, #402).
2. Conversion of Dry L1/L2 toolpaths into native FreeCAD Path commands (arcs are refused, #402).
3. Parametric 3D stepped pocket and lathe OD turning toolpath generation.
"""

import json
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional, Tuple

try:
    import FreeCAD
    import Path as FreeCADPath
    import Part
    IN_FREECAD = True
except ImportError:
    IN_FREECAD = False

# Try importing Dry SDK
try:
    import dry
except ImportError:
    repo_root = Path(__file__).resolve().parents[2]
    py_pkg = repo_root / "py" / "python"
    if py_pkg.exists():
        sys.path.insert(0, str(py_pkg))
        import dry
    else:
        dry = None


STEP_SLICING_DISABLED = (
    "STEP slicing is disabled: part placement is ignored and files that are not STEP are accepted "
    "(issue #402). Slice the part with a slicer."
)


def convert_dry_ops_to_path_commands(ops: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
    """Convert Dry L1/L2 operations to FreeCAD Path command structures."""
    commands = []
    for op in ops:
        op_type = op.get("op")
        if op_type == "move":
            x = op.get("x")
            y = op.get("y")
            z = op.get("z")
            feed = op.get("speed", 1200.0)
            commands.append({
                "name": "G1",
                "parameters": {"X": x, "Y": y, "Z": z, "F": feed}
            })
        elif op_type == "arc":
            raise ValueError(
                "FreeCAD arc conversion is disabled: it wrote the absolute centre as I and J, which a "
                "Path command reads from the start of the arc (issue #402). Write G-code for this "
                "toolpath with `dry emit` instead."
            )
        elif op_type in ("spline", "clothoid", "bezier", "polyline"):
            raise ValueError(
                f"FreeCAD conversion of {op_type} is disabled: the op was dropped, so its motion was "
                "lost (issue #402). Write G-code for this toolpath with `dry emit` instead."
            )
        elif op_type == "dwell":
            commands.append({
                "name": "G4",
                "parameters": {"P": op.get("seconds", 1.0)}
            })
    return commands


def slice_freecad_shape_with_dry(
    step_string: str,
    z_start: float = 0.0,
    z_end: float = 10.0,
    layer_height: float = 0.2,
    feedrate: float = 1500.0,
) -> List[Dict[str, Any]]:
    """Disabled: raises `ValueError`, because STEP slicing is wrong (#402)."""
    raise ValueError(STEP_SLICING_DISABLED)


def generate_freecad_pocket(
    width: float,
    height: float,
    depth: float,
    tool_diameter: float,
    stepover: float,
    stepdown: float,
    feedrate: float,
) -> List[Dict[str, Any]]:
    """Generate 2.5D stepped pocket operations."""
    if dry is None:
        return []

    opts = {
        "shape": "rect",
        "x": 0.0,
        "y": 0.0,
        "width": width,
        "height": height,
        "toolDiameter": tool_diameter,
        "depth": depth,
        "stepover": stepover,
        "depthPerPass": stepdown,
        "cutFeed": feedrate,
    }
    return dry.pocket_ops(opts)

