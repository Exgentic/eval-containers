# Attribution

This image contains the 503 multiple-choice questions with their contexts from LongBench v2, and a harness reproducing its 0-shot evaluation protocol.

- **Source:** https://huggingface.co/datasets/zai-org/LongBench-v2 (dataset, `data.json`); https://github.com/THUDM/LongBench (code); https://arxiv.org/abs/2412.15204 (paper); https://longbench2.github.io (leaderboard).
- **Authors:** Yushi Bai, Shangqing Tu, Jiajie Zhang, Hao Peng, Xiaozhi Wang, Xin Lv, Shulin Cao, Jiazheng Xu, Lei Hou, Yuxiao Dong, Jie Tang, Juanzi Li (THU-KEG, Tsinghua University, and Zhipu AI).
- **Version:** dataset `ARG BENCHMARK_VERSION=2b48e494f2c7a2f0af81aae178e05c7e1dde0fe9` (Hugging Face revision of zai-org/LongBench-v2), set in the Dockerfile; protocol from THUDM/LongBench commit `2e00731f8d0bff23dc4325161044d0ed8af94c1e`, named in `materialize.py`, `run_longbench_v2.py` and `README.md`.
- **License:** Dataset: Apache-2.0; code: MIT; full texts in `LICENSE`.
- **Changes:** `materialize.py` fills each question into upstream's `prompts/0shot.txt` verbatim, with the stripped `context`, `question` and `choice_A`–`choice_D` in `pred.py`'s substitution order, and writes `/tasks/all.jsonl` in dataset order (ids `0`–`502`) with the upstream `_id`, the rendered prompt, the gold letter and `domain`, `sub_domain`, `difficulty` and `length`. The text of the contexts, questions and choices is unchanged apart from stripping surrounding whitespace. `run_longbench_v2.py` reimplements `pred.py`'s middle truncation (with tiktoken's gpt-4o encoding for every model), single call and `extract_answer` (copied verbatim); an empty reply scores 0 instead of being skipped, and the `--cot` setting is not reproduced.
