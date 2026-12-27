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

The entrypoint passes codex `-c` overrides declaring a `eval-containers` model provider whose `base_url` is `$OPENAI_BASE_URL` and whose `env_key` is `OPENAI_API_KEY`, and enabling the `web_search` tool. With codex's own `view_image` tool, the agent can research the web and read image attachments, which benchmarks like GAIA need. codex takes a model it doesn't know to accept images. Its one per-model setting for that, `input_modalities` in a `model_catalog_json`, would replace the whole bundled catalog. So when the launch says the model takes none (`EVAL_MODEL_IMAGE_INPUT=false`), the entrypoint turns `view_image` off instead (`-c features.view_image=false`), and codex no longer reads image files into requests the model would refuse with HTTP 400; `true` or unset leaves it on. One path stays open: the model can still hand a sub-agent an image in `spawn_agent`'s `items`, and codex sends it. It then runs `codex exec --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check < "$EVAL_TASK_FILE"`: given no prompt, codex reads it from stdin, so a task over 128 KiB (which fails exec as an argument) or one that begins with `-` still reaches it. Approvals are bypassed because Docker is the sandbox. Answer is streamed to stdout.

When the launch sets `EVAL_MODEL_CONTEXT_WINDOW` ([agents rules 25–26](../../../.agents/agents/RULES.md)), the entrypoint passes it as `-c model_context_window=…`, and codex keeps its own compaction (see the [Dockerfile](Dockerfile)). codex lowers a told window to the model's own maximum, 272k for a model it doesn't know. Told a window that every model in codex's bundled catalog fits (500k on 0.173), codex runs as it ships, as a user would: the told window could only raise codex's toward a model's maximum, and the whole catalog counts because a sub-agent can run on another catalog model. Either way codex gets 90% of the told window as `model_auto_compact_token_limit`, its own compaction point for that window, so it never compacts past it. Unset, nothing changes.

## Version

Pinned to `0.173.0` at image build time. Override with the `AGENT_VERSION` build arg; there is no runtime override — see [agents rule 13](../../../.agents/agents/RULES.md).

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
