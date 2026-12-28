#!/usr/bin/env bash
# tests/static/helm.sweep.sh — assert every benchmark renders through the shared Helm
# chart and the rendered manifests are schema-valid and satisfy the gateway
# readiness policy. The framework-free replacement for tests/helm.rs (rule
# 29(d), issues #18/#21).
#
# Standard tools instead of Rust: `kubeconform` is the k8s-schema validator and
# `conftest`/OPA is the policy engine, both run over `helm template` output —
# the deploy artifact itself — so we assert on the rendered manifest rather than
# re-deriving its shape in Rust.
#
# helm has no native batch mode (one release per `helm template`), so the matrix
# is a loop — but we parallelize it the way helm.rs used threads:
#   1. render every benchmark in parallel (`xargs -P`), each to its own file so
#      parallel stdout can't interleave into a corrupt YAML stream;
#   2. assert each render contains the eval runner `kind: Job`;
#   3. validate ALL renders in ONE `kubeconform -strict -n` (its native
#      worker parallelism), and ONE `conftest test` over the whole set
#      (conftest evaluates each document) — 2 validator runs, not 2×N.
# Failures name the benchmark (each render file is <name>.yaml). Fail loud — no
# `2>/dev/null`, no `|| true`. Offline (no `.release.`): needs no cluster/images.
set -uo pipefail
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd) || exit 2
CHART="$ROOT/containers/benchmarks/_chart"
POLICY="$ROOT/tests/static/policy/helm"
JOBS=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)

for tool in helm kubeconform conftest; do
  command -v "$tool" >/dev/null ||
    { echo "$tool not found — required by .agents/benchmarks/RULES.md rule 29(d)"; exit 1; }
done

