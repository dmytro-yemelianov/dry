#!/usr/bin/env bash
# Prints the revision the test-weakening check starts from.
#   push to an existing branch    the revision before the push
#   pull request                  the merge base with the pull request's base branch
#   new branch or a local run     the merge base with origin/main
set -eu
if [ "${EVENT_NAME:-}" = push ] && [ -n "${BEFORE:-}" ] && [ -n "${BEFORE//0/}" ] \
   && git cat-file -e "${BEFORE}^{commit}" 2>/dev/null; then
  echo "$BEFORE"
else
  git merge-base "origin/${BASE_REF:-main}" HEAD
fi
