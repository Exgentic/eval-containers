# openclaw

OpenClaw: general-purpose open-source AI agent with pluggable providers.

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [openclaw/openclaw](https://github.com/openclaw/openclaw) |
| Version | `2026.4.11` |
| Install mechanism | npm (`openclaw`) |
| Language runtime | Node.js 22 |

## What it does

OpenClaw is a general-purpose agent CLI with a JSON configuration model and a pluggable provider system. It supports OpenAI-compatible providers via its `openai-completions` API type, which is how Eval Containers wires it to the LiteLLM proxy. Strength: flexible tool/approval policy you can fully declare in config.

## How Eval Containers runs it

The entrypoint writes `~/.openclaw/openclaw.json` declaring a `eval-containers` provider whose `baseUrl` is `$OPENAI_BASE_URL`, and `~/.openclaw/exec-approvals.json` that sets every agent's exec policy to `security: full, ask: off` so tool calls run without prompts. It then runs `openclaw agent --local --message <task>`, the task read from `$EVAL_TASK_FILE`. openclaw takes its task only as `--message`, and Linux refuses an argument over 128 KiB, so node puts the task into openclaw's own arguments in-process, where no exec carries it, and `OPENCLAW_NO_RESPAWN=1` keeps openclaw from re-executing itself with them. Output is plain text on stdout.

openclaw takes a custom model without `input` as text-only (`["text"]`), so its read tool sends the model no image, on a vision model too. When the launch says whether the model takes images (`EVAL_MODEL_IMAGE_INPUT`), the model's `input` is `["text", "image"]` for `true`, and openclaw hands the model the images its read tool opens and those the task names, or `["text"]` for `false`. Unset, the key is left out.

## Version

Pinned to `2026.4.11` at image build time (CalVer). Override with `EVAL_AGENT_VERSION=<ref>` at build or run time — see [RULES.md](../RULES.md) principle 9.

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
