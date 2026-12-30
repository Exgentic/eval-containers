# The Helm chart

*Concept · for operators · derives from [`.agents/benchmarks/RULES.md`](../../.agents/benchmarks/RULES.md) rules 24/29, [`.agents/src/RULES.md`](../../.agents/src/RULES.md).*

In `job` mode, every benchmark deploys through **one shared Helm chart**,
`containers/benchmarks/_chart`. A benchmark is selected by name (`--set benchmark=<x>`);
the chart renders the runner Job with an otelcol sidecar, plus a gateway sidecar
when `--gateway` asks for one. A benchmark with bespoke
topology adds an optional preset file inside the chart — standard benchmarks
contribute nothing, so the published chart is self-contained.

```
containers/benchmarks/
  _chart/                 # the one chart — pod shape, defined once
    Chart.yaml
    values.yaml           # defaults for every benchmark
    presets/              # optional per-benchmark topology, bundled in the chart
      osworld-verified.yaml  # adds sidecars/Deployments via composition hooks
      tau-bench.yaml
    templates/job.yaml
  aime/                   # standard benchmark — no preset; just --set benchmark=aime
```

## Why one chart

The k8s deploy needs three things at once: **reuse** (one pod shape for ~100
benchmarks), **composition** (a few benchmarks add bespoke sidecars), and
**per-run variables** (agent / task / model). Helm is the standard engine that
does all three, and it is first-class on OpenShift. (The previous per-benchmark
Kustomize overlays did reuse + composition but couldn't interpolate variables.)

## What a benchmark overrides

Most benchmarks override nothing — naming one with `--set benchmark=aime` is
enough, and the chart's `values.yaml` supplies everything else (image tags,
resources, timeout). The per-run axes — agent, task, model — arrive at deploy
time via `--set` (or the CLI). The bespoke benchmarks (osworld-verified, tau-bench,
visualwebarena, webarena) ship a `presets/<name>.yaml` in the chart that adds
sidecars/Deployments through composition hooks (`initContainers`,
`runnerExtraEnv`, `extraManifests`, …); the chart overlays it automatically when
that benchmark is selected. A native-harness benchmark's preset also pins
`agent: native` — its own harness is its only agent.

A benchmark built in another repository, which calls `release-images.yml`,
can't add a preset, since the chart is published from here. Its image declares
its runner's CPU and memory limits, its timeout and its pod-deadline grace as
labels instead ([rules 24n–24o](../../.agents/benchmarks/RULES.md)), which the
index carries. A launcher that reads the index sets them as that benchmark's
`resources.limits.cpu`, `resources.limits.memory`, `timeout` and `deadlineGrace`,
so a run's own `memoryOverride` or `timeoutOverride` still wins.

Full field list: [Chart values reference](../reference/chart-values.md).

## Rendering it

```bash
helm template aime containers/benchmarks/_chart --set benchmark=aime \
  --set agent=claude-code --set task=0 | kubectl apply -f -
```

The `eval-containers run … --mode job` command builds exactly this, mapping each
flag to a `--set`. Platform settings (registry, service account, affinity) layer
in as a second values file via `--overlay` — see
[Deploy on Kubernetes](../guides/deploy-on-kubernetes.md).

## No drift

One chart can't drift from itself — there is no `_base` to keep in sync. CI
renders every benchmark through `helm template --set benchmark=<x> | kubeconform`
(`tests/helm.rs`) so a broken chart or preset fails the build.