OUT=$(mktemp -d)
trap 'rm -rf "$OUT"' EXIT
# Every render here names an offline gateway, as deploy/values-openshift.yaml
# does: the chart refuses an offline benchmark without one (10 checks that).
GW="$OUT/.offline-gateway.yaml"
printf 'offlineGateway:\n  podSelector: { app: probe-gateway }\n  port: 4000\n' >"$GW"
# Benchmarks that may reach the internet; every other one is offline.
ONLINE=" $(sed -n 's/^[[:space:]]*"\([^"]*\)".*/\1/p' "$CHART/online.json" | tr '\n' ' ') "
export CHART OUT GW ONLINE

# Render one benchmark to $OUT/<name>.yaml; on a template failure, print the name
# (collected as a render failure) with the error captured beside it.
render_one() {
  local name=$1
  # ephemeral=true: these renders exist to be inspected, never applied, so they
  # name no output volume — which the chart otherwise refuses (eval.outputVolume).
  # gatewayEnabled=true where the benchmark is online: the readiness policy below
  # gates the gateway sidecar, which the chart renders only on request, and
  # refuses for an offline benchmark.
  local gw=false
  case "$ONLINE" in *" $name "*) gw=true ;; esac
  if ! helm template "$name" "$CHART" -f "$GW" --set "benchmark=$name" --set ephemeral=true \
    --set gatewayEnabled=$gw >"$OUT/$name.yaml" 2>"$OUT/$name.err"; then
    echo "$name"
  fi
}
export -f render_one

names=()
for d in "$ROOT"/containers/benchmarks/*/; do
  name=$(basename "$d"); case $name in _*|.*) continue ;; esac
  names+=("$name")
done
[ "${#names[@]}" -gt 0 ] || { echo "no benchmarks found under containers/benchmarks/"; exit 1; }

# 1. parallel render.
render_failures=$(printf '%s\n' "${names[@]}" | xargs -P "$JOBS" -I{} bash -c 'render_one "$@"' _ {})

fail=0
if [ -n "$render_failures" ]; then
  while IFS= read -r name; do
    echo "FAIL $name: helm template failed:"
    sed 's/^/  /' "$OUT/$name.err"
    fail=$((fail + 1))
  done <<<"$render_failures"
fi

# 2. each successful render must contain the eval runner Job.
for name in "${names[@]}"; do
  [ -s "$OUT/$name.yaml" ] || continue
  grep -q '^kind: Job$' "$OUT/$name.yaml" || { echo "FAIL $name: render produced no Job"; fail=$((fail + 1)); }
done

# 2b. values a component has to PARSE, rendered the way a person types them.
# `--set maxTokens=1000000` is a float to helm, and rendering it "1e+06" left the
# edge unable to read its own cap — a bounded run going unbounded with nothing
# said. Rendering is where that is cheap to catch; the cluster is where it was
# caught instead.
probe=${names[0]}
if ! helm template probe "$CHART" -f "$GW" --set "benchmark=$probe" --set ephemeral=true \
     --set maxTokens=1000000 >"$OUT/.numeric.yaml" 2>"$OUT/.numeric.err"; then
  echo "FAIL numeric value render failed:"; sed 's/^/  /' "$OUT/.numeric.err"; fail=$((fail + 1))
else
  got=$(grep -o 'name: EVAL_MAX_TOKENS, value: "[^"]*"' "$OUT/.numeric.yaml" | head -1 | sed 's/.*value: "\(.*\)"/\1/')
  case "$got" in
    1000000) ;;
    *) echo "FAIL EVAL_MAX_TOKENS rendered as \"$got\" — the edge parses this value, and cannot read that"
       fail=$((fail + 1)) ;;
  esac
fi

# 2c. an offline run whose way out is the egress gateway (#861), rendered into
# the set 3 and 4 validate: egress.rego holds the run's token to the edge's own
# container. 11 checks what each container is given.
EGRESS=(--set offlineGateway.proxy=probe-egress:3128 --set offlineGateway.tokenSecret=probe-run)
if ! helm template egress-probe "$CHART" -f "$GW" --set benchmark=humaneval --set ephemeral=true \
     "${EGRESS[@]}" >"$OUT/egress-probe.yaml" 2>"$OUT/egress-probe.err"; then
  echo "FAIL egress-gateway render failed:"; sed 's/^/  /' "$OUT/egress-probe.err"; fail=$((fail + 1))
fi

# 3. one schema validation over all renders (kubeconform's native -n parallelism).
if ! kc=$(kubeconform -strict -n "$JOBS" "$OUT"/*.yaml 2>&1); then
  echo "kubeconform: schema-invalid documents:"
  printf '%s\n' "$kc" | grep -iE 'invalid|error' | sed 's/^/  /'
  fail=$((fail + 1))
fi

# 4. one policy run over all renders (the gateway readiness gate, #18/#21).
if ! cf=$(conftest test "$OUT"/*.yaml --policy "$POLICY" 2>&1); then
  echo "conftest: helm policy denied:"
  printf '%s\n' "$cf" | grep -E 'FAIL|failure' | sed 's/^/  /'
  fail=$((fail + 1))
fi

# 4a. the policies' own unit tests (`*_test.rego`): each rule fires on its bad
# example and not on its good one (tests/static/RULES.md 11). `conftest test`
# above does not run them.
if ! cv=$(conftest verify --policy "$POLICY" 2>&1); then
  echo "conftest verify: a helm policy unit test failed:"
  printf '%s\n' "$cv" | grep -E 'FAIL|failure' | sed 's/^/  /'
  fail=$((fail + 1))
fi

# 4b. the sidecars are optional, and the gateway is off by default: off, neither
# container renders, and the edge is handed the real upstream instead of the
# gateway's loopback.
thin=$(helm template thin "$CHART" -f "$GW" --set benchmark="${names[0]}" --set ephemeral=true \
  --set otelEnabled=false 2>&1)
for pattern in "name: gateway" "name: otelcol" "OTEL_EXPORTER_OTLP_ENDPOINT"; do
  case "$thin" in
    *"$pattern"*) echo "FAIL thin render still has \`$pattern\`"; fail=$((fail + 1)) ;;
  esac
done
case "$thin" in
  *'EDGE_UPSTREAM'*) ;;
  *) echo "FAIL thin render does not tell the edge to forward to the provider"; fail=$((fail + 1)) ;;
esac

# 4c. a custom provider credential header reaches the framework-to-edge mapping
# only on the direct path. Empty preserves the wire-native default; a gateway
# owns its own provider authentication and the chart refuses to pretend otherwise.
custom=$(helm template custom-auth "$CHART" -f "$GW" --set benchmark="${names[0]}" --set ephemeral=true \
  --set apiKeyHeader=CUSTOM_API_KEY --set otelEnabled=false 2>&1)
for pattern in 'name: EVAL_API_KEY_HEADER' 'value: "CUSTOM_API_KEY"'; do
  case "$custom" in
    *"$pattern"*) ;;
    *) echo "FAIL custom auth render lost \`$pattern\`"; fail=$((fail + 1)) ;;
  esac
done
case "$thin" in
  *'EVAL_API_KEY_HEADER'*) echo "FAIL default render sets a custom API key header"; fail=$((fail + 1)) ;;
  *) ;;
esac
if conflict=$(helm template custom-auth-gateway "$CHART" -f "$GW" --set benchmark="${names[0]}" \
  --set ephemeral=true --set apiKeyHeader=CUSTOM_API_KEY --set gatewayEnabled=true --set gatewayImage=litellm \
  --set otelEnabled=false 2>&1); then
  echo "FAIL custom auth with gatewayEnabled rendered instead of refusing"; fail=$((fail + 1))
elif [[ "$conflict" != *'apiKeyHeader supports direct providers or gatewayImage=bifrost only'* ]]; then
  echo "FAIL custom auth gateway refusal was unclear: $conflict"; fail=$((fail + 1))
fi

# 4d. a preset's runnerExtraEnv merges with the caller's by name, the caller
# winning; it used to replace it, dropping a run's own upstream and key.
env_probe() { helm template env-probe "$CHART" -f "$GW" --set benchmark=osworld-verified --set ephemeral=true \
  --set-json "runnerExtraEnv=$1" 2>&1; }
out=$(env_probe '[{"name":"EVAL_PROBE_CALLER","value":"kept"},{"name":"EVAL_DESKTOP_HOST","value":"caller"}]')
for pattern in "name: EVAL_PROBE_CALLER" "value: caller"; do
  case "$out" in
    *"$pattern"*) ;;
    *) echo "FAIL runnerExtraEnv: merged render lost \`$pattern\`"; fail=$((fail + 1)) ;;
  esac
done
[ "$(grep -c 'name: EVAL_DESKTOP_HOST$' <<<"$out")" = 1 ] ||
  { echo "FAIL runnerExtraEnv: a name both set renders twice"; fail=$((fail + 1)); }
env_probe null >/dev/null || { echo "FAIL runnerExtraEnv: a null caller list does not render"; fail=$((fail + 1)); }

# 5. the pod backstop must track --timeout, not a fixed constant: a larger
# --timeout must not be killed early by a stale activeDeadlineSeconds (the
# derivation regression — see containers/benchmarks/_chart/values.yaml).
dl=$(helm template deadline-probe "$CHART" -f "$GW" --set benchmark=humaneval --set timeout=3000 \
  --set ephemeral=true 2>/dev/null |
  awk '/activeDeadlineSeconds:/{print $2; exit}')
if [ "${dl:-0}" -le 3000 ]; then
  echo "FAIL deadline: --timeout 3000 rendered activeDeadlineSeconds=${dl:-<none>} (<=3000) — backstop would kill the run before its own timeout"
  fail=$((fail + 1))
fi

# 6. results outlive the pod, or the render refuses. Every other check here
# asserts on a manifest; this one asserts that a manifest is NOT produced, which
# is the only way to test a guard whose whole job is to stop one existing. The
# emptyDir default it replaced discarded a whole run and still exited 0 (#428).
probe() { helm template vol-probe "$CHART" -f "$GW" --set benchmark=humaneval "$@" 2>&1; }

# runId first, so this probe reaches the volume guard rather than tripping the
# uniqueness one — the two are separate refusals and each is checked on its own.
if out=$(probe --set runId=probe) && [ -n "$out" ]; then
  echo "FAIL outputVolume: a run with no volume rendered instead of being refused — its results would go to an emptyDir the kubelet deletes with the pod"
  fail=$((fail + 1))
else
  # A refusal is only useful if it says what to do instead, and there are two
  # answers — name a volume, or declare the run disposable. Assert both, or the
  # message can quietly lose half its value.
  # Both tokens are the *actionable* form — a bare "outputVolume" would be
  # satisfied by the error's own opening words rather than by any guidance.
  for way in "--set outputVolume." "--set ephemeral=true"; do
    printf '%s' "$out" | grep -qF -- "$way" || {
      echo "FAIL outputVolume: the refusal never mentions '$way'; got: $out"
      fail=$((fail + 1)); }
  done
fi

# …and each way forward really does render the volume it names.
for probe_args in \
  "--set ephemeral=true|emptyDir" \
  "--set runId=probe --set outputVolume.persistentVolumeClaim.claimName=probe-claim|claimName: probe-claim" \
  "--set runId=probe --set outputVolume.hostPath.path=/probe/out|path: /probe/out"; do
  args=${probe_args%%|*}; want=${probe_args#*|}
  # $args is a controlled, space-separated flag list, so it must word-split.
  # shellcheck disable=SC2086
  got=$(probe $args | awk '/^ *- name: output$/{f=1;next} /^ *- /{f=0} f')
  case "$got" in
    *"$want"*) ;;
    *) echo "FAIL outputVolume: '$args' did not render '$want' on the output volume; got:$got"
       fail=$((fail + 1)) ;;
  esac
done

# 7. runId is offered, not demanded: the chart sees one render and cannot tell a
# fresh id from a constant, so it composes and the caller stays responsible. A
# caller that composed its own leaf into outputSubPath — as the dashboard does —
# must still render without one.
probe --set outputVolume.hostPath.path=/probe/out --set outputSubPath=runs/b/a/m/rid >/dev/null || {
  echo "FAIL runId: a render without one was refused, but composing the leaf is a caller's right"
  fail=$((fail + 1)); }

# What it must NOT do is mount the volume root: the runner empties the directory
# it is given, so a pathless mount would take every earlier run on the volume
# with it. Neither a prefix nor an id, and a volume that keeps its results, is
# the one shape that has to be refused.
if probe --set outputVolume.hostPath.path=/probe/out >/dev/null 2>&1; then
  echo "FAIL runId: a run with no prefix and no id mounted the volume root"
  fail=$((fail + 1)); fi

# What the chart does owe: when an id IS given it lands below the caller's prefix
# and above the index. That ordering is what makes the directory per-run.
got=$(probe --set ephemeral=true --set outputSubPath=pre/fix --set runId=rid --set datasetSize=2 |
  awk '/mountPath: \/output,/{sub(/ }$/, ""); print $NF}' | head -1)
# $(JOB_COMPLETION_INDEX) is the kubelet's to expand, not this shell's.
# shellcheck disable=SC2016
case "$got" in
  'pre/fix/rid/$(JOB_COMPLETION_INDEX)') ;;
  *) echo "FAIL runId: an Indexed run mounted '$got', not <prefix>/<runId>/<index>"
     fail=$((fail + 1)) ;;
esac

# 8. per-task naming is the CHART's to resolve, not the caller's: every name in
# per-task.json must render evals/<b>-<task>--<a> from `--set benchmark/task`
# alone, with no `--set perTask`, and a shared-env benchmark must not. This is
# the whole point of the committed set — a caller that has to remember a flag is
# a caller that forgets it, and the forgotten render names an image no per-task
# family publishes (deploy/oc/run.sh never set it; job mode set it from a
# cwd-relative read). The catalog↔labels half is a cargo test
# (chart_per_task_set_matches_labels); this is the rendered consequence.
img() { helm template pt-probe "$CHART" -f "$GW" --set benchmark="$1" --set task="$2" \
  --set ephemeral=true --set runId=r 2>/dev/null |
  awk '/image:.*\/evals\//{print $2; exit}'; }

while IFS= read -r b; do
  got=$(img "$b" t0)
  case "$got" in
    */evals/"$b"-t0--*) ;;
    *) echo "FAIL perTask: $b rendered '$got' — expected evals/$b-t0--<agent>; the chart did not resolve its own per-task.json"
       fail=$((fail + 1)) ;;
  esac
