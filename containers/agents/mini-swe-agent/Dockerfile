# syntax=docker/dockerfile:1
# mini-swe-agent — lightweight AI coding agent
# Rebuilt once so its combos rebuild on their parents' hash tags (#838).
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-python:latest
ARG AGENT_VERSION=2.4.6
LABEL eval.type="agent"
LABEL eval.agent.name="mini-swe-agent"
LABEL eval.agent.description="Mini-SWE-agent: lightweight AI coding agent for software engineering"
LABEL eval.agent.runtime="python"
LABEL eval.agent.url="https://github.com/SWE-agent/mini-swe-agent"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=mini-swe-agent
RUN uv pip install --system --no-cache mini-swe-agent==${AGENT_VERSION}
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh && echo "${AGENT_VERSION}" > /opt/agent/VERSION
#!/bin/bash
set -euo pipefail
# litellm pinned: mini leaves it unbounded, and 1.106.0 imports `mcp` (not a
# dependency) on every tool-calling completion, so each model call fails.
/opt/agent/setup-uv-venv.sh /opt/mini-venv mini-swe-agent==${AGENT_VERSION} litellm==1.104.1
I

# Writes the task as a mini config file, never an argument or env var: Linux
# refuses any one over 128 KiB, which a long issue or a few screenshots outgrow.
# safe_dump, which safe_load reads back exactly (JSON read as YAML turns an
# emoji into two lone surrogates). Inlines every image file the task names by
# absolute path as a data URL, in the tag mini's multimodal_regex expands into
# an image_url part — the way SWE-agent runs SWE-bench Multimodal — and sets
# that regex. Keyed on the file existing, never on the benchmark
# (agents/RULES.md rule 4). Told the model takes no images
# (EVAL_MODEL_IMAGE_INPUT=false), none is inlined: the task reaches the model as
# written, paths and all, rather than with images the model refuses (HTTP 400).
RUN cat > /opt/agent/attach-images.py <<'P'
import base64, mimetypes, os, re, sys, yaml

# newline="": the task's own line endings, \r\n included, reach the model.
task = open(os.environ["EVAL_TASK_FILE"], newline="").read()
found = False

def attach(m):
    global found
    path = m.group(0)
    if not os.path.isfile(path):
        return path
    found = True
    data = base64.b64encode(open(path, "rb").read()).decode()
    mime = mimetypes.guess_type(path)[0]
    return (f"{path} <MSWEA_MULTIMODAL_CONTENT><CONTENT_TYPE>image_url</CONTENT_TYPE>"
            f"data:{mime};base64,{data}</MSWEA_MULTIMODAL_CONTENT>")

out = task
if os.environ.get("EVAL_MODEL_IMAGE_INPUT") != "false":
    out = re.sub(r"/[^\s)\]\"'<>]+\.(?:png|jpe?g|gif|webp)\b", attach, task, flags=re.I)
config = {"run": {"task": out}}
if found:
    regex = r"(?s)<MSWEA_MULTIMODAL_CONTENT><CONTENT_TYPE>(.+?)</CONTENT_TYPE>(.+?)</MSWEA_MULTIMODAL_CONTENT>"
    config["model"] = {"multimodal_regex": regex}
with open(sys.argv[1], "w") as f:
    yaml.safe_dump(config, f)
P

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
set -euo pipefail
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
export OPENAI_BASE_URL="${OPENAI_BASE_URL:-http://model:4000}"
# Model name comes from $MODEL: run-agent scrubs the env (`env -i`) and maps
# EVAL_MODEL → MODEL, so the agent never sees EVAL_MODEL itself.
# MSWEA_CONFIGURED skips mini's first-run setup wizard.
# MSWEA_COST_TRACKING=ignore_errors + --cost-limit 0: mini's litellm cost lookup
# raises for any model name absent from litellm's cost map, and its default $3
# cap would stop the run on mini's own estimate. The gateway is the cost
# authority (EVAL_MODEL_MAX_BUDGET) and run-agent enforces the timeout.
# MSWEA_GLOBAL_CONFIG_DIR keeps mini's config + trajectory under /tmp (rule 8).
# --exit-immediately: without it mini prompts for confirmation after the agent
# submits, and nobody is there to answer.
export MSWEA_CONFIGURED=1
export MSWEA_COST_TRACKING=ignore_errors
export MSWEA_GLOBAL_CONFIG_DIR=/tmp/mini-swe-agent
# The task is a config file (attach-images.py), so --task is left off. A task
# that names image files gets them as images, not paths: mini sends an image
# only inside its multimodal tag, and only with multimodal_regex set (off by
# default). Told the model takes none (EVAL_MODEL_IMAGE_INPUT=false), it gets the
# paths.
# environment.timeout=180: mini SIGKILLs a command after 30s by default, which
# kills ordinary builds and test runs part-way (go build of helm or kgateway
# takes longer), leaves their temp files behind, and pushes the model into
# backgrounding builds and polling them. 180s is mini's own setting for its
# compile-heavy programbench config. `-c` replaces the default config, hence
# mini.yaml first. EVAL_AGENT_REASONING_EFFORT, when set, goes to
# model.model_kwargs, which mini passes to litellm.completion as is (unset ->
# nothing sent, the model's default).
mkdir -p "$MSWEA_GLOBAL_CONFIG_DIR"
task="$MSWEA_GLOBAL_CONFIG_DIR/task.yaml"
/opt/mini-venv/bin/python /opt/agent/attach-images.py "$task"
exec /opt/mini-venv/bin/mini --model "openai/${MODEL:-default}" --yolo --exit-immediately \
  --cost-limit 0 -c mini.yaml -c environment.timeout=180 \
  ${EVAL_AGENT_REASONING_EFFORT:+-c model.model_kwargs.reasoning_effort=$EVAL_AGENT_REASONING_EFFORT} \
  -c "$task"
E

ENTRYPOINT ["/run.sh"]
