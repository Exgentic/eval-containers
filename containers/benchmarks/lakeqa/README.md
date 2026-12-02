# lakeqa

**Status:** Unreleased — runnable; no replay fixture yet.

LakeQA-mini: exploratory, multi-hop question answering over a data lake
([ICML 2026](https://arxiv.org/abs/2606.10460)). Each question needs evidence
from several public Data.gov and Wikipedia files (about 7 on average) that the
agent must find, read and combine itself.

## At a glance

| Field | Value |
|-------|-------|
| Tasks | 135 (the upstream `lakeqa_mini` split) |
| Environment | shared-env |
| Internet required | false |
| Released | no |
| Upstream | [github.com/lakeagent/datalake-qa](https://github.com/lakeagent/datalake-qa) (MIT) |
| Paper | [arXiv 2606.10460](https://arxiv.org/abs/2606.10460) |
| Dataset revision | `507e07deaed4e6dc895a4c1f2c29658da9c45d14` |
| Lake | 472 dataset folders, 3,011 files, 15.8 GB, baked under `/lake` |

## What the agent sees

A read-only directory `/lake` laid out with the upstream S3 bucket's own paths:
`/lake/datagov/<dataset>/...` and `/lake/wikipedia/<page>/...`, holding CSV,
JSON, TXT, PDF and HTML files. The lake is every object in the dataset folders
the 135 mini tasks reference, so each question's evidence sits among many
datasets that belong to other questions. Python 3 with pandas and pypdf is
installed. There is no internet. The agent writes only the final answer to
`/home/agent/answer.txt`.

### Difference from upstream

Upstream agents reach the lake through five custom tools (`search`, `listdata`,
`download`, `inspect`, `query`) backed by live Wikipedia and data.gov search
APIs. Here the lake is a local filesystem the agent searches with its own tools,
offline. Scores are therefore **not comparable** to the upstream leaderboard.
This variant exists to measure agents working directly on large file data (time
in file access, bytes read vs. used, effect of what is reachable).

## How it's graded

`grade.py` applies upstream's deterministic exact match (`normalize_text` from
`evaluation/metrics.py`, copied verbatim: lowercase, punctuation to spaces,
whitespace collapsed) to `/home/agent/answer.txt` against the gold answer. A
missing or empty answer scores 0. The paper's optional LLM judge is not used.

The oracle (`solution.sh`) copies the task's gold answer, materialized root-only at
`/tasks/<id>/answer.txt`, to where the agent writes its answer.

## Building

The full image is about 16 GB and needs roughly twice that in free build space.
The S3 objects have no revision, so the build pins the bucket listing: the sha256 of
the sorted `key<TAB>size<TAB>ETag` lines must equal `LAKE_MANIFEST_SHA256`, and the
build fails if the bucket changed (a rewritten object gets a new ETag). Every
downloaded file is checked against its ETag, the MD5, or the MD5 of the part MD5s for
a multipart upload. The lake is written in four shards of about 4 GB, one image layer
each, to stay under the registry's per-layer cap.

For local development, `--build-arg LAKE_TASKS=<n>` builds only the first `n`
tasks and their dataset folders (the pinned check is skipped):

```bash
docker build --platform linux/amd64 --build-arg LAKE_TASKS=5 \
  -t ghcr.io/exgentic/benchmarks/lakeqa:latest containers/benchmarks/lakeqa
```

## Files

- `Dockerfile` — benchmark base image: tasks, the lake under `/lake`, grader, entrypoint.
- `fetch_lake.py` — build-time fetch of tasks (pinned repo tarball) and lake (public S3, anonymous), pinned and verified by ETag, in four shards.
- `grade.py` — exact-match grader.
- `solution.sh` — oracle; copies the materialized gold answer to `/home/agent/answer.txt`.
- `compose.yaml` — compose-mode deployment (`include:` shared base + lakeqa overrides).
- single — the standalone bundle, rendered from the generic `core/standalone.Dockerfile`.
- k8s — the shared chart `benchmarks/_chart`, selected with `--set benchmark=lakeqa`.

Lean-base build args (for CI to rebuild via `core/combination.Dockerfile`): `BENCHMARK_IMAGE`, `AGENT_IMAGE`, `AGENT_VERSION`.
