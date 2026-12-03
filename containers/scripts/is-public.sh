#!/usr/bin/env bash
# is-public.sh <image-name> — exit 0 if the image may sit in the PUBLIC registry,
# 1 if it belongs to a benchmark that is not on containers/PUBLIC_BENCHMARKS.
#
# <image-name> is the package path under ghcr.io/exgentic, e.g. benchmarks/gsm8k,
# benchmarks/terminal-bench-<task>, evals/<bench>--<agent>[-standalone],
# eval-<bench>, buildcache/benchmark-<bench>-amd64. Anything that is not a
# benchmark artifact (core/, agents/, models/, gateways/) is public. A
# benchmark artifact whose benchmark cannot be identified is NOT (fail closed).
set -euo pipefail
name="${1:?usage: is-public.sh <image-name>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
ns="${name%%/*}"; rest="${name#*/}"
case "$ns" in
  benchmarks) s="$rest" ;;
  evals) s="${rest%%--*}" ;;
  buildcache) s="$(sed -E 's/^benchmark-//; s/-(amd64|arm64)$//' <<< "$rest")" ;;
  eval-*) s="${ns#eval-}" ;;
  *) exit 0 ;;
esac
s="${s%-standalone}"
# The benchmark is the longest directory name that is s itself or a prefix of it
# up to a '-' (per-task images are <bench>-<task>).
best=""
for d in "$root"/containers/benchmarks/*/; do
  b="$(basename "$d")"; case "$b" in _*) continue ;; esac
  if [ "$s" = "$b" ] || [[ "$s" == "$b"-* ]]; then
    [ "${#b}" -gt "${#best}" ] && best="$b"
  fi
done
[ -n "$best" ] || exit 1
tr -d '\r' < "$root/containers/PUBLIC_BENCHMARKS" | grep -vE '^[[:space:]]*(#|$)' | grep -qxF "$best"
