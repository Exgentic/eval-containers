# Attribution

This image contains math word problems and their final answers from GSM8K (Grade School Math 8K).

- **Source:** dataset https://huggingface.co/datasets/openai/gsm8k; code https://github.com/openai/grade-school-math; paper https://arxiv.org/abs/2110.14168
- **Authors:** Karl Cobbe, Vineet Kosaraju, Mohammad Bavarian, Mark Chen, Heewoo Jun, Lukasz Kaiser, Matthias Plappert, Jerry Tworek, Jacob Hilton, Reiichiro Nakano, Christopher Hesse, John Schulman (OpenAI).
- **Version:** `LABEL eval.benchmark.data_revision="740312add88f781978c0658806c59bc2815b9866"` (Hub commit, set in the Dockerfile); data read from `hf://datasets/openai/gsm8k@~parquet/main/test/0000.parquet` (set in the Dockerfile).
- **License:** Dataset: MIT; full text in `LICENSE`.
- **Changes:** Only the `main` config's `test` split (1,319 problems) is kept; the `train` split and the `socratic` config are not carried. Each row gets a sequential `id` (0-based row number); `question` is kept unchanged as `problem`; `answer` is reduced to the text after the `####` marker, trimmed, with `,` thousands separators removed, dropping the worked reasoning.
