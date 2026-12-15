#!/bin/bash
# Oracle gold for terminal-bench-4.1 (Harbor) — fetch THIS task's upstream
# solution/ directory at the pinned ref into /solution and run solve.sh in the agent
# workspace; the grader then runs the verifier over the result (gold => reward 1,
# no-op => 0).
#
# The whole directory is needed, not just solve.sh: every 4.1 task's solve.sh uses
# sibling files, via $SOLUTION_DIR or the absolute /solution path (Harbor uploads
# solution/ to /solution). Fetched fresh at oracle run time (never baked into the
# agent image); the oracle runs as root with the network the sandboxed agent lacks.
# See core/oracle.
set -euo pipefail
ref="${TBENCH_REF:?TBENCH_REF not set}"
# The oracle/runner override EVAL_TASK_ID with their /tasks index, so use the real
# task name baked into the image (TBENCH_TASK), falling back to EVAL_TASK_ID.
task="${TBENCH_TASK:-${EVAL_TASK_ID:?TBENCH_TASK/EVAL_TASK_ID not set}}"
repo=harbor-framework/terminal-bench
rm -rf /solution

if command -v git >/dev/null 2>&1; then
  tmp="$(mktemp -d)"
  export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
  git -C "$tmp" init -q
  git -C "$tmp" remote add origin "https://github.com/$repo.git"
  git -C "$tmp" fetch -q --depth 1 --filter=blob:none origin "$ref"
  git -C "$tmp" sparse-checkout set "tasks/$task/solution"
  git -C "$tmp" -c advice.detachedHead=false checkout -q FETCH_HEAD
  mv "$tmp/tasks/$task/solution" /solution
  rm -rf "$tmp"
elif command -v python3 >/dev/null 2>&1; then
  python3 - "$repo" "$ref" "$task" <<'PY'
import json, os, ssl, sys, urllib.request
repo, ref, task = sys.argv[1:]
# Task envs often ship no CA store; build.sh bakes one at /.meta/ca-bundle.crt (root-only,
# readable here because the oracle runs as root).
cafile = next((p for p in ("/etc/ssl/certs/ca-certificates.crt", "/.meta/ca-bundle.crt")
    if os.path.exists(p) and os.path.getsize(p) > 0), None)
ctx = ssl.create_default_context(cafile=cafile)
def get(u): return urllib.request.urlopen(u, context=ctx).read()
def walk(path, dest):
    url = f"https://api.github.com/repos/{repo}/contents/{path}?ref={ref}"
    for e in json.loads(get(url)):
        p = os.path.join(dest, e["name"])
        if e["type"] == "dir":
            os.makedirs(p, exist_ok=True); walk(e["path"], p)
        else:
            open(p, "wb").write(get(e["download_url"]))
os.makedirs("/solution", exist_ok=True)
walk(f"tasks/{task}/solution", "/solution")
PY
else
  echo "solution.sh: need git or python3 to fetch /solution" >&2; exit 1
fi

cd "$(cat /.eval-workdir)"
bash /solution/solve.sh
