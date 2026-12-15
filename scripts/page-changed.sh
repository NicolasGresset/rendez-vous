#!/usr/bin/env bash
# Says whether the browser tests are needed (.github/workflows/ci.yml): "true" if a file outside the folders below changed
# between the commit given and HEAD, or if that commit is unknown. A file nobody thought of thus runs the tests.
#
#   scripts/page-changed.sh <commit>     the last commit of main whose CI passed, not the previous push: otherwise a
#                                        change of the docs after a broken page would let that page go live
set -euo pipefail

# What the page never reads. --no-renames: a file of the page moved to docs/ counts as deleted from the page
ELSEWHERE='^(engine|cities|middleware|docs)/|^(README|CLAUDE)\.md$|^\.github/workflows/(engine|middleware)\.yml$'

base=${1:-}
if [ -z "$base" ] || ! git merge-base --is-ancestor "$base" HEAD 2>/dev/null; then echo true; exit; fi
files=$(git diff --name-only --no-renames "$base" HEAD)
if grep -qvE "$ELSEWHERE" <<< "${files:-README.md}"; then echo true; else echo false; fi
