# syntax=docker/dockerfile:1
# Terminal-Bench 4.1 (Harbor) — per-task eval overlay (the AGENT image).
#
# Source: github.com/harbor-framework/terminal-bench @ v4.1.0. build.sh builds the
# task env (TASK_BASE) and THIS file overlays the eval pipeline on it. Upstream 4.x
# grades in a SEPARATE container built from tests/Dockerfile that sees only the
# task's declared artifacts. We do the same: that container ships as its own image
# (Dockerfile.verifier) and runs beside the runner, sharing /verifier-io. This image
# holds no tests and no verifier rootfs — only the instruction, the artifact list and
# the grader that hands artifacts across (rule 5/9/24g; gold is never baked, see
# solution.sh).
ARG TASK_BASE
FROM ${TASK_BASE}
# Some task envs end with `USER nobody`/`USER agent`; the overlay needs root (chown, /grade.sh).
# The pipeline's own entrypoint runs as root and drops to the agent uid itself (rule 13).
USER root
LABEL eval.type="benchmark"
LABEL eval.benchmark.name="terminal-bench-4.1"
LABEL eval.benchmark.description="Harbor Terminal-Bench 4.1: hard terminal tasks, each graded by its own separate verifier container."
LABEL eval.benchmark.tasks="41"
LABEL eval.benchmark.env="per-task"
# Agent internet policy from task.toml [environment].allow_internet (default true).
# No published v4.1.0 task sets it false: batched-eval-parity and lake-temp-glm set
# allow_internet = false only under [verifier.environment], which is the VERIFIER's
# network, not the agent's. build.sh passes the agent value as EVAL_INTERNET.
ARG EVAL_INTERNET=true
LABEL eval.benchmark.internet="${EVAL_INTERNET}"
ENV EVAL_INTERNET=${EVAL_INTERNET}
LABEL eval.benchmark.url="https://github.com/harbor-framework/terminal-bench"
LABEL eval.benchmark.released="true"
# EVAL_TASK_ID is the per-task marker (rule 24a/24f); TBENCH_TASK pins the real task
# name for solution.sh, since the oracle/runner override EVAL_TASK_ID at run time.
ARG EVAL_TASK_ID
ARG TBENCH_REF
LABEL eval.benchmark.data_revision="${TBENCH_REF}"
ENV EVAL_BENCHMARK=tbench \
    EVAL_TASK_ID=${EVAL_TASK_ID} \
    TBENCH_TASK=${EVAL_TASK_ID} \
    TBENCH_REF=${TBENCH_REF}

# Agent workspace. Tasks are authored for agent=root, but the pipeline runs the
# agent as uid 1002 (rule 13), so give it the task env's own WORKDIR (excluding
# `/`). /.eval-workdir carries the resolved path to solution.sh.
RUN set -eu; \
    d="$(pwd)"; \
    [ "$d" != / ] && [ -d "$d" ] || d=/app; \
    [ -d "$d" ] || { echo "no agent workspace: PWD is / and /app is absent" >&2; exit 1; }; \
    case "$d" in /app/*) w=/app ;; *) w="$d" ;; esac; \
    chown -R 1002:0 "$w"; chmod -R g+w "$w"; \
    printf '%s' "$d" > /.eval-workdir

# The instruction the agent sees (TASK) — agent-readable by design.
COPY instruction.md /task/instruction.md
# Grader config (declared artifacts, collect commands, verifier timeout), root-only.
COPY meta /.meta
RUN chown -R root:root /.meta && chmod -R go-rwx /.meta

# Grader (runs as root after the agent). Reproduces Harbor's separate-verifier
# sequence: run service-less [[verifier.collect]] commands here, tar the declared
# artifacts into the volume shared with the verifier container, signal it, wait for
# its verdict, and copy /logs/verifier back. A verifier that is missing or never
# answers is a framework failure, not a score: grade.sh leaves the reason in
# /logs/verifier/error, which write-result records as the attempt's `error` so a rerun
# retries it (output rule 17); the reward stays -1, never a silent 0.
# /logs is in-memory, so output is also kept under /output/task/verifier.
RUN <<'GRADE'
cat > /grade.sh <<'EOF'
#!/bin/bash
set -u
IO=/verifier-io
mkdir -p /logs/verifier /output/task/verifier
finish() {
  cp -r /logs/verifier/. /output/task/verifier/ 2>/dev/null || true
  exit 0
}
if [ ! -d "$IO" ]; then
  echo "no verifier container (/verifier-io missing): not graded" > /logs/verifier/test.log
  echo "verifier did not run: no verifier container" > /logs/verifier/error
  echo -1 > /logs/verifier/reward.txt; finish
fi
# The task's collect commands (shadow-relay builds /tmp/agent.patch with git) run in the
# agent's own repo, so they run as the agent uid, never as root: root git would execute
# whatever the agent put in /app/.git/config (core.fsmonitor, a clean filter, a diff
# driver) with write access to /verifier-io. The script is root-only, so it is read here
# and handed over as text.
if [ -s /.meta/collect.sh ]; then
  gosu agent bash -c "$(cat /.meta/collect.sh)" > /logs/collect.log 2>&1 || true
fi
paths=()
while IFS= read -r p; do
  p="${p%/}"; [ -n "$p" ] && [ -e "$p" ] && paths+=("${p#/}")
done < /.meta/artifacts.txt
# a repeat grade must never read the previous verdict: clear it before the new request
rm -rf "$IO/done" "$IO/go" "$IO/out"; mkdir -p "$IO/out"
if [ "${#paths[@]}" -gt 0 ]; then tar -C / -cpf "$IO/in.tar" "${paths[@]}"; else : > "$IO/in.tar"; fi
T="$(cat /.meta/verifier_timeout)"
echo "$T" > "$IO/timeout"
touch "$IO/go"
end=$(( $(date +%s) + T + 120 ))
until [ -f "$IO/done" ]; do
  [ "$(date +%s)" -lt "$end" ] || {
    echo "verifier did not finish within $((T+120))s" >> /logs/verifier/test.log
    echo "verifier did not run: no answer within $((T+120))s" > /logs/verifier/error; break; }
  sleep 2
done
cp -a "$IO/out/." /logs/verifier/ 2>/dev/null || true
if [ ! -f /logs/verifier/reward.txt ]; then
  if [ ! -f "$IO/done" ]; then
    echo -1 > /logs/verifier/reward.txt
  elif [ "$(cat "$IO/out/test.rc" 2>/dev/null)" = 124 ]; then
    # the verifier hit its own time limit: not a verdict on the agent's work
    echo "verifier did not run: timed out" > /logs/verifier/error; echo -1 > /logs/verifier/reward.txt
  else
    echo 0 > /logs/verifier/reward.txt
  fi
fi
finish
EOF
chmod +x /grade.sh
GRADE

# Entrypoint: runs as root before the agent phase. Seed TASK from the instruction,
# and close the verifier volume to the agent (uid 1002) so it can neither write the
# `go` signal / artifact tar nor read the verdict.
RUN printf '%s\n' \
  '#!/bin/bash' \
  '[ -d /verifier-io ] && chmod 700 /verifier-io 2>/dev/null' \
  'if [ -z "$TASK" ] && [ -f /task/instruction.md ]; then export TASK="$(cat /task/instruction.md)"; fi' \
  'exec "$@"' > /entrypoint.sh && chmod +x /entrypoint.sh

ENTRYPOINT ["/entrypoint.sh"]
CMD ["/grade.sh"]
