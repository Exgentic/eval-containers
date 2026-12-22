"""Run one BFCL task through its native harness and checkers (model-only).

The runner container holds the task identity (EVAL_TASK_ID) and the gateway
endpoint. BFCL addresses tasks by its own string id within a category, so we
resolve the sequential id to (category, bfcl_id) via the build-time map
(/tasks/all.jsonl or the materialized /tasks/$EVAL_TASK_ID/*.txt), then drive
BFCL in-process:

  1. Register a ModelConfig for the gateway handle so BFCL's OpenAI-compatible
     handler (native function-calling mode) points at the fleet gateway. BFCL
     refuses any --model not in MODEL_CONFIG_MAPPING, and the gateway handle is
     not a known model — so we inject one at runtime rather than editing the
     installed package.
  2. Write test_case_ids_to_generate.json selecting the single task (plus, for
     a memory question, its prerequisite conversations) and call the generation
     entrypoint in --run-ids mode.
  3. Call the evaluation entrypoint in partial-eval mode: the category's
     checker grades the model's output against the ground truth and writes a
     per-category score file.

Reward = that category's `accuracy` (for a single task, 0.0 or 1.0 — the
checker's own verdict; benchmarks/RULES.md rule 18 permits a float in
[0.0, 1.0]). `passed` is `reward == 1.0`.

Fail-closed: any error leaves reward = 0, and a model call BFCL caught and
recorded as the response (its relevance checker would pass it) fails the run.
"""

import os

# BFCL computes its result/score/id-file paths from PROJECT_ROOT at IMPORT time
# (bfcl_eval.constants.eval_config reads $BFCL_PROJECT_ROOT). The installed
# package tree is read-only, so point it at a writable dir BEFORE importing any
# bfcl_eval module.
PROJECT_ROOT = os.environ.setdefault("BFCL_PROJECT_ROOT", "/tmp/bfcl_root")
os.makedirs(PROJECT_ROOT, exist_ok=True)
os.environ.setdefault("HF_HOME", "/tmp/hf")
os.makedirs(os.environ["HF_HOME"], exist_ok=True)
# faiss (memory_vector) probes CPU features through numpy.distutils on aarch64,
# which Python 3.12 no longer has, and the import fails; skip the probe there.
if os.uname().machine == "aarch64":
    os.environ.setdefault("FAISS_OPT_LEVEL", "generic")

import ast  # noqa: E402
import json  # noqa: E402
import re  # noqa: E402
import sys  # noqa: E402
from pathlib import Path  # noqa: E402
from types import SimpleNamespace  # noqa: E402

REWARD_PATH = "/logs/verifier/reward.txt"
TASKS_JSONL = "/tasks/all.jsonl"


def write_reward(value: str) -> None:
    os.makedirs("/logs/verifier", exist_ok=True)
    with open(REWARD_PATH, "w") as f:
        f.write(value)


def resolve_task(task_id: int):
    """Map the sequential EVAL_TASK_ID to (category, bfcl_id).

    Prefer the fields the shared materializer wrote for this task; fall back to
    seeking the build-time map directly.
    """
    mat_cat = f"/tasks/{task_id}/category.txt"
    mat_id = f"/tasks/{task_id}/bfcl_id.txt"
    if os.path.exists(mat_cat) and os.path.exists(mat_id):
        with open(mat_cat) as f:
            category = f.read().strip()
        with open(mat_id) as f:
            bfcl_id = f.read().strip()
        if category and bfcl_id:
            return category, bfcl_id

    with open(TASKS_JSONL) as f:
        for line in f:
            row = json.loads(line)
            if int(row["id"]) == task_id:
                return row["category"], row["bfcl_id"]
    raise SystemExit(f"[runner] task id {task_id} not found in {TASKS_JSONL}")


def refusal(call: str, tools) -> str | None:
    """Why `call` is not a call of one of `tools` with literal arguments.

    BFCL executes a multi-turn or memory tool call by `eval()` of a string built
    from the model's tool name and argument names, so a model naming a tool
    `__import__('os').system` would run code in this privileged harness
    (benchmarks/RULES.md rule 12d). Only a plain call of a method of the task's
    simulated APIs may reach it — any of them, as upstream, so a held-out
    miss_func tool still runs if the model names it early.
    """
    try:
        node = ast.parse(call, mode="eval").body
        if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Name)):
            return "not a function call"
        if node.func.id not in tools:
            return f"no tool named {node.func.id!r}"
        if any(k.arg is None for k in node.keywords):
            return "no ** arguments"
        # Positional too: BFCL's own ground truth calls `cd('archives')`.
        for value in node.args + [k.value for k in node.keywords]:
            ast.literal_eval(value)
    except (SyntaxError, ValueError, TypeError) as e:
        return f"not a plain tool call: {e}"
    return None


