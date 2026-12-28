# ==============================================================================
# Dry Machina CAM — UltiMaker Cura Post-Processing Plugin
# Place in: Cura/plugins/PostProcessingPlugin/scripts/DryOptimizer.py
# ==============================================================================
from ..Script import Script

class DryOptimizer(Script):
    def __init__(self):
        super().__init__()

    def getSettingDataString(self):
        return """{
            "name": "Dry Machina Optimizer (placeholder, changes nothing)",
            "key": "DryOptimizer",
            "metadata": {},
            "version": 2,
            "settings": {
                "mode": {
                    "label": "Optimization Level",
                    "description": "Not implemented: this script does not change the G-code. Use dry rewrite-gcode.",
                    "type": "enum",
                    "options": {
                        "safe": "Safe (Collinear Merge)",
                        "balanced": "Balanced (+ Adaptive Speed)",
                        "max": "Max (+ Coasting & Travel Reorder)"
                    },
                    "default_value": "balanced"
                }
            }
        }"""

    def execute(self, data):
        # Placeholder: no dry pass runs here, so the header must not claim one did.
        mode = self.getSettingValueByKey("mode")
        header = f"; [Dry Machina Cura Plugin] NOT optimized (mode={mode} requested; plugin is a placeholder)\n"
        data[0] = header + data[0]
        return data
