# CLI reference

*Reference · for operators & contributors · derives from `cli/src/` (`main.rs`, `run.rs`, `build.rs`) and [`.agents/src/RULES.md`](../../.agents/src/RULES.md). The source is authoritative; run `eval-containers --help` for the exact, current flags.*

The `eval-containers` CLI is optional — every command maps to a plain
`docker` / `helm` / `kubectl` / `oc` command you could type yourself. State- or
outward-changing commands support `--dry-run` to print that command without
running it.

## Global

```
eval-containers [--registry <ref>] <command> [args]
```

| Flag | Env | Default |
|---|---|---|
| `--registry <ref>` | `EVAL_REGISTRY` | `ghcr.io/exgentic` |

## Commands

| Command | Does | Wraps |
|---|---|---|
| `run` | Run an evaluation | `docker compose` / `docker run` / `helm template \| kubectl apply` |
| `build` | Build images (agents, benchmarks, models, eval combos) | `docker buildx bake` / `docker build` |
| `push` | Push images to the registry | `docker push` |
| `list` | List images with metadata | reads the repo |
| `images` | Show images with sizes | `docker images` |
| `inspect` | Inspect an image | `docker inspect` |
| `prune` | Reclaim disk | `docker builder prune` + `docker image prune` |
| `report` | Aggregate results: pass/reward/tokens/cost + traces health | reads `output/` |
| `gen-bake` | Scaffold a `docker-bake.hcl` for an artifact | writes a file |
| `oracle` | Validate a benchmark's grading: a gold solution must score 1.0 and a no-op < 1.0 through the benchmark's own grader (no agent, no model). See [Oracle](../../containers/core/oracle/README.md). | `docker run` against the grader |

## `run` flags

`eval-containers run [BENCHMARK] [flags]` — `BENCHMARK` is a positional
shortcut for `--benchmark`. Every `EVAL_*` axis has a matching flag; the flag
overrides the env var.

| Flag | Maps to | Notes |
|---|---|---|
| `--benchmark <name>` | `EVAL_BENCHMARK` | or positional |
| `--agent <name>` | `EVAL_AGENT` | a native-harness benchmark takes `native` only (resolved inside a checkout) |
| `--model <handle>` | `EVAL_MODEL` | the `<provider>/<model>` upstream the gateway routes to |
| `--api-key-header <name>` | `EVAL_API_KEY_HEADER` | Job mode's direct-provider or Bifrost credential header; without it OpenAI uses `Authorization: Bearer`, Anthropic `x-api-key`, and Gemini `x-goog-api-key`; see [edge configuration](../../containers/core/edge/README.md#configuration) |
| `--gateway <name>` | `EVAL_GATEWAY` | which proxy serves it (`bifrost` / `litellm` / `portkey`, or a pinned per-model image); default `bifrost` |
| `--agent-reasoning-effort <level>` | `EVAL_AGENT_REASONING_EFFORT` | the agent applies it; e.g. `high` |
| `--model-context-window <tokens>` | `EVAL_MODEL_CONTEXT_WINDOW` | the model's context window; a supporting agent fits its output cap and compaction to it |
| `--model-web-search <true\|false>` | `EVAL_MODEL_WEB_SEARCH` | `false`: the model's endpoint runs no web search of its own, so a supporting agent does not offer one |
| `--task-id <id>` | `EVAL_TASK_ID` | default `0` |
| `--mode <compose\|container\|job>` | — | default `compose` |
| `--benchmark-tag <tag>` | `EVAL_BENCHMARK_TAG` | image tag |
| `--agent-tag <tag>` | `EVAL_AGENT_TAG` | image tag |
| `--gateway-tag <tag>` | `EVAL_GATEWAY_TAG` | image tag (renamed from `--model-tag`, which now errors) |
| `--benchmark-version <v>` | `EVAL_BENCHMARK_VERSION` | dataset revision inside the image |
| `--agent-version <v>` | `EVAL_AGENT_VERSION` | upstream CLI version inside the image |
| `--litellm-version <v>` | `EVAL_LITELLM_VERSION` | LiteLLM version inside the image |
| `--timeout <secs>` | `EVAL_TIMEOUT` | default `300` |
| `--idle-timeout <secs>` | `EVAL_IDLE_TIMEOUT` | default `1800`; `0` is off |
| `--max-budget <usd>` | `EVAL_MODEL_MAX_BUDGET` | hard spend cap, enforced by the gateway; default `$1` |
| `--max-tokens <n>` | `EVAL_MAX_TOKENS` | hard cap on input + output tokens, enforced by the edge (which reads it as `EDGE_MAX_TOKENS`, mapped by `runner/edge-env`); default none |
| `--output-dir <dir>` | `EVAL_OUTPUT_DIR` | output root; results at `<dir>/<benchmark>/<agent>/<model>/<run-id>/<task>/`; default `./output` (`job`: `runs`) |
| `--run-id <id>` | `EVAL_RUN_ID` | name of the run; rerunning an id skips complete tasks and retries failed ones; default: a fresh id |
| `--force` | `EVAL_FORCE` | rerun even a complete task, emptying its directory first |
| `--local` | — | use in-repo `containers/benchmarks/<name>/` instead of the registry |
| `--dry-run` | — | print/validate without deploying (`job`: `kubectl --dry-run=server`) |
| `-n, --namespace <ns>` | — | `job` mode only; `kubectl -n` |
| `--overlay <values.yaml>` | — | `job` mode only; extra `helm -f` (e.g. `deploy/values-openshift.yaml`) |

See [Environment variables](env-vars.md) for the full `EVAL_*` namespace.
`--api-key-header` applies only to Job runs, either direct-provider or with
`--gateway bifrost`. Bifrost requires `EVAL_MODEL_API=openai` in
`gatewayExtraEnv`; it adds the header upstream alongside ordinary bearer auth.

## `build` flags

`eval-containers build <agent|bench|model|eval> <name> [flags]`

`eval-containers build compose --benchmark <x>` publishes that benchmark's
compose stack to `oci://<registry>/eval-<x>` — the benchmark's `compose.yaml`
flattened (shared `services.yaml` resolved in via its `include:`, plus the
benchmark's sidecars) so `run --mode compose` consumes it with a single `-f`.
The runner image and env stay parameterized at run time by `EVAL_AGENT` /
`EVAL_TASK_ID`. Run once per benchmark (the release CI does this in a loop).

| Flag | Notes |
|---|---|
| `--benchmark <x>` | `build compose` only — which benchmark's stack to publish (required there) |
| `--builder <name>` | build with a named buildx builder (e.g. in-cluster `--driver kubernetes`); **implies `--push`** |
| `--dry-run` | print the underlying command(s) without running them (`build compose`: the `docker compose config` + `publish` pair; image builds: the `docker buildx bake` line) |

If the named builder doesn't exist, the command fails with the exact
`docker buildx create` line to run.
