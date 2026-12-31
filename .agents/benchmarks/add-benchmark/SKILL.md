---
name: add-benchmark
description: >-
  Use when adding a new benchmark image to the fleet — a Dockerized task plus
  verifier that evaluates an agent. Starts by checking the benchmark's licenses
  and telling the user whether it can likely be redistributed in our public
  GHCR, then walks the
  directory layout, the five
  authored files, the two version knobs, required labels, and the three
  deployment surfaces. For packaging the AI system that runs *inside* a
  benchmark (install + entrypoint, LLM access), use add-agent instead.
---

# Add a benchmark

A benchmark image contains everything needed to evaluate an agent on a task:
the task data, the test logic, and the entrypoints. This skill produces a new
benchmark that satisfies `.agents/benchmarks/RULES.md`. Read that RULES.md
before starting. A copyable starting point lives at
[`assets/TEMPLATE.md`](assets/TEMPLATE.md) — the steps below tell you how to use
it and why each piece exists.

## Before you start: check the license

Do this every time, before writing any file. Adding a benchmark publishes it in
our public GHCR, so skipping this could ship data there that its license does
not let us redistribute.

1. **Collect the license details.** Look at the dataset card, the upstream
   repository and any third-party base image the `FROM` line pulls, and note:
   - the dataset license and the code license, separately, each with a link;
   - the creators' country;
   - any extra terms: a gate, non-commercial or research-only use, a DMCA
     notice or a withdrawn dataset, encrypted or canary data, third-party
     content inside the dataset, or a request not to expose it publicly.

   Don't treat a missing license as permission.
2. **Tell the user the likely outcome.** Show the details with links, then
   give one of two verdicts:
   - **Should be OK to redistribute.** Continue with the steps below. When you
     finish, add the benchmark to `containers/PUBLIC_BENCHMARKS` in the same
     pull request (step 12); until it is listed, no workflow publishes it.
   - **Can't be redistributed.** Stop and tell the user why. If they still want
     the benchmark, build it for local or private use and leave it off
     `containers/PUBLIC_BENCHMARKS`: the release workflows publish only listed
     benchmarks, so it will not reach the public registry
     (`.agents/benchmarks/RULES.md:30a`). A benchmark whose source must stay
     private too goes in a private repository of its own that calls
     `release-images.yml` (same rule), not here.
3. **Keep the details for the README.** When you write `README.md` in step 1
   below, give it a `## License` section with the details, the verdict and the
   date (`.agents/benchmarks/RULES.md:30`).

## Pick the benchmark shape

Decide which of the three task models fits, because it changes how `EVAL_TASK_ID`
flows and how the image is built:

- **Shared-env** — one image, many tasks; all tasks share the same environment
  and only the instruction differs (AIME, SimpleQA, GPQA). `EVAL_TASK_ID` is the
  *only required runtime input* and selects the task at run time.
- **Per-task, prebuilt base** — one image per task and a per-task upstream base
  image already exists; `EVAL_TASK_ID` is a *build-time* `ARG` and a single
  `Dockerfile` bakes exactly one task (see
  `benchmarks/swe-bench/Dockerfile`).
- **Per-task, built-from-source** — one image per task, but **no** per-task
  upstream image exists and each task ships its own `environment/Dockerfile`
  (heterogeneous bases + setup — the Harbor task format). Ship an executable
  **`build.sh <image> <task-id>`** that (1)
  builds the task's own `environment/Dockerfile` into a task-env image, then (2)
  overlays the eval pipeline via a `FROM ${TASK_BASE}` `Dockerfile`. Do NOT
  improvise a shared base that clones the whole upstream repo — that is the
  anti-pattern rule 24g exists to prevent. Copy `benchmarks/terminal-bench/`
  (`build.sh` + overlay `Dockerfile` + fetch-the-gold `solution.sh`) and
  substitute the repo + ref (`.agents/benchmarks/RULES.md:24g`); its
  `LICENSE` and `ATTRIBUTION.md` are terminal-bench's, so rewrite them for the
  new benchmark, or drop them and the `/licenses/` `COPY` until step 12.
- **Native harness** — the upstream benchmark drives the model through its own
  scaffold, so there is no agent to install. Declare
  `LABEL eval.benchmark.agent="native"` and ship the harness at `/harness.sh`
  (run as root with `EVAL_TASK_ID`; it drives the model through
  `$OPENAI_BASE_URL` and writes `/logs/verifier/reward.txt`); the benchmark
  pairs only with the `native` agent. Never replace the launcher. Copy
  `benchmarks/walle/` (`.agents/benchmarks/RULES.md:12a`).

