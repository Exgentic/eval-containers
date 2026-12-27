#!/usr/bin/env bash
# Regenerate what is committed from upstream's docker-compose.yaml files: the chart's
# pod-sidecars/terminal-bench-4.1.json and the generated blocks of compose.yaml.
# Needs network (a sparse checkout of the 11 tasks at build.sh's pinned REF) and docker
# compose. `regen.sh --check` fails if the committed files differ (for CI / review).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BENCH="$(dirname "$HERE")"
REF="$(sed -n 's/^REF=//p' "${BENCH}/build.sh" | head -1)"
REPO="https://github.com/harbor-framework/terminal-bench.git"
W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT
g() { GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git -C "$W" "$@"; }
g init -q; g remote add origin "$REPO"
g fetch -q --depth 1 --filter=blob:none origin "$REF"
# shellcheck disable=SC2046
g sparse-checkout set $(grep -v '^#' "$HERE/tasks.txt" | sed 's#^#tasks/#')
g -c advice.detachedHead=false checkout -q FETCH_HEAD
if [ "${1:-}" = "--check" ]; then
  cp "$BENCH/compose.yaml" "$W/compose.yaml.orig"; cp "$BENCH/../_chart/pod-sidecars/terminal-bench-4.1.json" "$W/pod.orig"
fi
python3 -I "$HERE/gen.py" render "$W"
if [ "${1:-}" = "--check" ]; then
  cmp -s "$W/compose.yaml.orig" "$BENCH/compose.yaml" && cmp -s "$W/pod.orig" "$BENCH/../_chart/pod-sidecars/terminal-bench-4.1.json" \
    || { echo "sidecars: committed files are stale; run sidecars/regen.sh" >&2; exit 1; }
fi
