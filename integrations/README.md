# Dry Ecosystem Integrations & Addons

Official integrations, plugins, and bridge tools connecting the **Dry** deterministic CAD/CAM toolpath compiler to industry-standard 3D modeling, slicing, robotics, and printer fleet management software.

> **The slicer, Moonraker, OctoPrint and LinuxCNC safety hooks are disabled.** The dry Python
> package has no G-code verifier yet, so they never report a file as verified. Use
> `dry review-gcode <file>`.

---

## Integrations Directory

| Package | Host Application | Category | Description |
|---|---|---|---|
| [`fusion360/`](fusion360/) | Autodesk Fusion 360 | CAD / CAM | Add-In & JavaScript CAM Post-Processor for TPMS infill and RS-274 code (output is not verified). STEP slicing and helical or vertical-plane arcs are disabled (#402). |
| [`freecad/`](freecad/) | FreeCAD | CAD / CAM | Python module for FreeCAD Path workbench and parametric pocket generation. STEP slicing and arc conversion are disabled (#402). |
| [`linuxcnc/`](linuxcnc/) | LinuxCNC / Machinekit | CNC Controller | **Disabled:** refuses every program until a Python verifier exists. |
| [`mastercam_nx/`](mastercam_nx/) | Mastercam, Siemens NX, CATIA | Enterprise CAM | ISO 4343 APT-CL & NCI cutter location data pipeline (superseded by native CLI `dry import-apt`). |
| [`slicers/`](slicers/) | OrcaSlicer, PrusaSlicer, BambuStudio | 3D Printing / Slicing | **Disabled:** post-processing script that refuses every file until a Python verifier exists. |
| [`blender/`](blender/) | Blender 3.x / 4.x | CAD / 3D Modeling | Addon for parametric TPMS lattice generation, 5-axis mesh draping, and interactive 3D toolpath visualization. |
| [`robodk/`](robodk/) | RoboDK | Robotics Simulation | 6-Axis OLP bridge with Euler $\{A,B,C\}$ mapping and continuous dual-robot swept-capsule collision solving. |
| [`octoprint/`](octoprint/) | OctoPrint | Print Management | **Disabled:** logs uploads as not verified. Does not block prints. |
| [`moonraker/`](moonraker/) | Moonraker / Klipper | Print Management | **Disabled:** check script that reports every file as not verified. |

---

## Running Integration Tests

All integration packages include self-contained tests (they need `pytest`):

```bash
# Safety hooks
python3 -m pytest integrations/slicers integrations/linuxcnc integrations/moonraker integrations/octoprint

# Autodesk Fusion 360 Add-In
python3 integrations/fusion360/test_fusion_integration.py

# FreeCAD Path & CAM
python3 integrations/freecad/test_freecad_cam.py

# Blender 4.x Addon Helpers
python3 integrations/blender/test_blender_addon.py

# RoboDK Robotics Bridge
python3 -m pytest integrations/robodk
```
