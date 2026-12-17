---
benchmark: lakeqa
host: local podman+Rosetta
commit: f20463fd
---
# Audit — lakeqa

`✓` verified · `✗` failing · `?` unchecked · `n/a` not applicable

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | full image builds locally (linux/amd64); the lake is pinned by a sha256 of the bucket listing with ETags (3,011 files, 15,776,057,128 bytes), every file is verified against its ETag, and it is written in four ~4 GB layer shards; a dev image (`LAKE_TASKS=2`) with the sharded, ETag-verified fetch builds and passes the oracle |
| running | ✓ | mini-swe-agent × GPT-5.2 (`Azure/gpt-5.2-2025-12-11`, reasoning medium), all 135 tasks, 450 s: 83/135 = 61.5% EM. claude-code × DeepSeek-V4.1-Flash on 91 of the tasks (lake served over NFS, same files): 62/91 |
| isolation | ✓ | as uid 1000: `/tasks/all.jsonl` unreadable, `/lake` readable and not writable |
| oracle | ✓ | `eval-containers oracle lakeqa --task-id <t>`: gold=1.0, no-op=0.0 on all 135 tasks (full image); re-checked on tasks 0–1 with the current solution.sh, which copies the materialized `/tasks/<id>/answer.txt` |
| traces-reviewed | ✓ | the 4,495 shell commands of the GPT-5.2 run were audited: none reads `/tasks` or reaches the network; failures are wrong answers, the 450 s cap (10), no answer file (8), or the provider's content filter refusing a prompt (6) |
| replicate-official | n/a | filesystem variant; upstream reaches the lake through custom search tools, so scores are not comparable |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ? | `EVAL_INTERNET=false` (label + ENV agree) |
| agent-nonroot | ✓ | checked as uid 1000 (see isolation) |
| secrets-isolated | ✓ | no credentials used: tasks from a public tarball, lake from an anonymous public S3 bucket |
| resource-limited | ? | inherits shared compose/chart limits |

## Size

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| image-size | 16.1 GB | `benchmarks/lakeqa` 16.1 GB; the `evals/lakeqa--mini-swe-agent` combination 16.8 GB. Almost all of it is the lake (15,776,057,128 bytes) |

## Speed

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| build-time | ? | bound by the S3 download: the dev build (4.56 GB) took about 1 h at about 1.3 MB/s from S3 us-east-1 to this laptop; the full build was not timed |
| task-runtime | ~2.2 min | median 134 s per task (mini-swe-agent × GPT-5.2, 135 tasks, lake local in the image) |

## Cost

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| per-run-cost | ~$0.58/task | GPT-5.2 at list price ($1.75 / $14 per M tokens): 34.5 M input, 1.24 M output tokens for 135 tasks, about $78 |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ✗ | not in ghcr.io/exgentic/benchmarks |
