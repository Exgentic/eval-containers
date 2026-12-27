# open-interpreter

Open Interpreter — a natural-language code-execution agent that runs Python/shell locally from an LLM loop.

## At a glance

| Field | Value |
|-------|-------|
| Upstream | [OpenInterpreter/open-interpreter](https://github.com/OpenInterpreter/open-interpreter) |
| Version | `0.4.3` |
| Install mechanism | pip (`open-interpreter`) |
| Language runtime | Python 3.12 |

## What it does

Open Interpreter gives an LLM a persistent code-execution session — Python, shell, AppleScript, JavaScript — and a natural-language front door. The agent proposes code, the container runs it, the result loops back into the conversation. Strength: fast exploratory tasks where "write and run the snippet" beats tool-routing ceremony.

## How Eval Containers runs it

The entrypoint sets the LiteLLM proxy endpoint and API key, invokes `interpreter` with `--auto_run --no_tts --plain` so it executes without prompting for confirmation, and captures stdout. The container is the sandbox; Docker isolates any mistakes. The final stdout line is the submission.

open-interpreter asks litellm whether the model takes images, which says no for a name it doesn't know, and then leaves out of the request an image the model's code displays (a plot, a PIL image). When the launch says whether the model takes images (`EVAL_MODEL_IMAGE_INPUT`), `run_oi.py` sets `interpreter.llm.supports_vision` to that: told `true`, the image reaches the model. Unset, nothing changes.

## Version

Pinned to `0.4.3` at image build time. Override with `EVAL_AGENT_VERSION=<version>` at build or run time per [RULES.md](../RULES.md) principle 9.

## Files

- `Dockerfile` — builds the agent image (extends `core/agent-base-python`)
- `README.md` — this file
