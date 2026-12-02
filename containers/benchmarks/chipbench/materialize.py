"""Flatten a pinned ChipBench checkout into sequential per-task dirs (rules 15/16).

    /tasks/<n>/id.txt      upstream id, "<split>/<problem>" (e.g. gen_self_contain/Prob000_Four-to-one_multiplexer)
    /tasks/<n>/task.json   {id, track, split, problem}
    /tasks/<n>/prompt.txt  upstream <problem>_prompt.txt, verbatim (what the model sees)
    /tasks/<n>/ref.sv      golden RefModule (hidden; compiled with the answer at grade)
    /tasks/<n>/test.sv     VerilogEval-style testbench `tb` (hidden)
    /tasks/<n>/system.txt  reference-model tasks only: upstream gen_python_prompt.txt

Ids 0-222 are the Verilog tracks (generation, zero-shot and one-shot
debugging). Ids 223-267 are the Python reference-model track (paper Table 3):
the 45 generation problems again, in the same order, with the user message
rewritten as upstream's `Ref Model Gen/gen.py` does (Verilog -> Python) and
graded against the same golden ref.sv by upstream's Tool_Box/crosslang_verify.

Task order is fixed: the splits in SPLITS order, problems sorted by name inside
each split. Problems are enumerated from the *_prompt.txt files, NOT from
upstream's problems.txt — at the pinned commit dataset_not_self_contain and
dataset_cpu_ip list only 1 of their 6 / 9 problems there.
"""

import json
import os
import re
import shutil
import sys

src, out = sys.argv[1], sys.argv[2]
# CHIPBENCH_FIXES=0 materializes upstream's files untouched (paper replication).
FIXED = os.environ.get("CHIPBENCH_FIXES", "1") != "0"

# (split id, upstream dir, track)
SPLITS = [
    ("gen_self_contain", "Verilog Gen/dataset_self_contain", "gen"),
    ("gen_not_self_contain", "Verilog Gen/dataset_not_self_contain", "gen"),
    ("gen_cpu_ip", "Verilog Gen/dataset_cpu_ip", "gen"),
] + [
    (
        f"debug_{shot}_{kind}",
        f"Verilog Debugging/dataset_debug_{shot}_{kind}",
        f"debug_{shot}",
    )
    for shot in ("zero_shot", "one_shot")
    for kind in ("arithmetic", "assignment", "state_machine", "timing")
]
EXPECTED = {
    "gen_self_contain": 30,
    "gen_not_self_contain": 6,
    "gen_cpu_ip": 9,
    "debug_zero_shot_arithmetic": 24,
    "debug_zero_shot_assignment": 30,
    "debug_zero_shot_state_machine": 6,
    "debug_zero_shot_timing": 29,
    "debug_one_shot_arithmetic": 24,
    "debug_one_shot_assignment": 30,
    "debug_one_shot_state_machine": 6,
    "debug_one_shot_timing": 29,
}


def fix(path, old, new):
    """Replace one exact upstream snippet; fail the build if upstream changed."""
    s = open(path).read()
    assert s.count(old) == 1, f"{path}: expected one {old!r}"
    open(path, "w").write(s.replace(old, new))


# Upstream defects that made a task unpassable for every answer, the gold
# included (AUDIT.md, "Fixed upstream defects"). Each is keyed by problem and
# applied in every split that carries it. (problem, file, old, new)
FIXES = [
    # The reference drives lcm_out to 'hz while the GCD register is 0. The
    # testbench's compare (ref === ref ^ dut ^ ref) can never match a z, so even
    # the gold failed; the prompt never asks for high impedance. 'hx is the
    # testbench's own don't-care.
    (
        "Prob013_least_common_multiple",
        "ref.sv",
        "(mcd_out_r1 == 'd0) ? 'hz :",
        "(mcd_out_r1 == 'd0) ? 'hx :",
    ),
    # Prompt says ready_a is "always high"; the reference registers it and holds
    # it low during reset. State the reference's behaviour.
    (
        "Prob006_data_serial-to-parallel_circuit",
        "prompt.txt",
        "- ready_a is always high indicates the module is always ready to receive input data",
        "- ready_a is a registered output: it is 0 while rst_n is low and 1 from the first\n"
        "  rising clock edge after reset is released (the module is then always ready to\n"
        "  receive input data)",
    ),
    (
        "Prob006_data_serial-to-parallel_circuit",
        "prompt.txt",
        "  - ready_a indicates the module is always ready to receive upstream data",
        "  - ready_a indicates the module is ready to receive upstream data",
    ),
    # Icarus Verilog 12 rejects an assignment pattern on a packed struct.
    (
        "Prob006_cpu_top",
        "test.sv",
        "initial stats1 = '{default:0};",
        "initial stats1 = 0;",
    ),
    # These testbenches never print the "Mismatches: N in M samples" line that
    # sv-iv-analyze (and grade_sv.py) require for a pass.
    (
        "Prob008_chapter12_ctrl",
        "test.sv",
        '\t\telse $display("Hint: No mismatched samples.");\n',
        '\t\telse $display("Hint: No mismatched samples.");\n'
        '\t\t$display("Mismatches: %1d in %1d samples", stats1.errors, stats1.clocks);\n',
    ),
    (
        "Prob009_cp0_reg",
        "test.sv",
        '\t\t$display("Hint: Total mismatched samples is %1d out of %1d samples.", stats1.errors, stats1.clocks);\n',
        '\t\t$display("Hint: Total mismatched samples is %1d out of %1d samples.", stats1.errors, stats1.clocks);\n'
        '\t\t$display("Mismatches: %1d in %1d samples", stats1.errors, stats1.clocks);\n',
    ),
]

