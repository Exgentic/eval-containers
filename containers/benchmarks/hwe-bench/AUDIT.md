---
benchmark: hwe-bench
host: local docker (macOS, linux/amd64 emulation)
commit: add-hwe-bench
---
# Audit — hwe-bench (pku-liang/hwe-bench, 5 projects / 169 cases)

`✓` verified (a check passed) · `✗` failing · `?` unchecked · `n/a` not applicable

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | per-task PULL + overlay (rule 24g), not a source build: `build.sh` derives the base image ref + repo path from the task id (pure string transform, no dataset lookup), then `docker build --platform linux/amd64` an overlay `FROM ghcr.io/pku-liang/<org>_m_<repo>:pr-<number>` — verified on one case per project. All 5 base-image slugs anonymously pullable from GHCR (HTTP 200) |
| running | ? | not run with a live agent (oracle only) |
| isolation | ✓ | gold not baked into agent space (ships in `/tasks/0/config.json`, root-only `600`; `solution.sh` applies it as root); `/tests` root-only (`700`, `root:root`) holds the grader + the case's self-contained `tb_script`; the task id is excluded from the agent env (framework `env -i`, rule 7); the design repo at `/home/<repo>` is `chown`ed to `agent` |
| oracle | ✓ | gold=1.0 / no-op=0.0 confirmed on **one representative per project — all five** (`eval-containers oracle hwe-bench --task-id <id> --local --platform linux/amd64`): ibex `lowrisc__ibex-2232`, cva6 `openhwgroup__cva6-1482`, caliptra `chipsalliance__caliptra-rtl-963`, rocket-chip `chipsalliance__rocket-chip-3526`, XiangShan `openxiangshan__xiangshan-39`. Gold = the dataset's own `fix_patch`, graded by HWE's own simulation method. ibex independently confirmed at RTL level: buggy base → `TEST: pmp_debug_dm_access ... FAIL`; `+fix_patch` → `... PASS`. All five ids are registered in the oracle `SPECIAL` gate. (Chisel repos rocket-chip/XiangShan elaborate Scala→Verilog via Mill inside `tb_script` before Verilator sim; cva6 uses Spike — all emit the same markers, grader unchanged.) Task ids are **lowercase** (Docker-safe: the id is the per-task image namespace and must survive `docker compose`'s raw `${EVAL_TASK_ID}` interpolation, which YAML can't lowercase); `build.sh` maps the two mixed-case orgs (`lowRISC`, `OpenXiangShan`) back to their HF JSONL filename at build time (`HWE_HF_SLUG`). |
| traces-reviewed | ? | no human trajectory review |
| replicate-official | ? | no known-model reproduction of a published leaderboard score |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ✓ | `compose.yaml` includes the network-isolated shared runner (`compose/services.yaml`; runner on the `internal: true` network only); `LABEL eval.benchmark.internet="false"` — grading is offline (Verilator baked into the base image; no dataset package at run time; `tb_script` is self-contained) |
| agent-nonroot | ✓ | agent runs via the shared runner (`core/runner/process-compose.yaml`) as `gosu agent`; `entrypoint.sh` `chown -R agent:agent /home/<repo>` hands the repo to the agent; the benchmark image adds no agent/root override. On rocket-chip the base set sbt up for root only (`/tools/sbt`, root's ENV), so the agent's `sbt` failed on the root-owned boot lock and fetched everything again online; `agent-sbt.sh` gives anyone but root its own sbt directories and runs the agent's first build at image build, so it builds offline (#959). Checked as uid 1002 in a no-network namespace: `chipsalliance__rocket-chip-2994` `sbt compile` failed on the lock before and passes after, root's `/root` and `/tools` are byte-identical; `chipsalliance__rocket-chip-2018` and `-1656` pin snapshots no repository serves (firrtl; chisel3 3.2-SNAPSHOT), so their plain `sbt compile` fails online too (their tb_scripts build them with a repository override the agent is not given). The agent's sbt runs on its `JAVA_HOME`, else the tools script's JDK, as upstream's does through `BASH_ENV`; 13 rocket-chip tb_scripts build on `/opt/jdk8` where the tools script names 11, so an agent there sets `JAVA_HOME`, as upstream's must, and the sbt 0.13 builds among them are warmed up on Java 8. Still root's alone, as before: the tools script's other PATH entries (Verilator, the RISC-V toolchain, Mill) and Mill's caches, for the 5 Mill-built rocket-chip tasks and XiangShan |
| log4j-patched | ✓ | 11 of 169 bases cache Log4j < 2.17.1 with their sbt/Mill toolchain (rocket-chip 1656, 1878, 2368, 2543, 2621, 2984, 2988, 2994, 3004, 3065 at 2.8.1–2.11.2; XiangShan 739 at 2.11.2): CVE-2021-44228/45046/45105/44832. `patch-log4j.sh` swaps their content for checksum-pinned 2.17.1 at the same paths and rewrites coursier's sidecar sums. It searches the whole filesystem after `agent-sbt.sh`, so the sbt jars that the agent's first build leaves in `/home/agent`, on more rocket-chip bases than these, are patched too. Oracle gate on PR #731 (Actions run 41645327339, `Test affected`): `chipsalliance__rocket-chip-1878` logged 7 jars `2.11.1 -> 2.17.1` (sbt boot + ivy) and graded gold=1 / no-op=0; `openxiangshan__xiangshan-739` logged 2 jars `2.11.2 -> 2.17.1` (coursier) and graded gold=1 / no-op=0. Not yet re-scanned by a vulnerability scanner |
| secrets-isolated | ✓ | no secrets in `Dockerfile`/`build.sh` (no `ENV`/`COPY` of credentials; `build.sh`/Dockerfile only pull the public dataset + base image); model creds enter via the framework gateway (rule 8a) |
| resource-limited | ✓ | sized to upstream's own figures rather than the shared runner default (`cpus: 2` / `2G`), which was too tight for a Verilator/Mill build: upstream's Harbor adapter template (`hwe_bench/harness/harbor/templates/task.toml.j2`) hardcodes `cpus = 4` and `memory_mb = 16384` for **every** one of the 169 cases (the template takes only `instance_id`/`image_name`, so there is no per-task variation to size against). Declared on both surfaces per rule 24e: `compose.yaml`'s `deploy.resources.limits` (4 CPU / 16G) and `presets/hwe-bench.yaml`'s `resources.limits` (`'4'` / 16Gi), with `requests` left at 512Mi so the Kueue reservation does not widen. **Measured** on `lowrisc__ibex-2232` under the new limits (`--cpus=4 --memory=16g`, linux/amd64): the image builds, `nproc` reports 4, `memory.max` is exactly 17179869184 B (16 GiB), and a real `tb_script` Verilator build+sim completes and grades correctly (buggy base -> `TEST: pmp_debug_dm_access ... FAIL`). cgroup `memory.peak` for that grade was only **0.30 GiB** — but ibex is the LIGHTEST of the five projects; the Mill/JVM Chisel-elaboration cases (rocket-chip, XiangShan) that motivate the 16Gi figure are unmeasured there (XiangShan below), as is any live-agent run. So 16Gi remains upstream's declared ceiling, not an observed high-water mark; the measurement confirms the limits are correctly plumbed and non-breaking, not that they are necessary. **XiangShan's JVM heap**: 42 of the 52 XiangShan cases grade with a Mill fork heap past that limit, at 20G to 128G (`-Xmx` in `build.sc`, or its `jvm-xmx` default of 40G; 6 more default to 40G, but their `tb_script` passes `-Djvm-xmx=8G`), and the JVM grows into it instead of collecting. Uncapped, `openxiangshan__xiangshan-1907`'s gold grade (`--memory=12g`, linux/amd64 under Rosetta) committed a 9.5 GiB heap around a 1.2 GiB live set and was OOM-killed; on the cluster it was OOM-killed in all 25 runs since 2026-11-12, at 16, 24 and 32Gi. `grade.sh` caps every grading JVM of a XiangShan case at a quarter of the cgroup limit (`_JAVA_OPTIONS`, the JVM's own container default). The agent phase keeps the repo's own heap, so an agent that runs the build itself can still be OOM-killed. **Measured** by hand, since the oracle sets no memory limit and so never engages the cap: gold with the cap at `--memory=16g --memory-swap=16g` (linux/amd64 under Rosetta) grades 1 on all 51 cases measured; `openxiangshan__xiangshan-1931` is unmeasured (below). In 50 of the 51, no JVM heap passes 2.0 GiB after a GC and `memory.peak` stays at or under 7.1 GiB; 1907 is one (1.4 GiB, 5.7 GiB; no-op 0), and so is `openxiangshan__xiangshan-1395` (OOM-killed in 5 of 25 cluster runs; `memory.peak` 5.1 GiB, against 9.5 GiB uncapped). `openxiangshan__xiangshan-5496` (OOM-killed in 24 of 25 cluster runs; a full-chip `make verilog`) is the tight case: its heap fills the 4 GiB cap (3.7 GiB live after a full GC), Mill and `firtool` take most of the rest, and `memory.peak` is 13.6 GiB; no-op 0. `openxiangshan__xiangshan-1931` (OOM-killed in 7 of 25 cluster runs) is not measured at 16Gi: in its Verilator C++ build, which runs about 60 `cc1plus` at once, the local Docker VM (19.5 GiB) ran out first, with or without the cap (`memory.events` `oom 0`, `oom_kill 1`, the container at 14.2 GiB); with the cap its JVMs commit at most 2.3 GiB of heap. **Disk** (k8s-only; Compose has no portable disk limit): `presets/hwe-bench.yaml` sets `ephemeral-storage` limit 16Gi, request 2Gi, and `helm template x containers/benchmarks/_chart --set benchmark=hwe-bench --set task=x --set ephemeral=true` renders exactly that on the runner. Upstream declares no `storage_mb`, and Harbor sets no disk limit without one. Before the preset set it, the pod took the namespace LimitRange default (4Gi on exgentic-ns), and every eviction marker read said "Pod ephemeral local storage usage exceeds the total limit of containers 4Gi." That covers 16 tasks across agents, among them pi run `20261218-223550-89fc` `lowrisc__ibex-1469` (a fusesoc + Verilator build of simple_system) and `20261219-095557-5eb1` `openhwgroup__cva6-2916` (a cva6 testharness build plus a 2,497,037,863-byte VCD). 16Gi is about 4x the largest case seen, not a measured peak, and stays well under a node's spare disk (73–93G free), which a runaway simulation would otherwise fill: one writes its trace at about 51 MB/s. Runs `20260922-173534-0482` and `20260927-140012-a604` (86 ibex/cva6/caliptra tasks each) used 40Gi with no `out_of_disk` task. No size between 4Gi and 40Gi has been run, no peak has been measured, and the Chisel repos (rocket-chip, XiangShan) were not in those runs |

