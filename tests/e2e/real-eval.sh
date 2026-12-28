#!/usr/bin/env bash
# tests/e2e/real-eval.sh — run one real eval on a cluster and assert everything
# it was supposed to leave behind is there.
#
# cluster-contract.sh stubs the runner, so it can prove the chart's wiring and
# nothing about the output contract: a stub writes result.json itself, bypassing
# /entrypoint.sh, the uid drop and write-result. This runs the real machinery —
# the real combination image, the real entrypoint, the real grader — and checks
# each artifact the dashboard later reads.
#
# The agent makes no model call — recorded traffic and real traces are the replay
# suite's job — but it does probe its endpoint, so this also settles that the
# gateway Service is reachable from the runner through the egress policy an
# offline benchmark runs under, and that the public internet is not (#753);
# and, last, that an offline run whose way out is the egress gateway reaches its
# model through it, with a token only its edge holds (#861).
#
# It is affordable because both halves are the smallest of their kind:
# benchmarks/agents-smoke (~33 MB, unconditional-pass grader) and agents/mock (a
# deterministic agent that calls nothing). Their combination is ~35 MB. Nothing
# here is stubbed except the gateway, which mock never talks to.
# STUB is read by _lib.sh's build_stubs, and `fail` is set there — neither
# crossing is visible to a shellcheck run that does not follow the source.
# shellcheck disable=SC2034,SC2154
set -uo pipefail
ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/../.." && pwd) || exit 2
CHART="$ROOT/containers/benchmarks/_chart"
CLUSTER=${CLUSTER:-eval-real}
STUB="$ROOT/tests/e2e/stub"
OUT=/tmp/eval-real-output
SUB=runs/agents-smoke/mock/none
RUN=r1
# What an offline run's agent must not reach: the sites #753 names.
REACH="https://example.com https://pypi.org https://github.com"

# shellcheck source=tests/e2e/_lib.sh
. "$ROOT/tests/e2e/_lib.sh"
require_tools
# zstd decodes the edge's record below; a silent skip would quietly ungate it.
command -v zstd >/dev/null || { echo "zstd not found"; exit 1; }

step "build eval image (agents-smoke + mock)"
build_stubs gateway otel tls
docker build -q --load -t eval-e2e/mock:latest "$ROOT/containers/agents/mock" >/dev/null || exit 1
# From source, not ghcr: the combination image defaults EDGE_IMAGE to the
# PUBLISHED edge, so without this the run exercises whatever was last released
# and no change under containers/core/edge is testable here at all. Its own
# Dockerfile runs go vet and go test, so this builds and checks it in one step.
docker build -q --load -t eval-e2e/edge:latest "$ROOT/containers/core/edge" >/dev/null ||
  { echo "edge build failed"; exit 1; }
docker build -q --load -t eval-e2e/egress:latest "$ROOT/containers/core/egress" >/dev/null ||
  { echo "egress build failed"; exit 1; }
# From source too: only benchmarks on containers/PUBLIC_BENCHMARKS are
# published, so ghcr refuses an anonymous pull of agents-smoke (403).
docker build -q --load -t eval-e2e/agents-smoke:latest "$ROOT/containers/benchmarks/agents-smoke" >/dev/null ||
  { echo "agents-smoke build failed"; exit 1; }
# The combination image is what a launcher actually runs: benchmark base, the
# agent's /run.sh installed onto it, the runner and grading scripts.
docker build -q --load -t eval-e2e/eval:latest \
  -f "$ROOT/containers/core/combination.Dockerfile" \
  --build-arg BENCHMARK_IMAGE=eval-e2e/agents-smoke:latest \
  --build-arg AGENT_IMAGE=eval-e2e/mock:latest \
  --build-arg EDGE_IMAGE=eval-e2e/edge:latest \
  "$ROOT/containers/core" >/dev/null || { echo "combination build failed"; exit 1; }

step "create cluster"
start_cluster eval-e2e/eval:latest eval-e2e/gateway:stub eval-e2e/otel:stub \
  eval-e2e/edge:latest eval-e2e/egress:latest eval-e2e/tls:stub