done < <(sed -n 's/^[[:space:]]*"\([^"]*\)".*/\1/p' "$CHART/per-task.json")

got=$(img humaneval 0)
case "$got" in
  */evals/humaneval--*) ;;
  *) echo "FAIL perTask: shared-env humaneval rendered '$got' — expected evals/humaneval--<agent>"
     fail=$((fail + 1)) ;;
esac

# 9. `--set dataset=true` sizes the Job from the chart, so a render is the whole
# dataset with no image to inspect. Every wrapper used to read the benchmark
# image's eval.benchmark.tasks label through its own transport (oc: an
# imagestream; kind: a local `docker image inspect`), which meant a dry run
# resolved nothing and rendered a single-task Job, and the CLI, having neither
# transport, could not run a dataset at all.
#
# Asserted against the benchmark's DOCKERFILE LABEL, not against the chart's own
# dataset-sizes.json — reading the same file the chart reads would pass whatever
# the file said. (chart_dataset_sizes_match_labels covers the whole map; this
# covers the lookup, and the three ways it must refuse or defer.)
completions() { helm template ds-probe "$CHART" -f "$GW" --set benchmark="$1" \
  --set ephemeral=true --set dataset=true "${@:2}" 2>&1 |
  awk '/^  completions:/{print $2; exit}'; }

