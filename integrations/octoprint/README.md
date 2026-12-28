# Dry Safety Verifier — OctoPrint Plugin

> **Disabled.** The dry Python package has no G-code verifier yet, so every uploaded `.gcode` file is
> logged as not verified. To check a file, run `dry review-gcode <file>`.
>
> **This plugin does not block prints**, whatever the result. It has no web UI tab.

---

## 1. Behavior

On a `FileAdded` event the plugin logs the outcome to `octoprint.log`, at error level unless a
verifier ran and found no errors. Settings: `auto_verify_on_upload`, `max_flow_mm3_s`.

---

## 2. Installation

No Python packaging is provided. Copy this folder into OctoPrint's `plugins` directory (for example
`~/.octoprint/plugins/dry_verifier/`) and restart OctoPrint.
