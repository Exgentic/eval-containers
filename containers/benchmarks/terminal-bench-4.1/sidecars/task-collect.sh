# shellcheck shell=bash
# Runner side of collection, sourced by /grade.sh (root) for a task with services.
# Reproduces Harbor's separate-verifier hand-off for them: run the declared
# [[verifier.collect]] commands where upstream ran them (in `main`, or in the named
# service), pack the services' declared artifacts, then end the services and main so
# the verifier's own copies can take their ports (see sidecars/collect-agent.sh).
S=/sidecar-io

# ask <service> <request> <seconds>: leave a request for the sidecar, wait for its answer
_tb_ask() {
  local svc=$1 req=$2 t=$3 end
  rm -f "$S/$svc.ack" "$S/$svc.rc"
  printf '%s\n' "$req" > "$S/$svc.req.tmp" && mv "$S/$svc.req.tmp" "$S/$svc.req"
  end=$(( $(date +%s) + t + 60 ))
  until [ -f "$S/$svc.ack" ]; do
    [ "$(date +%s)" -lt "$end" ] || { echo "sidecar $svc: no answer to '$req' in $((t+60))s" >> /logs/collect.log; touch /logs/collect.failed; return 1; }
    sleep 1
  done
  [ "$(cat "$S/$svc.rc" 2>/dev/null)" = 0 ]
}

rm -f /logs/collect.failed
if [ -s /.meta/collect.seq ] && [ -d "$S" ]; then
  while read -r kind a b c; do
    case "$kind" in
      L) # in main: as the agent uid, never root (see /grade.sh); the bare oracle image
         # has neither gosu nor an agent user, and runs it as itself
         if command -v gosu >/dev/null 2>&1 && id agent >/dev/null 2>&1; then
           timeout "${b:-60}" gosu agent bash -c "$(cat /.meta/collect.d/$a.sh)" >> /logs/collect.log 2>&1 || true
         else
           timeout "${b:-60}" bash -c "$(cat /.meta/collect.d/$a.sh)" >> /logs/collect.log 2>&1 || true
         fi ;;
      S) _tb_ask "$a" "run $b $c" "$c" || { echo "collect $b in $a failed" >> /logs/collect.log; touch /logs/collect.failed; } ;;
    esac
  done < /.meta/collect.seq
fi
if [ -d "$S" ]; then
  rm -f "$IO"/in.*.tar
  for svc in $(cat /.meta/pack.svc 2>/dev/null); do
    if _tb_ask "$svc" pack 120 && [ -f "$S/$svc.tar" ]; then cp "$S/$svc.tar" "$IO/in.$svc.tar"
    else echo "pack of $svc failed" >> /logs/collect.log; touch /logs/collect.failed; fi
  done
  for svc in $(cat /.meta/stop.svc 2>/dev/null); do _tb_ask "$svc" stop 30 || true; done
fi
# main: everything the task's entrypoint started, and what the agent left running
for p in /proc/[0-9]*; do
  pid=${p#/proc/}; [ "$pid" = "$$" ] && continue
  if cat "$p/environ" 2>/dev/null | tr '\0' '\n' | grep -qx 'TBENCH_MAIN=1'; then kill -TERM "$pid" 2>/dev/null; fi
done
pkill -TERM -u 1002 2>/dev/null
sleep 3
for p in /proc/[0-9]*; do
  pid=${p#/proc/}; [ "$pid" = "$$" ] && continue
  if cat "$p/environ" 2>/dev/null | tr '\0' '\n' | grep -qx 'TBENCH_MAIN=1'; then kill -KILL "$pid" 2>/dev/null; fi
done
pkill -KILL -u 1002 2>/dev/null
true
