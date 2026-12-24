# Attribution

This image contains the harness, simulated tools and tasks of AutomationBench, installed as its Python package.

- **Source:** code https://github.com/zapier/AutomationBench; paper https://arxiv.org/abs/2604.18934
- **Authors:** Daniel Shepard, Robin Salimans (Zapier, Inc.).
- **Version:** `ARG BENCHMARK_VERSION=4a8e1061254004d9dac807054eed33fad7d1ff14` (set in the Dockerfile, also `LABEL eval.benchmark.data_revision="${BENCHMARK_VERSION}"`); `verifiers==0.2.1` (set in the Dockerfile).
- **License:** Code: MIT; full text in `LICENSE`.
- **Changes:** The package is installed unchanged from the pinned commit with pip. The 600 public tasks (six domains, upstream's order, no shuffle) are listed by name in `/tasks/all.jsonl` as `{id, task_name}`, mapping a sequential id to the upstream task name; no task text is copied or edited. `run_automationbench.py` runs upstream's `auto-bench` CLI for one task against the fleet gateway (`--api chat_completions`, `--domains public`, `--max-steps 50` by default, `--max-concurrent 1`) and writes its exported `score` as the reward.
