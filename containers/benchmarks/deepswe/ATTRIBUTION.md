# Attribution

This image contains one DeepSWE v1.1 task (instruction and verifier: `test.sh`, `grader.py`, `test.patch`, `config.json`), on top of that task's upstream environment image.

- **Source:** https://github.com/datacurve-ai/deep-swe (dataset `datacurve/deep-swe-1-1`, and code); https://deepswe.datacurve.ai/ (leaderboard); `public.ecr.aws/d3j8x8q7/swe-bench-202605:<ext_id>-v1.1` (base images, named by each task's `task.toml`).
- **Authors:** Datacurve AI Inc.
- **Version:** `REF=0b9fabbb63b9104d678fe965e1632f2dd9eaa2ea` (datacurve-ai/deep-swe commit, v1.1), set in `build.sh`, passed as `ARG DEEPSWE_REF` and recorded as `LABEL eval.benchmark.data_revision="${DEEPSWE_REF}"`; base images pinned by digest in `bases.tsv` (`ref<TAB>sha256:...`, 113 entries).
- **License:** Dataset: Apache-2.0; code: Apache-2.0; full text in `LICENSE`.
- **Changes:** The task's `instruction.md` and `tests/` are copied unchanged from `tasks/<task>/` at the pinned ref (instruction to `/task/instruction.md`, passed as `TASK`; tests root-only at `/tests`); `solution/` is not baked (the oracle fetches it at run time), and the task's `environment/Dockerfile` is not built, upstream's prebuilt image being the base. Grading runs in the agent's container instead of a separate verifier container: `grade.sh` commits any uncommitted work, diffs it against `base_commit` into `model.patch`, hard-resets and cleans the tree, runs upstream's `test.sh` unchanged and copies `reward.json`'s reward into `reward.txt`. For Rust tasks the base's `/root/.rustup` and `/root/.cargo` are moved to `/usr/local` (symlinked back). Task text is unchanged.