## Size

| Metric | Value |
|--------|-------|
| base image | per-task; the published `ghcr.io/pku-liang/<org>_m_<repo>:pr-<number>` (design repo at `/home/<repo>` + git + sim toolchain baked in). ibex base ≈ **1.42 GB** uncompressed; the Chisel repos (rocket-chip, XiangShan) carry a Mill/Scala toolchain and are larger |
| per-task image | base + eval overlay (apt `curl python3` + task metadata + `tb_script` + grader); one image per case. Cases in the same project share that project's `:base` layers (35/35/16/31/52 across the 5 projects) |

## Speed

| Metric | Value |
|--------|-------|
| build | per-task PULL of the published base + overlay (apt `curl python3`, fetch the JSONL row, bake); overlay itself ~1 min once the base is cached |
| grade | HWE's own simulation method: reset to base, apply the candidate diff, run `tb_script` (per project: Verilator build+sim; Spike for cva6; Mill Chisel-elaboration → Verilator for the Chisel repos), parse `TEST:` markers; resolved iff every fail-to-pass test PASSES |
| end-to-end | Verilator build+sim ≈ **2–4 min per grade** under amd64 emulation on Apple Silicon (native x86 faster); the Chisel repos are heavier (Mill elaboration adds minutes); oracle (gold + no-op) ≈ 2× that plus the base pull |

