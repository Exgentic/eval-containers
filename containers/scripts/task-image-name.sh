#!/usr/bin/env bash
# task-image-name — the task image name of each task ID (benchmarks/RULES.md
# 24j): ASCII letters lowercased, cut to the first 80 characters, and every
# trailing `-`, `.` and `_` stripped. This is the one implementation: every
# place that names a per-task image takes the name from here, so no two can
# drift apart.
#
# Usage: task-image-name.sh <task-id>…   (or ids on stdin, one per line)
# Output: one name per id, in order; an empty line stays empty, so the output
#         lines up with the input.
set -euo pipefail
if [ $# -gt 0 ]; then printf '%s\n' "$@"; else cat; fi \
  | LC_ALL=C awk '{ t = substr(tolower($0), 1, 80); sub(/[-._]+$/, "", t); print t }'
