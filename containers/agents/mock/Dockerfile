# syntax=docker/dockerfile:1
# mock — a deterministic agent, for testing the eval machinery rather than a model.
#
# Every other agent's output depends on a model, so a test that runs one can only
# assert that *something* happened. This one writes the same answer every time,
# which is what lets a test assert the whole output contract — task/agent/model
# result.json, the agent's own logs, the exit code — and notice when a piece of it
# stops being written.
#
# It makes no network call on purpose: the gateway and trace paths have their own
# coverage (models/replay, tests/run/replay), and a mock that reached for a model
# would stop being deterministic. Pure POSIX shell, so install.sh installs
# nothing and works on any benchmark base (agents/RULES.md 11) — the combination
# image is the benchmark base plus a few kilobytes.
FROM busybox:1.37
ARG AGENT_VERSION=1.0.0
LABEL eval.type="agent"
LABEL eval.agent.name="mock"
LABEL eval.agent.description="mock: writes a fixed answer, calls nothing — a deterministic carrier for testing the eval machinery"
LABEL eval.agent.runtime="sh"
LABEL eval.agent.url="https://github.com/Exgentic/eval-containers"
LABEL eval.agent.version="${AGENT_VERSION}"
ENV EVAL_AGENT=mock

RUN mkdir -p /opt/agent && echo "${AGENT_VERSION}" > /opt/agent/VERSION \
 && printf '#!/bin/sh\n# Nothing to install: the agent is /run.sh.\nexit 0\n' > /opt/agent/install.sh \
 && chmod +x /opt/agent/install.sh

# The contract a runner expects: read the task, work, leave the answer on stdout.
# Both streams are written to, because the harness captures them separately and a
# test that only ever sees stdout cannot tell that stderr was dropped.
# One request at the configured endpoint, with whatever HTTP client the base
# image happens to carry (agents/RULES.md 11 — assume no runtime). It is not a
# model call and does not pretend to be: it answers the one question a real agent
# asks first — does the endpoint it was given answer — and reports the answer on
# stdout, where a smoke test can read it instead of inferring it.
#
# GET <OPENAI_BASE_URL>/models, the path an OpenAI client lists models at, and
# only a 2xx counts as up. In a real pod the agent talks to the edge recorder,
# which answers 502 itself when the gateway behind it does not, so any status
# would have reported a dead gateway as up.
RUN cat > /run.sh <<'E' && chmod +x /run.sh
#!/bin/sh
set -eu
base="${OPENAI_BASE_URL:-${OPENAI_API_BASE:+${OPENAI_API_BASE%/}/v1}}"
# status <url>: the HTTP status, 000 when nothing answered; exit 2 with no client.
status() {
  if command -v curl >/dev/null; then
    curl -sm 5 -o /dev/null -w '%{http_code}' "$1" || true
  elif command -v python3 >/dev/null; then
    python3 - "$1" <<'P'
import sys, urllib.request, urllib.error
try:
    print(urllib.request.urlopen(sys.argv[1], timeout=5).status)
except urllib.error.HTTPError as e:
    print(e.code)
except Exception:
    print("000")
P
  elif command -v wget >/dev/null; then
    # busybox wget hides the status; it fails on anything but a 2xx.
    if wget -qT 5 -O /dev/null "$1" 2>/dev/null; then echo 200; else echo 000; fi
  else
    return 2
  fi
}
# tunnel <[user:token@]host:port> <url>: the status a proxy answers a CONNECT to
# <url>'s host with, 000 when nothing answered; exit 2 with no client.
tunnel() {
  if command -v curl >/dev/null; then
    curl -sm 5 -o /dev/null -w '%{http_connect}' -x "http://$1" "$2" || true
  elif command -v python3 >/dev/null; then
    python3 - "$1" "$2" <<'P'
import base64, socket, sys
cred, _, hostport = sys.argv[1].rpartition("@")
host, port = hostport.rsplit(":", 1)
target = sys.argv[2].split("://", 1)[-1].split("/", 1)[0]
target += "" if ":" in target else ":443"
req = f"CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n"
if cred:
    req += "Proxy-Authorization: Basic " + base64.b64encode(cred.encode()).decode() + "\r\n"
try:
    s = socket.create_connection((host, int(port)), timeout=5)
    s.sendall((req + "\r\n").encode())
    print(s.recv(64).split()[1].decode())
except Exception:
    print("000")
P
  else
    return 2
  fi
}
probe() {
  [ -n "$base" ] || return 1
  code=$(status "$base/models") || return 2
  case "$code" in 2??) return 0 ;; *) return 1 ;; esac
}
if probe; then gw=up; elif [ $? = 2 ]; then gw=unprobed; else gw=down; fi
# A second, identical call. Nothing here needs it — a spend cap does: it is
# checked BEFORE a call, so the first one always goes through and only a second
# can be refused. One probe made every cap untestable end to end.
probe >/dev/null 2>&1 || true
echo "mock agent, task: ${EVAL_TASK_ID:-?}, gateway: $gw at ${base:-<unset>}" >&2
echo "gateway:$gw"
# MOCK_REACH: URLs to try beyond the gateway, one `reach:<url>:<up|down>` line
# each — how a test asks whether the agent can get out of an offline run (#753).
# Any answer counts here: what is asked is whether the request got out.
for u in ${MOCK_REACH:-}; do
  case "$(status "$u" 2>/dev/null)" in ""|000) echo "reach:$u:down" ;; *) echo "reach:$u:up" ;; esac
done
# MOCK_VIA: a proxy, [user:token@]host:port, to ask for each of those as well,
# one `via:<url>:<status>` line each — how a test asks what the egress gateway
# answers a caller without the run's token, or with it for another host (#861).
if [ -n "${MOCK_VIA:-}" ]; then
  for u in ${MOCK_REACH:-}; do
    echo "via:$u:$(tunnel "$MOCK_VIA" "$u" 2>/dev/null || echo unprobed)"
  done
fi
echo "${EXPECTED_ANSWER:-OK}"
E

ENTRYPOINT ["/run.sh"]
