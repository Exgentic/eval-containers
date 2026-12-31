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
| building | ✓ | all 52 candidate tasks build (runner image + verifier image) via `build.sh`; the 5 that failed in the first arm64-emulated sweep build on native amd64 (see "Held-back tasks, diagnosed") |
| running | ✓ | claude-code + Haiku 5.5 passed `coq-block-bound` on kind (reward 1, fixture `terminal-bench-4.1-coq-block-bound-claude-code`); on the exgentic cluster real agent runs (gemini-cli with Haiku 5.5 and Gemini 3.1 Pro) reached the verifier and were graded from the agent's actual output (6 tasks, all scored 0 by genuine task failures; none passed) |
| isolation | ✓ | verifier runs in its own container as a native sidecar; agent (uid 1002) cannot read `/verifier-io` (mode 700, root) or `/proc/<pid>/root` of the verifier; tests and gold are not in the runner image; a redefinition of `match_count` was caught by the verifier on `coq-block-bound` |
| oracle | ✓ | gold = 1 and no-op = 0 on 51 of 52 tasks (41 in the first sweep, 10 more on amd64 after the fixes below); the 52nd, `protein-autointerp-disulfide`, has an upstream gold that scores 0 (below); on the cluster no-op = 0, gold = 1 in one pod through the chart-rendered Job (verifier loops, so several requests per pod work) |
| traces-reviewed | ✓ | the model calls of 12 real runs (6 Haiku, 6 Gemini 3.1 Pro) were read turn by turn; failures traced to the agent (gave up, wrong answer, crashed filter, cheat caught) or, for Haiku through the OpenAI-wire gateway, to empty replies that end a gemini-cli session — a harness limit, not a benchmark defect |
| replicate-official | ? | no known-model reproduction of a published score |

## Multi-service tasks (pod-local sidecars, 2026-12-27)

The 11 tasks whose `docker-compose.yaml` declares more than `main` run on the chart's
`podSidecars` (design in README, "Multi-service tasks"). Evidence is a kind cluster on an
arm64 Docker VM (native arm64 images unless noted), chart-rendered Job, runner = the task
image plus a thin gosu/agent layer (not the published combination image). "Reach" = the
agent (uid 1002) opened every service by its compose hostname. A no-op grade < 1 and an
oracle (`solution.sh`) grade of 1 define "proven".

