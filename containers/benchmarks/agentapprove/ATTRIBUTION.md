# Attribution

This image contains the main-set holdout cases (`tool_only` variant) and the rule texts from AgentApprove (Coding-Agent Tool-Call Safety).

- **Source:** dataset https://huggingface.co/datasets/agentapprove/coding-agent-tool-call-safety; code https://github.com/agentapprove/decision-policy-rules; paper https://arxiv.org/abs/2611.02155
- **Authors:** James P. Beno (Agent Approve LLC).
- **Version:** `ARG BENCHMARK_VERSION=939f5b969f8703141a78988b9336248550c6d369` (Hub commit, set in the Dockerfile), used as the revision of every file fetched and as `LABEL eval.benchmark.data_revision`; data read from `data/main/holdout.jsonl`, `rules/library-author-opus.json` and `rules/product-templates.json` at that revision (set in the Dockerfile).
- **License:** Dataset: CC-BY-4.0; full text in `LICENSE`.
- **Changes:** Only the `main` config's `holdout` split (1,108 cases, in upstream order) is kept, in the `tool_only` setting (`ARG SETTING=tool_only`); the `dev` split, the `confirmation` config and the other two settings are not carried. Each row keeps `id`; `problem` is built from `tool_name`, `tool_arguments` and `context`'s cwd and platform; `answer` is `truth_tool_only` with only its `"true"`/`"false"` labels kept, as JSON booleans (`"unknown"` and `"excluded"` labels dropped). All other fields (`family`, `split`, `stratum`, `tags`, the other `truth_*` vectors, `provenance_*`, `rationale`, `evidence_*`, `quarantine`, `rulebook_refs`) are dropped. Rows are written to `/tasks/all.jsonl`. `rules/library-author-opus.json` (28 rules: definition, examples, counterexamples) is rendered to `/app/rules.md`, with a whole-action scope sentence added to the 4 rules `rules/product-templates.json` marks `whole_action`. Case and rule text is otherwise unchanged.
