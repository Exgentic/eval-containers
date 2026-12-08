# Attribution

This image contains the level 1-3 problems (PyTorch reference models), their rendered prompts and the evaluator (`src/kernelbench`) from KernelBench.

- **Source:** https://github.com/ScalingIntelligence/KernelBench (dataset and code); https://arxiv.org/abs/2502.10517 (paper).
- **Authors:** Anne Ouyang, Simon Guo, Simran Arora, Alex L. Zhang, William Hu, Christopher Ré, Azalia Mirhoseini (Scaling Intelligence Lab, Stanford University).
- **Version:** `ARG BENCHMARK_VERSION=423217d9fda91e0c2d67e4a43bf62f96f6d104f1` (ScalingIntelligence/KernelBench commit), set in the Dockerfile and recorded as `LABEL eval.benchmark.data_revision="${BENCHMARK_VERSION}"`.
- **License:** Dataset: MIT; code: MIT; full text in `LICENSE`.
- **Changes:** `build-tasks.py` writes the 250 problems of levels 1-3 to `/tasks/all.jsonl` (level 4, which downloads Hugging Face models at run time, is excluded), one line per task in level and problem-number order, each with the upstream file name as `id`, the reference source unchanged as `reference`, and as `problem` upstream's one-shot CUDA fp32 prompt rendered by its own `get_prompt_for_backend`, followed by an added paragraph saying to write `ModelNew` to `/app/solution.py` and that the reference, CUDA, nvcc and PyTorch are available. The evaluator package `src/kernelbench` is copied unchanged to `/tests/deps`, with stand-in `openai.py` and `litellm.py` modules for its unused LLM-client imports; the rest of the upstream tree is deleted after the build.
