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
# fetch leaves a launcher with nothing to launch, so prove it runs here. /run.sh
# reads each model's window from the bundled catalog, so prove that is there too.
RUN npm install -g @openai/codex@${AGENT_VERSION} && npm cache clean --force && codex --version \
 && codex debug models --bundled | node -e 'const m = JSON.parse(require("fs").readFileSync(0, "utf8")).models; process.exit(m.length && m.every(c => c.context_window > 0) ? 0 : 1)' \
 && echo "${AGENT_VERSION}" > /opt/agent/VERSION
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh
#!/bin/bash
set -euo pipefail
/opt/agent/link-node.sh codex
I

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
# web_search must be the top-level key (codex ignores [tools].web_search);
# view_image is on by default. codex takes a model it doesn't know to accept
# images; its one per-model setting for that, `input_modalities` in a
# model_catalog_json, would replace the whole bundled catalog. So told the model
# takes none (EVAL_MODEL_IMAGE_INPUT=false), view_image, the tool that reads an
# image file into the request, is turned off rather than send the model images it
# refuses (HTTP 400). One path stays open: the model can still hand a sub-agent
# an image in spawn_agent's `items`, and codex sends it.
# EVAL_MODEL_CONTEXT_WINDOW (agents rules 25-26) is codex's model_context_window
# (unless told, the model's own; 272k for a model codex doesn't know). codex lowers
# a told window to the model's own maximum, and keeps its own compaction: at 90%
# of it, counting the tool results it is about to send (bytes/4), so a large one
# compacts before the next request. codex sends no reply cap, so nothing is
# reserved; a reply uses what is left of the window.
# Told a window that every model in codex's catalog fits, codex runs as it
# ships, as a user would run it: no model it knows has a larger window of its
# own, so the told one could only raise codex's toward a model's maximum
# (gpt-6-sol: 272k to 872k), and for a model it doesn't know it changes nothing
# (272k either way). It is the whole catalog, not the run's model, because a
# sub-agent can run on another catalog model with the run's settings. A smaller
# window is told (#877). Either way codex is given codex's own compaction point
# for the told window, 90% of it: codex compacts at the lower of that and 90%
# of the window it runs at, so a codex config the launch supplies can't move it
# past the window.
W=${EVAL_MODEL_CONTEXT_WINDOW:-}
if [ ${#W} -gt 9 ]; then echo "codex: EVAL_MODEL_CONTEXT_WINDOW=$W is over 999999999" >&2; exit 2; fi
if [ -n "$W" ] && codex debug models --bundled 2>/dev/null | /opt/agent/node/bin/node -e '
  const w = +process.argv[1], all = JSON.parse(require("fs").readFileSync(0, "utf8")).models;
  process.exit(all.length && all.every(c => w >= c.context_window) ? 0 : 1);
' -- "$W"; then
  unset EVAL_MODEL_CONTEXT_WINDOW
fi
[ "${EVAL_MODEL_IMAGE_INPUT:-}" = false ] || unset EVAL_MODEL_IMAGE_INPUT
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
# The task is codex's stdin (it reads stdin when given no prompt): as an
# argument, one over 128 KiB fails exec, and one beginning with "-" is parsed
# as options.
exec codex exec \
  --model "${MODEL:-default}" \
  -c model_provider=eval-containers \
  -c 'model_providers.eval-containers.name="Eval Containers LiteLLM Proxy"' \
  -c "model_providers.eval-containers.base_url=\"${OPENAI_BASE_URL:-http://model:4000/v1}\"" \
  -c 'model_providers.eval-containers.env_key="OPENAI_API_KEY"' \
  -c 'web_search="live"' \
  ${EVAL_AGENT_REASONING_EFFORT:+-c model_reasoning_effort=$EVAL_AGENT_REASONING_EFFORT} \
  ${W:+-c model_auto_compact_token_limit=$(( W / 10 * 9 ))} \
  ${EVAL_MODEL_CONTEXT_WINDOW:+-c model_context_window=$EVAL_MODEL_CONTEXT_WINDOW} \
  ${EVAL_MODEL_IMAGE_INPUT:+-c features.view_image=false} \
  --dangerously-bypass-approvals-and-sandbox --skip-git-repo-check < "$EVAL_TASK_FILE"
E

ENTRYPOINT ["/run.sh"]