step "run the eval"
helm template real "$CHART" \
  --set benchmark=agents-smoke --set agent=mock --set task=0 \
  --set otelImage=eval-e2e/otel:stub \
  "${OFFLINE_GW[@]}" \
  --set runnerImageRef=eval-e2e/eval:latest \
  --set outputVolume.hostPath.path="$OUT" \
  --set outputVolume.hostPath.type=DirectoryOrCreate \
  --set outputSubPath="$SUB" --set runId="$RUN" \
  --set-string maxTokens=1000000 \
  --set-json 'runnerExtraEnv=[{"name":"EVAL_MARK","value":"recorded"}]' \
  --set-json "agentEnv=[{\"name\":\"MOCK_REACH\",\"value\":\"$REACH\"}]" |
  kubectl apply -f - >/dev/null || { echo "apply failed"; exit 1; }

case "$(settle agents-smoke-mock-task-0 180)" in
  *Complete*) ;;
  *) bad "the eval did not complete"; diagnose agents-smoke-mock-task-0; exit 1 ;;
esac

step "check the Job can be asked where it wrote"
# fetch.sh copies results off a cluster by reading each Job's own `output`
# subPath rather than rebuilding a path from labels — the `model` label is the
# handle's last segment (label values forbid `/`), so a label-built path misses
# every run whose handle carried a provider. That only holds if the Job really
# reports the path it was given, which no render can prove: assert it here,
# against the API server, with the same query fetch.sh runs.
got=$(kubectl get job agents-smoke-mock-task-0 \
  -o jsonpath='{.spec.template.spec.containers[0].volumeMounts[?(@.name=="output")].subPathExpr}' 2>/dev/null)
[ "$got" = "$SUB/$RUN/0" ] \
  || bad "the Job reports subPath '${got:-<empty>}', not the '$SUB/$RUN/0' it writes to — fetch.sh would copy the wrong directory"

step "check the output contract"
# The contract the dashboard reads. Each file has a distinct writer, so a missing
# one names which part of the machinery stopped: the grader, write-result, or the
# runner's log capture.
for f in task/result.json agent/result.json model/result.json agent/launch.json; do
  r=$(onnode cat "$OUT/$SUB/$RUN/0/$f" 2>/dev/null)
  [ -n "$r" ] || { bad "$f is missing"; continue; }
  echo "  $f: $r"
done
# Presence is the weakest thing worth asserting, so assert the fields the
# dashboard actually keys off: the grader's verdict, and the exit code it uses to
# tell a failed run from an unscored one.
r=$(onnode cat "$OUT/$SUB/$RUN/0/task/result.json" 2>/dev/null)
case "$r" in
  *'"passed":true'*|*'"passed": true'*) ;;
  *) bad "the grader's verdict never reached task/result.json (got: ${r:-<empty>})" ;;
esac
case "$r" in
  *'"reward":1'*|*'"reward": 1'*) ;;
  *) bad "task/result.json carries no reward from the grader (got: $r)" ;;
esac
a=$(onnode cat "$OUT/$SUB/$RUN/0/agent/result.json" 2>/dev/null)
case "$a" in
  *'"exit_code":0'*|*'"exit_code": 0'*) ;;
  *) bad "agent/result.json has no exit_code — a crashed run would be indistinguishable from a clean one (got: ${a:-<empty>})" ;;
esac

# What the run was launched with. The Job that knew is collected within the hour,
# so a rerun can only replay a custom prompt if the run recorded it itself.
r=$(onnode cat "$OUT/$SUB/$RUN/0/agent/launch.json" 2>/dev/null)
case "$r" in
  *'"EVAL_MARK"'*) ;;
  *) bad "agent/launch.json does not carry what the run was given (got: ${r:-<empty>})" ;;
esac

# The agent's own streams. The run page falls back to these whenever a trace is
# empty, so it is not enough that both files exist: each has to hold the stream
# it is named for. mock writes a different marker to each precisely so a runner
# that merged or swapped them fails here.
out=$(onnode cat "$OUT/$SUB/$RUN/0/agent/stdout.log" 2>/dev/null)
err=$(onnode cat "$OUT/$SUB/$RUN/0/agent/stderr.log" 2>/dev/null)
case "$out" in
  *"OK"*) ;;
  *) bad "agent/stdout.log did not capture the agent's answer (got: ${out:-<empty>})" ;;
