# pi

`pi` — a minimal, terminal-native coding agent with built-in read/bash/edit/write tools (Mario Zechner / earendil.works).

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [mariozechner/pi-mono](https://github.com/mariozechner/pi-mono) |
| Version | `0.73.1` |
| Install mechanism | npm (`@mariozechner/pi-coding-agent`) |
| Language runtime | Node.js 22 |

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
(no env expansion), so the entrypoint interpolates it at runtime. It also writes
`reply-cap.js`, a pi extension loaded with `-e` that sets every request's
output cap to `$PI_MAX_OUTPUT_TOKENS` (default 128000, as opencode's is; lower it
through the launch's agent env for a model whose window is under ~160k): pi's own default for a custom model is
16384 and pi-ai clamps any `maxTokens` in `models.json` to 32000, and a reasoning
model that spends the cap thinking ends the run with exit 0 mid-task. A second
extension, `bash-timeout.js`, gives a bash call the model starts without a
positive timeout one of 600 s: pi's bash tool has no default, so a command that
never returns (a watch-mode test runner, a deadlocked script) otherwise holds the
task until `EVAL_TIMEOUT` (#744). The bash tool's description in each request
says so, so a model starting a long command, such as a full build, can set a
longer timeout; one started without is cut at 600 s and the model is told. It
only helps a run whose `EVAL_TIMEOUT` is over 600 s. It then runs
`pi --no-session -e reply-cap.js -e bash-timeout.js -p --model eval-containers/$MODEL <<<"$TASK"`.
The task goes on stdin because pi reads an argument that begins with `-` as an
option, and one that begins with `@` as a file to attach, and has no `--`; pi
trims what it reads there, whitespace around the task included. `-p` is
non-interactive print mode (tools run unattended, no permission prompts),
`--no-session` keeps each run self-contained, and `PI_OFFLINE=1` disables the
pi.dev update/telemetry calls that would fail in an egress-locked container.

When the launch sets `EVAL_MODEL_CONTEXT_WINDOW` ([agents rules 25–26](../../../.agents/agents/RULES.md)), the entrypoint gives pi the window and caps replies at min(`$PI_MAX_OUTPUT_TOKENS` or 128000, window/4). In print mode pi compacts only when the server rejects a call as too long, and only once per task. The derivation is in the `/run.sh` comment in the [Dockerfile](Dockerfile). Unset, nothing changes.

## Version

Pinned to `0.73.1` via a single `ARG AGENT_VERSION` at image build time — it
drives the install, the `eval.agent.version` label, and `/opt/agent/VERSION`,
which the combination image reuses so it installs the same version. Immutable
per image; override at build with `build agent --agent-version <x>` per
[RULES.md](../RULES.md) rule 13.

## Files

- `Dockerfile` — builds the agent image
- `README.md` — this file
