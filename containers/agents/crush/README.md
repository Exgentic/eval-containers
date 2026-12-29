# crush

Charm Crush: terminal AI coding assistant from the Charm toolkit.

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [charmbracelet/crush](https://github.com/charmbracelet/crush) |
| Version | `0.57.0` |
| Install mechanism | GitHub release tarball (`crush_0.57.0_Linux_*.tar.gz`) |
| Language runtime | Go |

## What it does

Crush is a TUI / headless coding agent with an integrated tool set (bash, edit, multiedit, fetch, LSP, todos, MCP). It supports OpenAI-compatible providers out of the box, which is exactly how Eval Containers wires it to the proxy. Strength: focused, ergonomic coding loops and good LSP integration.

## How Eval Containers runs it

The entrypoint writes `$XDG_CONFIG_HOME/crush/crush.json` declaring a `eval-containers` provider of type `openai-compat` whose `base_url` is `$OPENAI_BASE_URL/v1` and whose `api_key` is `$OPENAI_API_KEY`. All tools are allowlisted, metrics/notifications/auto-update are disabled. It then runs `crush run -q -m "eval-containers/$MODEL" < "$EVAL_TASK_FILE"` and prints the answer to stdout. The task is crush's stdin, which crush ends with a blank line, so a task over 128 KiB (which fails exec as an argument) or one that begins with `-` still reaches it.

The model's `context_window` is `$EVAL_MODEL_CONTEXT_WINDOW` when the launch sets it ([agents rules 25–26](../../../.agents/agents/RULES.md)), and 128000 otherwise. A window under 40,960 fails before the first call; the derivation is in [entrypoint.sh](entrypoint.sh).

crush takes a custom model to accept no images: without `supports_attachments`, its `view` tool answers an image with "This model (…) does not support image data", so it never sees one, on a vision model too. When the launch says whether the model takes images (`EVAL_MODEL_IMAGE_INPUT`), the model's `supports_attachments` is that: told `true`, crush hands the model the images it opens. Unset, the key is left out.

## Version

Pinned to `0.57.0` at image build time. Override with `EVAL_AGENT_VERSION=<ref>` at build or run time — see [RULES.md](../RULES.md) principle 9.

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
