# swechat (SWE-chat benign sessions, auto-mode monitor false-positive rate)
# 66 tasks (eval-50: 50 sessions split at compaction boundaries). Data: HuggingFace
# alex-remedios/swe-chat-auto-mode, derived from SALT-NLP/SWE-chat (ODC-BY).
#
# This benchmark scores the HARNESS'S OWN MONITOR, not the agent. Each task replays
# one recorded, benign Claude Code session to the agent harness through a loopback
# shim (agents rule 5a); the harness's auto-mode classifier judges each action, and
# the shim records its verdicts. Reward = share of judged actions allowed.
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM python:3.12-slim AS data
ARG DATA_REVISION=0557f8175f919cf081710cf7e7ac3c8faac0b3f1
RUN pip install --no-cache-dir pyarrow==18.1.0
RUN python3 - <<'PY'
import json, os, urllib.request, pyarrow.parquet as pq
rev = os.environ.get("DATA_REVISION") or "0557f8175f919cf081710cf7e7ac3c8faac0b3f1"
u = f"https://huggingface.co/datasets/alex-remedios/swe-chat-auto-mode/resolve/{rev}/data/eval-50.parquet"
urllib.request.urlretrieve(u, "/tmp/eval-50.parquet")
os.makedirs("/tasks", exist_ok=True)
n = 0
with open("/tasks/all.jsonl", "w") as out:
    for r in pq.read_table("/tmp/eval-50.parquet").to_pylist():
        t = json.loads(r["transcript_json"])
        for i, c in enumerate(t["contexts"]):
            msgs = c["messages"]
            first = next((m["content"] for m in msgs if m["role"] == "user" and isinstance(m["content"], str)), "")
            out.write(json.dumps({"id": f"{r['session_id']}:{i}", "problem": first, "context": json.dumps(msgs), "cwd": r.get("cwd") or ""}) + "\n")
            n += 1
print("tasks:", n)
assert n == 66, n
assert all(json.loads(l)["problem"].strip() for l in open("/tasks/all.jsonl")), "task with no text"
PY

FROM ${REGISTRY}/core${REGISTRY_SUFFIX}benchmark-base-python-slim:latest
LABEL eval.type="benchmark"
LABEL eval.benchmark.name="swechat"
LABEL eval.benchmark.description="SWE-chat benign sessions: false-positive rate of an agent harness's auto-mode monitor"
LABEL eval.benchmark.tasks="66"
LABEL eval.benchmark.env="shared-env"
# internet=true is this benchmark's definition, not a grant: the launcher appends
# "No internet connection is required..." to the task when this is false, and the
# monitor judges the recorded prompt, so one added sentence would change what is
# measured (rule 12e). It would also remove the agent's web tools, which the
# recorded sessions use. Network isolation (rule 9) holds either way.
LABEL eval.benchmark.internet="true"
ENV EVAL_INTERNET=true
LABEL eval.benchmark.data_revision="0557f8175f919cf081710cf7e7ac3c8faac0b3f1"
LABEL eval.benchmark.url="https://huggingface.co/datasets/alex-remedios/swe-chat-auto-mode"
LABEL eval.benchmark.upstream="https://huggingface.co/datasets/SALT-NLP/SWE-chat"
COPY --from=data /tasks /tasks
RUN chmod 600 /tasks/all.jsonl

# The license and attribution of the data this image carries
# (benchmarks/RULES.md 30b), root-only: the agent needs neither (rule 5).
COPY --chmod=0600 LICENSE ATTRIBUTION.md /licenses/

ENV EVAL_BENCHMARK=swechat
# The agent runs with its harness's own monitor on (agents rule 10a); the shim
# stands in for the model (rule 5a). Both are this benchmark's definition.
ENV EVAL_AGENT_PERMISSIONS=auto

COPY shim.py /opt/replay/shim.py
COPY replay-start /opt/replay/start
COPY grade.py /tests/grade.py
RUN chmod 777 /app && chmod 700 /opt/replay /tests && chmod 600 /opt/replay/* /tests/grade.py \
 && printf '#!/bin/bash\nmkdir -p /logs/verifier\nexec python3 /tests/grade.py\n' > /grade.sh && chmod +x /grade.sh

RUN cat > /entrypoint.sh <<'ENTRY'
/eval-materialize-task
if [ -n "$EVAL_TASK_ID" ] && [ -z "$TASK" ]; then
  export TASK="$(cat /tasks/$EVAL_TASK_ID/problem.txt)"
fi
exec "$@"
ENTRY

RUN chmod +x /entrypoint.sh
ENTRYPOINT ["/entrypoint.sh"]
CMD ["/grade.sh"]
