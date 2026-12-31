# syntax=docker/dockerfile:1
# ChipBench — AI-aided chip design benchmark (UCSD/Columbia, arXiv:2601.21448).
# Model-only, native harness. Upstream: github.com/zhongkaiyu/ChipBench (MIT),
# built on NVIDIA's VerilogEval v2 harness.
#
# Scope: 268 single-turn tasks, the paper's three tracks = Verilog generation
# (45: 30 self-contained, 6 hierarchical, 9 CPU IP) + Verilog debugging (89
# injected bugs: arithmetic / assignment / state machine / timing) in both
# upstream modes, zero-shot (spec + buggy code) and one-shot (+ the simulation
# waveform, inline) + Python reference models of the 45 generation problems
# (paper Table 3). SystemC/CXXRTL reference models are not reported in the paper
# and SystemC is not wired into upstream's checker; both are out of scope.
#
# Native harness (benchmarks/RULES.md 12a): upstream's evaluation is one model
# call per problem with its own prompt and extractor (scripts/sv-generate), so
# there is no agent. /harness.sh (run_chipbench.py) builds that prompt, calls the
# model once through the gateway, extracts the TopModule, and grades it with
# upstream's iverilog flow + sv-iv-analyze verdict (grade_sv.py); reference
# models are graded by upstream's Tool_Box/crosslang_verify (grade_py.py).
# Shared-env. The toolchain is upstream's Dockerfile: Ubuntu 22.04 with its
# packaged Verilator (4.038) and Python 3.11, Icarus Verilog built from source.
ARG BENCHMARK_VERSION=b4ba3a06759804ec88c26c3cf15b28b9a90b3443
# The checker is code, not task data: pinned on its own so a build at an older
# BENCHMARK_VERSION (the paper's 2dfbb80 predates this checker) still grades
# reference models with it.
ARG TOOLBOX_REF=b4ba3a06759804ec88c26c3cf15b28b9a90b3443

# Icarus Verilog v12, as upstream's Dockerfile (it builds the v12-branch; we pin
# the v12_0 release tag).
FROM ubuntu:22.04 AS iverilog
ARG IVERILOG_REF=v12_0
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ca-certificates git build-essential autoconf flex bison gperf && \
    git clone --depth 1 --branch ${IVERILOG_REF} https://github.com/steveicarus/iverilog.git /src && \
    cd /src && sh ./autoconf.sh && ./configure --prefix=/opt/iverilog && make -j"$(nproc)" && make install

FROM python:3.12-slim AS data
ARG BENCHMARK_VERSION
ARG TOOLBOX_REF
# 1 = repair the upstream task defects that no answer could pass (README,
# "Fixed upstream defects"); 0 = upstream's files untouched, for paper replication.
ARG CHIPBENCH_FIXES=1
COPY materialize.py /materialize.py
RUN python3 -c "import urllib.request as u; u.urlretrieve('https://codeload.github.com/zhongkaiyu/ChipBench/tar.gz/${BENCHMARK_VERSION}', '/tmp/cb.tgz'); u.urlretrieve('https://codeload.github.com/zhongkaiyu/ChipBench/tar.gz/${TOOLBOX_REF}', '/tmp/tb.tgz')" && \
    mkdir /src /tb && tar -xzf /tmp/cb.tgz -C /src --strip-components=1 && \
    tar -xzf /tmp/tb.tgz -C /tb --strip-components=1 && \
    CHIPBENCH_FIXES=${CHIPBENCH_FIXES} python3 /materialize.py /src /tasks && \
    cp -r /tb/Tool_Box/crosslang_verify /crosslang_verify && \
    find /crosslang_verify -name __pycache__ -prune -exec rm -rf {} +
# One deviation, closing a hole: the checker's Python comparison skips any output
# missing from the model's returned dict, so a model reporting nothing passed.
# Patched in the C++ testbench it generates, outside the answer's process: a
# missing output counts as a mismatch.
RUN python3 - <<'PY'
p = "/crosslang_verify/tools/dut.py"
src = open(p).read()
old = "                if (it != py_outputs[i].end()) {{\n"
new = """                if (it == py_outputs[i].end()) {{
                    if ({ev} < 10) {{
                        std::cerr << "[{self.label} MISMATCH] {label} " << (i - WARMUP_CYCLES) << ", " << name
                                  << ": expected=" << expected << ", got=<missing>" << std::endl;
                    }}
                    {ev}++;
                }} else {{
"""
assert src.count(old) == 1, "crosslang_verify's Python comparison changed"
open(p, "w").write(src.replace(old, new))
PY

# Second deviation, checker bugs that kept 11 tasks from ever building (README):
# - its line regex read ports from every module in ref.sv and, on a
#   parameterised width ([DATA_W-1:0]), took the type keyword (wire/reg/logic)
#   as the port name. Read the top module's ports from Verilator's own
#   elaboration instead, and the C++ names Verilator gives ports it renames
#   (`set` -> `__SYM__set`), which the generated testbench then uses;
# - is_clk_signal looks at the first input only, so a design whose clk is not
#   its first port was built as combinational, referencing an undeclared clk.
# Skipped with CHIPBENCH_FIXES=0, like the task fixes.
RUN python3 - <<'PY'
import os, sys
if os.environ["CHIPBENCH_FIXES"] == "0":
    sys.exit()