for b in aime humaneval mgsm; do
  want=$(sed -nE 's/^[[:space:]]*LABEL eval\.benchmark\.tasks="?([0-9]+)"?.*/\1/p' \
    "$ROOT/containers/benchmarks/$b/Dockerfile" | head -1)
  got=$(completions "$b")
  [ "$got" = "$want" ] || {
    echo "FAIL dataset: $b rendered completions=${got:-<none>}, but its Dockerfile says $want"
    fail=$((fail + 1)); }
done

# Running PART of a dataset stays a launch decision, so an explicit size wins.
[ "$(completions humaneval --set datasetSize=7)" = "7" ] \
  || { echo "FAIL dataset: an explicit --set datasetSize did not win over dataset=true"; fail=$((fail + 1)); }

# The two refusals. Captured before grepping, not piped: these renders are meant
# to fail, and `set -o pipefail` would report helm's exit code, not the match.
# Bifrost custom auth must render only in the gateway, never in the runner. On
# an online benchmark: an offline one refuses the gateway sidecar (#753).
read -r online _ <<<"$ONLINE"
custom_bifrost=$(helm template custom-bifrost "$CHART" --set benchmark="$online" \
  --set ephemeral=true --set apiKeyHeader=CUSTOM_API_KEY --set gatewayEnabled=true \
  --set-json 'gatewayExtraEnv=[{"name":"EVAL_MODEL_API","value":"openai"}]' \
  --set otelEnabled=false 2>&1)
