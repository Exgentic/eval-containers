# bfcl

**Status:** Released — model-only native-harness benchmark; a live-run replay fixture (`bfcl-0-native`, azure/FW-GLM-5.2) is recorded and replay-tested (see AUDIT.md).

Berkeley Function Calling Leaderboard — native function-calling, graded by BFCL's own checkers.

## At a glance

| Field | Value |
|-------|-------|
| Tasks | 4906 |
| Environment | shared-env |
| Internet required | false |
| Released | no |
| Upstream | [https://github.com/ShishirPatil/gorilla](https://github.com/ShishirPatil/gorilla) |
| Paper | [paper](https://arxiv.org/abs/2406.06840) |
| Dataset revision | pinned by `BENCHMARK_VERSION` (harness + data + checker from one commit) |

## What this is

BFCL grades a function call by **AST-checking the model's tool call against a
list of acceptable argument values** — not by string-matching printed text.
This image runs BFCL's own harness and checkers for one task, in native
function-calling mode, with the model served through the fleet gateway. The
request carries `tools` and the grade reads the returned `tool_calls`, so the
serving stack's tool-call parser is on the graded path.

It is a **model-only** benchmark (like `automationbench`): the harness is the
agent scaffold. There is no separate agent phase, no user simulator, and no
bridge.

Scope is every BFCL scoring category except web search — 4906 tasks, in
upstream's order, so ids 0–1149 are the six non-live AST categories they
always were:

| Ids | Categories | Tasks | Graded by |
|-----|-----------|------:|-----------|
| 0–1149 | `simple_python`, `simple_java`, `simple_javascript`, `multiple`, `parallel`, `parallel_multiple` | 1150 | AST checker |
| 1150–1389 | `irrelevance` | 240 | passes when the model makes no call |
| 1390–2740 | `live_simple`, `live_multiple`, `live_parallel`, `live_parallel_multiple` | 1351 | AST checker, user-contributed functions |
| 2741–3640 | `live_irrelevance`, `live_relevance` | 900 | no call / at least one call |
| 3641–4440 | `multi_turn_base`, `multi_turn_miss_func`, `multi_turn_miss_param`, `multi_turn_long_context` | 800 | state and response checks against BFCL's in-process simulated APIs |
| 4441–4905 | `memory_kv`, `memory_vector`, `memory_rec_sum` | 465 | answer match, after the scenario's prerequisite conversations |

Excluded: `web_search_base` and `web_search_no_snippet` call SerpAPI and fetch
pages, so they need internet and a paid key; `format_sensitivity` does not
apply to function-calling models and is not scored. A memory task replays its
scenario's 5–10 prerequisite conversations first (BFCL's `depends_on`), so it
costs several times the model calls of the question alone.

## What the model sees

The runner resolves `EVAL_TASK_ID` → `(category, bfcl_id)` from the build-time
map `/tasks/all.jsonl` (root-only, §5), then hands BFCL that single task. BFCL
builds the function-calling request from the task's question and function
definitions and sends it to the gateway. The task id is never exposed to a
scrubbed agent — the runner holds it.

## How it's graded

`run_bfcl.py` drives BFCL in-process:

1. It registers a runtime `ModelConfig` for the gateway handle so BFCL's
   OpenAI-compatible handler (function-calling mode) points at
   `OPENAI_BASE_URL`. BFCL refuses any unregistered `--model`; the gateway
   handle is injected rather than editing the installed package.
2. It writes `test_case_ids_to_generate.json` for the one task — plus, for a
   memory task, the prerequisite conversations it depends on — and runs
   generation in `--run-ids` mode.
3. It runs BFCL's evaluation in partial-eval mode: the category's checker
   grades the model's output against the ground truth and writes a
   per-category score file.

The reward is that category's `accuracy` — for a single task, `0.0` or `1.0`
(the checker's own verdict). Any failure is fail-closed to `0`, including a
model call that raised or ended in `error` or `content_filter`: BFCL records it
as the response and its relevance checker would pass it, so the runner exits
non-zero instead and the task reads as errored, not passed. That includes a 400, which may be the gateway refusing
a parameter as well as the model's context overflowing.

Multi-turn and memory tasks run the model's tool calls against BFCL's simulated
APIs, which BFCL does by `eval()` of the call. The runner lets through only a
plain call of a method of those APIs with literal arguments (rule 12d);
anything else comes back to the model as an execution error. As upstream, any
method of the task's APIs runs, a `miss_func` tool not yet offered included.

## License

*Assessed 2026-12-22. Not legal advice.*

| | |
|---|---|
| Dataset | Apache-2.0, not gated — [dataset card](https://huggingface.co/datasets/gorilla-llm/Berkeley-Function-Calling-Leaderboard) ("All the models, and data used to train the models are released under Apache 2.0"). The image installs the copy bundled in `bfcl_eval` at the pinned commit, under the repository's Apache-2.0 [LICENSE](https://github.com/ShishirPatil/gorilla/blob/6ea57973c7a6097fd7c5915698c54c17c5b1b6c8/LICENSE) |
| Code | Apache-2.0 — the same [LICENSE](https://github.com/ShishirPatil/gorilla/blob/6ea57973c7a6097fd7c5915698c54c17c5b1b6c8/LICENSE) (harness, checkers, simulated multi-turn APIs) |
| Embedding model | `sentence-transformers/all-MiniLM-L6-v2`, Apache-2.0 — [model card](https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2), baked at revision `1110a243` for `memory_vector` |
| Creators' country | US — Gorilla LLM, UC Berkeley ("Gorilla is an open source effort from UC Berkeley", dataset card) |
| Extra terms | None stated: no gate, no canary string. The live categories are real queries and function documents sent to Gorilla's hosted endpoint (2024-02-26 to 2024-04-01), which the authors filtered and de-identified ("We also replace any sensitive information with generic placeholders", [BFCL V2 post](https://gorilla.cs.berkeley.edu/blogs/12_bfcl_v2_live.html)). Web search, which is not run here, would fetch third-party pages at run time |
| Redistributable | **Yes** (Apache-2.0) |

## Files

- `Dockerfile` — installs BFCL (pinned), builds the task index, bakes the runner
- `run_bfcl.py` — single-task in-process runner (generation + evaluation)
- `compose.yaml` — compose file for `eval-containers run bfcl` (extends the shared `compose/runner-native.yaml`)
- `README.md` — this file