esac
# The agent's call was answered with a 2xx at the address the chart handed it
# — mock says `up` on nothing less, since the edge answers 502 itself when its
# upstream does not. That is the first thing every real agent does and the
# first thing that breaks: a gateway the runner cannot reach fails every run for
# one reason and reports it as the agent's fault.
case "$out" in
  *"gateway:up"*) ;;
  *"gateway:unprobed"*) bad "the base image had no HTTP client, so the endpoint was never probed" ;;
  *) bad "the gateway at the agent's OPENAI_API_BASE did not answer its call with a 2xx"
     echo "    stdout: ${out:-<empty>}"
     echo "    stderr: ${err:-<empty>}" ;;
esac
# …and nothing else. agents-smoke is offline, so the agent, as its own uid, tried
# the public sites from inside the egress policy; each must have failed. A site
# that cannot be reached from anywhere proves nothing, so the same probe runs
# below from a pod the policy does not select, where each must answer.
for u in $REACH; do
  case "$out" in
    *"reach:$u:down"*) ;;
    *"reach:$u:up"*) bad "the agent of an offline run reached $u — its egress is not limited to the gateway" ;;
    *) bad "the agent never tried $u — MOCK_REACH did not reach it" ;;
  esac
done
case "$err" in
  *"mock agent"*) ;;
  *) bad "agent/stderr.log did not capture the agent's stderr (got: ${err:-<empty>})" ;;
esac
case "$out" in
  *"mock agent"*) bad "stderr leaked into agent/stdout.log — the two streams are not being kept apart" ;;
esac

# The edge's record. The agent's probe above went through the edge (the runner
# points it at the edge, not the gateway directly), so a run that reached the
# gateway must also have recorded reaching it. The file is compressed — one
# stream held open for the run — and it is never closed, because the pod SIGKILLs
# the edge; so the thing worth asserting is that it decodes anyway.
rec="$OUT/$SUB/$RUN/0/model/calls.jsonl.zst"
if ! onnode test -s "$rec"; then
  bad "model/calls.jsonl.zst is missing or empty — the edge recorded nothing"
  onnode cat "$OUT/$SUB/$RUN/0/model/edge.log" 2>/dev/null | tail -5
else
  # Decoded here rather than on the node, which is a minimal image with no zstd.
  # The stream is never closed — the pod SIGKILLs the edge — so this asserts the
  # property actually at risk: an unterminated frame still yields its records.
  raw=$(mktemp); onnode cat "$rec" > "$raw"
  dec=$(zstd -dc "$raw" 2>/dev/null || true)
  case "$dec" in
    *'"path"'*) echo "  model/calls.jsonl.zst: $(printf '%s\n' "$dec" | grep -c '"path"') record(s) from $(wc -c < "$raw" | tr -d ' ') bytes" ;;
    # The first bytes name the failure: 28b52ffd is a zstd frame that did not
    # decode, anything else is the edge writing something other than a stream
    # under a .zst name — which is what a missing rebuild looks like.
    *) bad "model/calls.jsonl.zst holds no call record (first bytes:$(od -An -tx1 -N4 < "$raw"))"
       onnode cat "$OUT/$SUB/$RUN/0/model/edge.log" 2>/dev/null | tail -5 ;;
  esac
  rm -f "$raw"
fi

# The cap a launch asked for has to have reached the edge, which is three hops
# away from the chart value that set it: EVAL_MAX_TOKENS in the runner's env,
# start-edge translating it into the edge's own namespace, and the edge reading
# it. Nothing else in the run distinguishes "bounded at a million tokens" from
# "bounded by nothing", and the value above is far too high for this eval to
# cross — deliberately, since what is under test is the wiring, not the refusal
# (containers/core/edge covers that on every wire).
step "the run's token cap reached the edge"
case "$(onnode cat "$OUT/$SUB/$RUN/0/model/edge.log" 2>/dev/null)" in
  *"cap 1000000 tokens"*) echo "  edge.log: cap in force" ;;
  *) bad "the edge never saw EVAL_MAX_TOKENS — chart value, start-edge, or the edge itself dropped it"
     onnode cat "$OUT/$SUB/$RUN/0/model/edge.log" 2>/dev/null | tail -5 ;;