if [ "$(grep -c 'name: EVAL_API_KEY_HEADER' <<<"$custom_bifrost")" -ne 1 ]; then
  echo "FAIL Bifrost header must render exactly once, in the gateway"; fail=$((fail + 1))
fi
gateway_part=${custom_bifrost%%$'\n      containers:'*}
runner_part=${custom_bifrost#*$'\n      containers:'}
grep -q 'name: EVAL_API_KEY_HEADER' <<<"$gateway_part" || {
  echo "FAIL Bifrost gateway did not receive the custom header"; fail=$((fail + 1)); }
if grep -q 'name: EVAL_API_KEY_HEADER' <<<"$runner_part"; then
  echo "FAIL Bifrost runner received the custom header"; fail=$((fail + 1))
fi
refuses() {  # $1 = label, $2 = expected substring, rest = --set args
  local what=$1 want=$2; shift 2
  local out; out=$(helm template ds-probe "$CHART" -f "$GW" --set ephemeral=true --set dataset=true "$@" 2>&1)
  case "$out" in *"$want"*) ;;
    *) echo "FAIL dataset: $what"; fail=$((fail + 1)) ;;
  esac
}
# A benchmark the chart has no size for must say so, not quietly run one task.
refuses "an unknown benchmark rendered instead of failing" "no size for not-a-benchmark" \
  --set benchmark=not-a-benchmark
# per-task families bake one image per task; dataset=true must hit the same guard
# an explicit datasetSize does.
refuses "dataset=true bypassed the per-task guard" "cannot use a dataset" \
  --set benchmark=swe-bench

# 8. an index fails alone. `backoffLimit` on an Indexed Job is a whole-sweep
# budget — the first failure fails the Job and the controller deletes every pod
# still running, which cost run 20260910-091433-61fe 22 healthy tasks (#548).
# Asserted on the rendered manifest, per branch, because the trap was in the
# condition rather than the value: `{{ if }}` reads an explicit 0 as unset, so
# the safe setting rendered as the unsafe one.
indexed() { helm template idx-probe "$CHART" -f "$GW" --set benchmark=humaneval --set ephemeral=true \
  --set datasetSize=7 "$@" 2>/dev/null; }

