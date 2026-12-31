# syntax=docker/dockerfile:1
# DeepSWE (Datacurve v1.1) — per-task eval overlay.
#
# Source: github.com/datacurve-ai/deep-swe, dataset `datacurve/deep-swe-1-1`.
# 113 long-horizon tasks (TypeScript, Go, Python, JavaScript, Rust) drawn from
# active OSS repos. Each task ships instruction.md, environment/Dockerfile,
# tests/ (test.sh + grader.py + test.patch + config.json), and solution/.
#
# Upstream publishes a pinned per-task image (task.toml `[environment].docker_image`),
# so build.sh resolves it and passes it as TASK_BASE and THIS file overlays the
# eval pipeline on it. The base already holds the repo at base_commit with origin
# removed and future history gc'd ("git time-travel"), so the reference solution
# cannot leak from git history.
#
# We add ONLY: the instruction (TASK), a root-only copy of the verifier
# (tests/ = test.sh, grader.py, test.patch, config.json), the grader, and the
# entrypoint. The gold solution is NEVER baked — the oracle's solution.sh fetches
# it fresh (rules 5, 9, 20a).
#
# v1.1 deviation, deliberate: upstream grades in a SEPARATE pristine container
# (task.toml `[verifier].environment_mode = "separate"`), collecting the agent's
# work as /logs/artifacts/model.patch via `[[verifier.collect]]`. This repo's
# three-phase flow grades IN-PLACE after the agent (rule 12), the same deviation
# swe-bench documents. We preserve the semantics that matter: /grade.sh runs the
# collect command to produce model.patch, and grader.py `prepare` resets exactly
# the files that patch touches back to base_commit before re-applying it, so
# grading is not contaminated by uncommitted agent scratch state. Recorded in
# AUDIT.md.
ARG TASK_BASE
FROM ${TASK_BASE}
LABEL eval.type="benchmark"
LABEL eval.benchmark.name="deepswe"
# Every per-task base in task.toml is a single amd64 manifest, which is why
# build.sh pins --platform linux/amd64 (see its header). Declare it so the
# release skips arm64 up front instead of failing its first RUN there.
LABEL eval.platforms="linux/amd64"
LABEL eval.benchmark.description="DeepSWE v1.1 - long-horizon software engineering on active open-source repositories"
LABEL eval.benchmark.tasks="113"
LABEL eval.benchmark.released="true"
LABEL eval.benchmark.env="per-task"
LABEL eval.benchmark.internet="false"
ENV EVAL_INTERNET=false
# Upstream's [verifier].timeout_sec, 1800 s for test.sh, plus an allowance of
# 600 s, not measured, for what grade.sh does around it (collect, reset,
# reward). run-verifier ends grading past it, errored `verifier timeout`, rather
# than leave a hung verifier to the pod deadline (benchmarks rule 14h, #899).
# Not EVAL_*: a property of this grading, like grade.sh itself.
ENV VERIFIER_TIMEOUT=2400
LABEL eval.benchmark.url="https://github.com/datacurve-ai/deep-swe"
# No paper: DeepSWE is a dataset + leaderboard release, not a publication. The
# label is required by the benchmark PR template, so it is set explicitly to "n/a"
# rather than omitted, so a reader can tell "none exists" from "nobody checked".
LABEL eval.benchmark.paper="n/a"
LABEL eval.benchmark.upstream_base="public.ecr.aws/d3j8x8q7/swe-bench-202605 (per-task tag from task.toml)"

# EVAL_TASK_ID is consumed here (the per-task marker, rules 24a/24f).
# DEEPSWE_TASK pins the real task name for solution.sh: the oracle/runner
# override EVAL_TASK_ID at run time (their /tasks index), so the gold fetcher
# can't rely on it (rule 24i). DEEPSWE_REF is the pinned dataset commit, which
# also backs the data_revision label. build.sh passes all three as build args.
ARG EVAL_TASK_ID
ARG DEEPSWE_REF
LABEL eval.benchmark.data_revision="${DEEPSWE_REF}"

# The license and attribution of the data this image carries
# (benchmarks/RULES.md 30b), root-only: the agent needs neither (rule 5).
COPY --from=pipeline --chmod=0600 LICENSE ATTRIBUTION.md /licenses/

ENV EVAL_BENCHMARK=deepswe \
    EVAL_TASK_ID=${EVAL_TASK_ID} \
    DEEPSWE_TASK=${EVAL_TASK_ID} \
    DEEPSWE_REF=${DEEPSWE_REF}

# The instruction the agent sees (TASK) — agent-readable by design.
COPY instruction.md /task/instruction.md

# Root-only verifier — never agent-readable. tests/ holds the hidden tests
# (test.patch), the whitelist of graded node ids (config.json), and the grader.
# An agent that could read config.json would know exactly which tests are graded.
COPY tests /tests
RUN chmod -R 700 /tests && chown -R root:root /tests

