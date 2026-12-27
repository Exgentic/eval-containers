# syntax=docker/dockerfile:1
# OpenClaw agent image
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-node:latest
ARG AGENT_VERSION=2026.4.11
LABEL eval.type="agent"
LABEL eval.agent.name="openclaw"
LABEL eval.agent.description="OpenClaw general-purpose AI agent"
LABEL eval.agent.runtime="node"
LABEL eval.agent.url="https://github.com/openclaw/openclaw"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=openclaw
RUN npm install -g openclaw@${AGENT_VERSION}
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh && echo "${AGENT_VERSION}" > /opt/agent/VERSION
#!/bin/bash
set -euo pipefail
/opt/agent/link-node.sh openclaw
I

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
set -euo pipefail
mkdir -p ~/.openclaw
# agents.defaults.workspace pins the agent's cwd to the benchmark's own
# WORKDIR (wherever the task files actually landed — /app for most
# benchmarks, /testbed for swe-bench, etc.); without it openclaw defaults to
# ~/.openclaw/workspace and can't see the task files.
# EVAL_MODEL_IMAGE_INPUT is the model's `input`, openclaw's own setting for it
# (["text"] unless told): told true, ["text","image"], and openclaw hands the model
# the images its read tool opens and those the task names; told false, ["text"].
# Unset, the key is left out.
INPUT=""
case "${EVAL_MODEL_IMAGE_INPUT:-}" in
  true) INPUT=',"input":["text","image"]' ;;
  false) INPUT=',"input":["text"]' ;;
esac
cat > ~/.openclaw/openclaw.json <<CONF
{"models":{"providers":{"eval-containers":{"baseUrl":"${OPENAI_BASE_URL:-http://model:4000}","apiKey":"${OPENAI_API_KEY:-sk-proxy}","api":"openai-completions","models":[{"id":"eval-model","name":"Eval Containers Proxy Model"${INPUT}}]}}},"agents":{"defaults":{"model":{"primary":"eval-containers/eval-model"},"workspace":"$(pwd)"}},"tools":{"exec":{"security":"full","ask":"off"}}}
CONF
cat > ~/.openclaw/exec-approvals.json <<CONF
{"version":1,"defaults":{"security":"full","ask":"off","askFallback":"full"},"agents":{"*":{"security":"full","ask":"off","askFallback":"full","allowlist":[{"pattern":"**"}]}}}
CONF
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
# openclaw ${AGENT_VERSION} requires a session selector (one of --to /
# --session-id / --agent). --session-id is the cheapest — picks an
# ad-hoc session derived from the literal string. No real session
# state is needed for non-interactive agent invocations.
# openclaw takes its task only as --message, and Linux refuses an argument over
# 128 KiB, so node puts the task into openclaw's own arguments in-process, where
# no exec carries it. OPENCLAW_NO_RESPAWN: openclaw would re-exec node with them.
# The agent's own node and openclaw.mjs: the PATH's node may be the benchmark's,
# older than openclaw takes, and the PATH's openclaw a wrapper, not a link.
oc="$(dirname "$(readlink -f /opt/agent/node/bin/openclaw)")/openclaw.mjs"
OPENCLAW_NO_RESPAWN=1 exec /opt/agent/node/bin/node -e 'const [oc, ...args] = process.argv.slice(1);
process.argv = [process.argv[0], oc, ...args, "--message", require("fs").readFileSync(process.env.EVAL_TASK_FILE, "utf8")];
import(oc);' "$oc" agent --local --session-id smoke ${EVAL_AGENT_REASONING_EFFORT:+--thinking $EVAL_AGENT_REASONING_EFFORT}
E

ENTRYPOINT ["/run.sh"]
