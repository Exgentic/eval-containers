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

## Known gaps (found by diagnosing 3 dashboard runs of 41 tasks)

- **Non-root agent vs root-authored tasks.** Upstream's agent is root; ours is uid 1002.
  The overlay now (a) re-uids a task-defined `agent` account (e.g. `rs-archive-clone`,
  uid 10001) to 1002 so its file modes survive, (b) restores traversal on `chmod -R 444`
  data dirs (`telecom-entity-resolution`), and (c) opens the uv-managed Python under
  `/root` (`roy-polymorph-cn`). Not fixed: `cargo-flight-dispatch` expects the agent to
  write `/output/flight_plan.json`, but `/output` is the pipeline's root-owned volume.
- **Pod requests vs limits.** Preset requests are 300m / 512Mi against limits of 8 CPU /
  16Gi. With ~120 pods at once, contention is plausible (30 s cracker timeouts, slow
  benchmarks, VM boot timeouts, 3 OOMs) but node load was not observable, so unproven.
- **Dashboard.** A task that hits the launcher cap is counted `timeout` even when the
  verifier gave reward 1.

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
