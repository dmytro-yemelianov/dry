#!/usr/bin/env bash
# Installs a pinned cargo tool unless that version is already there, for example from the CI cache.
#   tools/ci_install.sh CRATE VERSION COMMAND [ARG..]    COMMAND ARG.. --version prints the version
set -euo pipefail
crate=$1 version=$2; shift 2
if have=$("$@" --version 2>/dev/null) && [[ " $have " == *" $version "* ]]; then
  echo "$crate $version is installed"
else
  cargo install "$crate" --version "$version" --locked
fi
