# terminus-2

Harbor Terminus-2: the reference terminal-driving agent from Harbor Framework.

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [harbor-framework/harbor](https://github.com/harbor-framework/harbor) |
| Version | `0.27.0` |
| Install mechanism | pip (`harbor`, which ships Terminus-2) |
| Language runtime | Python 3.12 |

## What it does

Terminus-2 is Harbor's reference coding agent. It has no standalone CLI — it's an out-of-container orchestrator that drives a sandboxed environment via tmux through Harbor's `BaseEnvironment` SDK. Eval Containers's image installs `harbor==0.27.0` and ships a custom `/opt/agent/run.py` that provides a `LocalEnvironmentShim` so Terminus-2 can execute commands inside this container directly.

## How Eval Containers runs it

The entrypoint sets `OPENAI_API_KEY` / `OPENAI_BASE_URL` and execs `python3 /opt/agent/run.py`. The wrapper imports `harbor.agents.terminus_2.Terminus2`, constructs it with `api_base=$OPENAI_BASE_URL`, runs `await agent.run(instruction=<the contents of $EVAL_TASK_FILE>, environment=shim, context=AgentContext())`, then walks `_trajectory_steps` in reverse to print the last assistant message to stdout. Trial and log dirs are created under `tempfile.mkdtemp`.

When the launch sets `EVAL_MODEL_CONTEXT_WINDOW` ([agents rules 25–26](../../../.agents/agents/RULES.md)), `run.py` passes it as `model_info.max_input_tokens` (Terminus-2 assumes 1,000,000 otherwise), and Terminus-2 summarizes once fewer than 8,000 of those tokens are free. It sends no reply cap. Unset, nothing changes.

When the launch sets `EVAL_AGENT_REASONING_EFFORT`, `run.py` passes it as Terminus-2's `reasoning_effort`, which goes out as `reasoning_effort` on every chat completion. Terminus-2 accepts `none`, `minimal`, `low`, `medium`, `high`, `xhigh` and `max`. Unset, nothing is sent.

## Version

Pinned to `0.27.0` at image build time. Override with `EVAL_AGENT_VERSION=<ref>` at build or run time — see [RULES.md](../RULES.md) principle 9.

## Files

- `Dockerfile` — builds the agent image (also inlines `/opt/agent/run.py` wrapper and `/opt/agent/install.sh`)
- `README.md` — this file
