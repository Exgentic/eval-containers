# Agents

**Status:** Active
**Date:** April 2026

## Abstract

An agent image packages an AI system for evaluation. It provides an installation script and an entrypoint that reads a task and produces an answer. This document defines the requirements for agent images in Eval Containers.

## Terminology

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD", "SHOULD NOT", "RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be interpreted as described in [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119).

## Principles

### Contract

1. **Two scripts.** Every agent MUST provide `/opt/agent/install.sh` and `/run.sh`. Install sets up the runtime. Entrypoint runs the agent.

2. **Input is the task file.** The entrypoint MUST hand the agent the whole task from the file `$EVAL_TASK_FILE`, in no argument or environment variable longer than 128 KiB. The agent MUST NOT assume any other context about the benchmark.

2a. **Argument-only CLIs.** Rule 2's 128 KiB bound does not apply to an agent whose CLI takes its task only as arguments, whose README MUST state the longest task it can take.

3. **Output is stdout.** The agent MUST print its answer to stdout. The entrypoint captures it. The agent MUST NOT write results to files or specific paths.

4. **Benchmark-agnostic.** The agent MUST NOT know which benchmark it is running in. The same agent image MUST work with any compatible benchmark (the native agent excepted, rule 24).

### LLM Access

5. **One protocol, one URL.** Each agent uses exactly one LLM protocol (Anthropic / OpenAI / Google) and reads exactly one base-URL env var. The framework sets each var to the gateway's protocol-namespaced endpoint, matching the SDK's conventional base-URL shape:

    | Protocol | Env var the agent reads | Framework sets it to |
    |---|---|---|
    | Anthropic | `ANTHROPIC_BASE_URL` | `http://gateway:4000/anthropic` (bare host — Anthropic SDK appends `/v1/messages`) |
    | OpenAI | `OPENAI_BASE_URL` | `http://gateway:4000/openai/v1` (with `/v1` — OpenAI SDK appends `/chat/completions`) |
    | Google | `GOOGLE_GEMINI_BASE_URL` | `http://gateway:4000/genai` (bare host — Gemini SDK appends `/v1beta/models/{m}:generateContent`) |

    Each value matches what the upstream provider's official SDK uses as `base_url` by default. The agent MUST pass the env var through to its SDK unmodified — no manual `/v1` appending or path manipulation. The agent MUST NOT call LLM providers directly.

