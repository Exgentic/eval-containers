# codex

OpenAI Codex CLI: autonomous coding agent from OpenAI.

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [openai/codex](https://github.com/openai/codex) |
| Version | `0.173.0` |
| Install mechanism | npm (`@openai/codex`) |
| Language runtime | Node.js 22 |

## What it does

Codex CLI is OpenAI's terminal coding agent. It edits and executes code against the current workspace using OpenAI models (or any OpenAI-compatible endpoint configured through its `config.toml`). Eval Containers registers a `eval-containers` model provider pointing at the LiteLLM proxy so every request leaves via `http://model:4000`.

## How Eval Containers runs it

The entrypoint passes codex `-c` overrides declaring a `eval-containers` model provider whose `base_url` is `$OPENAI_BASE_URL` and whose `env_key` is `OPENAI_API_KEY`, and enabling the `web_search` tool. With codex's own `view_image` tool, the agent can research the web and read image attachments, which benchmarks like GAIA need. It then runs `codex exec --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check "$TASK"`. Approvals are bypassed because Docker is the sandbox. Answer is streamed to stdout.

When the launch sets `EVAL_MODEL_CONTEXT_WINDOW` ([agents rules 25–26](../../../.agents/agents/RULES.md)), the entrypoint passes it as `-c model_context_window=…`, and codex keeps its own compaction (see the [Dockerfile](Dockerfile)). codex lowers a told window to the model's own maximum, 272k for a model it doesn't know. A model in codex's bundled catalog that is told a window no smaller than codex's own for it runs as codex runs it, as a user would: the told window could only raise codex's toward the model's maximum. Unset, nothing changes.

## Version

Pinned to `0.173.0` at image build time. Override with the `AGENT_VERSION` build arg; there is no runtime override — see [agents rule 13](../../../.agents/agents/RULES.md).

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