# The Rust toolchain, for the agent too (#828). The Rust tasks' base installs
# rustup as root with its defaults, so the toolchain and the crates the base
# pre-fetched sit in /root/.rustup and /root/.cargo, behind /root's 0700, and the
# agent finds no cargo at all. Move both to /usr/local, root-owned and writable
# by no one else (the agent's gid is 0, so not by group either), and leave
# symlinks behind so the root grader resolves the same paths
# (PATH=/root/.cargo/bin, rustup's default homes) and runs as before.
# The agent gets the proxies on run-agent's PATH through /usr/local/bin and the
# shared toolchain as its default RUSTUP_HOME ($HOME/.rustup). Its default
# CARGO_HOME ($HOME/.cargo) is its own — core/combination.Dockerfile chowns
# /home/agent to the agent — writable for cargo's locks and caches, with the
# pre-fetched crates linked in read-only, so it builds offline while nothing it
# writes is ever read by the grader. It builds into its own target dir too: it
# reaches the crates by a different path than the base's warm /app/target was
# built from, so building there would dirty every dependency and make the
# grader rebuild them all. Only a task with a Cargo.toml at /app is touched; no
# other task's image changes, and a Rust base laid out otherwise fails the build.
# The move copies the toolchain into this layer (~1 GB unpacked, without the
# offline HTML docs neither side needs); the base's copy stays in its layers.
RUN set -e; \
    if [ -f /app/Cargo.toml ]; then \
      for d in /root/.rustup /root/.cargo; do \
        if [ ! -d "$d" ] || [ -L "$d" ]; then \
          echo "deepswe: expected rustup's default $d (a real directory) in this Rust task's base" >&2; exit 1; \
        fi; \
      done; \
      if grep -qsiE 'token|credential|password' /root/.cargo/config /root/.cargo/config.toml; then \
        echo "deepswe: the base's cargo config holds a credential; refusing to make it world-readable" >&2; exit 1; \
      fi; \
      mv /root/.rustup /usr/local/rustup; mv /root/.cargo /usr/local/cargo; \
      ln -s /usr/local/rustup /root/.rustup; ln -s /usr/local/cargo /root/.cargo; \
      rm -rf /usr/local/rustup/toolchains/*/share/doc/rust/html; \
      rm -f /usr/local/cargo/credentials /usr/local/cargo/credentials.toml; \
      chown -R root:root /usr/local/rustup /usr/local/cargo; \
      chmod -R go-w,a+rX /usr/local/rustup /usr/local/cargo; \
      for b in /usr/local/cargo/bin/*; do \
        [ -e "/usr/local/bin/${b##*/}" ] || ln -s "$b" "/usr/local/bin/${b##*/}"; \
      done; \
      mkdir -p /home/agent/.cargo; ln -s /usr/local/rustup /home/agent/.rustup; \
      for d in registry git; do \
        [ ! -d "/usr/local/cargo/$d" ] || ln -s "/usr/local/cargo/$d" "/home/agent/.cargo/$d"; \
      done; \
      printf '[build]\ntarget-dir = "/home/agent/target"\n' > /home/agent/.cargo/config.toml; \
    fi

# The rest of what the base pre-fetched only for root — Go modules and
# toolchains, the pinned pnpm, Deno's cache, bun — and the Python paths of the
# image's ENV, for the agent too, so it builds and tests offline (#959).
# agent-env.sh says how; nothing root reads changes, so the grader runs as before.
RUN --mount=type=bind,from=pipeline,source=agent-env.sh,target=/agent-env.sh \
    bash /agent-env.sh

# Grader: reproduce upstream's verifier sequence in-place.
#   1. collect — the task.toml [[verifier.collect]] command: diff the agent's work
#      against base_commit into /logs/artifacts/model.patch.
#   2. test.sh — upstream's own entrypoint: grader.py prepare (reset the touched
#      files to base, re-apply model.patch, apply test.patch), run the suites,
#      grader.py grade -> /logs/verifier/reward.json.
#   3. bridge reward.json -> reward.txt, the framework's contract (rule 18).
#      reward.json.reward is already binary 0/1; -1 stays the crash sentinel.
#
# Our own files come from the named `pipeline` build context, not the main one:
# the main context is the UPSTREAM task directory (a git URL), which of course
# holds no files of ours. build.sh binds pipeline= this benchmark's directory.
# Entrypoint: seeds TASK from the instruction if the runner didn't set it.
COPY --from=pipeline grade.sh /grade.sh
COPY --from=pipeline entrypoint.sh /entrypoint.sh
RUN chmod +x /grade.sh /entrypoint.sh

ENTRYPOINT ["/entrypoint.sh"]
CMD ["/grade.sh"]
