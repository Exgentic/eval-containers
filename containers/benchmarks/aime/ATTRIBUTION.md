# Attribution

This image contains competition problems and their answers from AIMO Validation AIME.

- **Source:** dataset https://huggingface.co/datasets/AI-MO/aimo-validation-aime; problems https://artofproblemsolving.com/wiki/index.php/AIME_Problems_and_Solutions
- **Authors:** Project Numina (AI-MO); Mathematical Association of America (MAA).
- **Version:** `LABEL eval.benchmark.data_revision="13f9e12f613e720c2a2b2f345dd04b998a29494d"` (Hub commit, set in the Dockerfile); data read from `hf://datasets/AI-MO/aimo-validation-aime@~parquet/default/train/0000.parquet` (set in the Dockerfile).
- **License:** Dataset: Apache-2.0; full text in `LICENSE`.
- **Changes:** All 90 rows of the `train` split are kept; `id` (cast to text), `problem` and `answer` (cast to text) are written to `/tasks/all.jsonl`; the `solution` and `url` columns are dropped. The problem text and the answers are unchanged; the prompt that wraps them and the numeric grader are this repository's.
