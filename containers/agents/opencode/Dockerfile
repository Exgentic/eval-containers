# syntax=docker/dockerfile:1
# opencode agent image (SST). v2: npm @opencode/cli, a native binary.
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-node:latest
ARG AGENT_VERSION=2.4.1
# The monitor opencode runs under EVAL_AGENT_PERMISSIONS=auto (agents rule 10a): a plugin, as
# opencode has none of its own. Pinned like the CLI; MIT.
ARG AUTO_MODE_PLUGIN_VERSION=0.5.2
LABEL eval.type="agent"
LABEL eval.agent.name="opencode"
LABEL eval.agent.description="SST opencode open-source AI coding agent"
LABEL eval.agent.runtime="node"
LABEL eval.agent.url="https://github.com/sst/opencode"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=opencode
# The package's postinstall would copy one of its platform builds over
# bin/opencode.exe, picked for the build host: the AVX2 x64 build on an AVX2 host,
# which crashes on a node without AVX2. So scripts are off and the image places
# the build that runs on any CPU of its arch itself (x64 baseline, glibc like the
# node it ships with), then drops the others, ~260 MB each.
RUN npm install -g --ignore-scripts @mellena1/opencode-auto-mode@${AUTO_MODE_PLUGIN_VERSION} \
 && npm install -g --ignore-scripts @opencode/cli@${AGENT_VERSION} \
 && C=/opt/agent/node/lib/node_modules/@opencode/cli \
 && case "$(uname -m)" in x86_64) P=cli-linux-x64-baseline ;; aarch64) P=cli-linux-arm64 ;; *) exit 1 ;; esac \
 && rm -f "$C/bin/opencode.exe" && cp "$C/node_modules/@opencode/$P/bin/opencode" "$C/bin/opencode.exe" \
 && rm -rf "$C"/node_modules/@opencode/cli-* "$(npm config get cache)" \
 && opencode --version
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh && echo "${AGENT_VERSION}" > /opt/agent/VERSION
#!/bin/bash
set -euo pipefail
# opencode is a native binary. Where the base has no node on run-agent's PATH,
# node, npm and npx are linked so the model's shell keeps them; where it has one,
# none is, so a benchmark's own is neither replaced nor shadowed (agents rule 15)
# and its node never runs this npm, which needs Node 20+. An existing link,
# dangling or not, is left alone.
ln -sf /opt/agent/node/bin/opencode /usr/local/bin/opencode
if ! PATH=/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin command -v node >/dev/null 2>&1 \
  && [ ! -L /usr/local/bin/node ]; then
  for b in node npm npx; do
    [ -e "/usr/local/bin/$b" ] || [ -L "/usr/local/bin/$b" ] || ln -s "/opt/agent/node/bin/$b" "/usr/local/bin/$b"
  done
fi
# opencode's search tools use a system `rg`; with none they download ripgrep at
# first use, which a run with no internet cannot do. Best-effort: install.sh must
# work on any base (rule 11), offline or without apt-get.
if ! command -v rg >/dev/null 2>&1 && command -v apt-get >/dev/null 2>&1; then
  { apt-get update && apt-get install -y --no-install-recommends ripgrep; } \
    || echo "install.sh: no ripgrep to install; opencode will have to download it at run time" >&2
  rm -rf /var/lib/apt/lists/*
fi
I

# opencode's shell tool moves a command still running at its timeout (120 s
# unless the model sets one) to the background with no timeout, and `opencode
# run` waits for every background job before it exits, so a command that never
# returns would hold the task until EVAL_TIMEOUT (#744, #785). opencode has no
# setting for this, so its `shell` (config, /run.sh) is this wrapper: every
# command runs under timeout(1), which ends its process group at 600 s, Claude
# Code's maximum. The model sees the command end with exit code 124 (137 if it
# ignored SIGTERM for 10 s), not a "timed out" notice. 1.x killed a command at
# 120 s unless the model set a timeout; now one that needs 120-600 s finishes. A
# longer timeout the model asks for is cut at 600 s, where 1.x honoured any, and
# so is a command it starts with `background: true`; a `server &` inside a
# command that returns 0 outlives it. `exec` keeps timeout(1)
# the leader of the process group opencode gave the command, so opencode's own
# stop still ends the whole group. Every eval image has timeout(1): run-agent
# runs under it.
RUN mkdir -p /opt/agent/bin && cat > /opt/agent/bin/bash <<'W' && chmod +x /opt/agent/bin/bash
#!/bin/bash
exec timeout -k 10 600 /bin/bash "$@"
W

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
set -euo pipefail
mkdir -p "$HOME/.config/opencode"

# Native MCP wiring (parity with the openhands runner, and the eval-containers
# benchmark-agnostic contract — rule 2/4): a benchmark that exposes tools over
# MCP advertises the endpoint as prose inside $TASK, in a `=== MCP SERVER ===`
# block. Parse the url out of that block and wire it as a native opencode
# `remote` MCP server so the agent calls the 82 tools directly instead of
# bootstrapping an MCP client over bash. No block (a non-MCP benchmark, or the
# agents-smoke carrier) -> empty fragment -> behavior is unchanged.
# Match the first whitespace-delimited token after `url:` inside the block —
# equivalent to run_openhands.py's `re.search(r"url:\s*(\S+)")`, so both agents
# extract the identical endpoint from the same prose.
MCP_URL="$(printf '%s\n' "$TASK" | awk '/=== MCP SERVER ===/{f=1} f && /url:/ {sub(/^.*url:[[:space:]]*/,""); print $1; exit}')"
MCP_JSON=""
if [ -n "$MCP_URL" ]; then
  # Escape backslashes then double quotes so the url can never break out of its
  # JSON string (the endpoint is fixed benchmark prose today, but a stray quote
  # would otherwise emit invalid JSON and silently drop MCP).
  MCP_URL_ESC="${MCP_URL//\\/\\\\}"
  MCP_URL_ESC="${MCP_URL_ESC//\"/\\\"}"
  # `timeout` caps each MCP request in ms (connect, tool listing, each tool
  # call); match the servers' 300s tool timeout. `codemode:false` keeps the tools
  # direct: opencode 2 otherwise hides an MCP server's tools behind one `execute`
  # tool the model writes code for.
  MCP_JSON=",\"mcp\":{\"syntara\":{\"type\":\"remote\",\"url\":\"$MCP_URL_ESC\",\"enabled\":true,\"timeout\":300000,\"codemode\":false}}"
