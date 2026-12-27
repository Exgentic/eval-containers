#!/bin/sh
# tbench-collect-agent: the entrypoint wrapper of every terminal-bench-4.1 sidecar image.
#
# Runs the service (the image's own ENTRYPOINT + CMD, passed as "$@") as a child and
# answers requests the runner's /grade.sh leaves in the volume they share:
#   run N   run upstream's N-th [[verifier.collect]] command here (docker exec in
#           upstream) and report its exit status
#   pack    tar this service's declared artifacts (task.toml `artifacts` with
#           service = this one) for the verifier
#   stop    stop the service. Upstream tears the sidecars down before the verifier's
#           fresh container starts, and the verifier runs its own copies of them; in
#           one pod they would share its network namespace and its ports, so the
#           service is stopped and the container stays up (a native sidecar that
#           exits is restarted; a regular container exits, see TBENCH_EXIT_ON_STOP)
# Without /sidecar-io (the image run on its own) it is a plain exec of the service.
IO=/sidecar-io
SVC="${TBENCH_SERVICE:?}"
D=/usr/local/share/tbench
if [ ! -d "$IO" ]; then exec "$@"; fi
# Some runtimes (containerd defaults) hand out ~2^30 open files; programs that close every fd
# up to the limit (x11vnc, ...) then spin for minutes. Cap at the common 1048576.
# shellcheck disable=SC3045
_n="$(ulimit -n 2>/dev/null)"
# shellcheck disable=SC3045
case "$_n" in ''|unlimited) ;; *) [ "$_n" -gt 1048576 ] && ulimit -n 1048576 2>/dev/null ;; esac

# The image's own USER (recorded at build time) runs the service; the agent itself
# stays root so it can reach /sidecar-io.
if [ -n "${TBENCH_RUN_AS:-}" ] && [ "$(id -u)" = 0 ] && command -v runuser >/dev/null 2>&1; then
  RUNHOME="$(getent passwd "$TBENCH_RUN_AS" | cut -d: -f6)"
  set -- runuser -u "$TBENCH_RUN_AS" -- env "HOME=${RUNHOME:-/}" "$@"
fi
if command -v setsid >/dev/null 2>&1; then setsid "$@" & else "$@" & fi
pid=$!
mkdir -p "$IO" 2>/dev/null
rm -f "$IO/$SVC".*

stop_service() {
  kill -TERM -- "-$pid" 2>/dev/null || kill -TERM "$pid" 2>/dev/null
  i=0
  while kill -0 "$pid" 2>/dev/null && [ "$i" -lt 20 ]; do sleep 0.5; i=$((i+1)); done
  kill -KILL -- "-$pid" 2>/dev/null || kill -KILL "$pid" 2>/dev/null
}

serve() {
  while :; do
    if [ -f "$IO/$SVC.req" ]; then
      req=$(cat "$IO/$SVC.req"); rm -f "$IO/$SVC.req"
      rc=0
      case "$req" in
        run\ *)
          set -- $req; n=$2; t=${3:-300}
          if command -v timeout >/dev/null 2>&1; then
            timeout "$t" sh "$D/collect/$n.sh" > "$IO/$SVC.$n.log" 2>&1; rc=$?
          else
            sh "$D/collect/$n.sh" > "$IO/$SVC.$n.log" 2>&1; rc=$?
          fi ;;
        pack)
          list=""
          while IFS= read -r p; do
            p=${p%/}; [ -n "$p" ] && [ -e "$p" ] && list="$list ${p#/}"
          done < "$D/collect/artifacts"
          if [ -n "$list" ]; then
            # shellcheck disable=SC2086
            tar -C / -cpf "$IO/$SVC.tar.tmp" $list 2> "$IO/$SVC.pack.log"; rc=$?
          else
            : > "$IO/$SVC.tar.tmp"
          fi
          mv "$IO/$SVC.tar.tmp" "$IO/$SVC.tar" ;;
        stop)
          touch "$IO/$SVC.stopped"; stop_service ;;
      esac
      echo "$rc" > "$IO/$SVC.rc"
      touch "$IO/$SVC.ack"
    fi
    sleep 0.5
  done
}
serve &
agent=$!

term() { stop_service; kill "$agent" 2>/dev/null; exit 143; }
trap term TERM INT
# wait for the service; after a requested stop, keep the container alive
while :; do
  wait "$pid"; rc=$?
  if [ -f "$IO/$SVC.stopped" ]; then
    if [ -n "${TBENCH_EXIT_ON_STOP:-}" ]; then
      # a regular container of the pod (the chart sets this) must end for the Job to
      # complete; answer the stop request first
      i=0; while [ ! -f "$IO/$SVC.ack" ] && [ "$i" -lt 40 ]; do sleep 0.25; i=$((i+1)); done
      kill "$agent" 2>/dev/null; exit 0
    fi
    while :; do sleep 3600 & wait $!; done
  fi
  if kill -0 "$pid" 2>/dev/null; then continue; fi
  kill "$agent" 2>/dev/null
  exit "$rc"
done
