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

fetch_git() (
  # one && chain: -e is ignored when a function runs as an `if` condition
  tmp="$(mktemp -d)" && export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 &&
  git -C "$tmp" init -q &&
  git -C "$tmp" remote add origin "https://github.com/$repo.git" &&
  git -C "$tmp" fetch -q --depth 1 --filter=blob:none origin "$ref" &&
  git -C "$tmp" sparse-checkout set "tasks/$task/solution" &&
  git -C "$tmp" -c advice.detachedHead=false checkout -q FETCH_HEAD &&
  mv "$tmp/tasks/$task/solution" /solution &&
  rm -rf "$tmp"
)
fetch_py() (

  python3 - "$repo" "$ref" "$task" <<'PY'
import json, os, ssl, sys, time, urllib.request
repo, ref, task = sys.argv[1:]
# Task envs often ship no CA store; build.sh bakes one at /.meta/ca-bundle.crt (root-only,
# readable here because the oracle runs as root).
cafile = next((p for p in ("/etc/ssl/certs/ca-certificates.crt", "/.meta/ca-bundle.crt")
    if os.path.exists(p) and os.path.getsize(p) > 0), None)
ctx = ssl.create_default_context(cafile=cafile)
def get(u):
    for i in range(4):
        try: return urllib.request.urlopen(u, context=ctx).read()
        except Exception:
            if i == 3: raise
            time.sleep(5 * (i + 1))
# ONE api.github.com call (the recursive tree of solution/), then raw.githubusercontent.com
# per file. Walking contents/ dir by dir spends one API call per directory against the
# unauthenticated 60/h/IP limit, which shared CI runners exhaust (HTTP 403).
tree = json.loads(get(f"https://api.github.com/repos/{repo}/git/trees/{ref}:tasks/{task}/solution?recursive=1"))
assert not tree.get("truncated"), "solution tree truncated"
os.makedirs("/solution", exist_ok=True)
for e in tree["tree"]:
    dest = os.path.join("/solution", e["path"])
    if e["type"] == "tree": os.makedirs(dest, exist_ok=True)
    elif e["type"] == "blob":
        os.makedirs(os.path.dirname(dest), exist_ok=True)
        open(dest, "wb").write(get(f"https://raw.githubusercontent.com/{repo}/{ref}/tasks/{task}/solution/{e['path']}"))
        if e.get("mode") == "100755": os.chmod(dest, 0o755)
PY
)
fetch_node() (
  # node-only images (no git, no python3): same tree-then-raw fetch as fetch_py
  [ -s /.meta/ca-bundle.crt ] && export NODE_EXTRA_CA_CERTS=/.meta/ca-bundle.crt
  node - "$repo" "$ref" "$task" <<'JS'
const fs = require("fs"), path = require("path");
const [repo, ref, task] = process.argv.slice(2);
const get = async (u) => {
  for (let i = 0; ; i++) {
    try { const r = await fetch(u); if (!r.ok) throw new Error(r.status + " " + u); return Buffer.from(await r.arrayBuffer()); }
    catch (e) { if (i == 3) throw e; await new Promise(r => setTimeout(r, 5000 * (i + 1))); }
  }
};
(async () => {
  const tree = JSON.parse(await get(`https://api.github.com/repos/${repo}/git/trees/${ref}:tasks/${task}/solution?recursive=1`));
  if (tree.truncated) throw new Error("solution tree truncated");
  fs.mkdirSync("/solution", { recursive: true });
  for (const e of tree.tree) {
    const dest = path.join("/solution", e.path);
    if (e.type === "tree") fs.mkdirSync(dest, { recursive: true });
    else if (e.type === "blob") {
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      fs.writeFileSync(dest, await get(`https://raw.githubusercontent.com/${repo}/${ref}/tasks/${task}/solution/${e.path}`));
      if (e.mode === "100755") fs.chmodSync(dest, 0o755);
    }
  }
})().catch(e => { console.error(e); process.exit(1); });
JS
)
fetch_curl() (
  # curl-only images (no git, python3 or node): the same tree-then-raw fetch, parsing the
  # pretty-printed tree JSON with awk
  ca=; [ -s /etc/ssl/certs/ca-certificates.crt ] || { [ -s /.meta/ca-bundle.crt ] && ca=/.meta/ca-bundle.crt; }
  c() { curl -fsSL --retry 4 --retry-delay 5 ${ca:+--cacert "$ca"} "$@"; }
  list="$(c "https://api.github.com/repos/$repo/git/trees/$ref:tasks/$task/solution?recursive=1")" &&
  ! printf '%s' "$list" | grep -q '"truncated": true' &&
  mkdir -p /solution &&
  printf '%s\n' "$list" | awk '/^ *"path":/ { p=$0; sub(/^ *"path": *"/, "", p); sub(/",? *$/, "", p) }
                              /^ *"type": *"tree"/ { print "d " p }
                              /^ *"type": *"blob"/ { print "f " p }' |
  while IFS= read -r line; do
    kind="${line%% *}"; rel="${line#* }"
    if [ "$kind" = d ]; then mkdir -p "/solution/$rel"
    else mkdir -p "$(dirname "/solution/$rel")" &&
      c -o "/solution/$rel" "https://raw.githubusercontent.com/$repo/$ref/tasks/$task/solution/$rel" || exit 1
    fi
  done && [ -n "$(ls -A /solution)" ]
)
# git first; an old git in the task image may lack partial-clone support (--filter), so a
# failed fetch falls through to python3, node, then curl (task images ship only some of them).
if command -v git >/dev/null 2>&1 && fetch_git; then :
else
  rm -rf /solution
  if command -v python3 >/dev/null 2>&1 && fetch_py; then :
  else
    rm -rf /solution
    if command -v node >/dev/null 2>&1 && fetch_node; then :
    else
      rm -rf /solution
      if command -v curl >/dev/null 2>&1 && fetch_curl; then :
      else echo "solution.sh: could not fetch /solution (need a working git, python3, node or curl)" >&2; exit 1; fi
    fi
  fi
fi

cd "$(cat /.eval-workdir)"
bash /solution/solve.sh