n = 0
for split, rel, track in SPLITS:
    d = os.path.join(src, rel)
    problems = sorted(
        f[: -len("_prompt.txt")] for f in os.listdir(d) if f.endswith("_prompt.txt")
    )
    assert (
        len(problems) == EXPECTED[split]
    ), f"{split}: expected {EXPECTED[split]}, got {len(problems)}"
    for p in problems:
        base = os.path.join(out, str(n))
        os.makedirs(base)
        for suffix, name in (
            ("_prompt.txt", "prompt.txt"),
            ("_ref.sv", "ref.sv"),
            ("_test.sv", "test.sv"),
        ):
            shutil.copyfile(os.path.join(d, p + suffix), os.path.join(base, name))
        for problem, name, old, new in FIXES if FIXED else ():
            if problem == p:
                fix(os.path.join(base, name), old, new)
        uid = f"{split}/{p}"
        with open(os.path.join(base, "id.txt"), "w") as f:
            f.write(uid)
        with open(os.path.join(base, "task.json"), "w") as f:
            json.dump({"id": uid, "track": track, "split": split, "problem": p}, f)
        n += 1

MODULE = re.compile(r"^[ \t]*module[ \t]+(\w+).*?^[ \t]*endmodule\b", re.S | re.M)

# Verilator 4.038 (upstream's checker toolchain) rejects these two references'
# nonblocking assignments inside their reset branches (BLKANDNBLK, BLKLOOPINIT).
# Blocking is equivalent there: nothing else reads the register in that branch.
VERILATOR_FIXES = {
    "Prob023_gray_code_counter": ("      bin_out <= 4'b0;", "      bin_out = 4'b0;"),
    "Prob030_simple_implementation_RAM": ("myRAM[i] <= 0;", "myRAM[i] = 0;"),
}


def verilator_ref(d, p):
    """The golden ref.sv as the checker's standalone Verilator build needs it.

    The Verilog tracks compile ref.sv next to test.sv and the answer; the checker
    compiles it alone. So restate the `define macros only test.sv declares (CPU
    IP, cpu_top) and the submodules only the prompt supplies (hierarchical).
    """
    ref = open(os.path.join(d, p + "_ref.sv")).read()
    if not FIXED:
        return ref
    if p in VERILATOR_FIXES:
        old, new = VERILATOR_FIXES[p]
        assert ref.count(old) == 1, f"{p}: expected one {old!r}"
        ref = ref.replace(old, new)
    test = open(os.path.join(d, p + "_test.sv")).read()
    prompt = open(os.path.join(d, p + "_prompt.txt")).read()
    code = "\n".join(re.findall(r"```[^\n]*\n(.*?)```", prompt, re.S))
    have = {m.group(1) for m in MODULE.finditer(ref)}
    macros = {
        m.group(1): ln
        for ln in test.splitlines()
        if (m := re.match(r"\s*`define\s+(\w+)", ln))
    }
    subs = [
        m.group(0)
        for m in MODULE.finditer(code)
        if m.group(1) not in have and m.group(1) not in ("TopModule", "RefModule")
    ]
    used, todo = (
        set(),
        set(re.findall(r"`(\w+)", "\n".join([ref] + subs))) & set(macros),
    )
    while todo:  # a macro's body may name others
        used |= todo
        todo = (
            set(re.findall(r"`(\w+)", "\n".join(macros[u] for u in todo)))
            & set(macros) - used
        )
    defines = [ln for name, ln in macros.items() if name in used]
    return "\n".join(defines + [ref] + subs) if defines or subs else ref


# Python reference-model track over the generation problems (gen.py's prompt).
system = open(os.path.join(src, "Ref Model Gen/gen_python_prompt.txt")).read()
for split, rel, track in SPLITS[:3]:
    d = os.path.join(src, rel)
    for p in sorted(
        f[: -len("_prompt.txt")] for f in os.listdir(d) if f.endswith("_prompt.txt")
    ):
        base = os.path.join(out, str(n))
        os.makedirs(base)
        user = open(os.path.join(d, p + "_prompt.txt")).read()
        for problem, name, old, new in FIXES if FIXED else ():
            if problem == p and name == "prompt.txt":
                assert user.count(old) == 1, f"{p}: expected one {old!r}"
                user = user.replace(old, new)
        for a, b in (
            ("SystemVerilog", "Python"),
            ("systemverilog", "python"),
            ("Verilog", "Python"),
            ("verilog", "python"),
        ):
            user = user.replace(a, b)
        with open(os.path.join(base, "prompt.txt"), "w") as f:
            f.write(user)
        with open(os.path.join(base, "system.txt"), "w") as f:
            f.write(system)
        with open(os.path.join(base, "ref.sv"), "w") as f:
            f.write(verilator_ref(d, p))
        rsplit = "refmodel_python_" + split[len("gen_") :]
        uid = f"{rsplit}/{p}"
        with open(os.path.join(base, "id.txt"), "w") as f:
            f.write(uid)
        with open(os.path.join(base, "task.json"), "w") as f:
            json.dump(
                {"id": uid, "track": "refmodel_python", "split": rsplit, "problem": p},
                f,
            )
        n += 1

print(f"materialized {n} tasks")
assert n == 268, f"expected 268 tasks, got {n}"
