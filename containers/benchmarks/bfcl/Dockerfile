# BFCL (Berkeley Function Calling Leaderboard) — model-only, native-harness.
#
# BFCL grades a function call by AST-checking the model's tool call against a
# list of acceptable argument values — NOT by string-matching printed text.
# The previous image flattened each task to a prompt and graded stdout with
# core/test-exact-match; that can never match BFCL's ground-truth schema, so
# every task scored 0 regardless of correctness. This image instead runs
# BFCL's OWN harness + AST checker (the thing that actually knows how to grade)
# for one task, pointing its OpenAI-compatible endpoint at the fleet gateway.
#
# This is a model-only eval, exactly like automationbench: the harness IS the
# agent scaffold (native function-calling, no user simulator, so no bridge /
# second gateway / pass-through agent). The runner (which holds EVAL_TASK_ID)
# resolves the task, drives BFCL in-process, and writes the reward from BFCL's
# per-category score file.
#
# Scope: every BFCL scoring category but web search — non-live (incl.
# irrelevance), live, multi-turn, and memory (kv, vector, rec_sum) — 4906
# tasks, gradable with no external services. Multi-turn tasks run against
# BFCL's own in-process simulated APIs; a memory question first replays its
# scenario's prerequisite conversations. Web search needs SerpAPI and page
# fetches, so it is excluded; format_sensitivity does not apply to
# function-calling models and is not a scoring category.
#
# Upstream: github.com/ShishirPatil/gorilla (Apache-2.0), pinned by commit;
# the SAME pin supplies the harness, the bundled BFCL_v4 data, and the AST
# checker, so they can never disagree. Core deps are API-only (openai, tree-
# sitter); vLLM/SGLang are optional extras we never install.

# syntax=docker/dockerfile:1
ARG REGISTRY=ghcr.io/exgentic
ARG REGISTRY_SUFFIX=/
FROM ${REGISTRY}/core${REGISTRY_SUFFIX}entrypoint:latest AS entrypoint

FROM python:3.12-slim

# Rule 4: one ARG drives both the install ref and the data_revision label, so
# the label can never disagree with the code+data baked in. No usable release
# tags upstream for this subdir — pin by commit SHA.
ARG BENCHMARK_VERSION=6ea57973c7a6097fd7c5915698c54c17c5b1b6c8
ENV BENCHMARK_VERSION=${BENCHMARK_VERSION}

LABEL eval.type="benchmark"
LABEL eval.benchmark.name="bfcl"
# Released: a model-only replay fixture (bfcl-0-claude-code) was recorded from a
# live gateway run (azure/FW-GLM-5.2) and registered as a replay test. It
# replaces the removed legacy exact-match fixtures, which no longer described
# this benchmark after the grading paradigm changed to model-only (§21a).
LABEL eval.benchmark.released="true"
LABEL eval.benchmark.description="Berkeley Function Calling Leaderboard - native function-calling: single-turn AST, relevance, multi-turn, and memory categories"
LABEL eval.benchmark.tasks="4906"
LABEL eval.benchmark.env="shared-env"
LABEL eval.benchmark.agent="native"
LABEL eval.benchmark.internet="false"
ENV EVAL_INTERNET=false
LABEL eval.benchmark.data_revision="${BENCHMARK_VERSION}"
LABEL eval.benchmark.url="https://github.com/ShishirPatil/gorilla"
LABEL eval.benchmark.harbor_impl="https://github.com/laude-institute/harbor-datasets/tree/main/datasets/bfcl"
LABEL eval.benchmark.inspect_impl="https://github.com/UKGovernmentBEIS/inspect_evals/tree/main/src/inspect_evals/bfcl"
LABEL eval.benchmark.paper="https://arxiv.org/abs/2406.06840"

# The license and attribution of the data this image carries
# (benchmarks/RULES.md 30b), root-only: the agent needs neither (rule 5).
COPY --chmod=0600 LICENSE ATTRIBUTION.md /licenses/