def guard_tool_execution() -> None:
    """Route every multi-turn tool call through `refusal` before BFCL evals it."""
    from bfcl_eval.eval_checker.multi_turn_eval import multi_turn_utils

    process = multi_turn_utils._process_method_calls

    def checked(call, instance_mapping):
        reason = refusal(call, instance_mapping)
        if reason:
            # A string literal: eval returns it as the tool's (error) result.
            return repr(f"Error during execution: {reason}")
        return process(call, instance_mapping)

    multi_turn_utils._process_method_calls = checked


def inference_error() -> str | None:
    """The first model call BFCL caught and recorded as the response, if any.

    BFCL writes "Error during inference: ..." (with a `traceback`) as the
    result of a call that raised — an unreachable gateway, a refused budget, a
    5xx — and grades it like any response, so an irrelevance task passes it.
    """
    for path in sorted((Path(PROJECT_ROOT) / "result").rglob("*_result.json")):
        with path.open() as f:
            for line in f:
                entry = json.loads(line)
                if "traceback" in entry:
                    return f"{entry['id']}: {entry['result']}"
    return None


def register_model(registry_key: str, api_model: str) -> None:
    """Inject a ModelConfig so BFCL will drive `api_model` via the gateway.

    The handler reads OPENAI_BASE_URL / OPENAI_API_KEY from the environment and
    sends `api_model` as the OpenAI `model` field; the gateway resolves it to
    the real upstream. is_fc_model=True selects native function-calling
    (tool_calls), which is what the AST checker expects to parse.
    """
    from bfcl_eval.constants import model_config as mc
    from bfcl_eval.model_handler.api_inference.openai_completion import (
        OpenAICompletionsHandler,
    )

    class GatewayHandler(OpenAICompletionsHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            # Multi-turn and memory tools run on globals BFCL names after this
            # and eval()s by name; BFCL derives it from the API model name, so
            # an `@`, `+` or space there broke every call. The key is safe.
            self.model_name_underline_replaced = re.sub(r"\W", "_", self.registry_name)

        def _parse_query_response_FC(self, api_response):
            # A 200 that ended in error or a content filter carries no answer,
            # and an irrelevance task would pass its silence: raise, so BFCL
            # records the call as failed and the run is errored, not scored.
            finish = api_response.choices[0].finish_reason
            if finish in ("error", "content_filter"):
                raise RuntimeError(f"completion finished with {finish!r}")
            # vLLM answers in text with `tool_calls: []`; BFCL takes the text
            # only when tool_calls is null, so a memory answer was dropped.
            message = api_response.choices[0].message
            if message.tool_calls == []:
                message.tool_calls = None
            return super()._parse_query_response_FC(api_response)

    mc.MODEL_CONFIG_MAPPING[registry_key] = mc.ModelConfig(
        model_name=api_model,
        display_name=f"{api_model} (gateway, FC)",
        url="http://gateway",
        org="eval-containers",
        license="proprietary",
        model_handler=GatewayHandler,
        input_price=None,
        output_price=None,
        is_fc_model=True,
        # BFCL function names contain dots (e.g. `math.factorial`), which the
        # function-calling API forbids, so BFCL sends them as underscores. This
        # flag converts the model's underscore names back to dots before the AST
        # checker grades them against the dotted ground truth. Without it, every
        # dotted-name task fails on the name alone regardless of correct args.
        underscore_to_dot=True,
    )


def read_accuracy(category: str) -> float:
    """Read the category checker's accuracy from the score file."""
    from bfcl_eval.constants.category_mapping import VERSION_PREFIX

    score_root = Path(PROJECT_ROOT) / "score"
    target = f"{VERSION_PREFIX}_{category}_score.json"
    matches = list(score_root.rglob(target))
    if not matches:
        raise FileNotFoundError(f"no score file {target} under {score_root}")
    # The first line of a BFCL score file is the summary header dict.
    with matches[0].open() as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            header = json.loads(line)
            return float(header["accuracy"])
    raise ValueError(f"empty score file {matches[0]}")


def main() -> int:
    # Fail-closed baseline before anything can go wrong.
    write_reward("0")

    task_id = int(os.environ.get("EVAL_TASK_ID", os.environ.get("TASK_ID", "0")))
    api_model = os.environ.get("MODEL") or os.environ.get("EVAL_MODEL") or "eval-model"
    # No default: `run` sources /usr/local/bin/start-edge before this runs, which
    # sets OPENAI_BASE_URL to the edge's own :4100 — an unset var means nothing
    # is recording, and a gateway fallback would run unrecorded (#558).
    base_url = os.environ.get("OPENAI_BASE_URL")
    if not base_url:
        print(
            "[runner] OPENAI_BASE_URL is unset — the edge did not come up",
            file=sys.stderr,
        )
        return 1
    temperature = float(os.environ.get("BFCL_TEMPERATURE", "0.001"))
    # A registry key is a filesystem-safe handle BFCL uses for result/score
    # dir names; the API model string (possibly with "/") is sent on the wire.
    # No "_": BFCL's evaluator reads every "_" in the dir name back as "/", so
    # a key holding one is looked up as a model nobody registered. The prefix
    # keeps it off BFCL's own keys (`qwen3:8b` would otherwise become BFCL's
    # `qwen3-8b`, a prompt-mode Qwen handler).
    registry_key = "gateway-" + re.sub(r"[^0-9A-Za-z.-]", "-", api_model)

    category, bfcl_id = resolve_task(task_id)
    print(
        f"[runner] task={task_id} category={category} bfcl_id={bfcl_id}",
        file=sys.stderr,
    )
    print(f"[runner] model={api_model} base_url={base_url}", file=sys.stderr)

    # The key is a placeholder; the real credential lives on the gateway.
    os.environ.setdefault("OPENAI_API_KEY", "sk-proxy")
    os.environ["OPENAI_BASE_URL"] = base_url

    from bfcl_eval._llm_response_generation import main as generation_main
    from bfcl_eval.constants.eval_config import TEST_IDS_TO_GENERATE_PATH
    from bfcl_eval.eval_checker.eval_runner import main as evaluation_main
    from bfcl_eval.utils import is_memory, load_dataset_entry

    register_model(registry_key, api_model)
    guard_tool_execution()

    # Select exactly this one task for --run-ids generation. A memory question
    # reads what its scenario's prerequisite conversations wrote, so those run
    # first, in this same run; BFCL schedules them by `depends_on`.
    ids = [bfcl_id]
    if is_memory(category):
        entry = next(e for e in load_dataset_entry(category) if e["id"] == bfcl_id)
        ids = entry["depends_on"] + ids
    with open(TEST_IDS_TO_GENERATE_PATH, "w") as f:
        json.dump({category: ids}, f)

    gen_args = SimpleNamespace(
        model=[registry_key],
        test_category=[category],  # ignored under run_ids, but must be valid
        temperature=temperature,
        include_input_log=False,
        exclude_state_log=False,
        num_gpus=1,
        num_threads=1,
        gpu_memory_utilization=0.9,
        backend="sglang",  # unused for an API model
        skip_server_setup=False,
        local_model_path=None,
        result_dir="result",
        allow_overwrite=True,
        run_ids=True,
        enable_lora=False,
        max_lora_rank=None,
        lora_modules=None,
    )

    try:
        generation_main(gen_args)
    except Exception as e:  # noqa: BLE001 — fail-closed, reward stays 0
        print(f"[runner] generation failed: {e}", file=sys.stderr)
        return 1
    error = inference_error()
    if error:
        # Not a score: a 400 may be the gateway refusing a parameter as well as
        # the model's context overflowing, and this cannot tell them apart.
        print(f"[runner] model call failed: {error}", file=sys.stderr)
        return 1

    try:
        # partial_eval=True: score only the single entry present, tolerating the
        # rest of the category being absent.
        evaluation_main([registry_key], [category], "result", "score", True)
    except Exception as e:  # noqa: BLE001
        # The checker writes the per-category score file BEFORE the run's
        # final leaderboard-CSV aggregation, which computes a latency stdev and
        # raises on a single data point (we always run exactly one task). That
        # aggregation is cosmetic, so a crash here is non-fatal: the score file
        # is the graded verdict, and read_accuracy below is the real gate —
        # reward stays 0 only if no score file was actually written.
        print(
            f"[runner] evaluation post-processing raised (non-fatal): {e}",
            file=sys.stderr,
        )

    try:
        accuracy = read_accuracy(category)
    except (OSError, ValueError, KeyError) as e:
        print(f"[runner] could not read score: {e}; reward stays 0", file=sys.stderr)
        return 1

    reward = min(1.0, max(0.0, accuracy))
    write_reward(repr(reward))
    print(
        f"[runner] accuracy={accuracy} reward={reward} passed={reward == 1.0}",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