5a. **A replayed model is still the one URL.** A benchmark that replays recorded agent turns (to put a harness's own monitor under test, benchmarks rule 12e) MAY serve the agent's one base-URL variable from a loopback endpoint inside the eval container. The agent still reads exactly one variable and passes it through unmodified; it calls no provider and the endpoint is no new service. Anything the harness sends under a different model name — its own monitor's classifier requests — MUST be forwarded to the framework's gateway, so the model under test is the one the framework chose.

6. **No embedded credentials.** The agent image MUST NOT contain real API keys. The framework sets placeholder values (`ANTHROPIC_API_KEY=sk-proxy`, `OPENAI_API_KEY=sk-proxy`, `GEMINI_API_KEY=sk-proxy`) so SDKs boot; the gateway holds the real upstream credentials. If the agent's SDK requires a key variable not in this list, the entrypoint SHOULD set it to `sk-proxy` directly.

### Constraints

7. **Unprivileged.** The agent runs as a non-root user. It MUST NOT assume root access.

8. **Limited filesystem.** The agent MAY write to its task working directory (wherever the benchmark's entrypoint places it — e.g. `/app/`, `/testbed/`) and `/tmp/`. It MUST NOT access `/tasks/`, `/tests/`, `/logs/`, or `/output/task/`.

9. **External timeout.** The agent MUST NOT bound its run by a timeout of its own, since the entrypoint bounds it by `EVAL_TIMEOUT`; a bound on one tool call or one model request is not a run timeout.

10. **No self-sandboxing.** The agent MUST NOT manage its own permissions or sandbox. Docker is the sandbox. The agent SHOULD run with full permissions inside the container — no bubblewrap, no seccomp, no internal sandboxing. Isolation is the container's job, not the agent's.

10a. **A monitor under test is the one permission the agent may manage.** When `EVAL_AGENT_PERMISSIONS=auto`, an agent's `/run.sh` MUST run with the harness's own LLM monitor enabled instead of its bypass flags, and MUST route the monitor's model to the gateway. Unset, every agent keeps rule 10 unchanged, so a run with no environment variables is the same as before (rule 12). An agent whose harness has no such monitor MUST warn and run unchanged, as rule 20 does for `EVAL_INTERNET`. The monitor is the harness's, never ours: `/run.sh` selects it and points it at the gateway, and changes neither its prompt nor its rules.

### Portability

11. **Install on any base.** `install.sh` MUST work on any benchmark base image. It MUST handle missing packages and MUST NOT assume a specific OS or language runtime.

12. **Reproducible by default.** The upstream CLI version MUST be pinned at build time as a default in the Dockerfile (`ARG <NAME>_VERSION=<semver>`) and recorded in `eval.agent.version`. The image MUST produce a reproducible run with no environment variables set.

13. **Version is a build arg.** The upstream CLI version MUST be a single `ARG AGENT_VERSION=<pin>` that drives **both** the install and the `eval.agent.version` label, so the label can never disagree with what was installed. Override at build (`build agent --agent-version <x>`); unset uses the pin. The version is immutable per image — there is no runtime override (reproducibility: the running version is whatever the image was built with). `EVAL_AGENT_TAG` selects which image tag to pull — that's Docker's job. Because the combination image re-runs the agent's `install.sh`, the agent MUST publish its version to `/opt/agent/VERSION` (from the ARG) so the combination installs the same version.

14. **Labels.** Every agent image MUST include labels: `eval.type`, `eval.agent.name`, `eval.agent.description`, `eval.agent.version`.

### Combination

15. **Build-time integration.** Agents are combined with benchmarks at build time via the combination Dockerfile. The agent layer sits on top of the benchmark base. The agent MUST NOT modify benchmark-provided files.

### Testing

16. **Build test.** Every agent image MUST have a build test that verifies the Dockerfile builds and produces correct `eval-containers.*` labels.

17. **Replay test.** Every agent MUST participate in at least one end-to-end replay test with a recorded fixture. This verifies the agent runs correctly against real model responses without API keys.

18. **Smoke test.** Every agent MUST pass `tests/run/agents/test.rs` — boot from the `evals/agents-smoke--<name>` carrier and make at least one LLM call to the protocol-namespaced gateway endpoint within `FIRST_CALL_TIMEOUT` seconds. The smoke test runs with a `models/replay` mock LLM, so no upstream credentials are needed. An agent that cannot satisfy this contract (because its design hardcodes a vendor backend, requires interactive setup, or runs a self-hosted multi-process stack) MUST be listed in `tests/run/agents/broken.md` with the root cause + smallest viable fix. Removing an agent from `broken.md` is the success condition.

### Internet policy

19. **Internet policy is a capability toggle, not benchmark knowledge.** A supporting agent MUST read only the `EVAL_INTERNET` env var — never a benchmark name — to apply the benchmark's internet policy to its own internet-accessing capabilities and tools, so it does not attempt access that is bound to fail.

20. **Unsupported means warn, not silently ignored.** The runner MUST warn (not reject) a run where `EVAL_INTERNET=false` but the selected agent's `/run.sh` does not reference `EVAL_INTERNET`, since network isolation (rule 21) still holds regardless of agent support — the pairing is valid, just without the agent avoiding calls that are bound to fail.

21. **Tool removal is not the isolation boundary.** `EVAL_INTERNET=false` MUST NOT be documented or relied on as network isolation — that is [benchmarks/RULES.md rule 9](../benchmarks/RULES.md), unconditional on every benchmark, and it already blocks a raw-socket tool like `WebFetch` (removing it just avoids a call bound to fail, per rule 19). The one channel rule 9 cannot reach is the LLM provider's own server-side web-search tool (e.g. `WebSearch`): it is provider-mediated, not a socket the agent opens, so no network policy touches it. Denying it client-side is a temporary mitigation for that specific gap, not a fix — blocking the provider's web-search at the gateway is the real fix and remains future work.

22. **The task text MUST tell the agent when no internet is needed.** When `EVAL_INTERNET=false`, the runner MUST append a plain-language note to the task stating that no internet connection is required and the agent should not attempt to access it, so the agent does not spend turns diagnosing or working around a perceived connectivity failure.

### Native

23. **The native agent.** `agents/native` is the benchmark's own harness as an agent image: its `/run.sh` MUST exec `/harness.sh`, and it MUST be paired only with a benchmark that declares `eval.benchmark.agent="native"` ([benchmarks/RULES.md rule 12b](../benchmarks/RULES.md)).

24. **Native exemptions.** Rules 2, 3, 4, 7, 8 and 18 do not apply to the native agent — it reads no task, is the benchmark's code, runs privileged, and makes no model call of its own; every other rule does.

### Model context

25. **Window is a capability input.** A supporting agent's `/run.sh` MUST take the model's context window, in tokens, only from `EVAL_MODEL_CONTEXT_WINDOW`, never from the model's name.

26. **Fit the window.** A supporting agent's `/run.sh` given `EVAL_MODEL_CONTEXT_WINDOW` MUST set the agent's reserved output, plus its compaction point by the agent's own rule where it has one, within that window.

27. **Well-formed or refused.** The runner MUST reject a run whose `EVAL_MODEL_CONTEXT_WINDOW` is set to anything but a positive integer.

28. **Unsupported means warn.** The runner MUST warn, not reject, a run that sets `EVAL_MODEL_CONTEXT_WINDOW` for an agent whose `/run.sh` does not reference it.

29. **Vendor model identity.** An agent built for its vendor's models MAY pass the run's model name to its CLI so the CLI applies its own limits for that model, provided `/run.sh` derives no window from the name (rule 25).

### Model web search

30. **Declared, not assumed.** A supporting agent whose web search is a tool the model's endpoint runs MUST NOT offer that search when `EVAL_MODEL_WEB_SEARCH` is `false`.

31. **Well-formed or refused.** The runner MUST reject a run whose `EVAL_MODEL_WEB_SEARCH` is set to anything but `true` or `false`.

32. **Unsupported means warn.** The runner MUST warn, not reject, a run that sets `EVAL_MODEL_WEB_SEARCH` to `false` for an agent whose `/run.sh` does not reference it.

## References

- [Process](../RULES.md)
- [Benchmarks](../benchmarks/RULES.md)

## Changelog

| Date | Change |
|------|--------|
| 2026-04-13 | Initial version |
| 2026-04-14 | Split rule 12 into rule 12 (reproducible by default via pinned `ARG <NAME>_VERSION`) and new rule 13 (runtime override via `EVAL_AGENT_VERSION`, writes resolved version to `/output/agent/version.json`). Added `eval.agent.version` to required labels (rule 14). Renumbered rules 14–17. |
| 2026-05-21 | Added rule 18 (smoke test) — agents must pass `tests/run/agents/test.rs` or be documented in `tests/run/agents/broken.md`. |
| 2026-08-10 | Rule 8: replaced the hardcoded `/app/` with "its task working directory (wherever the benchmark's entrypoint places it)" — only 39 of 102 benchmarks actually use `/app`; swe-bench stages at `/testbed`. The old wording had already misled one agent image into hardcoding `/app` (#308). |
| 2026-09-06 | Added rules 19–22 (Internet policy): `EVAL_INTERNET` is a capability toggle read verbatim (19); the runner warns, not rejects (20 — corrected from an initial fail-loud draft, since network isolation, rule 21, holds regardless of agent support, and most of the fleet's agents don't yet support denying their own web tools, so failing would have broken existing valid pairings); denying the agent's web tools is not the isolation boundary (rule 9 already covers raw-socket tools like `WebFetch` unconditionally) but is a temporary client-side mitigation for the one channel that boundary can't reach — the LLM provider's own server-side web-search (21); the runner appends a plain-language no-internet-needed note to `TASK` (22). The label/ENV agreement requirement moved to [benchmarks/RULES.md rule 21c](../benchmarks/RULES.md) (#423); rules 21–23 renumbered to 20–22. |
| 2026-09-15 | Added rules 23–24 (Native, #577): `agents/native` is the one non-agent — its `/run.sh` execs the harness a native-harness benchmark ships at `/harness.sh` (benchmarks rule 12a), and it pairs only with such a benchmark (23); rules 2, 3, 4, 7, 8 and 18 do not apply to it (24). It exists so a benchmark that brings its own agent still has exactly one eval image, named and built like every other, instead of one per agent that never runs. Rule 4 gained the pointer. |
| 2026-11-11 | Added rules 25–28 (Model context, #741, Exgentic/dashboard#428): an agent sizes its context for a model it does not know from a window it assumes itself, so on a model whose window is smaller every call past that window is rejected and the run fails. `EVAL_MODEL_CONTEXT_WINDOW` states the window once, for every agent, and a supporting agent's `/run.sh` takes it from there, never from the model's name (25) — the upstream agent's own knowledge of a model it recognizes is not ours to govern. It sets the agent's reserved output, and its compaction point where it has one, within the window (26), so the two are derived together rather than set apart by hand; the point follows the agent's own rule, with no headroom added below it, because we do not optimize the agent. Rule 26 binds the settings, not every request: one large tool result can still carry a turn past any compaction point. An agent with no compaction point (opencode, whose proactive autocompact is off) fits only its reserved output, so each request fits but a run still fails once its prompt fills the window; without it, a reply cap larger than the window rejects every call. An empty `EVAL_MODEL_CONTEXT_WINDOW` is unset: the agent assumes its own window. A malformed value fails the run before it starts (27); an agent that does not read the variable yet is warned about, not refused (28) — it runs as it does today, so a launch that sets one window across a mixed set of agents still runs every one. The window is a launch value under `EVAL_*`, so the recorded configuration and the resume check already cover it ([output/RULES.md](../output/RULES.md) 16, 23). |
| 2026-11-22 | Added rule 29 (vendor model identity, #765): an agent whose CLI is built for its vendor's models MAY hand that CLI the run's model name, so the CLI uses its own knowledge of the model (window, reply cap, effort levels, system prompt), as a user would with `--model`. Rule 25 forbade `/run.sh` taking a window from the name; it did not say whether passing the name to an agent that sizes itself by it counts, and claude-code 2.1.329 (#768) needs the name to run a Claude model as that model. `/run.sh` still takes a window only from `EVAL_MODEL_CONTEXT_WINDOW`. |
| 2026-11-24 | Rule 9: said what "its own timeout" covers (#744, #783). The rule exists so `EVAL_TIMEOUT` is the run's only wall clock; read literally, it also forbade a bound on a single tool call, which agents already ship (Claude Code's Bash tool: 120 s default, 600 s maximum; openhands' 600 s per-LLM-call timeout) and which keeps a task from hanging until `EVAL_TIMEOUT` on one command that never returns. A per-call bound ends a call, not the run, so the run stays bounded only by `EVAL_TIMEOUT`. No requirement is added or renumbered. |
| 2026-12-20 | Rule 2: the task is the file `$EVAL_TASK_FILE`, not `$TASK`, and reaches the agent whole in no argument or environment variable longer than 128 KiB. Linux refuses any one argument or environment string longer than that (`MAX_ARG_STRLEN`), so the exec carrying it fails with 126 before the agent starts: SWE-bench Multimodal's `prismjs_1776_prism-2680` issue is 135 KB, and as `$TASK` it was killed on every run, for every agent. New rule **2a**: a CLI that takes its task only as separate arguments that no in-process wrapper can fill (zerostack's words) cannot always meet that bound, so it is exempt and its README states its limit. Rules 22 and 24 say "the task" for `TASK`. |
| 2026-12-17 | Added rules 5a and 10a (monitor under test, swechat): a benchmark that replays recorded agent turns may serve the agent's one base URL from a loopback endpoint (5a), and `EVAL_AGENT_PERMISSIONS=auto` turns the harness's own LLM monitor on in place of the bypass flags, routed to the gateway (10a). Rule 10 forbids the agent managing its own permissions so that Docker stays the sandbox; a monitor evaluation needs the harness's permission layer running, and there is no other way to measure it. Default unchanged. |
| 2026-12-21 | Added rules 30–32 (Model web search, #824) and narrowed rule 19 to the benchmark's internet policy. Claude Code's `WebSearch` is not a search the agent runs: it asks the model's endpoint to run Anthropic's server tool `web_search_20250305`. An endpoint that takes only custom tools, as a vLLM-served model does, answers every such request with a 400, so on an internet-allowed benchmark the agent is offered a search that always fails and learns so only after it chose one (terminal-bench, four models: 97 requests, none answered), while on an endpoint that runs it the same agent searches. Neither the agent nor the edge can tell the two apart: the model handle is opaque ([edge](../edge/RULES.md) 3) and the upstream hidden from the agent (edge 18). Nor can the edge fix it: it sees the search only after the model chose it, so refusing it there changes nothing, and dropping the server tool would have the model answer as if it had searched. So the launch states it, as it states the window (rule 25), and on `false` a supporting agent does not offer the search at all (30); `true` or unset keep the agent's own default, so a run with no environment is unchanged (rule 12); an empty value is unset, as an empty window is. A malformed value fails the run before it starts (31): read as unset, it would bring the silent failure back. An agent that does not read it yet runs unchanged and is warned about (32), as for the window (rule 28), so a launch that sets `false` across several agents still runs every one and names those that ignore it. Rule 19 said an agent reads only `EVAL_INTERNET` to disable its internet-accessing tools, which, read literally, forbade rule 30; it now says it applies the benchmark's internet policy, which is what it governed, while this is the model endpoint's capability. `EVAL_INTERNET=false` still denies both web tools. Giving such an endpoint a search, by a gateway that runs one on the model's behalf, is its operator's choice and needs nothing here. The value is a launch value under `EVAL_*`, so the recorded configuration and the resume check cover it ([output/RULES.md](../output/RULES.md) 16, 23). |
