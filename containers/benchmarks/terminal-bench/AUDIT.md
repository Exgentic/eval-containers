---
benchmark: terminal-bench
host: local podman+Rosetta
commit: 8be773e
---
# Audit — terminal-bench (Harbor 2.1)

`✓` verified (a check passed) · `✗` failing · `?` unchecked · `n/a` not applicable

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | built on Rosetta (`podman build --platform linux/amd64`) via `build.sh` (env from the task's `environment/Dockerfile` + overlay) for build-cython-ext, break-filter-js-from-html, bn-fit-modify |
| running | ? | not run with a live agent (oracle only) |
| isolation | ✗ | in the image: gold solution not baked (fetched fresh by `solution.sh`); tests root-only (`/tests` = 700); `/task` holds only `instruction.md`; the task id is excluded from the agent env (framework `env -i`, rule 7); path-tracing and path-tracing-reverse grade against `/app/image.ppm` and `/app/mystery`, root's 0644/0755 in a root 1775 `/app`, and path-tracing-reverse's test copies its two renders to `/app/original.ppm` and `/app/image2.ppm`, pre-created root's 0644: as uid 1002, cp, mv, chmod and `gcc -o` over the reference and ln or rm over the two render files are refused, and a fake that relied on either (overwriting `mystery`, or linking `image2.ppm` to `original.ppm`) scores 0 where it scored 1 before; the gold written as uid 1002 scores 1 (#843). That covers the agent's session only: the tests run the agent's program as root in a `chroot`, as upstream's do, so a program that leaves the jail, or leaves a symlink to the reference there for root to follow outside it, scores 1 (both reproduced on path-tracing-reverse, the symlink also on path-tracing). But the agent has the internet, and upstream's tests and solutions are public: in 28 recorded runs (five agents, five models) read by hand in #826, 70 passes in 18 runs came after the agent had fetched them, from upstream's repositories and from mirrors. The grader now scores a trial 0 when their canary is in the model record (README, How it's graded). Run over the records of 10 of those runs, the check catches 40 of their 43 such passes and flags no other pass; the three it misses reached the model without the canary |
| oracle | ✓ | gold=1.0 / no-op=0.0 on 3 tasks — `eval-containers oracle terminal-bench --task-id {build-cython-ext,break-filter-js-from-html,bn-fit-modify}` |
| traces-reviewed | ? | no human trajectory review |
| replicate-official | ? | no known-model reproduction of a published score |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ✗ | the agent has the internet by design: `LABEL eval.benchmark.internet="true"` since #425, `compose.yaml` adds the runner to `upstream`, and on k8s no NetworkPolicy selects its pods (rule 24d). Agents reach GitHub, Hugging Face and third-party mirrors of the tasks (#826) |
| agent-nonroot | ✓ | agent runs via the shared runner (`compose/services.yaml`) as `gosu agent`; the TB image adds no agent/root override. Agent-writable beyond `/app`: the global Python dirs (`g+w`), and per task one agent-owned placeholder in `/usr/local/bin` (pmars, povray, sqlite3, Rscript) or R's site library (mcmc-sampling-stan, gid 0 + sticky) — #827; their tests run the agent's build as root, as upstream's do, and their instructions end with a note naming that place. Grading runs git as the agent on the repository the agent owns (git-leak-recovery, merge-diff-arc-agi-task, sanitize-git-repo), never as root — #842 |
| secrets-isolated | ✓ | no secrets in `Dockerfile`/`build.sh` (no `ENV`/`COPY` of credentials); model creds enter via the framework gateway |
| resource-limited | ✓ | `compose.yaml` `deploy.resources.limits` = 2 CPU / 8G and `_chart/presets/terminal-bench.yaml` `resources.limits` = `'2'` / `8Gi` — matching modulo k8s unit syntax (rule 24e; `docker compose config` renders `8589934592` = 8Gi). Both are the MAXIMUM over the 89 `task.toml` `[environment]` blocks at the pinned ref: `memory_mb` 2048/4096/8192 (68/13/8 tasks), `cpus` 1/2/4 (83/3/3 — left at 2, CPU is compressible), `gpus` 0. The preset adds `ephemeral-storage` 10Gi (limit) / 2Gi (request) from `storage_mb`, which is 10240 for all 89 tasks; Compose has no ephemeral-storage concept, so it is k8s-only (as in `presets/deepswe.yaml`). `--set memoryOverride=` still raises memory for a single run. |

## Size

| Metric | Value |
|--------|-------|
| image | per-task; ~hundreds of MB, varies with the task's own `environment/Dockerfile` |
| per-task multiplier | per-task (one image per task) |

## Speed

| Metric | Value |
|--------|-------|
| build | task env (`environment/Dockerfile`) + overlay; varies per task |
| grade | upstream `tests/test.sh` (installs pytest + runs the suite) |
| end-to-end | ~minutes per task on Rosetta (clean build + gold + no-op); varies with the task |

## Cost

| Metric | Value |
|--------|-------|
| per task | ? |
| full suite | ? |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ✗ | not in ghcr.io/exgentic/benchmarks |
| pull size | — | not published (per-task, built from source) |
