# CLI

**Status:** Active
**Date:** April 2026

## Abstract

The `eval-containers` CLI is a **reminder of the simplest standard way to run an eval** — not a layer over it. Every command is a mnemonic for a plain `docker` / `kubectl` / `oc` invocation you could type yourself; running `eval-containers <X>` MUST be reducible to, and able to print, that exact command. It is a thin Rust wrapper around the standard container, Kubernetes, and OpenShift tools — Docker (including `docker buildx bake` and `docker compose`), `kubectl` with Kustomize, and `oc` — and it exists to save keystrokes, not to add abstractions. If a task cannot be expressed as a standard-tool command, it does not belong in the CLI. This document defines the design principles for the CLI.

## Terminology

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119).

## Principles

### Underlying tools

The CLI shells out only to this fixed set of standard, user-installable tools. "Underlying tool" elsewhere in this document means one of:

| Tool | Used for |
|------|----------|
| `docker build` | per-task benchmark variants (outside the static bake graph); the local `--mode container` bundle (`-f core/standalone.Dockerfile --build-context eval-base=docker-image://…`) |
| `docker buildx bake` | the artifact build graph (top-level RULES.md principle 15); in-cluster builds use the *same* command against a `--driver kubernetes` builder |
| `docker compose` | `run --mode compose`; publishing compose artifacts |
| `docker run` | `run --mode container` |
| `docker push` | publishing images |
| `kubectl` (+ `helm template`) | `run --mode job` — Helm renders the shared chart, `kubectl apply -f -` submits it |
| `oc` | applying manifests on OpenShift (`helm template … \| oc apply -f -`); single-artifact in-cluster builds via `BuildConfig` (`oc start-build`) for `build --builder oc`; the `kubectl` superset for OpenShift login and registry routing |
| `curl` | reading the published index over the registry's HTTP API (`list`, rule 14) — an anonymous token, a manifest, one blob |

Each tool MUST be a standard release the user can install and invoke themselves — no forks, no wrappers. Adding a tool to this list is a rule change and MUST be recorded in the changelog; the CLI MUST NOT reach for any tool outside it.

### Philosophy

1. **Optional.** The CLI MUST be optional. Everything it does MUST be reproducible by running the underlying tools (§Underlying tools) by hand. The CLI is a shortcut, not a dependency.

