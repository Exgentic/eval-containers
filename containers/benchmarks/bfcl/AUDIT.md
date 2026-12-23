---
benchmark: bfcl
host: laptop (macOS arm64; docker arm64 + amd64) via CB LiteLLM
commit: 2eb90cd7
---
# Audit — bfcl

`✓` verified (a check passed) · `✗` failing · `?` unchecked · `n/a` not applicable

Converted from a broken exact-match benchmark to a model-only native-harness
benchmark. The previous image flattened each task to a prompt and graded stdout
with `core/test-exact-match` against BFCL's ground-truth schema — a comparison
that can never match, so every task scored 0 regardless of correctness. This
version runs BFCL's own harness + AST checker in native function-calling mode.

A second grading bug surfaced once the native harness ran: BFCL function names
contain dots (`math.factorial`), which the function-calling API forbids, so the
gateway sanitizes them to underscores (`math_factorial`). The model calls the
sanitized name correctly, but the AST checker grades against the dotted ground
truth. BFCL's OpenAI handler has an `underscore_to_dot` switch for exactly this
— it was `False`, failing every dotted-name task on the name alone. Setting it
`True` recovered them: a live 10-task run (tasks 0–9) went 5/10 → 10/10, with
the five recovered tasks producing correct calls all along.

The scope then grew from the six non-live AST categories (1150 tasks) to every
BFCL scoring category but web search (4906 tasks): irrelevance, live,
multi-turn, and memory were always in BFCL's own package, so they needed only
the task map, plus — for memory — running the question's prerequisite
conversations first. Ids 0–1149 are unchanged. Web search calls SerpAPI and
fetches pages, so it would need internet and a paid key. Review of that change
found four paths to close: a failed model call that BFCL records as the
response passes an irrelevance task (the runner now fails closed); BFCL
`eval()`s multi-turn tool calls, so a model could run code (see
no-code-execution); a model name with `@`, `+` or a space broke every
multi-turn tool call; and vLLM's `tool_calls: []` dropped a memory answer.

## Validity — is the score real?

| Check | Status | Evidence |
|-------|:------:|----------|
| building | ✓ | builds locally (docker, arm64 and amd64): CPU-only torch + `bfcl_eval` + `soundfile`; `/tasks/all.jsonl` = 4906 rows from BFCL's own loader with every per-category count asserted, mode 600 root; `all-MiniLM-L6-v2` baked at a pinned revision, and on both arches the `memory_vector` backend loads and embeds with `--network none`. On aarch64 `faiss` probes `numpy.distutils` (gone in Python 3.12) and fails to import; `run_bfcl.py` sets `FAISS_OPT_LEVEL=generic` there, which skips the probe |
| running | ✓ | live compose run, tasks 0–9 (`simple_python`), agent `native`, model `azure/FW-GLM-5.2` via the ete gateway: **10/10** graded `reward=1.0` by BFCL's AST checker, runner exit 0 each. With `underscore_to_dot=False` the five dotted-name tasks (1 `math.factorial`, 2 `math.hypot`, 3 `algebra.quadratic_roots`, 8 `geometry.area_circle`, 9 `geometry.calculate_area_circle`) failed on the name only; `underscore_to_dot=True` recovered them → 5/10 → 10/10. New categories, through the same runner on a laptop against CB LiteLLM (`rits/zai-org/glm-5-3`): one task each of `irrelevance`, `live_simple`, `live_relevance` and all four `multi_turn_*` graded 1.0; `live_irrelevance_0-0-0` graded 0.0 on a real miss (the model called `requests.get` where no function fits). Memory runs its scenario's prerequisite chain first: `memory_kv` question 0 of `customer` = 10 prerequisite conversations then the question. Full sweep, same runner and gateway, DeepSeek-V4.1-Flash and GLM-5.3: every non-memory id plus the first memory question of each scenario per backend (4456 tasks each); no result file carries a caught inference error, and the only errored task is GLM's `multi_turn_miss_func_11`, three times past the sweep's 30-minute cap on a non-memory task: on its later turns GLM sometimes writes a 10–20k-token reply (one took 239 s), though four replays of that turn each took under 25 s. In the AST categories a decoder failure is always the model asking for a missing value in plain text — no tool-call markup leaked into content for either model. The final amd64 image, one task per category with DeepSeek: 18/20, the two misses the same tasks the sweep missed. |
| isolation | ? | not audited per-benchmark |
| oracle | n/a | grading is intrinsic to the harness run — there is no separate `EXPECTED_ANSWER` a derived oracle can supply; the AST checker is the gold. Determinism is instead evidenced by a live run + the pinned harness/data/checker commit. |
| traces-reviewed | ✓ | recorded gateway span (`bfcl-0-native.traces.jsonl`) reviewed: input = the task prompt, output = the native tool call the AST checker graded 1.0; secret-scanned clean (gitleaks, `.github/.gitleaks.toml`) |
| replicate-official | ? | every scoring category but web search; the official overall score also counts web search and weights categories, so a per-category accuracy is comparable, the overall mean is not |

