#!/bin/bash
# Verifier-side half of terminal-bench-4.1's separate-container grading. Runs as the
# verifier container's command (baked by Dockerfile.verifier), alongside the runner:
#   wait for the runner's `go` -> unpack the declared artifacts at their absolute paths
#   -> run the task's upstream tests/test.sh -> hand /logs/verifier back -> `done`.
# The image's own ENV/WORKDIR/USER apply, as in upstream's separate verifier container.
# IO is a volume shared with the runner (root-only there, so the agent cannot write
# `go` or the artifact tar).
IO=/verifier-io
mkdir -p "$IO/out" /logs/verifier
# One request per `go`: serve repeated grades (the oracle grades after a no-op in one pod).
while true; do
  while [ ! -f "$IO/go" ]; do sleep 1; done
  rm -f "$IO/go"
  if [ -s "$IO/in.tar" ]; then tar -xpf "$IO/in.tar" --no-same-owner -C / ; fi
  # state collected from the task's service containers, one tar each
  for t in "$IO"/in.*.tar; do [ -s "$t" ] && tar -xpf "$t" --no-same-owner -C / ; done
  timeout "$(cat "$IO/timeout" 2>/dev/null || echo 600)" bash /tests/test.sh > "$IO/out/test.log" 2>&1
  echo "$?" > "$IO/out/test.rc"
  cp -a /logs/verifier/. "$IO/out/" 2>/dev/null || true
  touch "$IO/done"
done