## Cost

| Metric | Value |
|--------|-------|
| per task | ? (no live agent run yet) |
| full suite | ? |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ✗ | not in ghcr.io/exgentic/benchmarks |
| released | ✓ | `LABEL eval.benchmark.released="true"` set (rule 21a) — proven end-to-end with a recorded replay fixture: `lowrisc__ibex-2232` × claude-code × `aws/claude-opus-4-8`, real live sweep (not oracle), reward=1/passed=true, recorded to `tests/run/replay/fixtures/hwe-bench-lowrisc__ibex-2232-claude-code.traces.jsonl` and exercised by `replay_hwe_bench_lowrisc_ibex_2232_claude_code` in `tests/run/replay/test.rs` (passes: `cargo test --test replay replay_hwe_bench_lowrisc_ibex_2232_claude_code -- --ignored`) |
| pull size | — | not published (per-task; base pulled from GHCR + overlay) |

## Coverage / status

All five source-buildable projects (169 gradeable cases) ship together, one grader
for all. OpenTitan (245 cases, 59% of the full 417) is permanently dropped —
commercial Synopsys VCS, images not distributed. Of the 172 open-tooling cases, 3
are excluded because their gold fix lives entirely or partly in a git submodule
(`Subproject commit` pointer bump), which the grader cannot score under the
contract that the agent edits only tracked superproject HDL source:
`chipsalliance__rocket-chip-177` (fix is *only* a submodule bump — unsolvable), and
`openxiangshan__xiangshan-2246` / `openxiangshan__xiangshan-2781` (mixed
submodule + source, where the source hunk alone does not pass the failing test —
verified: gold scores 0 under the fixed grader). The remaining 11 mixed
submodule+source cases are kept (source hunk alone resolves the test, gold=1); both
`grade.sh` and `solution.sh` ignore submodule-pointer hunks. Net: 169.

- **Shipped and released:** ibex (35), cva6 (35), caliptra-rtl (16), rocket-chip
  (31), XiangShan (52). One representative per project is oracle-proven and
  registered in the oracle `SPECIAL` gate; `lowrisc__ibex-2232` additionally has
  a real live-agent replay fixture (rule 21a).
