# syntax=docker/dockerfile:1
# Codex CLI agent image (OpenAI)
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-node:latest
ARG AGENT_VERSION=0.173.0
LABEL eval.type="agent"
LABEL eval.agent.name="codex"
LABEL eval.agent.description="OpenAI Codex CLI"
LABEL eval.agent.runtime="node"
LABEL eval.agent.url="https://github.com/openai/codex"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=codex
# The CLI is a native binary from a per-platform optional dependency; a failed
# fetch leaves a launcher with nothing to launch, so prove it runs here.
RUN npm install -g @openai/codex@${AGENT_VERSION} && codex --version \
 && echo "${AGENT_VERSION}" > /opt/agent/VERSION
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh
#!/bin/bash
set -euo pipefail
for b in node npm npx codex; do [ -e /opt/agent/node/bin/$b ] && ln -sf /opt/agent/node/bin/$b /usr/local/bin/$b || true; done
I

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
# web_search must be the top-level key (codex ignores [tools].web_search);
# view_image is on by default.
# EVAL_MODEL_CONTEXT_WINDOW (agents rules 25-26) is codex's model_context_window
# (unless told, the model's own; 272k for a model codex doesn't know). codex lowers
# a told window to the model's own maximum (272k for a model it doesn't know),
# and keeps its own compaction: at 90% of it, counting
# the tool results it is about to send (bytes/4), so a large one compacts before
# the next request. codex sends no reply cap, so nothing is reserved; a reply
# uses what is left of the window.
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
exec codex exec \
  --model "${MODEL:-default}" \
  -c model_provider=eval-containers \
  -c 'model_providers.eval-containers.name="Eval Containers LiteLLM Proxy"' \
  -c "model_providers.eval-containers.base_url=\"${OPENAI_BASE_URL:-http://model:4000/v1}\"" \
  -c 'model_providers.eval-containers.env_key="OPENAI_API_KEY"' \
  -c 'web_search="live"' \
  ${EVAL_AGENT_REASONING_EFFORT:+-c model_reasoning_effort=$EVAL_AGENT_REASONING_EFFORT} \
  ${EVAL_MODEL_CONTEXT_WINDOW:+-c model_context_window=$EVAL_MODEL_CONTEXT_WINDOW} \
  --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check "$TASK"
E

ENTRYPOINT ["/run.sh"]