fi

# opencode's reply cap is 32000. A reply cut at it is continued twice, and a third
# cut in a row ends the run with exit 1, so the cap is raised to
# OPENCODE_MAX_OUTPUT_TOKENS (128000 unless the launch's agent env sets it; no
# *TOKEN_* name, which run-agent refuses), as the model's `limit.output`. A non-numeric value means 128000. Told the model's window
# (EVAL_MODEL_CONTEXT_WINDOW, agents rules 25–26), the cap becomes min(that,
# window/4), and the window is the model's `limit.context`, which opencode
# compacts by (at window − max(15%, 16k); 1.x never compacted ahead). Untold,
# `limit.context` is 0, a window
# opencode does not know: it does not compact ahead, as the 1.x line here never
# did, and compacts when the provider rejects a call as too long, once per step.
# Either way, a recovered overflow exits 0. `compaction.background` is off: on, opencode would
# summarize ahead of the compaction point, in calls that cost tokens even when the
# summary is never used and interleave with the run's own.
CAP="${OPENCODE_MAX_OUTPUT_TOKENS:-128000}"
[[ "$CAP" =~ ^[1-9][0-9]*$ ]] || CAP=128000
CTX=0
if [ -n "${EVAL_MODEL_CONTEXT_WINDOW:-}" ]; then
  CTX=$EVAL_MODEL_CONTEXT_WINDOW
  CAP=$(( CAP < CTX / 4 ? CAP : CTX / 4 ))
fi
# EVAL_AGENT_PERMISSIONS=auto turns on opencode's auto-mode monitor (agents rule 10a):
# the plugin reviews every action opencode's own rules would allow, with a model it
# is given by name. That model is declared beside the run's own, on the same
# provider, so the monitor's calls take the same route as the agent's: the edge
# pins them to the run's model.
MONITOR_MODEL_JSON="" PLUGIN_JSON=""
if [ "${EVAL_AGENT_PERMISSIONS:-}" = "auto" ]; then
  MONITOR_MODEL_JSON=",\"eval-monitor\":{\"name\":\"Auto-mode monitor\",\"limit\":{\"context\":${CTX},\"output\":${CAP}}}"
  PLUGIN_JSON=",\"plugins\":[{\"package\":\"/opt/agent/node/lib/node_modules/@mellena1/opencode-auto-mode\",\"options\":{\"model\":{\"id\":\"eval-monitor\",\"providerID\":\"eval-containers\"}}}]"
fi
# `websearch` is denied: with no search provider configured, opencode asks the
# user to pick one, and an unattended run fails on the question (exit 1).
cat > "$HOME/.config/opencode/opencode.json" <<CONF
{"\$schema":"https://opencode.ai/config.json","model":"eval-containers/${MODEL:-default}","small_model":"eval-containers/${MODEL:-default}","disabled_providers":["anthropic","openai"],"shell":"/opt/agent/bin/bash","compaction":{"background":false},"provider":{"eval-containers":{"npm":"@ai-sdk/openai-compatible","name":"Eval Containers LiteLLM Proxy","options":{"baseURL":"${OPENAI_BASE_URL:-http://model:4000/v1}","apiKey":"${OPENAI_API_KEY:-sk-proxy}"},"models":{"${MODEL:-default}":{"name":"Eval Containers Proxy Model","limit":{"context":${CTX},"output":${CAP}}}${MONITOR_MODEL_JSON}}}}${MCP_JSON}${PLUGIN_JSON},"permission":{"edit":"allow","bash":"allow","webfetch":"allow","external_directory":"allow","websearch":"deny"}}
CONF
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
export ANTHROPIC_API_KEY="${ANTHROPIC_API_KEY:-sk-proxy}"
export OPENCODE_DISABLE_AUTOUPDATE=1
export OPENCODE_DISABLE_MODELS_FETCH=1
# `--standalone`: the run gets a private server that ends with it, never a shared
# background service that may already be running.
# stdin is /dev/null: `run` reads a stdin pipe to EOF, so an open one would hang.
# `--`: end-of-options. A task whose text begins with "-" is otherwise parsed as a
# flag, and `opencode run` exits without running, which scores as reward 0
# (observed on DeepSWE's ink-grid-box-layout, whose instruction.md opens with
# "- Update the `display` style property...").
exec opencode run --standalone --model "eval-containers/${MODEL:-default}" -- "$TASK" </dev/null
E

ENTRYPOINT ["/run.sh"]