for want in "backoffLimitPerIndex: 0" "maxFailedIndexes: 7"; do
  indexed | grep -qF "$want" || {
    echo "FAIL indexed: a dataset sweep did not render '$want' — one failed index would delete every pod still running (#548)"
    fail=$((fail + 1)); }
done
indexed | grep -qE '^  backoffLimit:' && {
  echo "FAIL indexed: a dataset sweep rendered a whole-Job backoffLimit — that is the all-or-nothing budget per-index isolation exists to replace"
  fail=$((fail + 1)); }

# An explicit retry count must survive, and 0 must mean "no retry", never "unset".
indexed --set backoffLimitPerIndex=2 | grep -qF "backoffLimitPerIndex: 2" || {
  echo "FAIL indexed: --set backoffLimitPerIndex=2 did not reach the manifest"
  fail=$((fail + 1)); }

# The opt-out for a cluster older than k8s 1.29 / OCP 4.16, which has neither
# field: empty — not 0 — falls back to the whole-Job budget.
indexed --set backoffLimitPerIndex= | grep -qE '^  backoffLimit: 0' || {
  echo "FAIL indexed: an empty backoffLimitPerIndex did not fall back to backoffLimit: 0 for a pre-1.29 cluster"
  fail=$((fail + 1)); }

# 9. /tmp lives where the preset says (#821). The default stays the 1Gi
# in-memory emptyDir; a `tmpVolume: disk` preset (deepswe) renders a disk-backed
# one, which is the whole fix for its Go builds overflowing /tmp; and a value
# that is neither must refuse to render rather than fall back to one of them.
tmpvol() { helm template tmp-probe "$CHART" -f "$GW" --set ephemeral=true "$@" 2>&1; }
tmpvol --set benchmark=humaneval | grep -qF '{ name: tmp,    emptyDir: { medium: Memory, sizeLimit: 1Gi } }' || {
  echo "FAIL tmpVolume: the default no longer renders the 1Gi in-memory /tmp"; fail=$((fail + 1)); }
tmpvol --set benchmark=deepswe --set task=abs-module-cache-flags | grep -qF '{ name: tmp,    emptyDir: {} }' || {
  echo "FAIL tmpVolume: deepswe's preset (tmpVolume: disk) did not render a disk-backed /tmp"; fail=$((fail + 1)); }
case "$(tmpvol --set benchmark=humaneval --set tmpVolume=Disk)" in
  *"tmpVolume must be memory or disk"*) ;;
  *) echo "FAIL tmpVolume: an unknown value rendered instead of being refused"; fail=$((fail + 1)) ;;
esac

# 10. a dataset Job leaves room for its pods' index (#904). An Indexed Job's pod
# hostname is `<job name>-<index>`, a DNS label of at most 63, and the API server
# refuses the Job whose last one would not fit: osworld-verified-offline's 251
# tasks under a launcher's 21-char run id put mini-swe-agent at 60 + `-250`, and
# claude-code-rtk and open-interpreter past it too. jobname.rego holds a rendered
# Indexed Job to that bound; these are the renders that reach it. A name that
# already fits comes out as it went in: launchers find their Job by this name, so
# one that works today must not move. mini-swe-agent's 60 chars at 100 tasks
# (`-99`) are exactly the bound, and at 101 (`-100`) one past it.
sfx=-20261216-215908-ef77
hashed=osworld-verified-offline-mini-swe-agent-20261216-2-415a72be
# agent | size (`dataset`: the chart's own, 251) | the name it must render, if pinned
for c in "mini-swe-agent|dataset|$hashed" "mini-swe-agent|101|$hashed" \
         "mini-swe-agent|100|osworld-verified-offline-mini-swe-agent$sfx" \
         "claude-code|dataset|osworld-verified-offline-claude-code$sfx" \
         "claude-code-rtk|dataset|" "open-interpreter|dataset|"; do
  IFS='|' read -r a n want <<<"$c"
  size=(--set dataset=true); [ "$n" = dataset ] || size=(--set datasetSize="$n")
  f="$OUT/.indexed-$a-$n.yaml"
  if ! helm template ix-probe "$CHART" -f "$GW" --set benchmark=osworld-verified-offline --set agent="$a" \
       "${size[@]}" --set nameSuffix="$sfx" --set ephemeral=true >"$f" 2>"$f.err"; then
    echo "FAIL indexed name: $a ($n) did not render:"; sed 's/^/  /' "$f.err"; fail=$((fail + 1))
  elif [ -n "$want" ] && ! grep -qx "  name: $want" "$f"; then
    echo "FAIL indexed name: $a ($n) rendered '$(awk '/^kind: Job/{j=1} j&&/^  name:/{print $2; exit}' "$f")', not '$want'"
    fail=$((fail + 1))
  fi
