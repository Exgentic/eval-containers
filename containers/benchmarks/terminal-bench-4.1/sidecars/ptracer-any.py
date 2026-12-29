#!/usr/bin/env python3
"""Let any process of the pod ptrace this one, then exec the real command.

Upstream's `main` container gets CAP_SYS_PTRACE (cap_add), so its agent can attach to the
server the task starts (kv-live-surgery). Where the platform grants no such capability
and the kernel runs Yama in its default mode (ptrace_scope=1: a process may attach only
to its descendants), the agent could never attach to a server that task-start.sh
started. PR_SET_PTRACER_ANY, set by the target itself, lifts exactly that restriction
for this process (the usual uid / dumpable checks still apply) and survives exec."""

import ctypes
import os
import sys

PR_SET_PTRACER = 0x59616D61
libc = ctypes.CDLL(None, use_errno=True)
libc.prctl(PR_SET_PTRACER, ctypes.c_ulong(-1), 0, 0, 0)  # best effort: no Yama = no-op
os.execvp(sys.argv[1], sys.argv[1:])
