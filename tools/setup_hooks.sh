#!/usr/bin/env bash
# Opt in to the repository's git hooks, once per clone: tools/setup_hooks.sh
# The path is relative, so each worktree uses the hooks of its own checkout and a branch without
# them runs none. To opt out: git config --unset core.hooksPath
set -eu
cd "$(git rev-parse --show-toplevel)"
default="$(git rev-parse --path-format=absolute --git-common-dir)/hooks"
current=$(git config --get core.hooksPath || true)
if [ -n "$current" ] && [ "$current" != tools/hooks ] && [ "$current" != "$default" ] && [ "${1:-}" != --force ]; then
  echo "core.hooksPath is already '$current'; use --force to replace it" >&2
  exit 1
fi
for f in "$default"/*; do
  name=$(basename "$f")
  case "$name" in *.sample | commit-msg | pre-push) continue ;; esac
  if [ -x "$f" ]; then echo "warning: $f stops running; copy it into tools/hooks to keep it" >&2; fi
done
git config core.hooksPath tools/hooks
echo "git hooks: tools/hooks"
