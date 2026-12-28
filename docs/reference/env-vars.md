# Environment variables

*Reference · for operators · derives from `src/run.rs` and [`.agents/src/RULES.md`](../../.agents/src/RULES.md). This page is the authoritative list of `EVAL_*` variables.*

All Eval Containers variables are prefixed `EVAL_` to avoid collision with CI
systems, orchestrators, and user scripts. Every variable has a matching
`--kebab-case` CLI flag (see [CLI reference](cli.md)); the flag overrides the
env var.

## Axis selection

| Variable | Meaning | Default |
|---|---|---|
| `EVAL_BENCHMARK` | Which benchmark to run | — |
| `EVAL_AGENT` | Which agent to run (`native` for a benchmark whose own harness is the agent) | — |
| `EVAL_MODEL` | LiteLLM handle `<provider>/<model>` the gateway routes to (e.g. `openai/gpt-5.4`) — **required**, must be `<provider>/<model>` form | — |
| `EVAL_TASK_ID` | Which task within the benchmark | `0` |
| `EVAL_GATEWAY` | Which proxy image serves the model | `bifrost` |
| `EVAL_OUTPUT_DIR` | Output root; a task writes to `<root>/<benchmark>/<agent>/<model slug>/<run-id>/<task>/` | `$PWD/output` |
| `EVAL_RUN_ID` | Name of the run; rerunning an id skips complete tasks and retries failed ones (**required** with plain `docker compose`; the CLI generates one) | — |
| `EVAL_MODEL_SLUG` | The model handle as a path segment (`/` → `--`); the CLI sets it | `EVAL_MODEL` |
| `EVAL_FORCE` | Set → rerun even a complete task, emptying its directory first | — |

Model and gateway are **independent axes** ([gateways/RULES.md](../../.agents/gateways/RULES.md)):
`EVAL_MODEL` is a *runtime handle, not an image* — any LiteLLM-supported
provider/model works with no per-model build — and `EVAL_GATEWAY` names the
proxy image that routes it (default `bifrost`; also `litellm`, `portkey`).
Set `EVAL_GATEWAY` to a **pinned per-model image** (e.g. `gpt-5.4`) — a baked,
shared artifact that ignores `EVAL_MODEL`. Both are pull-not-build; see
[Use a model](../guides/add-a-model.md).

> **Renamed.** `EVAL_GATEWAY_IMAGE` became `EVAL_GATEWAY` and `EVAL_MODEL_TAG`
> became `EVAL_GATEWAY_TAG` (both always addressed the gateway image). Old names
> are **refused by name**, never aliased: set one and the CLI stops and tells you
> the new spelling. Same for the flags — `--model-tag`, `build eval --model`, the
> deploy scripts' `--eval-model`, and a `--model` naming a proxy image. One live
> spelling per axis is the point of the rename; a *renamed artifact* gets its
> compatibility from the registry instead (the same digest published under both
> paths), so nothing in the code carries two names.

## Container versions — *which image tag to pull*

| Variable | Meaning | Default |
|---|---|---|
| `EVAL_BENCHMARK_TAG` | Benchmark container version | `latest` |
| `EVAL_AGENT_TAG` | Agent container version | `latest` |
| `EVAL_GATEWAY_TAG` | Gateway container version | `latest` |

## Internal software versions — *what runs inside the container*

| Variable | Meaning | Default |
|---|---|---|
| `EVAL_BENCHMARK_VERSION` | Dataset revision inside the benchmark | built-in pin |
| `EVAL_AGENT_VERSION` | Upstream CLI version inside the agent | built-in pin |
| `EVAL_LITELLM_VERSION` | LiteLLM version inside the model | built-in pin |

## Runtime

