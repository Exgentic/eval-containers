#!/usr/bin/env python3
import os
from interpreter import interpreter

interpreter.llm.api_base = os.environ.get("OPENAI_BASE_URL", "http://model:4000")
interpreter.llm.api_key = os.environ.get("OPENAI_API_KEY", "sk-proxy")
# EVAL_MODEL/MODEL is a bare, opaque handle that may already carry a routing
# prefix like `aws/claude-opus-4-8` or `gcp/gemini-3.5-flash-lite` (gateways/
# RULES.md: "MUST NOT split EVAL_MODEL to infer a provider or wire protocol").
# open-interpreter's Llm class has no field for litellm's custom_llm_provider
# (unlike terminus-2/harbor's LiteLLM wrapper), so a "/" in the handle reaches
# litellm.completion() unmodified and litellm tries to resolve it as a real
# provider name — "gcp"/"aws" aren't litellm provider names (those are
# "vertex_ai"/"bedrock"), so it raises BadRequestError: LLM Provider NOT
# provided. Force the wire explicitly by wrapping llm.completions (a plain
# function reference forwarding **params to litellm.completion(**params))
# to inject custom_llm_provider="openai" regardless of what the handle
# carries — same fix as #348 (terminus-2), applied via a wrapper since
# open-interpreter has no dedicated field for it.
model = os.environ.get("MODEL", "default")
interpreter.llm.model = model
_completions = interpreter.llm.completions


def _completions_via_openai_wire(**params):
    params.setdefault("custom_llm_provider", "openai")
    yield from _completions(**params)


interpreter.llm.completions = _completions_via_openai_wire
# EVAL_MODEL_IMAGE_INPUT is llm.supports_vision, open-interpreter's own setting for
# it (guessed by litellm from the model's name unless told; False for a name it
# doesn't know): told true, an image the model's code displays reaches the model;
# told false, it is left out of the request.
image_input = os.environ.get("EVAL_MODEL_IMAGE_INPUT")
if image_input:
    interpreter.llm.supports_vision = image_input == "true"
interpreter.auto_run = True
interpreter.offline = False
interpreter.disable_telemetry = True

# newline="": the task's own line endings, \r\n included, reach the model.
task = open(os.environ["EVAL_TASK_FILE"], newline="").read()

messages = interpreter.chat(task, display=False, stream=False)
final = ""
if isinstance(messages, list):
    for m in messages:
        if (
            isinstance(m, dict)
            and m.get("role") == "assistant"
            and m.get("type") == "message"
        ):
            final = m.get("content", "") or final
if not final and isinstance(messages, list) and messages:
    last = messages[-1]
    if isinstance(last, dict):
        final = last.get("content", "") or ""
print(final)
