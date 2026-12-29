"""STEP slicing is disabled (#402): it ignored placements and sliced files that are not STEP."""
import pytest

import dry

STEP = "ISO-10303-21;\nDATA;\n#100 = CYLINDRICAL_SURFACE('', #10, 20.0);\nENDSEC;\n"


@pytest.mark.parametrize(
    "call",
    [
        lambda: dry.slice_step_solid(STEP),
        lambda: dry.slice_brep_assembly([STEP]),
        lambda: dry.slice_brep_assembly_csg([STEP], [STEP]),
    ],
)
def test_step_slicing_is_refused(call):
    with pytest.raises(ValueError, match="STEP slicing is disabled.*#402"):
        call()