| Variable | Meaning | Default |
|---|---|---|
| `EVAL_TIMEOUT` | Agent timeout in seconds | `300` |
| `EVAL_IDLE_TIMEOUT` | Seconds with no model call through the edge before the agent is stopped and graded, errored `idle`, with what was running in `agent/idle.log`; `0` is off, empty is the default, a value that is not whole seconds is refused, and a native harness is never stopped this way | `1800` |
| `EVAL_MODEL_MAX_BUDGET` | Hard cap on model spend (USD) for this run | `1` |
| `EVAL_API_KEY_HEADER` | Header carrying the upstream credential on direct-provider or Bifrost Job runs; Bifrost requires `EVAL_MODEL_API=openai`; see [edge configuration](../../containers/core/edge/README.md#configuration) | wire-native authentication header |
| `EVAL_AGENT_REASONING_EFFORT` | Reasoning effort the agent applies (`low`/`medium`/`high`; some also accept `xhigh`/`max`) | agent default |
| `EVAL_MODEL_CONTEXT_WINDOW` | The model's context window in tokens; a supporting agent fits its requests within it, others warn and keep their own | agent's own |
| `EVAL_MODEL_IMAGE_INPUT` | Whether the model takes image input, `true` or `false`; told either, cline (`supportsImages`), crush (`supports_attachments`), factory (`noImageSupport`), openclaw (`input`), qwen-code (`modalities`) and open-interpreter (`llm.supports_vision`) declare it in their own setting; told `false`, pi and opencode declare the model text-only in theirs, openhands sets `disable_vision`, codex turns off its `view_image` tool and mini-swe-agent inlines no image; claude-code, claude-code-rtk, gemini-cli and goose have no such setting and send images to any model; other agents send what they always have; anything else is refused | not known: every agent as shipped |
| `EVAL_REGISTRY` | Registry to pull from | `ghcr.io/exgentic` |

Supported agents: **codex, claude-code, claude-code-rtk, aider, cline,
copilot-cli, openclaw**. Setting it for any other agent **fails loud** (the run
exits non-zero) rather than silently ignoring it.

The two version axes are orthogonal: the **tag** controls which container to
pull (Docker-native), the **version** is a runtime override the entrypoint
installs at container start. Every image ships a reproducible default, so casual
users never set these — see [Overview → Two version axes](../concepts/overview.md).

## Grading limit — *image-baked, a launch can override*

| Variable | Meaning | Default |
|---|---|---|
| `VERIFIER_TIMEOUT` | Seconds `/grade.sh` may run. Past it, grading is ended and the attempt is errored `verifier timeout`, with what was running in `task/verifier-timeout.log`. Set in the benchmark's image; a value set at launch wins. `0` is unbounded, and a value that is set but not whole seconds is refused before the agent starts | unset (unbounded) |

It is baked into a benchmark's image via `ENV`, as a property of its grading
(deepswe sets 2400: upstream's `[verifier].timeout_sec`, 1800, plus its
`grade.sh`'s own steps). A launch can override it, for a test; the chart, compose
and the CLI have no setting of their own for it (the chart's `runnerExtraEnv` can
set it, but the pod deadline does not follow it, #900). It has no `EVAL_` prefix because it is not
part of a run's configuration, so setting it does not stop earlier run
directories from resuming, and a run resumed under a different value is not
detected.

## Internet policy — *image-baked, not operator-settable*

| Variable | Meaning | Default |
|---|---|---|
| `EVAL_INTERNET` | Set to `"false"` when this benchmark's task does not need internet access | unset (web tools stay enabled) |
| `EVAL_AGENT_PORTS` | Offline, the runner-loopback ports the agent's own network reaches besides the edge's, space-separated (handbook's MCP proxy, `8000`) | unset |
| `EVAL_AGENT_NETWORK` | `runner` keeps the agent on the runner's network when the benchmark's sidecars or services reach it by name or are reached by it (osworld-verified-offline, webarena) | unset (its own, where the orchestrator asks) |

In a Kubernetes pod (`KUBERNETES_SERVICE_HOST` set) the agent gets a network of
its own unless `EVAL_AGENT_NETNS=false`, which the chart adds when `agentNetns`
is off; elsewhere only `EVAL_AGENT_NETNS=true` asks for it. Compose leaves it
unset, as its agent network is `internal: true` already. Offline, the agent runs in a
network namespace of its own whose loopback reaches only the edge, the replay
shim when the benchmark has one, and `EVAL_AGENT_PORTS`. Where the pod cannot give
it the namespace (a seccomp profile that denies `unshare`, a base URL off the
runner's loopback), the agent keeps the runner's network, and with it the
internet, with a warning; `agent/result.json` records which it had
(`"network": "own"` or `"runner"`). Any other failure to start it there (a bad
`EVAL_AGENT_PORTS`, a full namespace quota) errors the attempt instead.

`EVAL_INTERNET` is **not a runtime knob** — it is baked into a benchmark's image
via `ENV`, mirroring that benchmark's `eval.benchmark.internet` label, because
internet policy is a fixed property of the benchmark, not a per-run axis (same
reasoning as `EVAL_BENCHMARK`). Setting it on the CLI has no effect; a benchmark
that ships the `ENV` carries the policy on every surface automatically.

**The agent has no internet access by default**:
[benchmarks/RULES.md rule 9](../../.agents/benchmarks/RULES.md) blocks raw outbound
access on every benchmark that does not require internet (`internal: true` compose
network / `iptables` on the standalone bundle / on k8s the agent's own network
namespace, except where rule 24d records it cannot) — this already covers a
raw-socket tool like `WebFetch`, whatever the agent does with `EVAL_INTERNET`.
What `EVAL_INTERNET=false` adds on top, for a **supporting agent**, is two
things that make the *agent's own behavior* match that reality instead of
fighting it:

- the runner tells the agent directly, in the task text, that no internet is
  needed and not to try — so it doesn't burn turns diagnosing or "fixing"
  perceived connectivity instead of solving the task;
- the agent's own built-in web tools (`WebSearch`/`WebFetch` and equivalents)
  are removed from its tool list rather than left in to fail — a missing tool
  reads as "not available" where a failing one reads as "broken," which
  invites exactly the diagnose-and-fix behavior above. For `WebFetch`, network
  isolation already blocks the call; removing the tool just avoids the
  confusing failure. For `WebSearch` it's more than cosmetic: that tool's
  search runs server-side through the LLM provider, not as a socket the agent
  opens, so network isolation cannot reach it at all — removing the tool
  client-side is currently the only lever on that one channel, and only a
  temporary mitigation. Blocking the provider's web-search at the gateway
  (the real fix) is tracked as future work.

Supported agents: **claude-code, claude-code-rtk**. Selecting a benchmark that
declares `EVAL_INTERNET=false` with any other agent **warns** (the run still
completes) rather than silently saying nothing — the pairing is still valid,
since network isolation (rule 9) does not depend on agent support; the agent
just doesn't get the explicit no-internet note or the pruned tool list. Warn,
not fail, because the run's isolation is the same either way, and most of the fleet's
agents don't support this yet — most `EVAL_INTERNET=false` benchmarks are
routinely run with unsupported agents today.
