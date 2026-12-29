# aider

Aider: AI pair programming tool that edits local git repositories.

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [Aider-AI/aider](https://github.com/Aider-AI/aider) |
| Version | `0.86.2` |
| Install mechanism | pip (into `/opt/aider-venv`) |
| Language runtime | Python |

## What it does

Aider is a terminal-based pair programmer that applies LLM-generated edits to files in a local workspace. It speaks any LiteLLM-compatible provider; Eval Containers wires it at the proxy as `openai/<model>`. Strength: focused code editing with structured diff application.

## How Eval Containers runs it

The entrypoint exports `OPENAI_API_KEY` and invokes `aider --yes-always --no-git --no-auto-commits --no-stream --openai-api-base $OPENAI_BASE_URL --model openai/$EVAL_MODEL --message-file "$EVAL_TASK_FILE"`. The task comes from the file `$EVAL_TASK_FILE` (an argument over 128 KiB fails exec; aider reads the file as text, so a `\r\n` in it reaches the model as `\n`), all LLM traffic is routed at `http://model:4000`, and Aider prints its reply to stdout. No extra mounts are required beyond the standard Eval Containers workspace.

When the launch sets `EVAL_MODEL_CONTEXT_WINDOW` ([agents rules 25–26](../../../.agents/agents/RULES.md)), the entrypoint gives aider the window as `max_input_tokens` in a `--model-metadata-file`, which sizes its history summarizing (window/16, 1,024 to 8,192 tokens) and its over-window warning. It sends no reply cap. Unset, nothing changes.

## Version

Pinned to `0.86.2` at image build time. Override with `EVAL_AGENT_VERSION=<ref>` at build or run time — see [RULES.md](../RULES.md) principle 9.

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
