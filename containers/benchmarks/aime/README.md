# aime

**Status:** Released ✓ — sample trajectory: [`tests/fixtures/aime-0-claude-code.traces.jsonl`](../../tests/fixtures/aime-0-claude-code.traces.jsonl)


American Invitational Mathematics Examination

## At a glance

| Field | Value |
|-------|-------|
| Tasks | 90 |
| Environment | shared-env |
| Internet required | false |
| Released | yes |
| Upstream | [https://huggingface.co/datasets/AI-MO/aimo-validation-aime](https://huggingface.co/datasets/AI-MO/aimo-validation-aime) |
| Paper | — |
| Dataset revision | `13f9e12f613e720c2a2b2f345dd04b998a29494d` |
| Canonical gateway | `bifrost` |
| Canonical model | `openai/azure/gpt-5.4` |
| Canonical agent | `claude-code` |

## What the agent sees

The agent receives a task of the form: "Solve the following problem. Reason step by step, create the file /home/agent/answer.txt, and put your final answer there. Your answer should be a single integer from 0 to 999 inclusive." The problem text is read from `/tasks/$EVAL_TASK_ID/problem.txt` and passed in via the `TASK` environment variable.

The image ships `python3` with its standard library (`math`, `fractions`, `itertools`, ...) and no other packages, as the [Harbor AIME environment](https://github.com/laude-institute/harbor-datasets/tree/main/datasets/aime) does, so every agent can check its arithmetic the same way. Without it, agents hit `python3: command not found` on 39-79% of tasks and fell back to `node`, `perl` or mental arithmetic, whichever they tried next ([#825](https://github.com/Exgentic/eval-containers/issues/825)).

## How it's graded

The image replaces the shared exact-match `/grade.sh` with its own, defined in the `Dockerfile`: it strips all whitespace from `/home/agent/answer.txt` and scores 1 when what is left is all digits and equals `/tasks/$EVAL_TASK_ID/answer.txt` as a base-10 integer (so `042` matches `42`). A missing `answer.txt` scores 0.

## Files

- `Dockerfile` — builds the benchmark base image (tasks data + verifier).
- `compose.yaml` — compose-mode deployment artifact (`include:` shared base + aime overrides).
- single — the standalone bundle, rendered from the generic `core/standalone.Dockerfile` (no per-benchmark file).
- k8s — the shared chart `benchmarks/_chart`, selected with `--set benchmark=aime` (no per-benchmark file; aime has no bespoke topology).
- `README.md` — this file.

Lean-base build args (for CI to rebuild via `core/combination.Dockerfile`): `BENCHMARK_IMAGE`, `AGENT_IMAGE`, `AGENT_VERSION`.

## Running — three deployment surfaces

| Mode | File | Invocation |
|------|------|------------|
| **single** | `core/standalone.Dockerfile` (the standalone bundle) | `docker run -e OPENAI_API_KEY=… -e OPENAI_API_BASE=… <image>-standalone` |
| **compose** | `compose.yaml` | `docker compose -f benchmarks/aime/compose.yaml up` |
| **k8s** | shared chart | `helm template aime benchmarks/_chart --set benchmark=aime \| kubectl apply -f -` (needs `eval-secrets`) |

```bash
# Single mode — just docker run
docker run --rm \
  -e OPENAI_API_KEY="$OPENAI_API_KEY" -e OPENAI_API_BASE="$OPENAI_API_BASE" \
  -e EVAL_TASK_ID=0 \
  -v "$PWD/output/aime/claude-code/no-model/first/0:/output" \
  ghcr.io/exgentic/evals/aime--claude-code:latest

# Compose mode
OPENAI_API_KEY=… OPENAI_API_BASE=… \
  docker compose -f benchmarks/aime/compose.yaml up

# k8s mode (cluster Secret first, one-time)
kubectl create secret generic eval-secrets \
  --from-literal=OPENAI_API_KEY="$OPENAI_API_KEY" \
  --from-literal=OPENAI_API_BASE="$OPENAI_API_BASE"
helm template aime benchmarks/_chart --set benchmark=aime | kubectl apply -f -
```

## Different task

Per rule 24c, `compose.yaml` parameterizes task via `${TASK_ID:-0}`:

```bash
TASK_ID=42 docker compose -f benchmarks/aime/compose.yaml up
```

For k8s, the task is a Helm value:

```bash
helm template aime benchmarks/_chart --set benchmark=aime --set task=42 | kubectl apply -f -
```

## Build args

To rebuild the eval image from source (instead of pulling):

```bash
docker build -f core/combination.Dockerfile \
  --build-arg BENCHMARK_IMAGE=ghcr.io/exgentic/benchmarks/aime:latest \
  --build-arg AGENT_IMAGE=ghcr.io/exgentic/agents/claude-code:latest \
  --build-arg AGENT_VERSION=2.1.0 \
  --build-arg MODEL_IMAGE=ghcr.io/exgentic/models/bifrost:latest \
  -t ghcr.io/exgentic/evals/aime--claude-code:latest .
```
