#!/usr/bin/env bash
# Build one terminal-bench 4.1 (Harbor) per-task benchmark image.
#
# Source: github.com/harbor-framework/terminal-bench at tag v4.1.0 — each task
# ships tasks/<task>/{task.toml, instruction.md, environment/, tests/, solution/}.
# 4.x runs the verifier in a SEPARATE container built from tasks/<task>/tests/
# Dockerfile (task.toml [verifier].environment_mode = "separate"), which receives
# only the paths the task declares as `artifacts`. We keep that topology — the
# verifier is its own container beside the runner — so build.sh builds three things:
#   1. the task env      (environment/Dockerfile)  -> what the agent works in
#   2. the verifier env  (tests/Dockerfile) + a serve loop (Dockerfile.verifier)
#                                               -> the verifier CONTAINER image, run
#                                                  beside the runner (chart/compose)
#   3. the overlay       (Dockerfile) on top of (1), carrying instruction.md and
#                         /.meta (artifact list, collect commands, timeout)
# The gold solution is never baked. (benchmarks/RULES.md 24g.)
#
# Run by `eval-containers build`/`oracle`/`run` for per-task builds. Args:
#   $1 = image ref to produce        $2 = task id (a tasks/<task> name)
set -euo pipefail

IMAGE="${1:?usage: build.sh <image> <task-id>}"
TASK="${2:?usage: build.sh <image> <task-id>}"
HERE="$(cd "$(dirname "$0")" && pwd)"

# Pinned terminal-bench v4.1.0 commit — single source of truth for the ref,
# propagated to the image (ENV TBENCH_REF) so solution.sh fetches the matching gold.
REF=4070d6cef56a7d20cb5dc98d5e10ada88a6b9440
REPO="https://github.com/harbor-framework/terminal-bench.git"
ENVIMG="localhost/tbench4-env:${TASK}"
VERIMG="localhost/tbench4-verifier-base:${TASK}"
# The verifier container image (Dockerfile.verifier). The CLI hands us
# <registry>/benchmarks/<bench>-<task>:<tag>; the chart and compose look the verifier up
# as <registry>/evals/<bench>-<task>--verifier:<tag>, so derive that. Override with
# VERIFIER_IMAGE.
_repo="${IMAGE%:*}"; _tag="${IMAGE##*:}"; [ "${_repo}" = "${IMAGE}" ] && _tag=latest
_from=/benchmarks/; _to=/evals/
_vrepo=${_repo/$_from/$_to}
VERIFIER_IMAGE="${VERIFIER_IMAGE:-${_vrepo}--verifier:${_tag}}"

WORK="$(mktemp -d)"; trap 'rm -rf "${WORK}"' EXIT
# Scratch checkout of just this task (blobless shallow fetch + sparse checkout),
# ignoring the caller's git config as upstream's bytes must be what gets built.
SRC="${WORK}/src"; mkdir -p "${SRC}"
tgit() { GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git -C "${SRC}" "$@"; }
tgit init -q
tgit remote add origin "${REPO}"
tgit fetch -q --depth 1 --filter=blob:none origin "${REF}"
tgit sparse-checkout set "tasks/${TASK}"
tgit -c advice.detachedHead=false checkout -q FETCH_HEAD
TASKDIR="${SRC}/tasks/${TASK}"
[ -f "${TASKDIR}/task.toml" ] || { echo "[terminal-bench-4.1] no such task: ${TASK}" >&2; exit 1; }

# A just-built local image is occasionally not yet resolvable as a FROM base ("not found"),
# so retry the two builds that consume one.
retry() { local n; for n in 1 2 3; do "$@" && return 0; echo "[terminal-bench-4.1] retry $n/3: $*" >&2; sleep 5; done; return 1; }

# The local docker store has been seen to drop a just-built base image before the next
# build uses it (low disk / image GC). Rebuild a missing base (cached, so cheap) rather than fail.
ensure_env() { docker image inspect "${ENVIMG}" >/dev/null 2>&1 || docker build --provenance=false --sbom=false -t "${ENVIMG}" "${TASKDIR}/environment"; }
ensure_ver() { docker image inspect "${VERIMG}" >/dev/null 2>&1 || docker build --provenance=false --sbom=false -t "${VERIMG}" "${TASKDIR}/tests"; }
dbuild_ver() { ensure_ver && docker build "$@"; }
dbuild_overlay() { ensure_env && docker build "$@"; }

echo "[terminal-bench-4.1] 1/3 building task env for '${TASK}' (environment/Dockerfile)"
docker build --provenance=false --sbom=false -t "${ENVIMG}" "${TASKDIR}/environment"

echo "[terminal-bench-4.1] 2/3 building verifier env + container (tests/Dockerfile + serve loop)"
docker build --provenance=false --sbom=false -t "${VERIMG}" "${TASKDIR}/tests"

# Overlay build context: instruction.md + meta/, derived from task.toml. The agent
# image carries only the artifact list, service-less collect commands, timeouts.
CTX="${WORK}/ctx"; mkdir -p "${CTX}/meta"
cp "${TASKDIR}/instruction.md" "${CTX}/instruction.md"
VCTX="${WORK}/vctx"; mkdir -p "${VCTX}"
cp "${HERE}/verifier/serve.sh" "${VCTX}/serve.sh"
cp "${HERE}/Dockerfile.verifier" "${VCTX}/Dockerfile"
python3 -I - "${TASKDIR}/task.toml" "${CTX}/meta" "${VCTX}/Dockerfile" <<'PY'
import os, shlex, sys, tomllib
toml_path, out, vdockerfile = sys.argv[1:]
t = tomllib.load(open(toml_path, "rb"))
v = t.get("verifier", {})
# paths the verifier reads from the agent. An entry is a path, or {source, exclude=[...]}
# (a path minus tar-style name patterns, e.g. node_modules); {source, service} entries of a
# sidecar are collected there (sidecars/gen.py), those of `main` are the runner's own.
arts, excl = [], []
for a in t.get("artifacts", []):
    if isinstance(a, str): arts.append(a)
    elif a.get("service") in (None, "main") and "source" in a:
        arts.append(a["source"])
        excl += [f"{a['source'].rstrip('/')}\t{x}\n" for x in a.get("exclude", [])]
    # else: state of a service container, collected in the sidecar (sidecars/gen.py)
