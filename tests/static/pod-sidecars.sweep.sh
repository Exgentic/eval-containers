#!/usr/bin/env bash
# tests/static/pod-sidecars.sweep.sh — the multi-service (pod-local sidecar) hook of the
# shared chart, on the one benchmark that uses it (terminal-bench-4.1).
#
# For every task in the chart's generated pod-sidecars/<benchmark>.json, `helm template`
# must give the Job pod exactly what upstream's docker-compose.yaml described:
#   1. one container per service, image evals/<benchmark>-<task>--<service>;
#   2. a service others wait on is a native sidecar (restartPolicy: Always) with its
#      compose healthcheck as a startupProbe, so the runner starts only when it is
#      healthy; a run-to-completion service is a plain init container; a service that
#      depends on `main` is a regular container;
#   3. hostAliases map `main` and every service name to 127.0.0.1;
#   4. the runner mounts the sidecar-io volume the grader collects through;
#   5. no two services of a task use one port, and none a port the pod already uses;
#   6. the committed JSON and compose.yaml's generated block name the same services
#      (`docker compose config` under the task's profile), so the surfaces cannot drift;
#   7. a task without services, and any other benchmark (the hook is off by default), render
#      none of it: nothing else changes.
# Offline: helm, jq and docker compose's client-side `config` only.
set -uo pipefail
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd) || exit 2
CHART="$ROOT/containers/benchmarks/_chart"
B=terminal-bench-4.1
JSON="$CHART/pod-sidecars/$B.json"
COMPOSE="$ROOT/containers/benchmarks/$B/compose.yaml"
for tool in helm jq docker; do command -v "$tool" >/dev/null || { echo "$tool not found"; exit 1; }; done
[ -f "$JSON" ] || { echo "$JSON missing"; exit 1; }

fail=0
bad() { echo "FAIL $*"; fail=$((fail+1)); }
OUT=$(mktemp -d); trap 'rm -rf "$OUT"' EXIT

render() { # task [extra helm args]
  local task=$1; shift
  helm template t "$CHART" --set "benchmark=$B" --set "task=$task" --set ephemeral=true \
    --set model=openai/x "$@" 2>"$OUT/err"
}

tasks=$(jq -r 'keys[]' "$JSON")
n=0
for task in $tasks; do
  n=$((n+1))
  y="$OUT/$task.yaml"
  render "$task" > "$y" || { bad "$task: helm template failed: $(head -3 "$OUT/err")"; continue; }
  # the Job pod as JSON, for jq
  pod=$(python3 -c 'import sys, json, yaml
docs = [d for d in yaml.safe_load_all(sys.stdin) if d]
print(json.dumps(next(d for d in docs if d["kind"] == "Job")["spec"]["template"]["spec"]))' < "$y" 2>"$OUT/err") \
    || { bad "$task: cannot parse the rendered Job (needs python3 + PyYAML): $(head -2 "$OUT/err")"; continue; }
  while IFS=$'\t' read -r svc kind after hasprobe; do
    img="evals/$B-$task--$svc"
    c=$(jq -c --arg n "sc-$svc" '((.initContainers // []) + .containers)[] | select(.name==$n)' <<<"$pod")
    [ -n "$c" ] || { bad "$task/$svc: no container sc-$svc"; continue; }
    jq -e --arg i "$img:" '.image | contains($i)' <<<"$c" >/dev/null || bad "$task/$svc: image is not $img"
    inInit=$(jq -r --arg n "sc-$svc" '[(.initContainers // [])[] | select(.name==$n)] | length' <<<"$pod")
    native=$(jq -r '.restartPolicy // "" ' <<<"$c")
    if [ "$after" = true ]; then
      [ "$inInit" = 0 ] || bad "$task/$svc: depends on main but is an init container"
    elif [ "$kind" = sidecar ]; then
      [ "$inInit" = 1 ] && [ "$native" = Always ] || bad "$task/$svc: not a native sidecar"
      [ "$hasprobe" != true ] || jq -e '.startupProbe.exec.command | length > 0' <<<"$c" >/dev/null || bad "$task/$svc: no startupProbe from its healthcheck"
    else
      [ "$inInit" = 1 ] && [ -z "$native" ] || bad "$task/$svc: a run-to-completion service must be a plain init container"
    fi
  done < <(jq -r --arg t "$task" '.[$t].services | to_entries[] | [.key, .value.kind, .value.afterMain, (.value.probe != null)] | @tsv' "$JSON")
  # 3. names -> loopback
  want=$(jq -c --arg t "$task" '.[$t].hosts | sort' "$JSON")
  got=$(jq -c '[.hostAliases[] | select(.ip=="127.0.0.1") | .hostnames[]] | sort' <<<"$pod")
  [ "$want" = "$got" ] && jq -e 'index("main")' <<<"$got" >/dev/null || bad "$task: hostAliases $got != $want (with main)"
  # 4. the volume
  jq -e '.containers[] | select(.name=="runner") | .volumeMounts[] | select(.name=="sidecar-io")' <<<"$pod" >/dev/null \
    || bad "$task: runner does not mount sidecar-io"
  # 5. ports
  dup=$(jq -r --arg t "$task" '[.[$t].services[].ports[]] | group_by(.) | map(select(length>1)) | length' "$JSON")
  [ "$dup" = 0 ] || bad "$task: two services share a port"
  jq -e --arg t "$task" '[.[$t].services[].ports[]] | any(. == 4000 or . == 4317 or . == 4318 or . == 13133)' "$JSON" >/dev/null \
    && bad "$task: a service uses a port of the gateway/otelcol"
  # 6. compose: the same services under the task's profile
  cs=$(EVAL_TASK_ID=$task COMPOSE_PROFILES=$task EVAL_BENCHMARK=$B EVAL_MODEL=x OPENAI_API_KEY=x OPENAI_API_BASE=x \
       EVAL_RUN_ID=r EVAL_OUTPUT_DIR=/tmp docker compose -f "$COMPOSE" config --services 2>&1 | grep -- "^$task--" | sed "s/^$task--//" | sort | tr '\n' ' ')
  js=$(jq -r --arg t "$task" '.[$t].services | keys | sort | join(" ")' "$JSON")
  [ "${cs% }" = "$js" ] || bad "$task: compose services [${cs% }] != chart services [$js]"
done
# 7. off: a single-service task of the same benchmark, and a benchmark without the hook
render bun-sourcemap-leak | grep -q "name: sc-\|hostAliases" && bad "a single-service task renders pod sidecars"
# another benchmark renders none
helm template t "$CHART" --set benchmark=gsm8k --set task=0 --set ephemeral=true --set model=openai/x | grep -q "name: sc-" \
  && bad "gsm8k renders pod sidecars"
# excluded.txt no longer lists a task that has services
for task in $tasks; do grep -qx "$task" "$ROOT/containers/benchmarks/$B/excluded.txt" && bad "$task is both supported and excluded"; done

[ "$fail" -eq 0 ] || { echo "pod-sidecars: $fail failure(s)"; exit 1; }
echo "pod-sidecars: $n multi-service tasks render as upstream's compose describes"