esac

step "the same sites answer a pod outside the policy"
kubectl run reach-control --image=eval-e2e/eval:latest --image-pull-policy=Never \
  --restart=Never --env "MOCK_REACH=$REACH" --command -- /run.sh >/dev/null
kubectl wait --for=jsonpath='{.status.phase}'=Succeeded pod/reach-control --timeout=120s >/dev/null 2>&1
ctl=$(kubectl logs reach-control 2>/dev/null)
for u in $REACH; do
  case "$ctl" in
    *"reach:$u:up"*) ;;
    *) bad "$u did not answer a pod outside the policy either, so the offline run failing to reach it shows nothing (got: ${ctl:-<empty>})" ;;
  esac
done
kubectl delete pod reach-control --wait=false >/dev/null 2>&1

# ── a run that actually crosses its cap ─────────────────────────────────────
# Above proves the cap ARRIVES. These prove what it DOES, which is the part a
# bill depends on. Both Jobs are capped at one token — the first call always
# goes through, since the cap is checked before a call and not during one — so
# the second is the one under test.
capped_job() { # <suffix> <subpath> <extra runnerExtraEnv json>
  helm template "capped$1" "$CHART" \
    --set benchmark=agents-smoke --set agent=mock --set task=0 \
    --set nameSuffix="$1" \
    --set otelImage=eval-e2e/otel:stub \
    "${OFFLINE_GW[@]}" \
    --set runnerImageRef=eval-e2e/eval:latest \
    --set outputVolume.hostPath.path="$OUT" \
    --set outputVolume.hostPath.type=DirectoryOrCreate \
    --set outputSubPath="$2" --set runId="$RUN" \
    --set-string maxTokens=1 \
    --set-json "runnerExtraEnv=$3" |
    kubectl apply -f - >/dev/null
}

# decode <subpath> — the run's record, or empty if it wrote none.
decode() {
  local rec="$OUT/$1/$RUN/0/model/calls.jsonl.zst" raw dec
  onnode test -s "$rec" || return 1
  raw=$(mktemp); onnode cat "$rec" > "$raw"
  dec=$(zstd -dc "$raw" 2>/dev/null || true); rm -f "$raw"
  printf '%s' "$dec"
}

step "a capped run refuses its next call"
REFUSESUB=runs/agents-smoke/mock/capped-refuse
capped_job -refuse "$REFUSESUB" '[]' || bad "capped apply failed"
settle agents-smoke-mock-task-0-refuse 180 >/dev/null
if ! dec=$(decode "$REFUSESUB"); then
  bad "the capped run recorded nothing"
  onnode cat "$OUT/$REFUSESUB/$RUN/0/model/edge.log" 2>/dev/null | tail -5
else
  case "$dec" in
    *budget_exceeded*) echo "  refused, and the record says why" ;;
    *) bad "a run capped at 1 token made its calls anyway: $(printf '%s' "$dec" | grep -c '\"path\"') record(s), no refusal"
       printf '%s' "$dec" | grep -o '"status":[0-9]*' | sort | uniq -c | sed 's/^/    /'
       onnode cat "$OUT/$REFUSESUB/$RUN/0/model/edge.log" 2>/dev/null | tail -5 ;;
  esac
fi

# EVAL_ON_LIMIT=kill signals PID 1, which is a container's whole life: the Job
# fails and the grading that would have followed the agent never runs. That is
# the trade the setting names, and this is the only place PID 1 is real.
step "EVAL_ON_LIMIT=kill stops the run"
KILLSUB=runs/agents-smoke/mock/capped-kill
capped_job -kill "$KILLSUB" '[{"name":"EVAL_ON_LIMIT","value":"kill"}]' || bad "kill apply failed"
case "$(settle agents-smoke-mock-task-0-kill 180)" in
  *Failed*) echo "  the pod was stopped on its cap, and the run has no grade — as documented" ;;
  *Complete*) bad "EVAL_ON_LIMIT=kill ran to completion: the cap never stopped anything"
              onnode cat "$OUT/$KILLSUB/$RUN/0/model/edge.log" 2>/dev/null | tail -5 ;;
  *) bad "the kill run neither completed nor failed within 180s"; diagnose agents-smoke-mock-task-0-kill ;;