2. **Transparent.** Every command that drives containers or clusters MUST map to one or more underlying-tool commands (§Underlying tools) — never to behavior with no hand-runnable equivalent. (`report` and `gen-bake` are local utilities that only read or write the repo's own files and outputs; they map to no container tool, but MUST stay equally transparent and reproducible by hand — `find`/`jq`, or a text editor.) The CLI SHOULD print the underlying command(s) it runs; commands that change state or reach outward (`build`, `run`, `push`, `prune`) MUST support `--dry-run`, which prints those commands without executing them. The user MUST be able to reproduce the result by running those commands themselves — running the CLI is a way to discover the command it stands for, never to hide it.

3. **No magic.** The CLI MUST NOT introduce abstractions beyond what the underlying tools provide. No custom runtimes, no hidden state, no daemons, no orchestration that lives in the CLI. Where a build or deployment spans a *dependency* graph of artifacts, that graph MUST be expressed as data the tool executes — a `docker-bake.hcl` (top-level RULES.md principle 15) run by buildx, or a Kustomize overlay run by `kubectl`/`oc` — never as ordering logic re-derived inside the CLI. If the tools can't do it, Eval Containers doesn't promise it.

### Implementation

4. **Rust.** The CLI is written in Rust. It MUST be a single static binary with no runtime dependencies beyond the tools it shells out to: Docker for the default surfaces, and `kubectl`/`oc` only for the Kubernetes and OpenShift surfaces.

5. **Shell out.** The CLI MUST invoke the underlying tools (§Underlying tools) as subprocesses. It MUST NOT reimplement their functionality. It MUST NOT use their client libraries (e.g. the Docker or Kubernetes Go clients) when a shell command suffices.

6. **Simplest implementation.** Each command SHOULD be the shortest path to calling the right underlying tool with the right arguments. Prefer string formatting over abstractions.

### Behavior

7. **Auto-build.** When running an evaluation, the CLI SHOULD build any missing images (eval, model, agent) before starting. It MUST NOT rebuild images that already exist locally.

8. **Registry-aware.** The CLI MUST use `EVAL_REGISTRY` for all image paths. The same commands MUST work against any OCI-compliant registry, including `localhost:5000` and the OpenShift internal registry (`image-registry.openshift-image-registry.svc:5000`).

9. **Local-first.** The CLI SHOULD prefer locally cached images. It MUST support `--local` for development against local compose files.

10. **Env var ↔ CLI flag parity.** Every `EVAL_*` environment variable documented in the README or used by any `oci://` compose artifact MUST have a matching `--kebab-case` CLI flag derived by stripping `EVAL_` and lowercasing: `EVAL_BENCHMARK` → `--benchmark`, `EVAL_AGENT_VERSION` → `--agent-version`, `EVAL_TASK_ID` → `--task-id`, `EVAL_TIMEOUT` → `--timeout`, `EVAL_LITELLM_VERSION` → `--litellm-version`, and so on. No exceptions: if it's an env var the user can set, it MUST have a flag form. Positional shortcuts (e.g. `eval-containers run aime` accepting `aime` as the benchmark) are allowed but MUST NOT replace the corresponding `--flag`; both forms MUST work. When both a CLI flag and an env var are set, the CLI flag MUST override the env var. The CLI's sole job in `eval-containers run` is to translate every flag into its corresponding `EVAL_*` env var and shell out to the standard command for the selected `--mode` — the exact `docker compose … up`, `docker run …`, or `helm template … \| kubectl apply -f -` the README documents.

### Commands

11. **Build.** `eval-containers build agent|bench|model|eval` — each MUST map to a single `docker buildx bake <target>` invocation, which executes the artifact's build graph declared in its `docker-bake.hcl` (top-level RULES.md principle 15). Per-task variants (`--task-id`), which sit outside the static bake graph, fall through to a single `docker build`. The combined eval image has **two** bake targets: `eval` (the lean base) and `eval-standalone` (the single-container standalone bundle, `FROM` the lean base via `core/standalone.Dockerfile`); `build eval --standalone` selects the bundle, which builds `eval` first as a wired dependency so the bundle has a real build-graph node (principle 3 — no ad-hoc `docker build` for a published artifact). The variant is a name suffix (`evals/<b>--<a>-standalone`), never a tag — the `:tag` is the release version (principle 9). The bundle's `--local` build (`run --mode container --local`) is likewise a single `docker build -f core/standalone.Dockerfile --build-context eval-base=docker-image://<lean base>`, outside the bake graph. Building in a cluster is **not** a separate code path: it is the same `docker buildx bake` pointed at an in-cluster builder (`docker buildx create --driver kubernetes`). The CLI exposes this as `build --builder <name>` — a passthrough of buildx's own `--builder` that implies `--push` (a remote builder can't load into local Docker); a missing builder fails with the one-time `docker buildx create` command to run. The reserved value `build --builder oc` selects the **OpenShift `BuildConfig` backend** instead of buildx: it builds a single artifact in-cluster with `oc start-build` (buildah under the platform's `builder` SCC) — the no-admin path where baseline PodSecurity blocks in-cluster BuildKit. It MUST read the artifact's resolved build spec — `context`, `dockerfile`, and the eval combination's base-image args — from `docker buildx bake --print <target>` (the bake file stays the only build-graph artifact, principle 3); it adds only the OpenShift-specific translation: the single-segment imagestream naming (`core/otel` → `core-otel`, `benchmarks/aime` → `aime`) and the `REGISTRY`/`REGISTRY_SUFFIX` build args that resolve the parameterized `${REGISTRY}/...${REGISTRY_SUFFIX}` FROMs to the internal registry (binary builds ignore `oc start-build --build-arg`, so they live in the BuildConfig spec). Either backend builds **one** artifact: the CLI MUST NOT re-derive or order the build graph for any platform; dependency-ordered cold-graph builds are a thin loop over `build` that lives outside the CLI (e.g. `deploy/examples/openshift/`). Every build also stamps the OCI provenance label `org.opencontainers.image.source` (the pointer GitHub uses to link a package to its repo — on an Actions push or a one-time UI "Connect repository"; a manual push doesn't auto-link) — fleet-wide via `--set "*.labels…"`, and explicit on the per-task `docker build`; never stored in the per-artifact bake files (top-level principle 15.f).

