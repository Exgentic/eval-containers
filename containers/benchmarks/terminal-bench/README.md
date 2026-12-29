# terminal-bench

Terminal-Bench 2.1 (Harbor) — terminal tasks, built from upstream source.

## At a glance

| Field | Value |
|-------|-------|
| Tasks | 89 (`tasks/<task>` upstream); 84 published — `excluded.txt` drops 5 that cannot build or need a root agent |
| Environment | per-task |
| Internet required | true (agent, grader and build) |
| Released | no |
| Upstream | [github.com/harbor-framework/terminal-bench-2-1](https://github.com/harbor-framework/terminal-bench-2-1) |
| Leaderboard | [tbench.ai/leaderboard/terminal-bench/2.1](https://www.tbench.ai/leaderboard/terminal-bench/2.1) |

## What the agent sees

Each task is a terminal environment plus an instruction. The instruction is the
task's `instruction.md`, copied to `/task/instruction.md` and passed to the agent
via the `TASK` env var. The agent works in `/app` (the env's workdir) and must
modify files in place.

The agent runs as uid 1002 with no sudo, where upstream's agent is root. Beyond
`/app` it can write the global Python dirs, and, for the few tasks whose grader
runs what the agent installed (#827), exactly that: an agent-owned placeholder
`/usr/local/bin/pmars`, `povray`, `sqlite3` or `Rscript` to copy its build over,
or (mcmc-sampling-stan) R's site library. `/usr/local/bin` itself stays root's.
Those five tasks' instructions end with one added note naming that place, since
the root grader runs without the agent's PATH or environment. caffe-cifar-10's
gets one too: its grader runs the agent's Caffe build as root, so the build must
load the libraries the agent installed without its `LD_LIBRARY_PATH`.

The agent has the internet: some tasks need it to solve (build-cython-ext
clones `github.com/SPOCKnots/pyknotid`, #425). Upstream's tests and solutions
are public as well, in the terminal-bench repositories on GitHub, the
`harborframework/terminal-bench-2.*` datasets on Hugging Face and their
mirrors, and agents download them (#826). Nothing in the image stops that, and
no deny-list would, given the mirrors; that takes an egress allowlist, through
the planned egress gateway (#863, #780).

In path-tracing and path-tracing-reverse the tests grade against a file in `/app`
(`image.ppm`, and what `mystery` renders), so there `/app` is root's, writable by
the agent's group but sticky, and that file is root's, as are the two empty
`original.ppm` and `image2.ppm` that path-tracing-reverse's test copies its
renders to. The agent can read and run the reference and add its own files, but
cannot replace or link over those (#843). That holds only while the agent works:
the tests then run its program as root in a `chroot`, as upstream's do, and a
program written to leave the jail, or to leave a symlink to the reference in it,
still scores 1.

## How it's graded

`/grade.sh` runs the task's upstream `tests/test.sh` (which downloads uv and
pytest and runs `tests/test_outputs.py`, writing `1`/`0` to
`/logs/verifier/reward.txt`). The test harness lives in a **root-only** `/tests`
(chmod 700) and no solution is baked, so the image gives the agent neither
(benchmarks/RULES.md rule 9 / eval integrity); the public copies above are
another matter.

Upstream scores a trial that found the solution on the internet 0
([Leaderboard Integrity Update](https://www.tbench.ai/news/leaderboard-integrity-update)),
and so does `/grade.sh` when it can tell. Upstream marks its tests and solutions
with one canary line, `terminal-bench-canary GUID 26b5c67b-…` (`sandbox-canary`
in four solutions); when the edge's record of the agent's model calls
(`/output/model/calls.jsonl.zst`), which holds everything the model read,
contains it, the reward is 0. The bare GUID alone does not count: other files
carry it too, such as harbor's sources, which the terminus-2 agent installs.
`answer-check.txt`, beside `test.log` in
`/output/task/verifier/`, says what the check found:

- `leaked: … reward R, scored 0` — the canary reached the model, or the model
  wrote it itself; `R` is what the tests gave, and `test.log` and `ctrf.json`
  still show them.
- `clean: …` — the record holds no canary.
- `not checked: …` — there is no record (no model call was made, or an
  oracle run), the edge truncated part of it (an exchange past
  `EDGE_MAX_RECORD_BYTES` keeps only its head), or the task itself hands the
  agent files that carry the canary (custom-memory-heap-crash,
  llm-inference-batching-scheduler, break-filter-js-from-html). The build finds
  these by searching the task env, before the tests are added.
- `error: …` — the record is there but the edge could not read it. The attempt
  is errored, so it is retried and never counted as a score.

A clean check does not mean no answer was seen. It misses whatever reaches the
model without the canary: a grep hit inside a solution (crack-7z-hash), part of
a file shown without its header (a terminal screen holding only the end of a
long output), an expected value quoted in a README, all of headless-terminal
(the one task whose tests and solution carry no canary), and a model that knows
the answer already. It also misses a solution or test the agent fetches and runs
without showing the model (`curl …/solve.sh | bash`).

Three tasks' tests read a git repository the agent worked in
(git-leak-recovery, merge-diff-arc-agi-task, sanitize-git-repo). Git refuses,
as root, a repository the agent owns, and trusting it would run the agent's own
repository config as root, so the grader, and the oracle's gold, run git on it
as the agent (#842). As upstream's do, these tests trust what git reports, so
the repository's own state (a textconv or clean filter, an assume-unchanged
bit, a replace ref) can hide a change from them.

Two environment details match upstream's Docker environment, because tests depend
on them (#843). `/tmp` is the container's own filesystem on every surface, not a
mount, so a test can `rename(2)` between `/app` and `/tmp` (path-tracing-reverse
does). The path-tracing tests run the program under `chroot`, which needs
`SYS_CHROOT`. Docker grants it by default, and so does containerd. Under CRI-O
(OpenShift), the chart adds it for those two tasks only when the platform lists it
in `allowedCapabilities`. Without it, the grader does not run their tests: the
attempt is recorded as errored (`verifier did not run`), not as a model's 0. It
has still spent its whole agent phase, and a repeated run retries it, so leave
those two tasks out of a run there. The agent's uid holds no capabilities either way
([platform postures](../../../docs/reference/platform-postures.md)).

The `/tmp` change applies to all 89 tasks. `/tmp` used to be a 1 GiB in-memory
mount; now it counts against the runner's `ephemeral-storage` limit (10 GiB). A
task that writes heavily to `/tmp` can therefore score differently than in runs
made before #843.

## Per-task build (built from source)

No per-task upstream images exist, and each task ships its own
`environment/Dockerfile` (heterogeneous base + setup). So `build.sh` builds each
per-task image in two steps (benchmarks/RULES.md 24g):

1. build the task's **own** `environment/Dockerfile` → the task env;
2. overlay our eval pipeline (`Dockerfile`, `FROM ${TASK_BASE}`) → instruction,
   root-only tests, grader, entrypoint.

Both steps use the upstream task dir at the pinned `TBENCH_REF` (in `build.sh`):
step 1 from a scratch checkout, so a task env can be patched before it builds
(`fix-git`'s clone of a deleted repo is pointed at a mirror, #770; the
transformers pin of `mteb-leaderboard`, `mteb-retrieve` and `hf-model-inference`
is lifted to 5.10.4 for CVE-2026-5241, which cluster admission blocks, and the
frozen `debian:13.0-slim` base of `winning-avg-corewars` and `build-pmars` is
upgraded to current packages; `break-filter-js-from-html` and
`filter-js-from-html` purge the samba libraries that chromium's recommends pull
in, since cluster admission blocks their libldb2), step 2
directly from the builder.

## Oracle

`solution.sh` fetches **this task's** upstream `solution/solve.sh` at `TBENCH_REF`
and runs it in `/app`. It is fetched fresh at oracle run time — never baked into
the agent image. Verify:

```bash
eval-containers oracle terminal-bench --task-id build-cython-ext --local
```

## Files

- `Dockerfile` — the eval overlay (`FROM ${TASK_BASE}`); not built directly, see `build.sh`
- `build.sh` — the two-step per-task build (task env → overlay)
- `solution.sh` — oracle gold (fetches the per-task upstream `solve.sh`)
- single — the standalone bundle, rendered from the generic `core/standalone.Dockerfile` with the `eval-base` build context = `evals/terminal-bench-<task>--<agent>:latest` (no per-benchmark file)
- `compose.yaml` — compose file for `eval-containers run terminal-bench`
- `README.md` — this file