Either `docker run` (single-image) or `docker compose up` (multi-service) MUST
work with no Dock install and no internet, resolving task content, expected
answer, and any attached files from `EVAL_TASK_ID` alone
(`.agents/benchmarks/RULES.md:1`, `.agents/benchmarks/RULES.md:2`).

## Steps

1. **Create the benchmark directory.** Make `benchmarks/<name>/` and copy
   [`assets/TEMPLATE.md`](assets/TEMPLATE.md) as your scaffold. Every benchmark
   ships three authored files: `Dockerfile` (builds the base image with
   tasks + verifier), the per-benchmark deploy file `compose.yaml`, and
   `README.md`. The single-container surface (the standalone bundle) renders
   from the one generic `core/standalone.Dockerfile`, and the k8s surface from the
   shared chart selected with `--set benchmark=<name>` — neither needs a
   per-benchmark file (author a `benchmarks/_chart/presets/<name>.yaml` only for
   bespoke topology). *Why:* the directory is the unit a CI test walks; a missing
   `compose.yaml` makes the benchmark incomplete
   (`.agents/benchmarks/RULES.md:24`, `.agents/benchmarks/RULES.md:29`).

2. **Write the `Dockerfile` to materialize tasks as flat files.** Fetch the
   dataset and write each task as `/tasks/<id>/problem.txt` + `answer.txt`
   (+ `id.txt`), then `chmod -R 600 /tasks` so the agent UID cannot read them.
   *Why:* tasks SHOULD be plain files, no databases or archives
   (`.agents/benchmarks/RULES.md:16`); shared-env tasks MUST be addressable by
   sequential integers with the upstream id preserved in `id.txt`
   (`.agents/benchmarks/RULES.md:15`); and the agent MUST NOT be able to read
   anything the test phase uses (`.agents/benchmarks/RULES.md:5`,
   `.agents/benchmarks/RULES.md:28`). If a task has attached files, copy them
   into `/app/` (agent-readable) in the entrypoint — never loosen `/tasks/`
   permissions (`.agents/benchmarks/RULES.md:17`). For a **built-from-source**
   benchmark you do not materialize tasks here — the task's own
   `environment/Dockerfile` provides them and the overlay `Dockerfile` adds only
   the agent-readable `instruction.md` plus a **root-only** copy of the tests
   (`chmod 700`, root-owned). Never bake the upstream repo into the image: it
   carries every task's gold solution and tests, which the agent could then read
   (`.agents/benchmarks/RULES.md:5`, `.agents/benchmarks/RULES.md:9`).

3. **Pin the dataset version (knob 1 of 2 — build-time default).** Set
   `ARG DATA_REVISION=<sha>` (or equivalent) as the default and record it in the
   `eval.benchmark.data_revision` label. *Why:* the image MUST produce identical
   task content on every build when no env vars are set
   (`.agents/benchmarks/RULES.md:3`). Get the sha with
   `curl -s https://huggingface.co/api/datasets/<dataset> | jq .sha`.

4. **Honor the runtime version override (knob 2 of 2 — `EVAL_BENCHMARK_VERSION`).**
   The entrypoint MUST read `EVAL_BENCHMARK_VERSION` and, when set, fetch and
   materialize that dataset revision into `/tasks/` in place of the default,
   writing the resolved revision to `/output/task/version.json` before the agent
   runs. When unset, the build-time default applies unchanged. *Why:* this is
   how a caller evaluates against a specific dataset revision without rebuilding
   (`.agents/benchmarks/RULES.md:4`). Note `EVAL_BENCHMARK_TAG` selects the
   image tag to pull — that is Docker's job, not the entrypoint's.

5. **Reuse the shared entrypoint and verifier; do not reimplement them.** `COPY`
   in `core/entrypoint`'s `dock-entrypoint.sh` and, for exact-match scoring,
   `core/test-exact-match`. Your thin `/entrypoint.sh` only assembles `TASK`
   and `EXPECTED_ANSWER` from `/tasks/$TASK_ID/`, then `exec`s the shared
   entrypoint. A task that can be longer than 128 KiB goes in a file named by
   `EVAL_TASK_FILE` instead of `TASK` (`.agents/benchmarks/RULES.md` 7a). *Why:* execution MUST follow the three-phase flow agent → test →
   result via the shared entrypoint, and benchmarks MUST NOT bypass it or
   reimplement shared logic (`.agents/benchmarks/RULES.md:12`,
   `.agents/benchmarks/RULES.md:22`). Do NOT bake agent-specific tools
   (browsers, SDKs) into the benchmark image — the agent's `install.sh` brings
   its own (`.agents/benchmarks/RULES.md:23`).

