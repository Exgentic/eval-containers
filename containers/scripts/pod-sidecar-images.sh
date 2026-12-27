#!/usr/bin/env bash
# pod-sidecar-images.sh <benchmark> <task-id>
# The image names (under evals/) of a multi-service task's pod-local services, one per
# line: <benchmark>-<task>--<service>. Read from the chart's generated
# pod-sidecars/<benchmark>.json (derived from upstream's docker-compose.yaml by the
# benchmark's sidecars/regen.sh), so the release builds, pushes and merges exactly the
# images the chart and compose will ask for. Prints nothing for any other task.
set -euo pipefail
b=${1:?usage: pod-sidecar-images.sh <benchmark> <task-id>}; task=${2:?usage: pod-sidecar-images.sh <benchmark> <task-id>}
f="$(dirname "$0")/../benchmarks/_chart/pod-sidecars/${b}.json"
[ -f "$f" ] || exit 0
tid=$(printf '%s' "$task" | tr '[:upper:]' '[:lower:]')
jq -r --arg t "$task" --arg p "${b}-${tid}--" '.[$t].services // {} | keys[] | $p + .' "$f"
