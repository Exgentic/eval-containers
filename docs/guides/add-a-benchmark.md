# Add a benchmark

*Guide · for contributors · the canonical procedure is [`.agents/benchmarks/add-benchmark/SKILL.md`](../../.agents/benchmarks/add-benchmark/SKILL.md).*

Adding a benchmark is governed by doctrine. This page is a map, not a
replacement — follow the skill and the rules it links.

1. **Read the rules** — [`.agents/benchmarks/RULES.md`](../../.agents/benchmarks/RULES.md)
   (what a finished benchmark must be).
2. **Follow the skill** — [`.agents/benchmarks/add-benchmark/SKILL.md`](../../.agents/benchmarks/add-benchmark/SKILL.md)
   (the step-by-step procedure, with a template).
3. **Ship the deploy artifact** — every benchmark needs `compose.yaml` (the
   compose surface; `tests/static/check.rs` enforces it). The single-container
   surface (the standalone bundle) renders from the one generic
   `containers/core/standalone.Dockerfile`, and the k8s surface from the shared
   chart selected with `--set benchmark=<x>` — neither needs a per-benchmark
   file (add a `containers/benchmarks/_chart/presets/<x>.yaml` only for bespoke
   topology). See [Triple-mode](../concepts/triple-mode.md).
4. **Bringing your own harness?** Declare `LABEL eval.benchmark.agent="native"`,
   ship it at `/harness.sh`, extend `compose/runner-native.yaml`, and pin
   `agent: native` in the preset — the benchmark pairs only with the `native`
   agent (`.agents/benchmarks/RULES.md` 12a–12d; `benchmarks/walle` is the model).
5. **Check the license, and ship it with the data** — the skill starts with the
   license check; a benchmark cleared for the public registry is listed in
   `containers/PUBLIC_BENCHMARKS` and carries its license texts and an
   attribution file in the image, at `/licenses/`
   (`.agents/benchmarks/RULES.md` 30–30b).
6. **Open the PR** using the
   [benchmark PR template](../../.github/PULL_REQUEST_TEMPLATE/benchmark.md),
   which lists every required label, env var, and evidence step.

For the conventions that keep images thin and bake files valid, see
[`.agents/delivery/build/SKILL.md`](../../.agents/delivery/build/SKILL.md).