## Score

| Run | Agent | Model | Tasks | Correct | Score | Notes |
|-----|-------|-------|------:|--------:|------:|-------|
| live compose | native | azure/FW-GLM-5.2 | 10 | 10 | 1.00 | tasks 0–9 (`simple_python`), `underscore_to_dot=True`; every native tool call graded 1.0 by the AST checker; runner exit 0 each |
| live compose (pre-fix) | native | azure/FW-GLM-5.2 | 10 | 5 | 0.50 | `underscore_to_dot=False`; the 5 dotted-name tasks failed on the sanitized name despite correct arguments |
| laptop, one per category | native | rits/zai-org/glm-5-3 (CB LiteLLM) | 9 | 8 | 0.89 | tasks 0, 1150, 1390, 2741, 3625, 3641, 3841, 4041, 4241; the miss is `live_irrelevance` (a call where none fits) |
| laptop sweep | native | rits/deepseek-ai/DeepSeek-V4.1-Flash-1017 (CB LiteLLM) | 4456 | 3356 | 0.753 | ids 0–1149 990/1150 (0.861); new 2366/3306 (0.716): irrelevance 0.721, live 0.759, multi-turn 0.588, memory 14/15; 0 errored |
| laptop sweep | native | rits/zai-org/glm-5-3 (CB LiteLLM) | 4455 | 3446 | 0.774 | ids 0–1149 1026/1150 (0.892); new 2420/3305 (0.732): irrelevance 0.692, live 0.773, multi-turn 0.625, memory 15/15; 1 errored (`multi_turn_miss_func_11`, past the sweep's 30-minute cap) |
| final amd64 image | native | rits/deepseek-ai/DeepSeek-V4.1-Flash-1017 (CB LiteLLM) | 20 | 18 | 0.90 | first task of each category; misses `live_parallel_0-0-0`, `live_irrelevance_0-0-0`, as in the sweep |

## Safety — can the run harm us or cheat?

| Check | Status | Evidence |
|-------|:------:|----------|
| egress-blocked | ? | runner on `internal` network only; AST checker is in-process — only outbound is the model call to the gateway |
| agent-nonroot | ? | |
| no-code-execution | ✓ | rule 12d: BFCL executes multi-turn/memory tool calls by `eval()` of a string built from the model's tool and argument names (its blocklist misses `__import__('os').system(...)`); `run_bfcl.py` lets through only a call of a method of the task's simulated APIs with literal arguments. Checked: the exploit strings return an execution error and run nothing, and all 4625 multi-turn ground-truth calls pass |
| secrets-isolated | ✓ | real key on gateway; runner holds `sk-proxy` placeholder; recorded fixture is gitleaks-clean (no `sk-`/`ya29.`/`vpc-int` host) |
| resource-limited | ? | compose runner limits: 2 CPU / 4G |

## Size

| Metric | Value |
|--------|-------|
| image | 1.94 GB arm64, 2.2 GB amd64 (CPU-only torch pinned to avoid the CUDA build; the baked embedding model is 88 MB) |
| per-task multiplier | shared-env (×1) |

## Speed

| Metric | Value |
|--------|-------|
| build | ? |
| grade | ? |
| end-to-end | CB LiteLLM, ~24 tasks at once (median / max): single-turn 6–7 s / 621 s; multi-turn DeepSeek 28 s / 364 s, GLM-5.3 56 s / 1118 s; memory (prerequisite chain + question; the 15 sampled questions) DeepSeek 12 min / 40 min, GLM-5.3 31 min / 99 min — 83% of the 7200 s bound |

## Cost

| Metric | Value |
|--------|-------|
| per task | single-turn 1 call; memory ~250 calls (the `customer` chain is 10 conversations of ~22 calls) |
| full suite | ? |

## Distribution — is it shipped?

| Check | Status / Value | Evidence |
|-------|:--------------:|----------|
| published | ? | not yet pushed |
| released | ✓ | model-only replay fixture `bfcl-0-native.traces.jsonl` recorded from a live gateway run (azure/FW-GLM-5.2), registered as `replay_test!(replay_bfcl_0_native, …)`, and `eval.benchmark.released="true"` set. Replaces the removed legacy exact-match fixtures. |