6. **Keep the agent unprivileged, credential-free, and offline by default.** The
   agent process runs as a non-root user (the test phase MAY be root), cannot
   read the LLM API key, and has no outbound internet unless the benchmark
   explicitly needs it (on k8s, except where `.agents/benchmarks/RULES.md:24d`
   leaves it the pod's network). *Why:* `.agents/benchmarks/RULES.md:13` (agent as
   non-root), `.agents/benchmarks/RULES.md:8` (no agent access to credentials),
   `.agents/benchmarks/RULES.md:9` (no agent internet by default). Use the
   simplest isolation that works — file permissions over extra containers
   (`.agents/benchmarks/RULES.md:6`), and standard Docker and kernel features only
   (`.agents/benchmarks/RULES.md:11`). A process the benchmark starts before the
   agent, outside its network, runs as a uid other than the agent's
   (`.agents/benchmarks/RULES.md:9c`). Only the task (as the file `EVAL_TASK_FILE`), `OPENAI_BASE_URL`, and
   `ANTHROPIC_BASE_URL` SHOULD reach the agent; benchmark
   internals MUST NOT leak (`.agents/benchmarks/RULES.md:7`). Agent execution
   MUST be bounded by `EVAL_TIMEOUT`, which the shared entrypoint enforces — the
   benchmark does not implement its own timeout (`.agents/benchmarks/RULES.md:14`).

7. **Wire the scorer to the reward contract.** The test script MUST write a
   float in `[0.0, 1.0]` to `/logs/verifier/reward.txt` (or `-1` for externally
   graded benchmarks). Use the simplest correct scorer — exact match when
   possible, code execution for programming, LLM-as-judge only when nothing
   simpler works. *Why:* `.agents/benchmarks/RULES.md:18` (reward contract),
   `.agents/benchmarks/RULES.md:19` (simplest correct scorer). If grading needs
   an outside service, still collect the agent's output, write `-1`, and do NOT
   approximate the external grader (`.agents/benchmarks/RULES.md:20`). For a
   custom scorer, replace the `test-exact-match` COPY with your own
   `/grade.sh`. Then add the **oracle** that validates this scorer — a
   `benchmarks/<name>/solution.sh`, mounted read-only at oracle run time and never
   `COPY`'d into the image — that *derives* the gold (runs the upstream reference
   solution, or fetches the dataset's canonical answer) and writes it where the
   agent would; never hardcode a literal answer or copy the test's expected-output
   file — a derived oracle stays valid as the data revision moves and proves the
   task is solvable (`.agents/benchmarks/RULES.md:20a`). For a built-from-source benchmark the
   `solution.sh` fetches the per-task upstream gold fresh and MUST read the task
   name from a baked `ENV`, not `EVAL_TASK_ID` (which the oracle overrides to `0`)
   (`.agents/benchmarks/RULES.md:24i`). Validate both halves with
   `eval-containers oracle <name> [--task-id <t>] --local`: a correct gold MUST
   score `1.0` and a no-op MUST score `< 1.0`.

8. **Set the required labels.** Every benchmark image MUST carry `eval.type`,
   `eval.benchmark.name`, `eval.benchmark.description`, `eval.benchmark.tasks`,
   `eval.benchmark.env`, and `eval.benchmark.internet`
   (`.agents/benchmarks/RULES.md:21`). If the `FROM` points at a third-party
   registry outside Dock's control, also declare
   `eval.benchmark.upstream_base="<full image ref>"` so the external dependency
   is visible to audit tools (`.agents/benchmarks/RULES.md:21b`). Do NOT add
   `eval.benchmark.released="true"` yet — that label is earned at the release
   gate (step 11).