esac

# ── the launcher people actually use ────────────────────────────────────────
# Everything above renders the chart the way this test wants it. deploy/kind/run.sh
# is what a person runs, and nothing has ever executed it: it resolves the image
# refs, loads them into the node, reads the dataset size off an image label and
# composes the output path — several hundred lines that only a cluster can
# exercise. Give it the images it will look for and let it drive.
step "drive deploy/kind/create.sh and run.sh"
# create.sh runs the real gateway image as the offline gateway, upstream of
# stub-upstream, and run.sh points the offline run at it by default (#753).
# The upstream is reachable only from the cluster, so the probe is skipped.
OPENAI_API_KEY=stub OPENAI_API_BASE=http://stub-upstream:4000 \
  bash "$ROOT/deploy/kind/create.sh" --cluster "$CLUSTER" --no-probe >/dev/null 2>&1 ||
  { bad "deploy/kind/create.sh did not bring up the offline gateway"; kubectl describe deployment eval-gateway | tail -20; }
kubectl delete job agents-smoke-mock-task-0 --wait=true >/dev/null 2>&1
docker tag eval-e2e/eval:latest  local/evals/agents-smoke--mock:latest
docker tag eval-e2e/otel:stub    local/core/otel:latest

if bash "$ROOT/deploy/kind/run.sh" \
     --benchmark agents-smoke --agent mock --model azure/gpt-5-mini \
     --registry local --cluster "$CLUSTER" \
     --output-path "$OUT" --task 0 --no-build >/dev/null 2>&1; then
  case "$(settle agents-smoke-mock-task-0 180)" in
    *Complete*)
      # Where it put things is its own business — the model segment is in flux
      # (#443) and the run id is generated — so assert the shape, not the string:
      # one run directory under <benchmark>/<agent>/<model>, and the task under it.
      found=$(onnode sh -c "ls $OUT/agents-smoke/mock/*/*/0/task/result.json 2>/dev/null | head -1")
      [ -n "$found" ] \
        || bad "the launcher's Job completed but left no result under $OUT/agents-smoke/mock/*/*/0/"
      # Its agent's call was answered, with a 2xx, by eval-gateway: the only
      # way out, and the real gateway image in front of stub-upstream.
      case "$(onnode sh -c "cat $OUT/agents-smoke/mock/*/*/0/agent/stdout.log 2>/dev/null")" in
        *"gateway:up"*) ;;
        *) bad "eval-gateway did not answer the launcher's offline run with a 2xx" ;;
      esac ;;
    *) bad "the Job deploy/kind/run.sh applied did not complete"
       diagnose agents-smoke-mock-task-0 ;;
  esac
else
  bad "deploy/kind/run.sh failed to apply a Job"
  bash "$ROOT/deploy/kind/run.sh" --benchmark agents-smoke --agent mock \
    --model azure/gpt-5-mini --registry local \
    --cluster "$CLUSTER" --output-path "$OUT" --task 0 --no-build 2>&1 | tail -15
fi

# ── an upstream task id the launcher must not have to sanitize ──────────────
# SWE-bench ids carry `_` (sympy__sympy-24066) and run past Helm's 53-char
# release-name cap. The launcher used to pass its own composed name to helm as
# the RELEASE name, so such an id died on helm's check before the chart rendered;
# worse, any wrapper-side truncation would have addressed a Job the chart never
# created, and `kubectl get job` on a missing name is silent, not an error.
#
# This id is chosen to reach BOTH chart branches: `_` and uppercase to sanitize,
# and long enough that the name is truncated and given a sha1 suffix — the branch
# no bash reimplementation was going to match. The launcher reports the name the
# chart gave the Job, so this asks the CLUSTER whether that object exists, which
# is the only answer that is not a restatement of the launcher's own arithmetic.
step "an RFC-1123-hostile task id still launches and is addressable"
HOSTILE='Sympy__Sympy-24066-with-a-long-tail-to-pass-fifty-three-chars'
launch=$(bash "$ROOT/deploy/kind/run.sh" \
           --benchmark agents-smoke --agent mock --model azure/gpt-5-mini \
           --registry local --cluster "$CLUSTER" \
           --output-path "$OUT" --task "$HOSTILE" --no-build 2>&1) && rc=0 || rc=1
