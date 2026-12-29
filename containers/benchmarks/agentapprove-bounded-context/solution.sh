#!/bin/bash
# Oracle for agentapprove: write the gold rule labels for this task as the answer.
# answer.txt is baked root-only into /tasks by the loader from the pinned dataset
# revision (only labels that are true/false in this setting); the oracle runs as root
# in place of the agent, which cannot read it. Rules whose label is not scored in this setting
# (unknown / excluded) are omitted from the answer.
set -euo pipefail
mkdir -p /home/agent
cat "/tasks/${EVAL_TASK_ID:-0}/answer.txt" > /home/agent/answer.txt