9. **Author the three deployment surfaces with one shared env contract.** The
   surfaces MUST share the same env contract (`EVAL_MODEL`, `EVAL_TASK_ID`,
   upstream credentials) and produce byte-equivalent `task/result.json` for the
   same inputs (`.agents/benchmarks/RULES.md:24`):
   - **single** — no per-benchmark file. The single-container standalone bundle
     renders from the one generic `core/standalone.Dockerfile` (`FROM eval-base` +
     the in-process gateway/otelcol/process-compose); the lean base is the
     `eval-base` build context (bake `target:eval` / `--build-context`), and
     per-task resolution lives in that context ref — so there is no per-benchmark
     stub and no `ARG EVAL_TASK_ID` indirection. Record the lean base's canonical build
     args (`BENCHMARK_IMAGE`, `AGENT_IMAGE`, `AGENT_VERSION`) in the `README.md` so
     CI can rebuild via `core/combination.Dockerfile`
     (`.agents/benchmarks/RULES.md:24a`).
   - `compose.yaml` (**compose**) — pull in `compose/services.yaml` via
     `include:` and only declare overrides; do NOT inline a service, network, or
     volume that already exists there
     (`.agents/benchmarks/RULES.md:24b`, `.agents/benchmarks/RULES.md:25`); a
     native harness extends `compose/runner-native.yaml` instead.
   - **k8s** — the shared chart `benchmarks/_chart`, selected with
     `--set benchmark=<name>`. A standard benchmark needs nothing here. One with
     bespoke topology adds `benchmarks/_chart/presets/<name>.yaml` to compose its
     sidecars/`Deployment`s/`Service`s through the chart's hooks
     (`initContainers`, `runnerExtraEnv`, `extraManifests`, …) — do NOT
     redeclare the otelcol/gateway/runner Pod, and do NOT set `runnerArgs`
     (`.agents/benchmarks/RULES.md:24b`, `.agents/benchmarks/RULES.md:25`); a
     native harness's preset pins `agent: native`.

   For a simple shared-env benchmark, copy `benchmarks/aime/` and substitute the
   name (no preset needed). Changes to the compose base (`compose/services.yaml`)
   or the chart (`benchmarks/_chart`) MUST be reflected in the other in the same
   commit.

10. **Parameterize the task and enforce limits/isolation in every surface.**
    - Task: shared-env `compose.yaml` MUST read `TASK_ID: ${TASK_ID:-0}` (never
      hardcode a literal); the k8s task comes from `helm --set task=` (default
      0), so a preset MUST NOT hardcode a task. Per-task benchmarks bake
      `EVAL_TASK_ID` via build `ARG` and the artifacts inherit it
      (`.agents/benchmarks/RULES.md:24c`).
    - Resource limits: declare CPU and memory in BOTH `compose.yaml`
      (`deploy.resources.limits` on the runner) and the k8s runner — the chart
      default, overridden per benchmark via its preset's `resources:` —
      matching modulo k8s unit syntax
      (`.agents/benchmarks/RULES.md:10`, `.agents/benchmarks/RULES.md:24e`).
      A benchmark built in a private repository of its own has no preset: its
      `Dockerfile` declares the runner's limits, timeout and pod-deadline grace
      as `LABEL eval.benchmark.cpu`, `LABEL eval.benchmark.memory` (Kubernetes
      quantities), `LABEL eval.benchmark.timeout` and
      `LABEL eval.benchmark.deadline_grace` (seconds; the grace at least its
      `VERIFIER_TIMEOUT` plus 300, rule 14n) instead, and must when its
      compose limits differ from the chart default. A benchmark in this
      repository never declares these labels: its preset holds the values
      (`.agents/benchmarks/RULES.md:24n-24q`).
    - Network: enforce no-agent-internet per surface — `internal: true` in
      compose, `iptables --uid-owner` in the standalone bundle (single mode),
      a network namespace of the agent's own in k8s. An offline benchmark whose
      agent reaches a loopback port other than the edge's declares it in
      `EVAL_AGENT_PORTS` (rule 9a); one whose agent reaches, or is reached by,
      anything off the runner's loopback sets `EVAL_AGENT_NETWORK=runner` instead
      (rule 9b). If the benchmark *requires* internet, declare
      `eval.benchmark.internet=true` and remove the isolation in every surface;
      asymmetry is forbidden, except that on k8s an agent with
      `EVAL_AGENT_NETWORK=runner`, or on a cluster that refuses the namespace,
      keeps the pod's network (`.agents/benchmarks/RULES.md:24d`).