12. **Run.** `eval-containers run {benchmark} --agent {name} --task-id {id}` — maps to the standard command for the chosen `--mode`: `docker compose up` (compose, the default), `docker run` (container), or `helm template <chart> -f <benchmark values> --set … \| kubectl apply -f -` (job). `--mode container` runs the **standalone bundle** (`evals/<b>--<a>-standalone`, the lean base + the in-process gateway/otelcol/process-compose); `--mode compose`/`job` run the lean base with the gateway + otelcol as sidecars. MUST accept both the container-tag axis (`--benchmark-tag`, `--agent-tag`, `--gateway-tag`) and the internal-version axis (`--benchmark-version`, `--agent-version`, `--litellm-version`), plus the two independent upstream axes — `--model` (the `<provider>/<model>` handle) and `--gateway` (the proxy image serving it, [gateways/RULES.md](../gateways/RULES.md) rule 2c) — and `--timeout`, `--local`. Cluster- and platform-specific settings for `job` mode (e.g. the service account an OpenShift cluster requires) MUST be supplied as a composable Helm values file via `--overlay <file>` — not encoded per-platform inside the CLI (principle 3); the reference OpenShift overlay is `deploy/values-openshift.yaml`. MUST accept `--output-dir`, `--run-id`, and `--force` — the output root, run id, and forced run of [output/RULES.md](../output/RULES.md) rules 19, 22, and 29.

13. **Report.** `eval-containers report ./output/` — MUST walk the output directory, read `result.json` files, and aggregate. MUST support `--format csv|json`.

14. **List.** `eval-containers list benchmarks|agents|models|evals` — MUST answer from what the fleet has published and the labels its components declare, and MUST NOT keep a list of its own. It MAY read both from the published **index** (`evals/index:latest`, written by containers/scripts/fleet-index.py from the registry itself and from those same labels), so that a listing answers for the whole fleet without pulling an image. What a *checkout* declares is not this command's job — `ls containers/benchmarks` already answers that, and re-implementing it here would be a command that is not a mnemonic for one. A listing MUST offer a benchmark×agent pair only if that pair is published under the tag a run would pull, and MUST NOT derive pairs by multiplying a benchmark list by an agent list.

14a. **Index task IDs.** The published index (rule 14) MUST record, for every per-task image it lists, its benchmark and its task ID as the benchmark's task list spells it.

15. **Push.** `eval-containers push agent|bench|model|eval` — MUST map to `docker push`.

## References

- [Process](../RULES.md)

## Changelog

