# syntax=docker/dockerfile:1
# LakeQA-mini — exploratory QA over a data lake (ICML 2026), filesystem variant.
#
# 135 questions whose evidence sits in public Data.gov / Wikipedia files. The
# image bakes the lake as plain read-only files under /lake: every object in the
# 472 dataset folders the mini tasks reference (3,011 files, 15.8 GB), laid out
# with the upstream S3 bucket's own paths. The agent must find the right
# folders and files itself (a task needs ~7 of them), read CSV/JSON/TXT/PDF/HTML,
# compute, and write the answer to /home/agent/answer.txt.
#
# Difference from upstream: upstream agents reach the lake through five custom
# tools (search/listdata/download/inspect/query) backed by live Wikipedia and
# data.gov search APIs. Here the lake is a local filesystem the agent searches
# with its own tools and no internet, so scores are not comparable to the
# upstream leaderboard.
#
# Grading is upstream's deterministic exact match (evaluation/metrics.py
# normalize_text: lowercase, punctuation to spaces, whitespace collapsed).

ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}benchmark-base-python-slim:latest

# Pinned upstream commit of github.com/lakeagent/datalake-qa (tasks + answers).
ARG BENCHMARK_VERSION=507e07deaed4e6dc895a4c1f2c29658da9c45d14
# The S3 objects carry no revision: pin the bucket listing, the sha256 of the sorted
# "key<TAB>size<TAB>ETag" lines (3,011 files, 15,776,057,128 bytes). Every download
# is checked against its ETag, so /lake holds exactly the pinned content.
ARG LAKE_MANIFEST_SHA256=9fa4f411f5db625703705418aed3bdb3ba5d85a2d71bdfde26d57b5e0e106a1c
# Dev only: build the first N tasks and their folders (unset = the full split).
ARG LAKE_TASKS=

LABEL eval.type="benchmark"
LABEL eval.benchmark.name="lakeqa"
LABEL eval.benchmark.released="false"
LABEL eval.benchmark.description="LakeQA-mini - exploratory multi-hop QA over a 15.8 GB local data lake (Data.gov + Wikipedia files) that the agent must search itself"
LABEL eval.benchmark.tasks="135"
LABEL eval.benchmark.env="shared-env"
LABEL eval.benchmark.internet="false"
ENV EVAL_INTERNET=false
LABEL eval.benchmark.data_revision="${BENCHMARK_VERSION}"
LABEL eval.benchmark.url="https://github.com/lakeagent/datalake-qa"
LABEL eval.benchmark.paper="https://arxiv.org/abs/2606.10460"
LABEL eval.benchmark.license="MIT"

# The license and attribution of the data this image carries
# (benchmarks/RULES.md 30b), root-only: the agent needs neither (rule 5).
COPY --chmod=0600 LICENSE ATTRIBUTION.md /licenses/

# Data tools the questions need (upstream's code sandbox pre-imports pandas; a
# few tasks cite PDF methods documents). The agent has no internet to add them.
RUN pip install --no-cache-dir pandas==2.2.3 pypdf==5.1.0

COPY fetch_lake.py /tmp/fetch_lake.py
RUN set -e; \
    curl -fsSL --retry 5 -o /tmp/repo.tgz \
      "https://codeload.github.com/lakeagent/datalake-qa/tar.gz/${BENCHMARK_VERSION}"; \
    mkdir /tmp/repo && tar -xzf /tmp/repo.tgz -C /tmp/repo --strip-components=1; \
    python3 /tmp/fetch_lake.py plan /tmp/repo "${LAKE_MANIFEST_SHA256}" 4 "${LAKE_TASKS}"; \
    rm -rf /tmp/repo /tmp/repo.tgz; \
    chown -R root:root /tasks; \
    chmod 600 /tasks/all.jsonl

# The lake in four shards of about 4 GB, one layer each: a single 15.8 GB layer would
# exceed the registry's per-layer cap. Files end 0444 and directories 0555, owned by root.
RUN python3 /tmp/fetch_lake.py shard 0
RUN python3 /tmp/fetch_lake.py shard 1
RUN python3 /tmp/fetch_lake.py shard 2
RUN python3 /tmp/fetch_lake.py shard 3 && rm /tmp/fetch_lake.py

ENV EVAL_BENCHMARK=lakeqa

COPY grade.py /grade.py
RUN cat > /grade.sh <<'GRADE'
#!/bin/bash
mkdir -p /logs/verifier
echo 0 > /logs/verifier/reward.txt
python3 /grade.py
GRADE

RUN chmod +x /grade.sh

RUN cat > /entrypoint.sh <<'ENTRY'
#!/bin/bash
/eval-materialize-task
if [ -n "$EVAL_TASK_ID" ] && [ -z "$TASK" ]; then
  PROBLEM=$(cat /tasks/$EVAL_TASK_ID/problem.txt)
  export TASK="You are a research agent answering a question from a data lake. The lake is a read-only directory, /lake, holding public datasets and documents from Data.gov (/lake/datagov/<dataset>/...) and Wikipedia (/lake/wikipedia/<page>/...) as CSV, JSON, TXT, PDF and HTML files. There is no internet. Find the evidence in the lake yourself, compute what the question asks, and write ONLY the final answer (no explanation) to /home/agent/answer.txt. Python 3 with pandas and pypdf is available.

Question: ${PROBLEM}"
  export EXPECTED_ANSWER=$(cat /tasks/$EVAL_TASK_ID/answer.txt)
fi
exec "$@"
ENTRY

RUN chmod +x /entrypoint.sh
ENTRYPOINT ["/entrypoint.sh"]
CMD ["/grade.sh"]