named=$(sed -n 's/^.*job: \(.*\)$/\1/p' <<<"$launch" | head -1)
if [ "$rc" -ne 0 ]; then
  bad "the launcher refused an upstream task id: $(grep -m1 -iE 'error|invalid' <<<"$launch")"
elif [ -z "$named" ]; then
  bad "the launcher did not report which Job it applied"
elif ! kubectl get job "$named" >/dev/null 2>&1; then
  bad "the launcher says it applied Job '$named', but no such Job exists — it addressed a name the chart never used"
fi
# Whether this Job then RUNS is not the claim: the mock bakes only /tasks/0, so a
# made-up id has no task to load. The run above is what proves a Job completes;
# this one proves the launcher can apply and address one at all. Clean it up so a
# doomed pod is not left retrying.
[ -n "$named" ] && kubectl delete job "$named" --wait=false >/dev/null 2>&1

# ── the egress gateway: an offline run's one way out, to its model alone ────
# (#861) The edge, in a container of its own, calls a provider over HTTPS
# through the egress gateway, with the run's token as its proxy credential. The
# agent beside it shares its address and has no token. Last, because it points
# eval-secrets at that provider and agents-smoke's egress policy at the gateway.
step "an offline run reaches its model through the egress gateway alone"
TOKEN=$(od -An -tx1 -N16 /dev/urandom | tr -d ' \n')
ca=$(mktemp)
docker run --rm --entrypoint cat eval-e2e/tls:stub /cert.pem > "$ca"
kubectl create configmap stub-tls-ca --from-file=ca.pem="$ca" >/dev/null
rm -f "$ca"
# The run's own Secret, and the gateway's: one key per run, `<token> <host>`.
kubectl create secret generic eval-run-egress --from-literal=token="$TOKEN" >/dev/null
kubectl create secret generic eval-egress-tokens --from-literal=egress="$TOKEN stub-tls" >/dev/null
kubectl create deployment stub-tls --image=eval-e2e/tls:stub --port=443 >/dev/null
kubectl expose deployment stub-tls --port=443 >/dev/null
# Its pods carry no eval-internet label, so no egress policy holds them.
kubectl apply -f - >/dev/null <<'YAML'
apiVersion: apps/v1
kind: Deployment
metadata: { name: eval-egress }
spec:
  selector: { matchLabels: { app: eval-egress } }
  template:
    metadata: { labels: { app: eval-egress } }
    spec:
      containers:
        - name: egress
          image: eval-e2e/egress:latest
          imagePullPolicy: Never
          env: [{ name: EGRESS_TOKENS, value: /etc/egress }]
          volumeMounts: [{ name: tokens, mountPath: /etc/egress, readOnly: true }]
          readinessProbe: { exec: { command: [/opt/egress/start, health] }, periodSeconds: 1 }
      volumes: [{ name: tokens, secret: { secretName: eval-egress-tokens } }]
---
apiVersion: v1
kind: Service
metadata: { name: eval-egress }
spec:
  selector: { app: eval-egress }
  ports: [{ port: 3128 }]
YAML
kubectl rollout status deployment/stub-tls deployment/eval-egress --timeout=60s >/dev/null ||
  bad "the egress gateway or its HTTPS upstream did not come up"
kubectl create secret generic eval-secrets --from-literal=OPENAI_API_KEY=stub \
  --from-literal=OPENAI_API_BASE=https://stub-tls --dry-run=client -o yaml | kubectl apply -f - >/dev/null
