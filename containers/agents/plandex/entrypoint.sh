#!/bin/bash
set -euo pipefail

PLANDEX_HOST="http://127.0.0.1:8099"
PLANDEX_DATA_DIR="${PLANDEX_DATA_DIR:-/tmp/plandex}"
PG_DATA_DIR="$PLANDEX_DATA_DIR/pgdata"
PG_RUN_DIR="$PLANDEX_DATA_DIR/pgrun"
SERVER_DATA_DIR="$PLANDEX_DATA_DIR/server"
mkdir -p "$PG_DATA_DIR" "$PG_RUN_DIR" "$SERVER_DATA_DIR"

PG_BIN="/usr/lib/postgresql/16/bin"
if [ ! -s "$PG_DATA_DIR/PG_VERSION" ]; then
    "$PG_BIN/initdb" -D "$PG_DATA_DIR" -U plandex --auth=trust >/dev/null
fi
"$PG_BIN/pg_ctl" -D "$PG_DATA_DIR" -o "-k $PG_RUN_DIR -h 127.0.0.1 -p 5432" -l "$PLANDEX_DATA_DIR/pg.log" start
for _ in $(seq 1 30); do "$PG_BIN/pg_isready" -h 127.0.0.1 -p 5432 -U plandex >/dev/null 2>&1 && break; sleep 1; done
"$PG_BIN/psql" -h 127.0.0.1 -p 5432 -U plandex -d postgres -tc "SELECT 1 FROM pg_database WHERE datname='plandex'" | grep -q 1 \
    || "$PG_BIN/psql" -h 127.0.0.1 -p 5432 -U plandex -d postgres -c "CREATE DATABASE plandex"

export DATABASE_URL="postgres://plandex@127.0.0.1:5432/plandex?sslmode=disable"
export GOENV=development
export LOCAL_MODE=1
export PLANDEX_BASE_DIR="$SERVER_DATA_DIR"
export MIGRATIONS_DIR="/opt/agent/plandex/migrations"
export PATH="/opt/agent/venv/bin:/opt/agent/bin:$PATH"
export OPENAI_API_KEY="${OPENAI_API_KEY:-sk-proxy}"
export OPENAI_API_BASE="${OPENAI_BASE_URL:-http://model:4000}"
export OPENAI_BASE_URL="${OPENAI_BASE_URL:-http://model:4000}"
# plandex's CLI scans for built-in provider keys at startup regardless
# of the selected model pack — populate every one or it blocks on
# "Connect your X subscription?" prompts (no TTY in our env).
export ANTHROPIC_API_KEY="${ANTHROPIC_API_KEY:-sk-proxy}"
export OPENROUTER_API_KEY="${OPENROUTER_API_KEY:-sk-proxy}"
export DEEPSEEK_API_KEY="${DEEPSEEK_API_KEY:-sk-proxy}"
export GOOGLE_API_KEY="${GOOGLE_API_KEY:-sk-proxy}"
export GEMINI_API_KEY="${GEMINI_API_KEY:-sk-proxy}"

# plandex-server's spawned `uvicorn litellm_proxy:app` uses its CWD as
# the import root; stage the module here and cd in.
export PYTHONPATH="/opt/agent/plandex:${PYTHONPATH:-}"
cd /opt/agent/plandex
plandex-server 2>&1 | tee "$PLANDEX_DATA_DIR/server.log" >&2 &
PSP=$!
trap 'kill $PSP 2>/dev/null || true' EXIT
for _ in $(seq 1 90); do
  curl -sf "$PLANDEX_HOST/health" >/dev/null 2>&1 && break
  sleep 1
done
if ! curl -sf "$PLANDEX_HOST/health" >/dev/null 2>&1; then
  echo "plandex-server failed to become healthy at $PLANDEX_HOST/health" >&2
  cat "$PLANDEX_DATA_DIR/server.log" >&2 || true
  exit 1
fi

HOME_DIR="${HOME:-/tmp}"
AUTH_DIR="$HOME_DIR/.plandex-home-v2"
mkdir -p "$AUTH_DIR"
if [ ! -f "$AUTH_DIR/auth.json" ]; then
    RESP=$(curl -sfS -X POST "$PLANDEX_HOST/accounts" -H "Content-Type: application/json" \
        -d '{"email":"local-admin@plandex.ai","userName":"Local Admin","pin":""}')
    python3 - "$RESP" "$PLANDEX_HOST" "$AUTH_DIR/auth.json" <<'PY'
import json, sys
resp = json.loads(sys.argv[1]); host = sys.argv[2]; path = sys.argv[3]
org = (resp.get("orgs") or [{}])[0]
auth = {"isCloud": False,"host": host,"email": resp.get("email","local-admin@plandex.ai"),
    "userName": resp.get("userName","Local Admin"),"userId": resp.get("userId",""),
    "token": resp.get("token",""),"isLocalMode": True,"isTrial": False,
    "orgId": org.get("id",""),"orgName": org.get("name",""),"orgIsTrial": False,"integratedModelsMode": False}
open(path,"w").write(json.dumps(auth))
PY
    python3 - "$AUTH_DIR/auth.json" "$AUTH_DIR/accounts.json" <<'PY'
import json, sys
a = json.load(open(sys.argv[1]))
open(sys.argv[2],"w").write(json.dumps([{"email":a["email"],"userName":a["userName"],"userId":a["userId"],
    "token":a["token"],"isCloud":False,"host":a["host"],"isLocalMode":True,"isTrial":False}]))
PY
fi

WORK_DIR="${PLANDEX_WORK_DIR:-/tmp/plandex-work}"
mkdir -p "$WORK_DIR"; cd "$WORK_DIR"
if [ ! -d .git ]; then
    git init -q; git config user.email agent@eval.local; git config user.name eval-agent
    git commit --allow-empty -qm "eval-containers: init" || true
fi
# Register a custom provider + model + model-pack pointing at our mock.
# Docs: https://docs.plandex.ai/models/custom-models
CMF="/tmp/plandex-custom-models.$$.json"
sed "s|PLANDEX_BASE_URL_PLACEHOLDER|${OPENAI_BASE_URL}|" /opt/agent/custom-models.json > "$CMF"
plandex models custom -f "$CMF" --save >/dev/null 2>&1 || true
# Set the default pack BEFORE `plandex new` — otherwise `new --full`
# spawns the claude-subscription prompt.
plandex set-model default eval-mock-pack >/dev/null 2>&1 || true
plandex new --full --name eval-task >/dev/null 2>&1 || true
plandex set-model eval-mock-pack >/dev/null 2>&1 || true
# `plandex tell` opens /dev/tty; wrap in `script` for a fake-PTY. -f: the task
# is a file plandex reads, never part of the command line `script` runs: there
# its quotes and `$` were the shell's, and one over 128 KiB fails exec.
exec script -qec "plandex tell -f \"$EVAL_TASK_FILE\" --apply --auto-exec --auto-load-context --auto-update-context --commit" /dev/null