done
if ! cf=$(conftest test "$OUT"/.indexed-*.yaml --policy "$POLICY/jobname.rego" 2>&1); then
  echo "FAIL indexed name: conftest denied:"
  printf '%s\n' "$cf" | grep -E 'FAIL' | sed 's/^/  /'
  fail=$((fail + 1))
fi

# 11. an offline benchmark's pods have no way out but the offline gateway (#753).
# What the policy allows is egress.rego's, over every render in 4; this is that
# each render has one exactly when it is offline, and the two refusals.
for name in "${names[@]}"; do
  [ -s "$OUT/$name.yaml" ] || continue
  has=$(grep -c '^kind: NetworkPolicy$' "$OUT/$name.yaml")
  case "$ONLINE" in
    *" $name "*) [ "$has" = 0 ] || { echo "FAIL egress: $name is online, yet renders an egress NetworkPolicy"; fail=$((fail + 1)); } ;;
    *) [ "$has" = 1 ] && grep -q 'eval-internet: "false"' "$OUT/$name.yaml" ||
         { echo "FAIL egress: $name is offline, yet its runner is not under the egress NetworkPolicy"; fail=$((fail + 1)); } ;;
  esac
done
offline=humaneval
if out=$(helm template egress-probe "$CHART" --set benchmark=$offline --set ephemeral=true 2>&1); then
  echo "FAIL egress: an offline run with no offlineGateway rendered instead of being refused"; fail=$((fail + 1))
elif [[ "$out" != *'set offlineGateway.podSelector'* ]]; then
  echo "FAIL egress: the no-offlineGateway refusal was unclear: $out"; fail=$((fail + 1))
fi
if out=$(helm template egress-probe "$CHART" -f "$GW" --set benchmark=$offline --set ephemeral=true \
  --set gatewayEnabled=true 2>&1); then
  echo "FAIL egress: an offline run with a gateway sidecar rendered instead of being refused"; fail=$((fail + 1))
elif [[ "$out" != *'omit --gateway'* ]]; then
  echo "FAIL egress: the gateway-sidecar refusal was unclear: $out"; fail=$((fail + 1))