# Data the instruction points the agent at under /root (formal-crypto, protein-autointerp-
# disulfide): upstream's agent is root; ours is uid 1002 and /root is mode 700, so the overlay
# opens exactly these paths for reading (agent-readable.txt, one path per line).
import re
instr = open(os.path.join(os.path.dirname(toml_path), "instruction.md")).read()
open(f"{out}/agent-readable.txt", "w").write("".join(sorted({m.rstrip(".,;:)") + "\n" for m in re.findall(r"/root/[A-Za-z0-9_./+-]+", instr)})))
open(f"{out}/artifacts.txt", "w").write("".join(a + "\n" for a in arts))
open(f"{out}/excludes.txt", "w").write("".join(excl))
open(f"{out}/verifier_timeout", "w").write(str(int(v.get("timeout_sec", 600))))
# collect commands without a `service` run in the agent container before artifacts
# are copied out (shadow-relay builds /tmp/agent.patch this way)
open(f"{out}/collect.sh", "w").write("".join(
    f"( {c['command']} ) || true\n" for c in v.get("collect", []) if "service" not in c))
# [verifier.env] reaches the verifier container as ENV
with open(vdockerfile, "a") as f:
    for k, x in (v.get("env") or {}).items():
        f.write(f"ENV {k}={shlex.quote(str(x))}\n")
# internet policy for the agent: [environment].allow_internet (no published v4.1.0 task
# sets it false). The VERIFIER's own policy is [verifier.environment].allow_internet
# (batched-eval-parity and lake-temp-glm set it false); record it as a label on the
# verifier image so a surface that can isolate the verifier knows.
open(f"{out}/../internet", "w").write("false" if t.get("environment", {}).get("allow_internet") is False else "true")
# the task's own agent timeout, baked as eval.benchmark.timeout so a launcher that
# takes the image's default does not apply its generic one (every v4.1.0 task: 28800 s)
open(f"{out}/../agent_timeout", "w").write(str(int(t.get("agent", {}).get("timeout_sec", 28800))))
venv = v.get("environment") or {}
with open(vdockerfile, "a") as f:
    f.write('LABEL eval.verifier.internet="%s"\n' % ("false" if venv.get("allow_internet") is False else "true"))
PY
# Multi-service tasks (environment/docker-compose.yaml declares more than `main`):
# build each service's image next to the task's and write the runner-side hand-off
# files into /.meta. A task with one service is untouched.
ensure_env
python3 -I "${HERE}/sidecars/gen.py" build "${TASKDIR}" "${TASK}" "${_vrepo}" "${_tag}" "${ENVIMG}" "${CTX}/meta"
# A CA bundle for the oracle (solution.sh fetches the gold over TLS; task envs often
# ship none). Public data, root-only in /.meta. Prefer the verifier image's own.
docker run --rm --entrypoint cat "${VERIMG}" /etc/ssl/certs/ca-certificates.crt > "${CTX}/meta/ca-bundle.crt" 2>/dev/null \
  || python3 -I -c 'import ssl;print(open(ssl.get_default_verify_paths().cafile).read())' > "${CTX}/meta/ca-bundle.crt" 2>/dev/null \
  || : > "${CTX}/meta/ca-bundle.crt"
INTERNET="$(cat "${CTX}/internet")"; rm -f "${CTX}/internet"
AGENT_TIMEOUT="$(cat "${CTX}/agent_timeout")"; rm -f "${CTX}/agent_timeout"
echo "[terminal-bench-4.1] agent internet = ${INTERNET}"
# shellcheck disable=SC2086
retry dbuild_ver --provenance=false --sbom=false -t "${VERIFIER_IMAGE}" \
  ${EVAL_INPUT_HASH:+--label=eval.input-hash=${EVAL_INPUT_HASH}} \
  --build-arg "VERIFIER_BASE=${VERIMG}" --build-arg "EVAL_TASK_ID=${TASK}" \
  --build-arg "TBENCH_REF=${REF}" "${VCTX}"


echo "[terminal-bench-4.1] 3/3 overlaying the eval pipeline -> ${IMAGE}"
# EVAL_INPUT_HASH (optional): the release stamps the build-input hash here
# (delivery/RULES.md rule 12) — this path has no bake invocation to --set it on.
# shellcheck disable=SC2086  # the hash is hex; empty expands to no arg
retry dbuild_overlay --provenance=false --sbom=false -t "${IMAGE}" \
  ${EVAL_INPUT_HASH:+--label=eval.input-hash=${EVAL_INPUT_HASH}} \
  --build-arg "TASK_BASE=${ENVIMG}" \
  --build-arg "EVAL_TASK_ID=${TASK}" \
  --build-arg "TBENCH_REF=${REF}" \
  --build-arg "EVAL_INTERNET=${INTERNET}" \
  --build-arg "EVAL_AGENT_TIMEOUT=${AGENT_TIMEOUT}" \
  -f "${HERE}/Dockerfile" "${CTX}"
echo "[terminal-bench-4.1] verifier container image: ${VERIFIER_IMAGE}"