# ── apt: git + jq (network-resilient, mirrors benchmark-base-external) ────
RUN set -e; ok=0; \
    for i in 1 2 3 4 5; do \
      if apt-get update --fix-missing \
         && apt-get upgrade -y \
         && apt-get install -y --no-install-recommends \
           curl ca-certificates git jq; then ok=1; break; fi; \
      echo "apt attempt $i failed; retry" >&2; sleep $((i*5)); \
    done; \
    [ "$ok" = 1 ] || { echo "apt install failed after 5 tries" >&2; exit 1; }; \
    rm -rf /var/lib/apt/lists/*

# ── BFCL, pinned. sentence-transformers (a core dep) pulls torch; install the
# CPU-only wheel first so the default CUDA build (~2 GB of unused GPU libs) is
# never fetched — this is an API-only eval. Then install bfcl_eval itself,
# which sees torch already satisfied. Retry loop for transient PyPI flake.
#
# soundfile is pinned explicitly: bfcl_eval's model registry imports qwen_agent
# at module load (constants.model_config → api_inference.qwen), and qwen_agent's
# utils import `soundfile` unconditionally — yet nothing in the dependency graph
# declares it, so without this the very first `import bfcl_eval...` in the runner
# fails with ModuleNotFoundError. The wheel bundles libsndfile (no apt package
# needed). We drive the OpenAI-compatible handler, not Qwen, but the import is
# eager, so the dep must be present.
ENV PIP_DISABLE_PIP_VERSION_CHECK=1
RUN set -e; ok=0; \
    for i in 1 2 3 4 5; do \
      if pip install --no-cache-dir --retries=5 --timeout=120 \
           --index-url https://download.pytorch.org/whl/cpu torch \
      && pip install --no-cache-dir --retries=5 --timeout=120 \
           "bfcl_eval @ git+https://github.com/ShishirPatil/gorilla.git@${BENCHMARK_VERSION}#subdirectory=berkeley-function-call-leaderboard" \
           soundfile \
      ; then ok=1; break; fi; \
      echo "pip attempt $i failed; retry" >&2; sleep $((i*5)); \
    done; \
    [ "$ok" = 1 ] || { echo "pip dependency install failed after 5 tries" >&2; exit 1; }

# ── Build the stable index → (category, bfcl_id) map ──────────────────────
# The runner selects one task by its sequential integer EVAL_TASK_ID, but BFCL
# addresses tasks by its own string id (e.g. "simple_python_0") within a
# category. Walk BFCL's own scoring categories in its canonical order (category
# order × in-file order, no shuffle) through its own loader — so memory ids
# carry their backend (memory_kv_0-customer-0) exactly as the harness will
# look them up — and record one row per task as /tasks/all.jsonl:
# {id, category, bfcl_id}. Memory prerequisite conversations are not tasks (the
# runner replays them before the question). Web search is left out: it calls
# SerpAPI and fetches pages, so it needs internet and a paid key. Upstream's
# order starts with the six non-live AST categories, so ids 0–1149 keep the
# meaning they had before the other categories were added. Assert every count
# so a dataset change is caught at build. Root-only (§5): the agent must never
# read the task store.
RUN python3 <<'PYEOF'
import json, os
os.environ["BFCL_PROJECT_ROOT"] = "/tmp/bfcl_root"
from bfcl_eval.constants.category_mapping import ALL_SCORING_CATEGORIES
from bfcl_eval.utils import is_web_search, load_dataset_entry

EXPECTED = {
    "simple_python": 400, "simple_java": 100, "simple_javascript": 50,
    "multiple": 200, "parallel": 200, "parallel_multiple": 200,
    "irrelevance": 240,
    "live_simple": 258, "live_multiple": 1053, "live_parallel": 16,
    "live_parallel_multiple": 24, "live_irrelevance": 884, "live_relevance": 16,
    "multi_turn_base": 200, "multi_turn_miss_func": 200,
    "multi_turn_miss_param": 200, "multi_turn_long_context": 200,
    "memory_kv": 155, "memory_vector": 155, "memory_rec_sum": 155,
}

categories = [c for c in ALL_SCORING_CATEGORIES if not is_web_search(c)]
assert categories == list(EXPECTED), f"category set changed: {categories}"
os.makedirs("/tasks", exist_ok=True)
rows = []
for category in categories:
    ids = [e["id"] for e in load_dataset_entry(category, include_prereq=False)]
    assert len(ids) == EXPECTED[category], \
        f"{category}: expected {EXPECTED[category]} entries, got {len(ids)}"
    rows += [{"category": category, "bfcl_id": bfcl_id} for bfcl_id in ids]

assert len(rows) == 4906, f"expected 4906 tasks, got {len(rows)}"
with open("/tasks/all.jsonl", "w") as out:
    for i, row in enumerate(rows):
        out.write(json.dumps({"id": i, **row}) + "\n")
print(f"Wrote {len(rows)} tasks to /tasks/all.jsonl")
PYEOF

# memory_vector embeds with all-MiniLM-L6-v2, which sentence-transformers
# fetches on first use; bake it, pinned, so a run needs no internet. BFCL asks
# for no revision, so `refs/main` names the pinned snapshot for the offline
# lookup.
ARG EMBEDDING_REVISION=1110a243fdf4706b3f48f1d95db1a4f5529b4d41
ENV HF_HOME=/opt/hf
RUN python3 -c "from sentence_transformers import SentenceTransformer; SentenceTransformer('all-MiniLM-L6-v2', device='cpu', revision='${EMBEDDING_REVISION}')" \
 && mkdir -p /opt/hf/hub/models--sentence-transformers--all-MiniLM-L6-v2/refs \
 && printf %s "${EMBEDDING_REVISION}" > /opt/hf/hub/models--sentence-transformers--all-MiniLM-L6-v2/refs/main
ENV HF_HUB_OFFLINE=1

RUN chmod 600 /tasks/all.jsonl

# Shared task materializer (writes /tasks/$EVAL_TASK_ID/<field>.txt at runtime).
COPY --from=entrypoint /eval-materialize-task /eval-materialize-task
RUN chmod +x /eval-materialize-task

WORKDIR /app
ENV EVAL_BENCHMARK=bfcl
# The standalone bundle reads no preset or compose file: the same bound as
# theirs (a memory task replays its prerequisite chain). A caller's wins.
ENV EVAL_TIMEOUT=7200

# Single-task runner: resolve EVAL_TASK_ID → (category, bfcl_id), drive BFCL's
# generation + evaluation in-process against the gateway, and write the
# reward from the score file.
COPY run_bfcl.py /app/run_bfcl.py
RUN chmod 755 /app/run_bfcl.py \
 && printf '#!/bin/bash\nexec python3 /app/run_bfcl.py\n' > /harness.sh && chmod +x /harness.sh

RUN printf '#!/bin/bash\n/eval-materialize-task\nexec "$@"\n' > /entrypoint.sh && chmod +x /entrypoint.sh
ENTRYPOINT ["/entrypoint.sh"]

# The runner writes /logs/verifier/reward.txt itself; keep a fail-closed
# baseline grader so a run that never reaches the writer still scores 0.
RUN mkdir -p /logs/verifier && cat > /grade.sh <<'GRADE'
#!/bin/bash
mkdir -p /logs/verifier
[ -s /logs/verifier/reward.txt ] || echo 0 > /logs/verifier/reward.txt
GRADE
RUN chmod +x /grade.sh
CMD ["/grade.sh"]
