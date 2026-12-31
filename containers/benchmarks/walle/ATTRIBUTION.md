# Attribution

This image contains the JSON-Schema validator test cases (data) from walle, Moonshot AI's JSON-Schema validator.

- **Source:** Dataset: https://github.com/MoonshotAI/walle (corpus under `testdata/validator_cases`).
- **Authors:** Moonshot AI.
- **Version:** MoonshotAI/walle tag v0.1.10, commit `BENCHMARK_VERSION=cc1c6b7dab5496d5184677ecf4c3b95fc1bd1606`, set in the `Dockerfile` (also `LABEL eval.benchmark.data_revision`).
- **License:** Dataset: MIT; full text in `LICENSE`.
- **Changes:** The image fetches `valid.jsonl` and `invalid.jsonl` for all 16 suites under `testdata/validator_cases` at the pinned commit, which gives 395 cases (212 valid, 183 invalid). It writes them to `/tasks/all.jsonl` in suite-name, kind and line order, skipping blank lines. A valid line is kept verbatim as `schema`. For an invalid line, only its inner `schema` string is kept: upstream's `expect` explanation and `unmarshal` flag are dropped. Each row gains `id`, `suite`, `kind`, `expect` (`accept` for valid, `reject` for invalid) and `upstream_id` (`<suite>:<kind>:<line>`). The text of the schemas is unchanged. The probe `run_walle.py` is this repository's own code, not upstream's.
