---
benchmark: terminal-bench-4.1
host: kind (linux/arm64, amd64 task images emulated) and the exgentic OpenShift cluster (amd64)
commit: c0dcd8ca
---
# Audit — terminal-bench-4.1 (Harbor 4.1, separate verifier container)

`✓` verified (a check passed) · `✗` failing · `?` unchecked · `n/a` not applicable

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | 47 of 52 candidate tasks build (runner image + verifier image) via `build.sh`; the 5 that do not (cad-model, formal-crypto, takens-embedding-lean, vba-userform-port, vpp-loss-divergence) are in `excluded.txt` |
| running | ✓ | claude-code + Haiku 5.5 passed `coq-block-bound` on kind (reward 1, fixture `terminal-bench-4.1-coq-block-bound-claude-code`); on the exgentic cluster real agent runs (gemini-cli with Haiku 5.5 and Gemini 3.1 Pro) reached the verifier and were graded from the agent's actual output (6 tasks, all scored 0 by genuine task failures; none passed) |
| isolation | ✓ | verifier runs in its own container as a native sidecar; agent (uid 1002) cannot read `/verifier-io` (mode 700, root) or `/proc/<pid>/root` of the verifier; tests and gold are not in the runner image; a redefinition of `match_count` was caught by the verifier on `coq-block-bound` |
| oracle | ✓ | sweep: gold = 1 and no-op = 0 on 41 of 52 tasks; on the cluster no-op = 0, gold = 1 in one pod through the chart-rendered Job (verifier loops, so several requests per pod work) |
| traces-reviewed | ✓ | the model calls of 12 real runs (6 Haiku, 6 Gemini 3.1 Pro) were read turn by turn; failures traced to the agent (gave up, wrong answer, crashed filter, cheat caught) or, for Haiku through the OpenAI-wire gateway, to empty replies that end a gemini-cli session — a harness limit, not a benchmark defect |
| replicate-official | ? | no known-model reproduction of a published score |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ? | per-task `EVAL_INTERNET` from `task.toml`; the network-policy enforcement on k8s was not verified; verifier egress follows `[verifier.environment].allow_internet` in compose only (k8s shares the pod network) |
| agent-nonroot | ✓ | agent runs as uid 1002 via the shared runner; upstream's agent is root |
| secrets-isolated | ✓ | no credentials in `Dockerfile`/`build.sh`/`Dockerfile.verifier`; model credentials enter via the framework edge/gateway |
| resource-limited | ✓ | preset `resources.limits` 8 CPU / 16Gi / 50Gi ephemeral = the maximum over the published tasks; compose matches modulo k8s units |

## Environment fidelity (found by diagnosing three 41-task dashboard runs)

| Check | Status | Evidence |
|-------|:------:|----------|
| agent timeout matches upstream | ✓ | preset `timeout: '28800'` = every task's `[agent].timeout_sec`; previously the launcher's 300 s capped 18-23 of 41 tasks |
| non-root agent vs root-authored tasks | ✓ | overlay re-uids a task-defined `agent` (`rs-archive-clone`, uid 10001) to 1002, restores traversal on `chmod -R 444` dirs (`telecom-entity-resolution`), opens the `/root` uv Python (`roy-polymorph-cn`); checked in a synthetic container (agent runs as gid 0, so group bits matter) |
| documented output path writable | ✗ | `cargo-flight-dispatch` names `/output/flight_plan.json`, but `/output` is the run-record dir and not agent-writable. Known, accepted: the instruction stays byte-identical to upstream for reproducibility, so the agent may fail this task on that. Grading itself is unaffected (the verifier writes its own `/output`) |
| pod requests near real need | ✓ | requests 1 CPU / 2Gi (was 300m / 512Mi vs 8 CPU / 16Gi limits); inside the namespace quota (60 CPU, 256Gi) for ~55 pods; contention evidence was circumstantial, node load was not observable |

A task the runner ends at its cap is recorded as `timeout` even when the verifier gave reward
1 (output rule 17: a framework-ended attempt is errored and retried, never a clean score).
That is the rule working as written; with the upstream timeout the cap no longer fires on
agents that are still working.

## Size

| Metric | Value |
|--------|-------|
| image | per-task, about 3-4 GB (runner and verifier each) |
| per-task multiplier | 2 images per task (runner, verifier) |

## Speed

| Metric | Value |
|--------|-------|
| build | task env + verifier env + overlay; minutes each, longer under emulation |
| pull | 12-45+ min on a cold OpenShift node; the preset sets `deadlineGrace: 10800` |
| end-to-end | agent time is the task's; the verifier adds seconds to about 70 s |

## Cost

| Metric | Value |
|--------|-------|
| per task | ? |
| full suite | ? |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ✗ | pending the PR that lists it in `containers/PUBLIC_BENCHMARKS` |
| pull size | ? | not yet published |
