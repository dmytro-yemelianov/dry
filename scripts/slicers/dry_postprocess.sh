#!/usr/bin/env bash
# Dry Machina slicer post-processing hook: DISABLED.
# It never optimized anything: without `dry` on PATH it only added a header, and with it the
# `dry optimize` call always failed. It now refuses and leaves the G-code untouched.
echo "[Dry Machina] NOT processed: this hook is disabled and the G-code was not changed. Remove it from the slicer; run \`dry review-gcode <file>\` to check a file." >&2
exit 1
