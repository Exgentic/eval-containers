# shellcheck shell=bash
# Runner side of a multi-service task, sourced by /entrypoint.sh as root before the
# pipeline starts. Everything it reads is in /.meta, written by sidecars/gen.py from
# upstream's docker-compose.yaml; a task without services has none of those files.
#
# What upstream's `main` container gets from Harbor and our image would otherwise lack:
#   * its compose `environment` (service hostnames, credentials), for the task's own
#     processes and, by name, for the agent (run-agent reads /.meta/agent-env-names)
#   * its image ENTRYPOINT, run in the background (upstream starts main as
#     `ENTRYPOINT sleep infinity`; kv-live-surgery's server, live-database-cutover's
#     API and payments-pipeline-fix's workers are started that way)
#   * its compose healthcheck, awaited before the agent starts
#   * a wait for the services that depend on main (they cannot gate the runner)

[ -d /sidecar-io ] && chmod 700 /sidecar-io 2>/dev/null

if [ -f /.meta/main-env ]; then set -a; . /.meta/main-env; set +a; fi
# (the names in /.meta/agent-env-names reach the agent through run-agent, which reads that
# file itself: not through EVAL_AGENT_ENV, whose rules refuse credential-like names)

# Service names resolve to this pod's loopback on k8s (hostAliases). Where they resolve
# elsewhere (compose networks) the task still expects its own ports on 127.0.0.1
# (ctr-optimization: http://localhost:5000, nextjs-performance: 127.0.0.1:4100), so
# forward them, as Harbor's `network_mode: service:<svc>` did by sharing the namespace.
_tb_forward() {
  local host=$1 port=$2 ip
  ip=$(getent hosts "$host" 2>/dev/null | awk '{print $1; exit}')
  case "$ip" in ""|127.*|::1) return 0 ;; esac
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$host" "$port" >/dev/null 2>&1 <<'PY' &
import socket, sys, threading
host, port = sys.argv[1], int(sys.argv[2])
def pump(a, b):
    try:
        while True:
            d = a.recv(65536)
            if not d: break
            b.sendall(d)
    except OSError: pass
    for s in (a, b):
        try: s.shutdown(socket.SHUT_RDWR)
        except OSError: pass
def serve(c):
    try: u = socket.create_connection((host, port))
    except OSError: c.close(); return
    threading.Thread(target=pump, args=(c, u), daemon=True).start(); pump(u, c)
l = socket.socket(); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
l.bind(("127.0.0.1", port)); l.listen(128)
while True:
    c, _ = l.accept(); threading.Thread(target=serve, args=(c,), daemon=True).start()
PY
  elif command -v node >/dev/null 2>&1; then
    node -e 'const n=require("net");n.createServer(c=>{const u=n.connect(+process.argv[2],process.argv[1]);c.pipe(u).pipe(c);u.on("error",()=>c.destroy());c.on("error",()=>u.destroy())}).listen(+process.argv[2],"127.0.0.1")' "$host" "$port" >/dev/null 2>&1 &
  else
    echo "task-start: no python3 or node to forward $host:$port to localhost" >&2
  fi
}
if [ -s /.meta/forward ]; then
  while read -r _h _p; do [ -n "$_h" ] && _tb_forward "$_h" "$_p"; done < /.meta/forward
fi

_tb_start_main() {
  local user ep
  [ -s /.meta/main-entrypoint ] || return 0
  user=$(cat /.meta/main-entrypoint-user 2>/dev/null || echo root)
  ep=$(cat /.meta/main-entrypoint)
  # upstream's main has cap_add SYS_PTRACE; see ptracer-any.py for what we do without it
  if grep -qw SYS_PTRACE /.meta/main-cap-add 2>/dev/null && command -v python3 >/dev/null 2>&1; then
    # (/.meta is root-only and the server may run as the agent's uid: install a copy)
    if install -m 755 /.meta/ptracer-any.py /usr/local/bin/tbench-ptracer-any 2>/dev/null; then
      ep="python3 /usr/local/bin/tbench-ptracer-any $ep"
    fi
  fi
  # TBENCH_MAIN marks every process this tree starts (daemons included) so that the
  # grader can end them, as Harbor ends the main container before the verifier starts.
  if [ "$user" = root ]; then
    ( export TBENCH_MAIN=1; eval "exec setsid $ep sleep infinity" ) > /.meta/main-entrypoint.log 2>&1 &
  else
    ( export TBENCH_MAIN=1; eval "exec setsid gosu $user $ep sleep infinity" ) > /.meta/main-entrypoint.log 2>&1 &
  fi
}
_tb_start_main

_tb_wait_main() {
  local interval retries start n=0 budget
  [ -s /.meta/main-healthcheck ] || return 0
  read -r interval retries start < /.meta/main-health-params
  # compose: start_period, then `retries` failures; allow generous slack for a cold node
  budget=$(( start + retries * interval + 300 ))
  while [ $((n * interval)) -lt "$budget" ]; do
    if sh -c "$(cat /.meta/main-healthcheck)" >/dev/null 2>&1; then return 0; fi
    sleep "$interval"; n=$((n + 1))
  done
  echo "task-start: main never became healthy: $(cat /.meta/main-healthcheck)" >&2
  tail -20 /.meta/main-entrypoint.log >&2 2>/dev/null
  return 1
}
_tb_wait_main || exit 1

_tb_wait_ports() {
  local h p n
  [ -s /.meta/wait ] || return 0
  while read -r h p; do
    [ -n "$h" ] || continue
    n=0
    until (exec 3<>"/dev/tcp/$h/$p") 2>/dev/null; do
      n=$((n + 1)); [ "$n" -lt 1800 ] || { echo "task-start: $h:$p never came up" >&2; return 1; }
      sleep 2
    done
  done < /.meta/wait
}
_tb_wait_ports || exit 1
