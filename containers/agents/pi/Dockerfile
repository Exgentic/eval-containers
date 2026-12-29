# syntax=docker/dockerfile:1
# pi coding agent image (Mario Zechner / earendil.works)
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}agent-base-node:latest
ARG AGENT_VERSION=1.10.0
LABEL eval.type="agent"
LABEL eval.agent.name="pi"
LABEL eval.agent.description="pi: minimal terminal coding agent (@earendil-works/pi-coding-agent)"
LABEL eval.agent.runtime="node"
LABEL eval.agent.url="https://github.com/earendil-works/pi"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=pi
RUN npm install -g @earendil-works/pi-coding-agent@${AGENT_VERSION} && npm cache clean --force
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh && echo "${AGENT_VERSION}" > /opt/agent/VERSION
#!/bin/bash
set -euo pipefail
/opt/agent/link-node.sh pi
I

RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/bash
set -euo pipefail
MODEL="${MODEL:-default}"
export PI_CODING_AGENT_DIR="${HOME:-/app}/.pi/agent"
export PI_OFFLINE=1
mkdir -p "$PI_CODING_AGENT_DIR"
# The reply cap and the told window go where a pi user puts them, the model's
# maxTokens and contextWindow in models.json. pi's own default for a custom model
# is 16384, and a reasoning model that spends it thinking is cut off (print mode
# then exits 1), so the cap is 128000, as opencode's is, unless the launch's agent
# env sets PI_MAX_OUTPUT_TOKENS. A value that is not 1-9 digits means 128000: no
# cap needs ten, and past 2^63 bash arithmetic wraps.
# EVAL_MODEL_CONTEXT_WINDOW (agents rules 25-26) becomes contextWindow, and the
# cap min(its cap, window/4). pi then keeps each request inside the window by its
# own rules, on its estimate of the prompt (the last reply's usage plus the
# characters added since): each request asks for at most what is left of the
# window after the prompt, and pi compacts between tool calls once the prompt passes
# window − reserveTokens (16384, pi's default), keeping the last keepRecentTokens
# (20000) of it. A window of 36384 or less leaves pi nothing it can compact
# before the threshold, so it is refused.
# Untold, pi assumes a window of 128000.
N='^[1-9][0-9]{0,8}$'
CAP=${PI_MAX_OUTPUT_TOKENS:-128000}
[[ "$CAP" =~ $N ]] || CAP=128000
CTX=""
if [ -n "${EVAL_MODEL_CONTEXT_WINDOW:-}" ]; then
  W=$EVAL_MODEL_CONTEXT_WINDOW
  if ! [[ "$W" =~ $N ]] || [ "$W" -le 36384 ]; then
    echo "pi: EVAL_MODEL_CONTEXT_WINDOW=$W must be 36385 (pi's reserve, 16384, plus the 20000 tokens it keeps when it compacts, plus one) to 999999999" >&2
    exit 2
  fi
  CAP=$(( CAP < W / 4 ? CAP : W / 4 ))
  CTX=",\"contextWindow\":${W}"
fi
# models.json takes baseUrl as a literal (no env expansion) — interpolate here.
# A custom model without `input` is text-only to pi: its read tool then replaces
# every image with "tool image omitted: model does not support images", so on
# OSWorld the agent never sees a screenshot. Declared, the image goes to the model
# as Claude Code sends it. Told the model takes none (EVAL_MODEL_IMAGE_INPUT=false),
# input is ["text"], so pi sends that placeholder instead of an image the model
# would refuse (HTTP 400).
INPUT='"text","image"'
[ "${EVAL_MODEL_IMAGE_INPUT:-}" = false ] && INPUT='"text"'
cat > "$PI_CODING_AGENT_DIR/models.json" <<CONF
{"providers":{"eval-containers":{"baseUrl":"${OPENAI_BASE_URL:-http://model:4000/openai/v1}","api":"openai-completions","apiKey":"${OPENAI_API_KEY:-sk-proxy}","models":[{"id":"${MODEL}","name":"${MODEL}","input":[${INPUT}],"maxTokens":${CAP}${CTX}}]}}}
CONF
# pi's bash tool has no default timeout: a command the model starts without one
# that never returns (a watch-mode test runner, a deadlocked script) blocks the
# agent until EVAL_TIMEOUT, and the task loses its verdict (#744, dashboard #444).
# Give such a call 600 s, Claude Code's maximum; on timeout pi kills the
# command's process group and tells the model, which can retry with its own
# timeout. A positive timeout the model sets is kept. pi's tool description says
# there is no default, so the description the requests carry is changed to say
# 600 (pi passes its tool schema by reference, so the change holds from the first
# request on), and a model starting a long command (a full build or test suite)
# knows to set a longer one. This bounds one tool call; EVAL_TIMEOUT still bounds
# the run, so under an EVAL_TIMEOUT of 600 s or less it changes nothing.
cat > "$PI_CODING_AGENT_DIR/bash-timeout.js" <<'X'
export default function (pi) {
  pi.on("tool_call", (event) => {
    if (event.toolName === "bash" && !(event.input.timeout > 0)) event.input.timeout = 600;
  });
  pi.on("before_provider_request", ({ payload }) => {
    for (const t of payload.tools ?? []) {
      const timeout = t.function?.name === "bash" && t.function.parameters?.properties?.timeout;
      if (timeout) timeout.description = "Timeout in seconds (optional; 600 if not set, so set a longer one for a command that needs it)";
    }
    return payload;
  });
}
X
# pi drops a reply it can recover, compacts, and retries it: one rejected as too
# long, or one cut at a limit below maxTokens (pi lowers a request's limit to fit
# the window). With too little history to compact (under keepRecentTokens), or
# when the summary request fails, pi retries nothing and exits 0 with no answer,
# as if the agent had answered.
# So when the model's last reply ended on an error or at a limit, exit 1, as
# print mode does for such a reply it keeps (an exit code already set, by print
# mode or a signal, stands).
cat > "$PI_CODING_AGENT_DIR/last-reply.js" <<'X'
export default function (pi) {
  let failed;
  pi.on("message_end", ({ message }) => {
    if (message.role === "assistant") failed = ["error", "length"].includes(message.stopReason) ? message : undefined;
  });
  process.on("exit", () => {
    if (!failed || process.exitCode) return;
    process.exitCode = 1;
    console.error(`pi: the model's last reply ended on ${failed.stopReason}${failed.errorMessage ? `: ${failed.errorMessage}` : ""}`);
  });
}
X
# The task is pi's stdin: pi reads an argument beginning with "-" as an option
# and one beginning with "@" as a file to attach, the latter even after `--`.
# pi trims stdin, so no whitespace around the task reaches the model.
exec pi --no-session -e "$PI_CODING_AGENT_DIR/bash-timeout.js" -e "$PI_CODING_AGENT_DIR/last-reply.js" -p --model "eval-containers/${MODEL}" < "$EVAL_TASK_FILE"
E

ENTRYPOINT ["/run.sh"]
