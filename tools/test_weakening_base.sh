#!/usr/bin/env bash
# Prints the revision the test-weakening check starts from. HEAD_SHA names the head (default HEAD).
#   push to an existing branch    the revision before the push
#   pull request                  the merge base with the pull request's base branch
#   new branch or a local run     the merge base with origin/main
#   nothing left to compare       the head's first parent (main after a force push)
set -eu
head=$(git rev-parse "${HEAD_SHA:-HEAD}")
if [ "${EVENT_NAME:-}" = push ] && [ -n "${BEFORE:-}" ] && [ -n "${BEFORE//0/}" ] \
   && git cat-file -e "${BEFORE}^{commit}" 2>/dev/null; then
  base=$BEFORE
else
  base=$(git merge-base "origin/${BASE_REF:-main}" "$head")
fi
if [ "$base" = "$head" ]; then base=$(git rev-parse "$head^"); fi
echo "$base"
