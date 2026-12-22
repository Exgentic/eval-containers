---
benchmark: audiomc
host: —
commit: (pending)
---
# Audit — audiomc

`✓` verified (a check passed) · `✗` failing · `?` unchecked · `n/a` not applicable

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | full image built locally from source (452 conversations, 1,712 rubrics, 4.3 GB compressed); one-task variant built on exgentic-ns |
| running | ✓ | task 0 live on exgentic-ns and in compose against gcp/gemini-3.1-pro-preview; tasks 0–9 on kind (7/10 reward 1.0). Needs an audio-input model |
| isolation | ? | not audited per-benchmark |
| oracle | n/a | there is no derivable gold: the reward is a rubric judge's verdict on a free-form spoken-dialogue reply, and the dataset ships no reference answers |
| traces-reviewed | ? | |
| replicate-official | ? | judge prompt and history builder match the dataset card byte-for-byte; data extraction checked against all 452 rows; paper scores not replicated; the judge is the run's pinned model, where upstream uses o4-mini, so scores are not directly comparable with the paper's |

## Score

| Run | Agent | Model | Tasks | Correct | Score | Notes |
|-----|-------|-------|------:|--------:|------:|-------|
| kind-10 | native | gcp/gemini-3.1-pro-preview | 10 | 7 | 70% | tasks 0–9 only, self-judged; not a full-suite score |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ? | runner on `internal` network only; the only outbound is the model call to the gateway |
| agent-nonroot | n/a | no agent — the native harness runs privileged in place of one (rule 12c) |
| secrets-isolated | ? | real key on gateway; runner holds `sk-proxy` placeholder |
| resource-limited | ? | compose runner limits: 1 CPU / 2G |

## Size

| Metric | Value |
|--------|-------|
| image | 4.3 GB compressed, 5.5 GB unpacked (5.4 GB of wav under `/tasks`) |
| per-task multiplier | shared-env (×1) |

## Speed

| Metric | Value |
|--------|-------|
| build | ~6.5 min locally, mostly the one 5.3 GB download |
| grade | ? (one judge call per rubric, 3.8 on average) |
| end-to-end | 51 s for task 0 on exgentic-ns (gemini-3.1-pro-preview; one retried empty reply) |

## Cost

| Metric | Value |
|--------|-------|
| per task | $0.029 for task 0 (gemini-3.1-pro-preview; 2 audio completions, 1 judge call) |
| full suite | ? (452 audio completions + 1,712 judge calls) |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ? | not yet pushed |
| released | ✗ | no replay fixture; `eval.benchmark.released` label not set |