p = "/crosslang_verify/tools/extract_ports.py"
src = open(p).read()
head = "def extract_ports_from_verilog(verilog_path):"
tail = "def extract_ports_from_json(json_path):"
assert src.count(head) == 1 and src.count(tail) == 1, "crosslang_verify's port parser changed"
new = '''CPP_RENAMED = []  # ports Verilator renames in C++, set by the call below


def extract_ports_from_verilog(verilog_path):
    """Ports of the top module, as Verilator elaborates them: [(name, width)]."""
    import os, re, subprocess, tempfile, xml.etree.ElementTree as ET
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(
            ["verilator", "--xml-only", "-Wno-fatal", "--top-module", "RefModule",
             "-Mdir", tmp, os.path.abspath(verilog_path)],
            check=True, capture_output=True)
        root = ET.parse(f"{tmp}/VRefModule.xml").getroot()
        subprocess.run(
            ["verilator", "--cc", "-Wno-fatal", "--top-module", "RefModule",
             "-Mdir", tmp, os.path.abspath(verilog_path)],
            check=True, capture_output=True)
        CPP_RENAMED[:] = re.findall(r"__SYM__(\\w+)", open(f"{tmp}/VRefModule.h").read())
    types = {t.get("id"): t for t in root.iter() if t.get("id")}

    def width(dtype_id):
        t = types[dtype_id]
        if t.get("left") is not None:
            return abs(int(t.get("left")) - int(t.get("right"))) + 1
        return width(t.get("sub_dtype_id")) if t.get("sub_dtype_id") else 1

    top = next(m for m in root.iter("module") if m.get("origName") == "RefModule")
    inputs, outputs = [], []
    for v in top.findall("var"):
        if v.get("dir") in ("input", "output"):
            (inputs if v.get("dir") == "input" else outputs).append(
                (v.get("origName") or v.get("name"), width(v.get("dtype_id"))))
    return inputs, outputs


'''
open(p, "w").write(src[: src.index(head)] + new + src[src.index(tail):])

p = "/crosslang_verify/tools/clk.py"
src = open(p).read()
old = "    for input in inputs:\n"
new = "    if any(name.lower() == 'clk' for name, _ in inputs):\n        return True\n" + old
assert src.count(old) == 1, "crosslang_verify's clock detection changed"
open(p, "w").write(src.replace(old, new))

p = "/crosslang_verify/src/generate_testbench.py"
src = open(p).read()
old = "    code += _gen_results(duts, is_sequential)\n    return code\n"
new = """    code += _gen_results(duts, is_sequential)
    for name in extract_ports.CPP_RENAMED:
        code = re.sub(rf"\\b(ref|dut)->{name}\\b", rf"\\1->__SYM__{name}", code)
    return code
"""
assert src.count(old) == 1, "crosslang_verify's testbench generator changed"
open(p, "w").write("import re\n" + src.replace(old, new))
PY

FROM ubuntu:22.04
LABEL eval.type="benchmark"
LABEL eval.benchmark.name="chipbench"
LABEL eval.benchmark.description="ChipBench - Verilog generation (incl. hierarchical + CPU IP modules), debugging of injected bugs (zero-shot and with waveform) and Python reference models, one model call each with upstream's prompts, graded by simulation against the golden module (iverilog; Verilator for reference models). Model-only."
LABEL eval.benchmark.tasks="268"
LABEL eval.benchmark.env="shared-env"
LABEL eval.benchmark.agent="native"
ARG EVAL_INTERNET=false
LABEL eval.benchmark.internet="${EVAL_INTERNET}"
ENV EVAL_INTERNET=${EVAL_INTERNET}
ARG BENCHMARK_VERSION
LABEL eval.benchmark.data_revision="${BENCHMARK_VERSION}"
LABEL eval.benchmark.url="https://github.com/zhongkaiyu/ChipBench"
LABEL eval.benchmark.paper="https://arxiv.org/abs/2601.21448"
LABEL eval.benchmark.license="MIT"

# The license and attribution of the data this image carries
# (benchmarks/RULES.md 30b), root-only: the agent needs neither (rule 5).
COPY --chmod=0600 LICENSE ATTRIBUTION.md /licenses/

ENV EVAL_BENCHMARK=chipbench

# Upstream's runtime: Python 3.11, Verilator + a C++ toolchain for the checker.
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      python3.11 verilator perl g++ make && \
    update-alternatives --install /usr/bin/python3 python3 /usr/bin/python3.11 1 && \
    rm -rf /var/lib/apt/lists/*
COPY --from=iverilog /opt/iverilog /opt/iverilog
ENV PATH="/opt/iverilog/bin:${PATH}"
COPY --from=data /crosslang_verify /opt/crosslang_verify

COPY --from=data /tasks /tasks
RUN chmod -R 600 /tasks && find /tasks -type d -exec chmod 700 {} + && chmod 711 /tasks

WORKDIR /app
COPY run_chipbench.py grade_sv.py grade_py.py /app/
RUN printf '#!/bin/bash\nexec python3 /app/run_chipbench.py\n' > /harness.sh && chmod +x /harness.sh && \
    printf '#!/bin/bash\nexec "$@"\n' > /entrypoint.sh && chmod +x /entrypoint.sh
# The harness writes the reward itself; this baseline grader keeps a run that
# never reaches it fail-closed.
RUN printf '#!/bin/bash\nmkdir -p /logs/verifier\n[ -s /logs/verifier/reward.txt ] || echo 0.0 > /logs/verifier/reward.txt\n' > /grade.sh && \
    chmod +x /grade.sh
ENTRYPOINT ["/entrypoint.sh"]
CMD ["/grade.sh"]