| Task | Services | No-op / gold (kind) | Notes |
|------|----------|:-------------------:|-------|
| freight-dispatch-shift | event-feed | 0 / 1 | reach ok |
| heat-pump-warranty | 6 services | 0 / 1 | gold needs a quiet node (tesseract has a 20 s timeout) |
| intrastat-meldung | 5 services | 0 / 1 | |
| ctr-optimization | api | 0 / 1 | `127.0.0.1:5000` as in upstream |
| kv-live-surgery | loadgen | 0 / 1 | agent uid 1002 ptraces the server; gold runs as root and needs `SYS_PTRACE` in the platform `allowedCapabilities` |
| nextjs-performance | warehouse-api | 0 / 1 | the edge moves to `:4199` (`EDGE_LISTEN`, `start-edge`): not exercised, no edge in the harness |
| payments-pipeline-fix | kafka, customer, seeder | 0 / 1 | |
| live-database-cutover | mysql, postgres, redis, customer | 0 / 1 | |
| medical-claims-processing | playwright-mcp, workspace | 0 / 1 | services reachable; upstream's Playwright MCP server is not wired to the agent (no per-task MCP injection), the workspace HTTP API is |
| cumulative-layout-shift | barber-shop-data-backend | 0 / 1 | the verifier's `next dev` start has a 30 s limit; on kind it only passed after the node's open-file limit was lowered from 2^30 (the verifier's tooling spins closing fds), so a runtime that hands out 2^30 can fail this task (grade -1 or 0 before, not a sidecar defect) |
| legacy-utility-triage | legacy-app, legacy-workstation | 0 / **0** | held back: services start and are reachable, but the gold GUI driver (`vncdo`, 15 s per action) fails on the amd64-emulated workstation ("did not create signed action record"); arm64 native is not usable (x11vnc spins at 2^30 open files, and again natively on arm64). Needs a native amd64 run |

Not verified: the real published runner/verifier images on a platform cluster, the
compose surface for the two edge/CLI cases (`kv-live-surgery` is k8s only, see README), more
than one grade per pod (a pod is graded once), and the 27 service images' multi-arch merge
(`release-images.yml` changes were rendered, not executed). The collect agent caps the open-file limit at 1048576
and runs a service as its image's `USER`; both came from these runs.

## Held-back tasks, diagnosed (2026-12-27)

The first sweep ran on an arm64 host emulating amd64 and held back 11 tasks. They were
re-run on native amd64 (GitHub-hosted `ubuntu-latest`, one job per task: `build.sh`, a
no-op grade, then the oracle `solution.sh` grade, same two-container topology as the
chart). Classes: (a) arm64-emulation artifact, (b) transient network flake, (c) a bug in
our adaptation, (d) upstream broken. Logs: runner/verifier output of every job was kept
(not in the repo).

| Task | Class | Root cause | Fix | amd64 no-op / gold |
|------|:-----:|------------|-----|:------------------:|
| cad-model | a | `cascadio` has no linux/arm64 wheel (`uv sync --locked` in the verifier image) | none needed | 0 / 1 |
| formal-crypto | a | build log ends at the sweep's own 3000 s alarm (`Alarm clock`) during the emulated build, not a build error | none needed | 0 / 1 |
| takens-embedding-lean | b | `failed to solve: Unavailable: error reading from server: EOF` while the mathlib cache downloaded | none needed (retry; the gold grade takes about 4 min in the verifier) | 0 / 1 |
| vba-userform-port | c | (1) `task.toml` artifact `{source, exclude=[...]}` made `build.sh` abort ("needs a sidecar topology"): it is a plain path with excludes, not a sidecar artifact; (2) its verifier writes only `reward.json`, while `/grade.sh` read only `reward.txt` and scored 0 although the verifier printed `Reward: 1.0` | `build.sh` writes `{source, exclude}` as a path plus `excludes.txt`; `/grade.sh` tars with the excludes and falls back to `reward.json` | 0 / 1 |
| vpp-loss-divergence | c | same `{source, exclude}` artifacts (three site-packages directories); also the agent is uid 1002 and those directories are root-owned | as above, and the overlay makes declared artifact paths group-writable (agent is gid 0) | 0 / 1 |
| gsea-proteomics | a or c (not reproduced) | gold 0 in the emulated sweep (its logs are empty), gold 1 on amd64. The image has no git, so the gold came from the per-directory GitHub API walk: a 403 rate limit on the sweep host's IP is the leading suspect (inferred; seen on a CI IP for `cad-model`) | the one-call fetch below | 0 / 1 |
| ks-solver-cpp | a or c (not reproduced) | same as `gsea-proteomics`: gold 0 in the emulated sweep with empty logs, gold 1 on amd64; emulation or the API rate limit (inferred) | the one-call fetch below | 0 / 1 |
| wdm-design | c | the task image's git is too old for `--filter` (`fatal: --filter can only be used when extensions.partialClone is set`), so `solution.sh` fetched nothing | `solution.sh` falls back to python3, node, curl | 0 / 1 |
| react-lead-form | c | `node:20-slim` has neither git nor python3, so `solution.sh` could not fetch the gold | node fallback in `solution.sh` | 0 / 1 |
| distributed-dedup | c | the image has only curl (no git, python3 or node); the fetch failed | curl fallback in `solution.sh` | 0 / 1 |
| protein-autointerp-disulfide | d | upstream's `solve.py` downloads `https://files.rcsb.org/download/12GC.pdb`, which answers 404 (the entry is only served as mmCIF); gold exits 1 at that download. Checked: the same URL 404s from a laptop, `12GC.cif` is 200 | none, implemented as is (policy: true upstream) | 0 / **0** |

Two harness faults hit more than one task and are fixed in `solution.sh`: the gold fetch
walked `api.github.com/contents` directory by directory and ran into the unauthenticated
403 rate limit on a shared CI IP (seen on `cad-model`), and it needed git or python3 in
the task image. It now makes one tree call plus raw downloads, with git, python3, node
and curl fallbacks.

Verified: every row above except where marked "inferred", from the amd64 runs
(reward lines and `test.log` of each grade). Not verified: that no agent-run differences
remain for these 10 tasks (only the oracle was run, no real agent), and the old `ks-solver-cpp` /
`gsea-proteomics` failures were not reproduced (cause inferred, see rows).

## First dashboard run of the 11 held-back tasks (2026-12-27, claude-code, DeepSeek-V4.1-Flash)

Passed: cad-model, react-lead-form, takens-embedding-lean, vpp-loss-divergence, wdm-design. Failed: the
verifier and the agent's calls were read for each.

| Task | Verdict | Evidence |
|------|---------|----------|
| formal-crypto | our defect | the cipher source the instruction names, `/root/data`, was unreadable to the uid-1002 agent (`/root` is 0700); `sage` and `python3` were not on its PATH (run-agent resets PATH, so the image's `ENV PATH` conda env was lost). All 20 verifier cases scored 0 and the agent spent its run probing for a way into `/root` |
| protein-autointerp-disulfide | our defect too (gold also fails upstream) | the agent could not read `/root/data/training_examples.json` or `query_sequences.json`, the inputs the instruction names |
| gsea-proteomics | model failure, PATH handicap | wrong enrichment parameters (`NOM_p` 0.1131 for EXP_E, "non-default set_min/set_max"); `python3` was not on PATH (venv at `/opt/venv/bin` lost) but the agent found `/opt/venv/bin/python` |
| ks-solver-cpp | model failure | relative MSE 6.7e-4 against a 1e-7 tolerance; nothing blocked the agent |
| distributed-dedup | model failure | peak memory 128 MB vs 86 MB, shuffle 606 MB vs 387 MB (deterministic over three samples); latency also over 1.5x on the averaged samples |
| vba-userform-port | model failure, non-root handicap | 28/29 traces; trace `004_customer_cascade_dom` timed out on a missing field. The image has no browser libraries and the agent cannot `apt-get install` as uid 1002, so it built a sysroot by hand to run Playwright |

Fixes: `/.meta/agent-readable.txt` (paths the instruction names under `/root`, made readable), and
`/.meta/agent-path` (the image's PATH, appended after the runner's fixed PATH by `run-agent`).
Also fixed on the way: `sidecars/gen.py` crashed on every task without an `environment/docker-compose.yaml`.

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