EGRESSSUB=runs/agents-smoke/mock/egress
helm template egress "$CHART" \
  --set benchmark=agents-smoke --set agent=mock --set task=0 --set nameSuffix=-egress \
  --set otelImage=eval-e2e/otel:stub \
  --set offlineGateway.podSelector.app=eval-egress --set offlineGateway.port=3128 \
  --set offlineGateway.proxy=eval-egress:3128 --set offlineGateway.tokenSecret=eval-run-egress \
  --set edgeImageRef=eval-e2e/edge:latest \
  --set runnerImageRef=eval-e2e/eval:latest \
  --set outputVolume.hostPath.path="$OUT" \
  --set outputVolume.hostPath.type=DirectoryOrCreate \
  --set outputSubPath="$EGRESSSUB" --set runId="$RUN" \
  --set-string maxTokens=1000000 \
  --set-json 'extraVolumes=[{"name":"stub-tls-ca","configMap":{"name":"stub-tls-ca"}}]' \
  --set-json 'edgeExtraVolumeMounts=[{"name":"stub-tls-ca","mountPath":"/etc/stub-tls","readOnly":true}]' \
  --set-json 'edgeExtraEnv=[{"name":"SSL_CERT_FILE","value":"/etc/stub-tls/ca.pem"}]' \
  --set-json "agentEnv=[{\"name\":\"MOCK_REACH\",\"value\":\"$REACH\"},{\"name\":\"MOCK_VIA\",\"value\":\"eval-egress:3128\"}]" |
  kubectl apply -f - >/dev/null || bad "the egress render did not apply"
case "$(settle agents-smoke-mock-task-0-egress 180)" in
  *Complete*)
    out=$(onnode cat "$OUT/$EGRESSSUB/$RUN/0/agent/stdout.log")
    # The model call: agent → edge → egress gateway → stub-tls, over HTTPS.
    case "$out" in
      *"gateway:up"*) ;;
      *) bad "the agent's model call did not get through the edge and the egress gateway (got: ${out:-<empty>})"
         kubectl logs deployment/eval-egress --tail=5 ;;
    esac
    case "$(kubectl logs deployment/eval-egress 2>/dev/null)" in
      *"tunnel stub-tls:443"*) ;;
      *) bad "the egress gateway never tunnelled to stub-tls, so the call did not cross it" ;;
    esac
    case "$(decode "$EGRESSSUB")" in
      *'"status":200'*) ;;
      *) bad "the edge in its own container recorded no answered call" ;;
    esac
    case "$(kubectl logs job/agents-smoke-mock-task-0-egress -c edge 2>/dev/null)" in
      *"cap 1000000 tokens"*) ;;
      *) bad "the edge in its own container never saw maxTokens" ;;
    esac
    for u in $REACH; do
      case "$out" in
        *"reach:$u:down"*) ;;
        *) bad "the agent of an egress-gateway run reached $u, or never tried it" ;;
      esac
      # The agent reaches the gateway itself, which refuses it: no token.
      case "$out" in
        *"via:$u:407"*) ;;
        *) bad "the egress gateway did not refuse the agent's CONNECT to $u, without the token, with a 407" ;;
      esac
    done ;;
  *) bad "the egress-gateway run did not complete"; diagnose agents-smoke-mock-task-0-egress ;;
esac
# The token itself names one host, and the gateway refuses it every other one.
kubectl run via-control --image=eval-e2e/eval:latest --image-pull-policy=Never \
  --restart=Never --env "MOCK_REACH=$REACH" --env "MOCK_VIA=run:$TOKEN@eval-egress:3128" \
  --command -- /run.sh >/dev/null
kubectl wait --for=jsonpath='{.status.phase}'=Succeeded pod/via-control --timeout=120s >/dev/null 2>&1
ctl=$(kubectl logs via-control 2>/dev/null)
for u in $REACH; do
  case "$ctl" in
    *"via:$u:403"*) ;;
    *) bad "the egress gateway did not refuse the run's token for $u with a 403 (got: ${ctl:-<empty>})" ;;
  esac
done
kubectl delete pod via-control --wait=false >/dev/null 2>&1

[ "$fail" -eq 0 ] && echo "PASS: all output-contract artifacts present, and deploy/kind/run.sh drives a run end to end"
printf '\ntotal: %ss, %s failed\n' "$SECONDS" "$fail"
[ "$fail" -eq 0 ]
