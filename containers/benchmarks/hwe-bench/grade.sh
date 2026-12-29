#!/bin/bash
# Capture the candidate (agent/gold) diff, then run hwe-bench's grader.
mkdir -p /logs/verifier
cd "${HWE_REPO_DIR:-/home}" 2>/dev/null || true
git config --global --add safe.directory "${HWE_REPO_DIR:-/home}" 2>/dev/null || true
# --ignore-submodules=all: some cases' image build (prepare_script) populates
# submodules / nested build repos (e.g. .deps/riscv-fesvr with a compiled
# libfesvr.so), which git reports as dirty "Subproject commit …-dirty" hunks.
# Baking those into the candidate patch makes grade.py's `git apply` fail
# atomically ("does not exist in index"), silently dropping the real source fix.
# The agent only ever edits tracked HDL source, so submodule pointers are noise.
git diff --ignore-submodules=all > /home/fix.patch 2>/dev/null || true
# XiangShan's own build sets its Mill fork's heap past the runner's memory (20G to
# 128G in 42 of 52 cases, by build.sc's -Xmx or its jvm-xmx default of 40G), so
# the JVM grows its heap instead of collecting until the OOM killer ends the grade
# (#745). _JAVA_OPTIONS outranks a command line's -Xmx; a quarter of the limit is
# the JVM's own container default (xiangshan-5496 grades with a 3.7 GiB live heap).
limit=$(cat /sys/fs/cgroup/memory.max 2>/dev/null)
if [ "${HWE_REPO_DIR:-}" = /home/xiangshan ] && [[ "$limit" =~ ^[0-9]+$ ]]; then
  export _JAVA_OPTIONS="-Xmx$((limit / 4 / 1048576))m"
fi
python3 /tests/grade.py > /logs/verifier/reward.txt 2>>/logs/verifier/grade.log || echo 0 > /logs/verifier/reward.txt