| Date | Change |
|------|--------|
| 2026-04-13 | Initial version |
| 2026-04-14 | Added principle 10: env var / CLI flag parity — every `EVAL_*` env var MUST be exposable as a `--kebab-case` flag; CLI flag overrides env var. Updated `eval-containers run` (principle 12) to list the standard version/timeout flags. Renumbered commands (11–15). |
| 2026-04-14 | Updated `eval-containers run` (principle 12) to enumerate both axes of versioning: container tags (`--benchmark-tag`, `--agent-tag`, `--model-tag`) and internal upstream versions (`--benchmark-version`, `--agent-version`, `--litellm-version`). |
| 2026-09-10 | Rule 14 (List): a listing answers from the published **index**, not only from images pulled to the local daemon, and what a checkout declares stays `ls`'s job. "MUST read Docker image labels" had one workable reading — `docker images` + `docker inspect` — under which `list` could only describe what you already had, never what the fleet publishes, which is the question a listing is asked. The index is not the list the rule forbids: the release derives it from the registry and from the components' own labels, so nothing is kept that a component does not declare. The last sentence is the lesson from the dashboard: it offered every benchmark×agent product, so an agent published for one benchmark was offered for ninety-nine, and an image whose manifest list was never stitched (`latest-amd64`, no `latest`) was offered although nothing could pull it. Added `curl` to the underlying tools for the three HTTP calls that read the index. |
| 2026-04-14 | Tightened principle 10 (parity): every `EVAL_*` env var used anywhere in the README or in a published compose artifact MUST have a matching `--kebab-case` flag with no exceptions. Positional shortcuts are allowed but MUST NOT replace the flag form. `eval-containers run`'s job is to translate every flag to its env var and shell out to the exact docker compose command in the README. |
| 2026-05-31 | Restated the CLI's purpose (Abstract): it is a *reminder of the simplest standard command* for each task — every command MUST be reducible to, and able to print, a plain `docker`/`kubectl`/`oc` invocation; anything not expressible that way does not belong in the CLI. Principle 2 reinforced: the CLI exists to discover the command, never to hide it. |
| 2026-05-31 | Generalized the tool surface from Docker-only to the set actually in use: added the **Underlying tools** subsection (docker `build`/`buildx bake`/`compose`/`run`/`push`, `kubectl`+Kustomize, `oc`) and rewrote principles 1–6, 8, 10 to reference it. Principle 2 now requires `--dry-run` to print the underlying commands; principle 3 forbids CLI-resident dependency-ordering — a build/deploy graph MUST be data the tool executes (bake file run by buildx, Kustomize overlay run by `kubectl`/`oc`), linking top-level principle 15. |
| 2026-05-31 | Principle 11 (Build): `docker build` → `docker buildx bake` (post-bake-migration); in-cluster builds are the *same* `docker buildx bake` against a `--driver kubernetes` builder — not a re-derived per-platform build graph. |
| 2026-05-31 | Principle 12 (Run): documented all three modes (compose → `docker compose up`, container → `docker run`, job → `kubectl apply -k`); platform-specific `job` settings are composable Kustomize overlays, not per-platform CLI code. |
| 2026-05-31 | Principle 11 (Build): exposed in-cluster builds as `build --builder <name>` — a passthrough of buildx's `--builder` that implies `--push`; a missing builder fails with the `docker buildx create --driver kubernetes` command to run. |
| 2026-05-31 | Principle 2 refined: scoped "maps to a tool command" to container/cluster-driving commands and carved out `report`/`gen-bake` as local file utilities; scoped the `--dry-run` requirement to state-changing/outward commands (`build`, `run`, `push`, `prune`). |
| 2026-06-01 | `run --mode job` moved from synthesizing a Kustomize overlay to `helm template benchmarks/_chart -f benchmarks/<x>/values.yaml --set … \| kubectl apply -f -`. `--overlay` now takes a Helm values file (e.g. `deploy/values-openshift.yaml`), not a Kustomize component directory. |
| 2026-06-03 | `run --mode job` drops the per-benchmark `-f values.yaml`; the benchmark is named via `--set benchmark=<x>` and its bespoke topology (if any) lives in the chart at `presets/<x>.yaml`. The chart is now self-contained (renders with no external file), so it can be packaged/published. |
| 2026-06-03 | Principle 11 (Build) + tools table: added the reserved `build --builder oc` OpenShift `BuildConfig` backend — reads the build spec (context, dockerfile, eval base-image args) from `docker buildx bake --print` (bake stays the source of truth) and translates it to `oc start-build` (buildah), the no-admin in-cluster path where baseline PodSecurity blocks BuildKit. One artifact, no graph ordering in the CLI; the ordered loop lives in `deploy/examples/openshift/`. |
| 2026-06-11 | Principle 11 (Build): every build stamps the OCI provenance label `org.opencontainers.image.source` (the pointer GitHub uses to link a package to its repo, via an Actions push or UI connect — not a manual push) — fleet-wide via `--set "*.labels…"`, explicit on per-task `docker build`; not in the per-artifact bake files (15.f). |
| 2026-06-14 | Lean base + single-container standalone bundle (#142). Principle 11 (Build): the combined eval image gains a second bake target — `eval` (lean base) + `eval-standalone` (the standalone bundle, `FROM` the lean base via `core/standalone.Dockerfile`); `build eval --standalone` selects it. The variant is a name suffix (`evals/<b>--<a>-standalone`), not a tag (the tag is the version). Principle 12 (Run): `--mode container` runs the standalone bundle; `--mode compose`/`job` run the lean base with the gateway + otelcol as sidecars. Tools table: `docker build` also builds the local `--mode container` bundle via `core/standalone.Dockerfile --build-context eval-base=docker-image://…`. |
| 2026-09-02 | Principle 12 (Run): `--gateway` added and `--model-tag` renamed `--gateway-tag`, so the model and the proxy image serving it each have one selector (`EVAL_GATEWAY` / `EVAL_GATEWAY_TAG` per principle 10). `build eval --model` renamed `--gateway` for the same reason — it names the gateway image baked into the standalone bundle, never a model. |
| 2026-09-06 | Principle 12 (Run): `--output-dir`, `--run-id`, and `--force` added, mapping to `EVAL_OUTPUT_DIR` / `EVAL_RUN_ID` / `EVAL_FORCE` — the CLI selectors for the output root, run id, and forced run defined in [output/RULES.md](../output/RULES.md) rules 19, 22, and 29 (#467). |
| 2026-12-22 | New rule **14a**: the published index records each per-task image's benchmark and task ID, so a reader takes the task from the index rather than parsing it out of a name, which since [benchmarks](../benchmarks/RULES.md) 24j is lowercased and may be cut (#950). |
