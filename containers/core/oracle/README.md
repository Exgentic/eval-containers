# Oracle — benchmark grading validation

Every task is solvable by a fixed set of commands. The **oracle** runs that gold
solution through the benchmark's **real grader** and asserts it earns full reward
— and that a no-op earns less. This validates benchmark integrity (the grader
accepts a correct solution and rejects a non-solution) using no agent and no
model.

## Run

```bash
eval-containers oracle aime                              # exact-match: default solution
eval-containers oracle aime --task-id 17
eval-containers oracle humaneval --task-id 0             # custom solution.sh
eval-containers oracle aime --local                      # build the image first
```

It resolves the image, auto-discovers the solution, runs the gold + no-op
checks, and prints `PASS`/`FAIL`. The gate over every listed benchmark:

```bash
cargo test --test oracle -- --ignored
```

A repository whose benchmarks are built outside this one
([benchmarks/RULES.md](../../../.agents/benchmarks/RULES.md) 30a) checks every
task of one of them by calling `.github/workflows/nightly-oracle.yml` with
`benchmark` and `code_ref`, against its published `:latest`, or with `local` a
build of the caller's commit. Each check there has 20 minutes, plus twice the
benchmark's `eval.benchmark.deadline_grace` when it declares one, since a check
grades twice; the first past its bound ends its shard.

## The gold solution is supplied by the harness — never in the image

**The gold solution must not live in the artifact the agent runs against.** The
oracle supplies it at run time:

- **Exact-match benchmarks** (most — ~50): nothing to add — the default emits
  `EXPECTED_ANSWER`, the value the grader already holds (and which `env -i`
  strips from the agent). The gate **auto-covers every one of them** (any
  shared-env benchmark using the `test-exact-match` grader). *Example: aime.*
- **Other graders** (run-tests, fuzzy / byte-sensitive match, …): add a
  `containers/benchmarks/<name>/solution.sh` — co-located with the benchmark's `Dockerfile`
  and versioned with it, **mounted** read-only at oracle run time and **never
  `COPY`'d** into the image (a daemon-free test, `oracle_solutions_are_never_baked`,
  enforces that).
  *Example: humaneval* (the grader runs the dataset's tests against the agent's
  completion). Its solution **fetches the dataset's `canonical_solution` fresh**
  and writes it to stdout:

  ```python
  # python3 + urllib + pyarrow (no curl): read the pinned openai_humaneval parquet,
  # take row[EVAL_TASK_ID].canonical_solution, write it to /output/agent/stdout.log
  ```

  The benchmark image ships **no** reference solution; the oracle fetches it as
  root, with network the agent lacks.

## A benchmark with sidecars, or a solution per task

A benchmark whose tasks need another container — a desktop, a site — is run on
its own stack: the oracle starts every service its `compose.yaml` adds to the
shared three, runs the benchmark image as that stack's `runner`, and removes the
stack again, once for the gold run and once for the no-op, because a gold run
changes the sidecar. The sidecar is the published image, not a local build.

Where the gold is one script a task, they go in
`containers/benchmarks/<name>/solutions/`, mounted read-only at
`/oracle-solutions` beside `solution.sh`, which picks the task's own.
*Example: osworld-verified*, whose upstream publishes no reference solutions:
each gold is the actions one passing agent run sent to the desktop, replayed.

## Why it is privileged

The oracle runs the solution **outside** the agent sandbox — as root, with
`/tasks` and network the sandboxed agent (`gosu agent env -i`, `/tasks` `0600`,
no egress) is denied. It is a local integrity check run on a build-capable host
(CI does not build images), never part of a real eval run, and the solution is
never baked into the agent-facing image.

## Extend it

Exact-match benchmarks are covered automatically — nothing to do. For another
grader, add a `containers/benchmarks/<name>/solution.sh` and a row in `SPECIAL`
(`tests/oracle/test.rs`) if it needs a `--task-id`.
