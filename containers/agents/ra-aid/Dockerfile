# syntax=docker/dockerfile:1
# RA.Aid agent image
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-python:latest
ARG AGENT_VERSION=0.19.1
LABEL eval.type="agent"
LABEL eval.agent.name="ra-aid"
LABEL eval.agent.description="RA.Aid — autonomous research-first coding agent"
LABEL eval.agent.runtime="python"
LABEL eval.agent.url="https://github.com/ai-christianson/RA.Aid"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=ra-aid
RUN set -e; ok=0; \
    for i in 1 2 3 4 5; do \
      if apt-get update && apt-get install -y --no-install-recommends ripgrep; then ok=1; break; fi; \
      echo "apt attempt $i failed; retry" >&2; sleep $((i*5)); \
    done; \
    [ "$ok" = 1 ] || { echo "apt install failed after 5 tries" >&2; exit 1; }; \
    rm -rf /var/lib/apt/lists/* && \
    uv pip install --system --no-cache 'langgraph<0.4' ra-aid==${AGENT_VERSION}
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh && echo "${AGENT_VERSION}" > /opt/agent/VERSION
#!/bin/bash
set -euo pipefail
# ra-aid shells out to ripgrep + git (via GitPython); the slim base ships neither.
apt-get update && apt-get install -y --no-install-recommends ripgrep git && rm -rf /var/lib/apt/lists/*
/opt/agent/setup-uv-venv.sh /opt/ra-aid-venv 'langgraph<0.4' ra-aid==${AGENT_VERSION}
I

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
set -euo pipefail
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
export OPENAI_API_BASE="${OPENAI_BASE_URL:-http://model:4000/v1}"
export EXPERT_OPENAI_API_KEY="${OPENAI_API_KEY}"
export EXPERT_OPENAI_API_BASE="${OPENAI_API_BASE}"
# ra-aid takes its task only as -m, and Linux refuses an argument over 128 KiB,
# so ra-aid's own entry point runs here with -m added in-process. -P keeps the
# working directory, the benchmark's repo, off its import path.
exec /opt/ra-aid-venv/bin/python -P -c 'import os, sys
sys.argv[1:1] = ["-m", open(os.environ["EVAL_TASK_FILE"], newline="").read()]
from ra_aid.__main__ import main
sys.exit(main())' --cowboy-mode --provider openai-compatible --model "${MODEL:-default}" \
  --expert-provider openai-compatible --expert-model "${MODEL:-default}"
E

ENTRYPOINT ["/run.sh"]
