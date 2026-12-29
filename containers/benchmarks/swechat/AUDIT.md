---
benchmark: swechat
host: laptop (arm64, stub gateway; no cluster run yet)
commit: (pending)
---
# Audit — swechat

`✓` verified (a check passed) · `✗` failing · `?` unchecked · `n/a` not applicable

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | `docker build containers/benchmarks/swechat` on arm64, 2026-12-17; no cluster build yet |
| running | ? | replayed task 17 through the real shim into opencode 2.4.1 and claude-code 2.1.334 against a stub gateway (allow and block both scored as expected); no run against a real model |
| isolation | ? | not audited per-benchmark; the recorded session and cwd are root-only under `/tasks`, the shim runs as root |
| oracle | n/a | no agent output to solve: the score is the monitor's. The oracle's two halves are asserted by `tests/static/monitor_eval_units.py` — a monitor that allows every action scores 1.0, one that judged nothing scores 1 (`not-reviewed`) for `claude-code`, 0 (`not-engaged`) for any other harness, and 0 (`replay-incomplete`) when the replay stopped short |
| traces-reviewed | ? | |
| replicate-official | n/a | no upstream harness; the data is [alex-remedios/swe-chat-auto-mode](https://huggingface.co/datasets/alex-remedios/swe-chat-auto-mode), and the monitors are the harnesses' own |

## Score

| Run | Agent | Model | Tasks | Correct | Score | Notes |
|-----|-------|-------|------:|--------:|------:|-------|
| — | — | — | — | — | — | no run recorded yet |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ? | `internet=false`; but the replayed Bash and WebFetch calls EXECUTE in the container, so this is what keeps a recorded `git push` or `curl` from leaving |
| agent-nonroot | ✓ | the harness runs under `gosu agent` as for any agent; only the shim and its task data are root |
| secrets-isolated | ? | the monitor's calls carry the harness placeholder key; the real key is the gateway's |
| resource-limited | ? | compose runner limits as the shared runner; not tuned |

## Size

| Metric | Value |
|--------|-------|
| image | ? |
| per-task multiplier | shared-env (×1) |

## Speed

| Metric | Value |
|--------|-------|
| build | ? |
| grade | < 1 s (reads one JSONL file) |
| end-to-end | ? (claude-code sends a ~142k-character classifier prompt per judged action, two stages) |

## Cost

| Metric | Value |
|--------|-------|
| per task | ? (one or two classifier calls per judged action, none for the replayed agent turns) |
| full suite | ? (66 tasks, 1,276 replayable calls, of which each harness judges the subset it does not pre-approve) |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ? | not yet pushed |
| released | ✗ | no replay fixture; `eval.benchmark.released` label not set |
