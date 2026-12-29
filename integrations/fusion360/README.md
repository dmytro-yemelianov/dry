# Autodesk Fusion 360 Add-In & CAM Post-Processor

Official Autodesk Fusion 360 integration tools for **Dry CAM Studio**.

---

## 1. Components

1. **Fusion 360 Python Add-In (`dry_fusion_addin.py`)**:
   - Parametric TPMS Lattice generation inside selected solid CAD bodies.
   - STEP export of a body. Slicing the STEP file is disabled (#402).
2. **Autodesk CAM Post-Processor (`dry_fusion_postprocessor.cps`)**:
   - Converts Fusion 360 milling toolpaths into RS-274 / LinuxCNC / GRBL CNC code.
   - Refuses helical arcs and arcs outside the XY plane, which it wrote without Z (#402). Use
     Autodesk's LinuxCNC post for them.
   - Does **not** verify its output or check machine limits. Run `dry review-gcode <file>` on it.

---

## 2. Installation in Fusion 360

### Installing the Add-In
1. In Fusion 360, press `Shift + S` (or go to **Utilities** $\to$ **Add-Ins**).
2. Select the **Add-Ins** tab and click the **+** (Create/Add) button.
3. Select the folder `integrations/fusion360/`.
4. Click **Run** and check **Run on Startup**.

### Installing the CAM Post-Processor
1. In the **Manufacture** workspace, click **Post Process** (`Ctrl + P`).
2. Click the folder icon next to **Post Configuration** and choose **Open Post Library**.
3. Import `dry_fusion_postprocessor.cps` into your **My Posts / Cloud Posts**.