fi
# offlineGateway.url names one of this repo's gateways: the offline runner's edge
# forwards to it keeping the namespace, and holds no credential. An online run
# is unchanged by it, and a provider's custom auth header is refused with it.
URL=(--set offlineGateway.url=http://probe-gateway:4000)
out=$(helm template egress-probe "$CHART" -f "$GW" --set benchmark=$offline --set ephemeral=true "${URL[@]}" 2>&1)
for want in '{ name: EDGE_UPSTREAM,               value: "gateway" }' \
            '{ name: OPENAI_API_BASE,             value: "http://probe-gateway:4000" }' \
            '{ name: OPENAI_API_KEY,              value: "sk-proxy" }'; do
  grep -qF "$want" <<<"$out" || { echo "FAIL egress: offlineGateway.url did not render $want"; fail=$((fail + 1)); }
done
read -r online _ <<<"$ONLINE"
helm template egress-probe "$CHART" --set benchmark="$online" --set ephemeral=true "${URL[@]}" 2>&1 |
  grep -qF '{ name: EDGE_UPSTREAM,               value: "provider" }' ||
  { echo "FAIL egress: offlineGateway.url changed an online run's upstream"; fail=$((fail + 1)); }
if out=$(helm template egress-probe "$CHART" -f "$GW" --set benchmark=$offline --set ephemeral=true "${URL[@]}" \
  --set apiKeyHeader=CUSTOM_API_KEY 2>&1); then
  echo "FAIL egress: apiKeyHeader with offlineGateway.url rendered instead of being refused"; fail=$((fail + 1))
elif [[ "$out" != *'offlineGateway.url names a gateway'* ]]; then
  echo "FAIL egress: the apiKeyHeader/offlineGateway.url refusal was unclear: $out"; fail=$((fail + 1))
fi
# offlineGateway.proxy: the edge runs in a container of its own, holding the
# run's token, the upstream and its credential; the runner holds none of them.
edge=$(sed -n '/^        - name: edge$/,/^        - name: /p' "$OUT/egress-probe.yaml")
runner=$(sed -n '/^        - name: runner$/,$p' "$OUT/egress-probe.yaml")
for want in 'secretKeyRef: { name: "probe-run", key: token }' \
            '{ name: HTTPS_PROXY,                 value: "http://run:$(EGRESS_TOKEN)@probe-egress:3128" }' \
            'secretKeyRef: { name: eval-secrets, key: OPENAI_API_KEY }' \
            '{ name: EDGE_UPSTREAM,               value: "provider" }'; do
  grep -qF "$want" <<<"$edge" || { echo "FAIL egress: offlineGateway.proxy's edge container lacks $want"; fail=$((fail + 1)); }
done
for unwanted in 'probe-run' 'eval-secrets' 'EDGE_UPSTREAM'; do
  ! grep -qF "$unwanted" <<<"$runner" || { echo "FAIL egress: offlineGateway.proxy still gives the runner $unwanted"; fail=$((fail + 1)); }
done
helm template egress-probe "$CHART" --set benchmark="$online" --set ephemeral=true "${EGRESS[@]}" 2>&1 |
  grep -q '^        - name: edge$' &&
  { echo "FAIL egress: offlineGateway.proxy gave an online run an edge container"; fail=$((fail + 1)); }
for bad in "--set offlineGateway.tokenSecret= |offlineGateway.tokenSecret to the run's own Secret" \
           "--set offlineGateway.url=http://probe-gateway:4000|Set one"; do
  if out=$(helm template egress-probe "$CHART" -f "$GW" --set benchmark=$offline --set ephemeral=true \
       "${EGRESS[@]}" ${bad%%|*} 2>&1); then
    echo "FAIL egress: offlineGateway.proxy with ${bad%%|*} rendered instead of being refused"; fail=$((fail + 1))
  elif [[ "$out" != *"${bad#*|}"* ]]; then
    echo "FAIL egress: the refusal of offlineGateway.proxy with ${bad%%|*} was unclear: $out"; fail=$((fail + 1))
  fi
done
# The label is the truth: a --set cannot take an offline benchmark online.
helm template egress-probe "$CHART" -f "$GW" --set benchmark=$offline --set ephemeral=true \
  --set internet=true 2>&1 | grep -q '^kind: NetworkPolicy$' ||
  { echo "FAIL egress: --set internet=true dropped an offline benchmark's egress NetworkPolicy"; fail=$((fail + 1)); }

# 12. idleTimeout (#901). A values file gives a number as a float, and made an
# int, 0.5 became "0", the idle bound off. A whole float renders as its integer,
# never "1e+06"; a fractional one must refuse to render.
idlev() { printf 'idleTimeout: %s\n' "$1" >"$OUT/.idle.yaml"
  helm template idle-probe "$CHART" -f "$GW" --set benchmark=humaneval --set ephemeral=true -f "$OUT/.idle.yaml" 2>&1; }
for pair in 0:0 900:900 900.0:900 1000000:1000000; do
  idlev "${pair%%:*}" | grep -qF "{ name: EVAL_IDLE_TIMEOUT,           value: \"${pair#*:}\" }" || {
    echo "FAIL idleTimeout: ${pair%%:*} did not render as \"${pair#*:}\""; fail=$((fail + 1)); }
done
for v in 0.5 1.5; do
  case "$(idlev "$v")" in
    *"idleTimeout must be a whole number of seconds"*) ;;
    *) echo "FAIL idleTimeout: $v rendered instead of being refused"; fail=$((fail + 1)) ;;
  esac
done

echo "helm sweep: ${#names[@]} benchmarks rendered (parallel -P$JOBS) + validated (kubeconform -n$JOBS + conftest), $fail failed"
[ "$fail" -eq 0 ]
