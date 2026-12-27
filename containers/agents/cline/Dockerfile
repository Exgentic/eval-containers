# syntax=docker/dockerfile:1
# Cline agent image (cline.bot)
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-node:latest
ARG AGENT_VERSION=2.15.0
LABEL eval.type="agent"
LABEL eval.agent.name="cline"
LABEL eval.agent.description="Cline autonomous coding agent CLI (Plan/Act modes, MCP integration)"
LABEL eval.agent.runtime="node"
LABEL eval.agent.url="https://github.com/cline/cline"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=cline
RUN npm install -g cline@${AGENT_VERSION}
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh
#!/bin/bash
set -euo pipefail
/opt/agent/link-node.sh cline
I

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
set -euo pipefail
export OPENAI_BASE_URL="${OPENAI_BASE_URL:-http://model:4000}"
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
# cline would update itself with `npm install -g`, through the PATH's npm (the
# benchmark's, where it has one); the version is pinned (agents rule 12).
export CLINE_NO_AUTO_UPDATE=1
# cline's auth state lives in $HOME/.cline/data/{globalState,secrets}.json
# and is only recognised when written via `cline auth`.
cline auth -p openai -k "$OPENAI_API_KEY" -m "${MODEL:-default}" -b "$OPENAI_BASE_URL" >/dev/null 2>&1 || true
# EVAL_MODEL_CONTEXT_WINDOW (agents rules 25-26) is the model's contextWindow. With
# none set, cline 2.15.0 uses its default model info (128000, no reply cap). For
# each mode, a model info already in the state is kept and only given the window
# if it has none; with no info, cline's default info is written with the window.
# cline keeps its own truncation: before each request, once the last one used
# more than the window less 27k (64k window), 30k (128k), 40k (200k), or else
# max(window - 40k, 80%). It sends no reply cap, so nothing is reserved.
# EVAL_MODEL_IMAGE_INPUT is the model info's supportsImages, cline's own "Supports
# Images" setting (true in its default info): told false, cline answers a read of
# an image with "Current model does not support image input" and offers no browser
# tool, rather than send images the model refuses (HTTP 400). Told only that, the
# default info is written without a window, which cline takes as 128000, and
# without the window path's temperature 0: cline sends no temperature for an
# info's 0, and 0 when there is no info (as shipped), so it still sends 0.
if [ -n "${EVAL_MODEL_CONTEXT_WINDOW:-}${EVAL_MODEL_IMAGE_INPUT:-}" ]; then
  /opt/agent/node/bin/node -e 'const [f, w, images] = process.argv.slice(1), s = require(f);
for (const k of ["actModeOpenAiModelInfo", "planModeOpenAiModelInfo"]) {
  s[k] = s[k] || {maxTokens: -1, supportsImages: true, supportsPromptCache: false, isR1FormatRequired: false,
    inputPrice: 0, outputPrice: 0, ...(w ? {temperature: 0} : {})};
  if (w && s[k].contextWindow === undefined) s[k].contextWindow = +w;
  else if (w) console.error(`cline: ${k}.contextWindow already set, kept`);
  if (images) s[k].supportsImages = images === "true";
}
require("fs").writeFileSync(f, JSON.stringify(s))' "$HOME/.cline/data/globalState.json" "${EVAL_MODEL_CONTEXT_WINDOW:-}" "${EVAL_MODEL_IMAGE_INPUT:-}"
fi
# The task is cline's stdin: as an argument, one over 128 KiB fails exec, and
# one beginning with "-" is parsed as options.
exec cline -y ${EVAL_AGENT_REASONING_EFFORT:+--reasoning-effort $EVAL_AGENT_REASONING_EFFORT} < "$EVAL_TASK_FILE"
E

ENTRYPOINT ["/run.sh"]
