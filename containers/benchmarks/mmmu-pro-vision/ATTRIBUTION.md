# Attribution

This image contains the 1,730 test questions of the vision setting (each a screenshot or photo with the question and its options embedded) from MMMU-Pro, and a harness (`core/mmmu-pro-harness`) reproducing its prompts and answer parser.

- **Source:** https://huggingface.co/datasets/MMMU/MMMU_Pro (dataset, config `vision`); https://github.com/MMMU-Benchmark/MMMU/tree/main/mmmu-pro (code); https://arxiv.org/abs/2409.02813 (paper); https://mmmu-benchmark.github.io (leaderboard).
- **Authors:** Xiang Yue, Tianyu Zheng, Yuansheng Ni, Yubo Wang, Kai Zhang, Shengbang Tong, Yuxuan Sun, Botao Yu, Ge Zhang, Huan Sun, Yu Su, Wenhu Chen, Graham Neubig (MMMU-Benchmark).
- **Version:** dataset `ARG BENCHMARK_VERSION=0d7426df4ccb3d8704a992fe6850abee7c262127` (Hugging Face revision of MMMU/MMMU_Pro), set in the Dockerfile; harness protocol from MMMU-Benchmark/MMMU commit `b26bdefc7e5e007962fde8f93b2bb53c99c8d13d`, named in `core/mmmu-pro-harness/run_mmmu_pro.py`.
- **License:** Dataset: Apache-2.0; code: Apache-2.0; full text in `LICENSE`.
- **Changes:** The four test parquet shards of the `vision` config are read into `/tasks/all.jsonl`, one row per question in dataset order, keeping `id`, `subject`, `options` and `answer`. Each screenshot is written byte-for-byte to `/tasks/images/<task>.png` (JPEGs keep their bytes under the `.png` name). The screenshots, options and answers are unchanged. The harness rebuilds upstream's vision prompt and parser; it differs from upstream in seeding the no-answer random guess per question, scoring a failed request 0, sending no system message, and sending each image with its real media type.
