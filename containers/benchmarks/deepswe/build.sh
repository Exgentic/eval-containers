#!/usr/bin/env bash
# Build one DeepSWE (Datacurve v1.1) per-task benchmark image.
#
# Source: github.com/datacurve-ai/deep-swe (dataset `datacurve/deep-swe-1-1`).
# Each task ships tasks/<task>/{task.toml, instruction.md, environment/, tests/,
# solution/} in the Harbor task format.
#
# Upstream publishes a ready per-task image on a PUBLIC ECR registry (the
# `[environment].docker_image` key in each task.toml), so this is a per-task
# PULL + overlay like swe-bench-pro — NOT a source build (rule 24g). The task's
# own environment/Dockerfile exists only to reproduce that image, so building it
# would re-clone the repo and re-run `npm ci` for no gain.
#
# Two steps:
#   1. resolve the task's base image from tasks/<task>/task.toml, pinned to the
#      digest in bases.tsv (and, in a release, copied to the fleet's registry)
#   2. docker build the overlay Dockerfile FROM that digest
#
# The upstream base is amd64-only, so --platform linux/amd64 is pinned here
# (unlike terminal-bench, whose per-task envs build natively on either arch).
# On arm64 hosts this runs under emulation.
#
# The gold solution is NEVER baked; the oracle's solution.sh fetches it fresh
# (rule 20a). Run by `eval-containers build`/`oracle`/`run` (src/build.rs invokes
# benchmarks/<name>/build.sh when present).
# Args: $1 = image ref to produce, $2 = task id (a tasks/<task> directory name)
set -euo pipefail

IMAGE="${1:?usage: build.sh <image> <task-id>}"
TASK="${2:?usage: build.sh <image> <task-id>}"
HERE="$(cd "$(dirname "$0")" && pwd)"

# Pinned deep-swe commit — the single source of truth for the ref, propagated to
# the image (ENV DEEPSWE_REF) so solution.sh fetches the matching gold. v1.1 has
# no upstream tag (only v1.0.0 is tagged), so the version is pinned by SHA; the
# tasks/dataset.toml at this commit names the dataset `datacurve/deep-swe-1-1`.
# 0b9fabbb (2026-08-26) is upstream HEAD: it raises [agent].timeout_sec on all
# 113 tasks from 5400 to 10800 and changes nothing else (the dataset.toml digests
# move only because each task.toml changed). build.sh does not read that value —
# the agent budget is set by the chart preset and compose.yaml, kept in step.
REF=0b9fabbb63b9104d678fe965e1632f2dd9eaa2ea
RAW="https://raw.githubusercontent.com/datacurve-ai/deep-swe/${REF}/tasks/${TASK}"

# Resolve the pinned per-task base image from the task's own task.toml — the
# authoritative value, so a task that re-pins its image needs no change here.
echo "[deepswe] resolving base image for '${TASK}' from task.toml"
TASK_BASE="$(curl -fsSL --retry 3 --retry-delay 2 "${RAW}/task.toml" \
  | sed -n 's/^[[:space:]]*docker_image[[:space:]]*=[[:space:]]*"\(.*\)"[[:space:]]*$/\1/p' \
  | head -1)"
[ -n "${TASK_BASE}" ] || { echo "ERROR: docker_image not found in ${TASK}/task.toml" >&2; exit 1; }

# Upstream pins only a tag, which can be re-pushed. bases.tsv (ref<TAB>digest)
# pins the image each tag named when we adopted it, and is a build input
# (delivery rule 11), so the image is built FROM that exact digest. README.md
# has the command that regenerates it, to adopt a re-pushed base on purpose.
DIGEST="$(awk -F'\t' -v r="${TASK_BASE}" '$1 == r { print $2 }' "${HERE}/bases.tsv")"
[ -n "${DIGEST}" ] || { echo "ERROR: ${TASK_BASE} has no digest in bases.tsv" >&2; exit 1; }

# A re-pushed tag is a different benchmark environment: fail until bases.tsv
# adopts it. A registry that does not answer proves nothing either way (ECR
# Public answers 429 once a shared runner IP spends its anonymous cap, #840),
# so that only warns and the build goes on from the pin.
if now="$(docker buildx imagetools inspect "${TASK_BASE}" --format '{{json .Manifest.Digest}}' 2>/dev/null)"; then
  now="${now//\"/}"
  [ "${now}" = "${DIGEST}" ] || {
    echo "ERROR: upstream base changed: ${TASK_BASE} is ${now:-unknown}, bases.tsv pins ${DIGEST}" >&2; exit 1; }
else
  # The registry's error is dropped: the release's retry() reads this output,
  # and ECR's 429 text there would stop it retrying a later, unrelated failure.
  echo "WARNING: ${TASK_BASE} did not answer upstream; building from the pinned ${DIGEST}" >&2
fi

# EVAL_BASE_MIRROR (the release sets it to its own registry): pull the base
# from a copy there, made once on first use, instead of from ECR Public, whose
# anonymous data cap is per IP and shared by every GitHub runner on it (#840).
# `imagetools create` stores the upstream manifest byte-identical under the
# upstream digest (the mirror's tag points at a wrapping index), and FROM
# <mirror>@digest pulls that manifest by digest — the upstream image or a failure.
# The copy is made only when the mirror answers that it lacks the digest — a
# missing digest reads `not found`, a package not yet created `403`/`denied` at
# the token step. Any other failed read (EOF, timeout, 5xx) fails the build for
# retry() to rerun: copying then would send a build that could use the copy to
# ECR, the very pull that 429s (#840). The read's error is not echoed, for the
# same retry() reason as above.
BASE="${TASK_BASE%:*}@${DIGEST}"
if [ -n "${EVAL_BASE_MIRROR:-}" ]; then
  repo="${TASK_BASE%:*}"; mirror="${EVAL_BASE_MIRROR}/${repo#*/}"
  if ! err="$(docker buildx imagetools inspect "${mirror}@${DIGEST}" 2>&1 >/dev/null)"; then
    grep -qiE 'not found|MANIFEST_UNKNOWN|NAME_UNKNOWN|403 Forbidden|denied' <<< "${err}" || {
      echo "ERROR: cannot read ${mirror}@${DIGEST}; not copying a base the mirror may already hold" >&2; exit 1; }
    docker buildx imagetools create --tag "${mirror}:${TASK_BASE##*:}" "${BASE}"
  fi
  BASE="${mirror}@${DIGEST}"
fi

echo "[deepswe] base=${BASE}; overlaying the eval pipeline -> ${IMAGE}"
# EVAL_INPUT_HASH (optional): the release stamps the build-input hash here
# (delivery/RULES.md rule 12) — this path has no bake invocation to --set it on.
#
# The MAIN context is the upstream task dir (instruction.md + tests/ come from
# there, at the pinned ref, with no local checkout). Our own pipeline files
# (grade.sh, entrypoint.sh) live here, so they arrive via a NAMED context —
# `COPY --from=pipeline` — since the main context has no files of ours.
# shellcheck disable=SC2086  # the hash is hex; empty expands to no arg
docker build --platform linux/amd64 -t "${IMAGE}" \
  ${EVAL_INPUT_HASH:+--label=eval.input-hash=${EVAL_INPUT_HASH}} \
  --build-arg "TASK_BASE=${BASE}" \
  --build-arg "EVAL_TASK_ID=${TASK}" \
  --build-arg "DEEPSWE_REF=${REF}" \
  --build-context "pipeline=${HERE}" \
  -f "${HERE}/Dockerfile" \
  "https://github.com/datacurve-ai/deep-swe.git#${REF}:tasks/${TASK}"
