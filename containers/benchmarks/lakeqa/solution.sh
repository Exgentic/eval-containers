#!/bin/bash
# Oracle for lakeqa: write the task's gold answer (already materialized root-only
# at /tasks/<id>/answer.txt) where the agent would.
set -euo pipefail
mkdir -p /home/agent
cat "/tasks/${EVAL_TASK_ID:-0}/answer.txt" > /home/agent/answer.txt