11. **Add the tests, then earn the release label.** Provide a build test
    (Dockerfile builds + correct `eval.*` labels,
    `.agents/benchmarks/RULES.md:26`), a compose-config test
    (`.agents/benchmarks/RULES.md:27`), and at least one end-to-end replay test
    with a recorded fixture that verifies `result.json` schema
    (`.agents/benchmarks/RULES.md:28`). The triple-mode CI gate
    (`.agents/benchmarks/RULES.md:29`) checks the per-benchmark files exist and
    parse, the chart renders for the benchmark, and all surfaces share one env
    contract. Once the benchmark is proven end-to-end against
    at least one agent with a replay fixture at
    `tests/fixtures/<benchmark>-<task>-<agent>.traces.jsonl`, add
    `LABEL eval.benchmark.released="true"` (`.agents/benchmarks/RULES.md:21a`).

12. **Publish it, if it is cleared.** Add the benchmark's directory name to
    `containers/PUBLIC_BENCHMARKS` in this pull request, once the verdict in
    "Before you start" is that it can be redistributed and the `## License`
    section of its `README.md` says so (`.agents/benchmarks/RULES.md:30-30a`).
    In the same pull request, put the license and the attribution in the image
    (`.agents/benchmarks/RULES.md:30b`), so whoever pulls it learns where the
    data came from and on what terms:
    - `LICENSE` — the upstream license texts, verbatim, from the upstream
      repository's own file at the pinned revision where there is one (it keeps
      the copyright line); one block per license, headed by what it covers, its
      SPDX id and the URL the text came from.
    - `ATTRIBUTION.md` — the shape in `assets/TEMPLATE.md`: the source URLs,
      the authors as upstream credits them, the pinned revision, the licenses,
      and every change this repository makes to the data (subset kept, fields
      dropped, answers normalized, files re-laid out).
    - One line in the Dockerfile's final stage, added only now, as the build
      fails without the two files:
      `COPY --chmod=0600 LICENSE ATTRIBUTION.md /licenses/` (`--from=pipeline`
      where the main build context is upstream's). Root-only, as the agent
      needs neither.

    `cargo test --test check license` checks that the two files exist, that
    `ATTRIBUTION.md` has all five fields, that its Version names the default
    pinned revision — the Dockerfile's `eval.benchmark.data_revision`, else
    `build.sh`'s `REF=`, else the core base's — and that the final stage has the
    `COPY`. Bump the revision and the Version together. It does not read what
    the License line says; that it matches `LICENSE` is for review.
    An unlisted benchmark builds and runs locally but the nightly channel and
    dispatch runs skip it. Name the rules you checked in the pull request
    description (`.agents/contributing/RULES.md`).

13. **Give the analysis agent its benchmark summary.** The dashboard's
    analysis report describes each benchmark from
    `report/benchmarks.json` in `Exgentic/dashboard`, and `/results` reads the
    same file for the category line under the benchmark's name. A benchmark with
    no entry shows "No curated description is available" in its reports. This
    lives in another repository, so it is a second pull request, opened once
    this one is merged. Add one entry for **each** variant you ship (the report
    matches a key by family prefix, but `/results` matches exactly): a
    `category`, a `description` (what the agent must do and how it is graded,
    taken from this benchmark's README) and an `example` (one real task as the
    agent receives it, from `EVAL_TASK_PROMPT`). The dashboard's
    `.claude/skills/new-benchmark/SKILL.md` has the exact format and the
    command that lists benchmarks still missing an entry. Link the dashboard
    pull request from this one's description.

## Rules served

- `.agents/benchmarks/RULES.md:1-29` — the
  benchmark contract this skill produces (self-contained, version knobs,
  isolation, three-phase execution, task format, scoring, labels, the three
  deployment surfaces, and testing).
- `.agents/benchmarks/RULES.md:30-30b` — the license record, the public
  allowlist that decides whether a benchmark's images are published, and the
  license and attribution a published image carries.

## References

- [`assets/TEMPLATE.md`](assets/TEMPLATE.md) — copyable scaffold with the
  Dockerfile, the per-benchmark deploy files, the blanks-to-fill table, and gotchas.
- `.agents/benchmarks/RULES.md` — the outcomes every benchmark MUST satisfy.
- `benchmarks/aime/` — canonical simple shared-env reference.
- `benchmarks/terminal-bench/` — canonical per-task built-from-source reference
  (`build.sh` + `FROM ${TASK_BASE}` overlay + fetch-the-gold `solution.sh`).
- `benchmarks/_chart/` — the shared k8s Helm chart (the canonical Pod, once).
