# Dry LinuxCNC / Machinekit Pre-Filter

> **Disabled.** The dry Python package has no G-code verifier yet, so this filter refuses every
> program. If you configure it, **LinuxCNC will not load any file with these extensions.** To check
> a file, run `dry review-gcode <file>`.

---

## 1. LinuxCNC Configuration

In your LinuxCNC machine `.ini` file (e.g. `my_mill.ini`), add:

```ini
[FILTER]
PROGRAM_EXTENSION = .ngc, .nc, .tap Dry Safety Filter
ngc = /usr/bin/python3 /path/to/dry/integrations/linuxcnc/dry_linuxcnc_filter.py
nc = /usr/bin/python3 /path/to/dry/integrations/linuxcnc/dry_linuxcnc_filter.py
```

---

## 2. Behavior

The filter writes the program to stdout only if a verifier ran and found no errors. If the program
is rejected or cannot be verified, it writes the reason to stderr, emits no program and exits `1`.
