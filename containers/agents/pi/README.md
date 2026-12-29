# pi

`pi` — a minimal, terminal-native coding agent with built-in read/bash/edit/write tools (Mario Zechner / earendil.works).

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [earendil-works/pi](https://github.com/earendil-works/pi) |
| Version | `1.10.0` |
| Install mechanism | npm (`@earendil-works/pi-coding-agent`) |
| Language runtime | Node.js 22 (pi needs 22.19 or later) |

## What it does

`pi` runs a compact agent loop over a small set of built-in tools (read, bash,
edit, write). It speaks several provider APIs directly and adds custom
providers through a `models.json` config. Eval Containers registers a single
custom provider that points every request at the gateway's OpenAI-compatible
endpoint, so all model traffic routes through one logged proxy.

## How Eval Containers runs it

The entrypoint writes `models.json` under `PI_CODING_AGENT_DIR`, declaring one
provider (`eval-containers`) whose `baseUrl` is `$OPENAI_BASE_URL` and whose
`api` is `openai-completions`. `models.json` takes the base URL as a literal
(no env expansion), so the entrypoint interpolates it at runtime. The model's
`maxTokens`, its reply cap, is `$PI_MAX_OUTPUT_TOKENS` (default 128000, as
opencode's is; set it through the launch's agent env): pi's own default for a
custom model is 16384, and a reasoning model that spends that thinking cuts its
reply short. The model's `input` is `["text", "image"]`: pi takes a custom model
without it as text-only and replaces every image its `read` tool returns with
"(tool image omitted: model does not support images)", which leaves it blind on
OSWorld's screenshots and SWE-bench Multimodal's images. When the launch says the
model takes no images (`EVAL_MODEL_IMAGE_INPUT=false`), `input` is `["text"]`, and
that placeholder is what the model gets instead of an image it would refuse with
HTTP 400; `true` or unset leaves `input` as above. A pi extension, `bash-timeout.js`, loaded with `-e`, gives a bash
call the model starts without a positive timeout one of 600 s: pi's bash tool has
no default, so a command that never returns (a watch-mode test runner, a
deadlocked script) otherwise holds the task until `EVAL_TIMEOUT` (#744). The bash
tool's description in each request says so, so a model starting a long command,
such as a full build, can set a longer timeout; one started without is cut at
600 s and the model is told. It only helps a run whose `EVAL_TIMEOUT` is over
600 s. A second, `last-reply.js`, makes a run whose last model reply ended on an
error or at its output limit exit 1, so it is recorded as errored. pi's print
mode does that for such a reply it keeps, but pi drops one it can recover (a call
rejected as too long, or a reply cut at a limit pi lowered to fit the window) to
compact and retry it, and with too little history to compact, or when the
summary request fails, it retries nothing and exits 0 with no answer. It then runs
`pi --no-session -e bash-timeout.js -e last-reply.js -p --model eval-containers/$MODEL < "$EVAL_TASK_FILE"`.
The task goes on stdin because an argument over 128 KiB fails exec, and pi reads
one that begins with `-` as an option, and one that begins with `@` as a file to
attach, even after `--`; pi trims what it reads there, whitespace around the
task included. `-p` is
non-interactive print mode (tools run unattended, no permission prompts),
`--no-session` keeps each run self-contained, and `PI_OFFLINE=1` disables pi's
startup calls to pi.dev (version check, model catalog), which would fail in an
egress-locked container. A model request that sends nothing for 300 s (pi's
`httpIdleTimeoutMs`), its first byte included, is retried three times; so is a
transient error (a 429 or 5xx), after 2, 4 and 8 s, with no `Retry-After`
honoured (pi's `retry` defaults; 0.73.1 also let the OpenAI SDK retry each
attempt twice). A task request that still fails ends the run with exit 1, so an
endpoint down for more than about 15 s fails it. A compaction summary that still
fails (a long prefill, such as a nearly full 1M window on a loaded server, can)
fails that compaction: the run carries on uncompacted, or, when the compaction
was to recover a dropped reply, exits 1. Print mode
can't ask about project trust, so a task repository's own `.pi/` settings,
extensions and skills are not loaded (pi's default); its `AGENTS.md` and
`CLAUDE.md` are.

When the launch sets `EVAL_MODEL_CONTEXT_WINDOW` ([agents rules 25–26](../../../.agents/agents/RULES.md)), it becomes the model's `contextWindow` and the reply cap becomes min(`$PI_MAX_OUTPUT_TOKENS` or 128000, window/4). pi then fits each request into the window itself, on its estimate of the prompt (the last reply's usage plus the characters added since): it asks for no more output than the window leaves after the prompt, and compacts once the prompt passes the window less 16384 tokens (its default `reserveTokens`), between tool calls too, keeping the last 20000 (`keepRecentTokens`). A call the server still rejects as too long, or a reply cut at a limit pi lowered, is compacted and retried, once each time until a reply succeeds. A window of 36384 or less, where pi could not compact before the threshold, is refused (exit 2). Unset, pi assumes a window of 128000: against a model with a smaller one the first request may ask for more than fits and be rejected (exit 1), and against a larger one pi compacts at about 112000 tokens. Tell it the window.

## Version

Pinned to `1.10.0` via a single `ARG AGENT_VERSION` at image build time — it
drives the install, the `eval.agent.version` label, and `/opt/agent/VERSION`,
which the combination image reuses so it installs the same version. Immutable
per image; override with the `AGENT_VERSION` build arg per
[agents rule 13](../../../.agents/agents/RULES.md).

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
