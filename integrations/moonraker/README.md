# Dry Moonraker / Klipper Hook

> **Disabled.** The dry Python package has no G-code verifier yet, so this script reports every file
> as not verified and exits `1`. To check a file, run `dry review-gcode <file>`.

A script that checks one G-code file. It does not subscribe to Moonraker, post anything to Mainsail
or Fluidd, or block prints.

---

## 1. Usage

```bash
python3 dry_moonraker_hook.py /path/to/klipper/gcode_files/part.gcode
```

It prints a JSON result. Exit code `0` only if a verifier ran and found no errors, `1` otherwise,
`2` on a missing argument.
