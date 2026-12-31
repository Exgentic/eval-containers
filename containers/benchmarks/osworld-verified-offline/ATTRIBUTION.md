# Attribution

This image contains the tasks, task files, harness and graders from OSWorld (OSWorld-Verified): Benchmarking Multimodal Agents for Open-Ended Tasks in Real Computer Environments.

- **Source:** Code: https://github.com/xlang-ai/OSWorld (task definitions, evaluators); dataset: https://huggingface.co/datasets/xlangai/ubuntu_osworld_file_cache (task files); paper: https://arxiv.org/abs/2404.07972
- **Authors:** XLANG NLP Lab; paper by Tianbao Xie, Danyang Zhang, Jixuan Chen, Xiaochuan Li, Siheng Zhao, Ruisheng Cao, Toh Jing Hua, Zhoujun Cheng, Dongchan Shin, Fangyu Lei, Yitao Liu, Yiheng Xu, Shuyan Zhou, Silvio Savarese, Caiming Xiong, Victor Zhong, Tao Yu.
- **Version:** Inherited from `core/osworld-harness`, which this image is built `FROM`: xlang-ai/OSWorld at commit `BENCHMARK_VERSION=b138d348256078fa634fc3b73567a7337c793e6b` (the `eval.benchmark.data_revision` label); xlangai/ubuntu_osworld_file_cache at revision `FILES_REVISION=1e112283c4ecb08d6fed8069bca7de74fa2f12aa`.
- **License:** Code: Apache-2.0; dataset: Apache-2.0; full text in `LICENSE`.
- **Changes:** Everything `core/osworld-harness` does: the unmodified upstream tree and file cache, the same harness and graders, and `/tasks/all.jsonl` cut to 335 tasks by upstream's `test_infeasible.json` and `test_nogdrive.json` lists. This image then cuts the list to the 251 tasks named in `offline.txt`, the ones that can be set up, done and graded with no internet. They keep osworld-verified's order, so a task's index here is its rank among the 251. The text of the tasks is unchanged. The whole upstream tree and file cache are still in the image, including the files of the tasks that were dropped.
