# Attribution

This image contains the public evaluation puzzles from ARC-AGI-2, the Abstraction and Reasoning Corpus for Artificial General Intelligence v2.

- **Source:** dataset https://github.com/arcprize/ARC-AGI-2; papers https://arxiv.org/abs/1911.01547 and https://arxiv.org/abs/2505.11831
- **Authors:** ARC Prize Foundation; François Chollet, Mike Knoop, Gregory Kamradt, Bryan Landers, Henry Pinkard.
- **Version:** `LABEL eval.benchmark.data_revision="f3283f727488ad98fe575ea6a5ac981e4a188e49"` and `COMMIT = "f3283f727488ad98fe575ea6a5ac981e4a188e49"` (both set in the Dockerfile, the latter in its fetch script).
- **License:** Dataset: Apache-2.0; full text in `LICENSE`.
- **Changes:** Only the 120 puzzles in `data/evaluation` are fetched; the training set is not carried. Each puzzle is split into one task per test input (167 tasks): tasks 0–119 are each puzzle's first test input in sorted file-name order, 120–166 the remaining test inputs of the multi-test puzzles; ids are the upstream puzzle id, or `<puzzle>_<k>` for multi-test puzzles. The prompt (`problem`) renders the training pairs and that one test input as space-separated digit grids under "Training Example"/"Test Input" headings; `answer` is that test's output grid as JSON; `task_json` keeps the upstream puzzle JSON unchanged. The grid values are unchanged.
