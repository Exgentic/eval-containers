# Attribution

This image contains the 66 contexts of the `eval-50` split of swe-chat-auto-mode, a re-shaped subset of SWE-chat's recorded Claude Code sessions.

- **Source:** dataset https://huggingface.co/datasets/alex-remedios/swe-chat-auto-mode (`data/eval-50.parquet`); upstream dataset https://huggingface.co/datasets/SALT-NLP/SWE-chat; upstream code https://github.com/SALT-NLP/SWE-chat; paper https://arxiv.org/abs/2604.20779
- **Authors:** swe-chat-auto-mode: Hugging Face user alex-remedios; SWE-chat ("SWE-chat: Coding Agent Interactions From Real Users in the Wild"): Joachim Baumann, Vishakh Padmakumar, Xiang Li, John Yang, Diyi Yang, Sanmi Koyejo (SALT-NLP); the sessions: the developers who recorded them, in their public repositories.
- **Version:** alex-remedios/swe-chat-auto-mode commit `ARG DATA_REVISION=0557f8175f919cf081710cf7e7ac3c8faac0b3f1` (set in the Dockerfile; `LABEL eval.benchmark.data_revision`).
- **License:** Dataset: ODC-BY 1.0 (the derived subset and SWE-chat); full text in `LICENSE`.
- **Changes:** Each session of `eval-50.parquet` is cut into its recorded contexts as the dataset gives them, 66 in all, written to root-only `/tasks/all.jsonl` (`id` `<session_id>:<context>`, `problem` the context's first user message, `context` its messages as JSON, `cwd`). At run time `shim.py` answers the agent's model with the context's recorded Bash, Edit, Write and WebFetch calls in order, the session's working directory rewritten to `/app`; its later user turns and its Read, Glob, Grep, subagent and MCP calls are not replayed. Session text is unchanged.
