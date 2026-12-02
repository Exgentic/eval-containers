#!/bin/bash
# Oracle for lakeqa: fetch the task's canonical answer fresh from the pinned
# upstream repo (the task path is in id.txt) and write it where the agent would.
# Runs as root with network the agent lacks; nothing here is baked into the image.
set -euo pipefail
REV=507e07deaed4e6dc895a4c1f2c29658da9c45d14
TASK_PATH=$(cat "/tasks/${EVAL_TASK_ID:-0}/id.txt")
mkdir -p /home/agent
curl -fsSL --retry 5 "https://raw.githubusercontent.com/lakeagent/datalake-qa/${REV}/${TASK_PATH}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["answer"])' > /home/agent/answer.txt
