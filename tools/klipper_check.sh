#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Dmytro Yemelianov
# Have Klipper read G-code files and write down the moves it understood:
#
#     tools/klipper_check.sh OUT_DIR FILE.gcode...     -> OUT_DIR/FILE.gcode.trace
#
# Klipper (GPL-3.0) is fetched at a pinned commit and run as a separate program, for development and CI
# only. Linux only: it needs git, a C compiler, make and Python 3.9 to 3.12. Set KLIPPER_DIR to keep the
# build between runs. Exit: 0 Klipper accepted every file, 1 Klipper refused one, 2 a fault of the setup.
set -euo pipefail
KLIPPER_COMMIT=57330fa0a5b9e7d8ea73984a616f0a9f91470476
here=$(cd "$(dirname "$0")" && pwd)
[ $# -ge 2 ] || { sed -n '3,10p' "$0" >&2; exit 2; }
[ "$(uname -s)" = Linux ] || { echo "klipper_check: needs Linux" >&2; exit 2; }
out=$(cd "$1" && pwd); shift
dir=${KLIPPER_DIR:-$here/../target/klipper}

setup() {
  cd "$dir"
  git init -q .
  git fetch -q --depth 1 https://github.com/Klipper3d/klipper.git "$KLIPPER_COMMIT"
  git checkout -q --force FETCH_HEAD
  "${PYTHON:-python3}" -m venv env
  env/bin/pip install -q -r scripts/klippy-requirements.txt
  cp test/configs/linuxprocess.config .config
  make olddefconfig
  make -j2
  test -s out/klipper.dict
  (cd klippy && ../env/bin/python -c 'import chelper; chelper.get_ffi()')  # once, before the parallel runs
  echo "$KLIPPER_COMMIT" > .dry-ready
}
if [ "$(cat "$dir/.dry-ready" 2>/dev/null)" != "$KLIPPER_COMMIT" ]; then
  mkdir -p "$dir"
  rm -f "$dir/.dry-ready"
  export -f setup
  export dir KLIPPER_COMMIT
  # A shell of its own: `set -e` does nothing inside a function that `||` follows.
  bash -euo pipefail -c setup > "$dir/setup.log" 2>&1 || { tail -30 "$dir/setup.log" >&2; echo "klipper_check: setup failed" >&2; exit 2; }
fi
dir=$(cd "$dir" && pwd)
cp "$here/klipper/dry_trace.py" "$dir/klippy/extras/dry_trace.py"

read_one() {
  local trace=$out/$(basename "$1").trace log
  log=$(mktemp)
  if ! DRY_TRACE=$trace timeout 300 "$dir/env/bin/python" "$dir/klippy/klippy.py" "$here/klipper/printer.cfg" \
      -i "$1" -o /dev/null -d "$dir/out/klipper.dict" -l "$log" > "$log.out" 2>&1; then
    echo "klipper_check: Klipper stopped in $1:" >&2
    { grep -vi 'unknown command' "$log" || true; cat "$log.out"; } | tail -5 >&2
    return 1
  fi
}
export -f read_one
export out dir here
printf '%s\0' "$@" | xargs -0 -P "$(nproc)" -I{} bash -c 'read_one "$1"' _ {} || exit 1
