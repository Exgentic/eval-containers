# syntax=docker/dockerfile:1
# Shared base for node-runtime agents (Rule 11a).
# Provides: apt-retry wrapper, node tarball install with arch detect, /opt/agent skeleton,
# and /opt/agent/link-node.sh, which every node agent's install.sh runs.
# Pin platform: benchmark bases are amd64 (python:3.12-slim pulls amd64
# by default on our build hosts), so the combo runtime is amd64. Node
# binaries COPYd from here into the combo must match that arch or fail
# with "cannot execute: required file not found" under Rosetta. CI on
# Linux amd64 is a no-op; on Apple Silicon, this forces Rosetta-assisted
# amd64 builds so the produced node binary matches what runs at runtime.
FROM ubuntu:24.04
LABEL eval.type="core-base"
LABEL eval.base.runtime="node"
# Bumped 22.11.0 → 22.20.0 (latest LTS Node 22 release):
#   - openclaw explicitly requires Node ≥22.14
#   - newer node flags (e.g. --disable-sigusr1) used by some agent
#     CLIs require >= 22.14
#   - stays on Node 22 LTS so we don't break any agent expecting LTS
#     behaviour (Node 23 is current but not LTS)
ARG NODE_VERSION=22.20.0
RUN set -e; ok=0; \
    for i in 1 2 3 4 5; do \
      if apt-get update --fix-missing \
         && apt-get upgrade -y \
         && apt-get install -y --no-install-recommends \
           curl ca-certificates xz-utils git; then ok=1; break; fi; \
      echo "apt attempt $i failed; retry" >&2; sleep $((i*5)); \
    done; \
    [ "$ok" = 1 ] || { echo "apt install failed after 5 tries" >&2; exit 1; }; \
    rm -rf /var/lib/apt/lists/*
RUN set -e; for i in 1 2 3; do \
      ARCH=$(dpkg --print-architecture 2>/dev/null || uname -m); \
      case "$ARCH" in arm64|aarch64) NA=linux-arm64 ;; *) NA=linux-x64 ;; esac; \
      curl -fsSL --retry 3 --retry-delay 5 --connect-timeout 30 \
        "https://nodejs.org/dist/v${NODE_VERSION}/node-v${NODE_VERSION}-${NA}.tar.xz" -o /tmp/n.tar.xz && \
      [ "$(stat -c %s /tmp/n.tar.xz)" -gt 10000000 ] && break || \
      (echo "node dl attempt $i failed; retry" >&2; sleep 5); \
    done && mkdir -p /opt/agent/node && \
    tar -xJf /tmp/n.tar.xz -C /opt/agent/node --strip-components=1 && rm /tmp/n.tar.xz && \
    ln -sf /opt/agent/node/bin/node /usr/local/bin/node && \
    ln -sf /opt/agent/node/bin/npm  /usr/local/bin/npm && \
    ln -sf /opt/agent/node/bin/npx  /usr/local/bin/npx
ENV PATH=/opt/agent/node/bin:$PATH
# Network-flake defence for `npm install -g ...` in subclasses. Registry
# metadata + tarball fetches under concurrent builds frequently 5xx or
# reset; stock npm gives up after 2 retries. One config in the base
# lifts every subclass (rule 11).
RUN npm config set fetch-retries 10 --global && \
    npm config set fetch-retry-mintimeout 20000 --global && \
    npm config set fetch-retry-maxtimeout 120000 --global && \
    npm config set fetch-timeout 600000 --global
# CVE remediation for node's bundled npm dependency tree. The npm that ships
# with this node tarball (npm@10.x) bundles vulnerable minimatch/glob/tar and a
# transitive picomatch. A pinned npm@11.17.0 (reproducible per rule 9, and what
# `@latest` resolves to today) replaces the ENTIRE bundled tree with patched
# versions — verified to bundle minimatch 10.2.5, glob 13.0.6, tar 7.5.16,
# refreshing the transitive picomatch as well. This is the npm tree the trivy
# `library` scanner walks, so the refresh clears all four:
#   minimatch CVE-2026-26996/27903/27904  (fixed >= 10.2.3)
#   glob      CVE-2025-64756              (fixed >= 11.1.0)
#   picomatch CVE-2026-33671              (fixed >= 4.0.4)
#   tar       CVE-2026-23745/.../31802    (fixed >= 7.5.11)
RUN npm install -g --fetch-retries 10 npm@11.17.0
# Every node agent's install.sh runs this inside the benchmark image
# (core/combination.Dockerfile), naming the agent's CLIs. The grader runs there
# after the agent, so the benchmark's node, npm and npx are never replaced or
# shadowed (agents rule 15): they are linked only where run-agent's PATH has no
# node and /usr/local/bin has no node link, dangling or not. A CLI that is a node
# script is started by this node, with its shebang's flags, whatever node the
# PATH has (pi needs 22.19 or later); a native binary is linked.
RUN cat > /opt/agent/link-node.sh <<'L' && chmod +x /opt/agent/link-node.sh
#!/bin/bash
set -euo pipefail
if ! PATH=/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin command -v node >/dev/null 2>&1 \
  && [ ! -L /usr/local/bin/node ]; then
  for b in node npm npx; do
    [ -e "/usr/local/bin/$b" ] || [ -L "/usr/local/bin/$b" ] || ln -s "/opt/agent/node/bin/$b" "/usr/local/bin/$b"
  done
fi
for b in "$@"; do
  f=/opt/agent/node/bin/$b
  [ -e "$f" ] || { echo "link-node.sh: no $f" >&2; exit 1; }
  rm -f "/usr/local/bin/$b"
  line=
  read -r line < "$f" || true
  flags=${line#*node}
  case $line in
    # Flags that are plain words mean the same to sh as to env -S.
    '#!/usr/bin/env node'|'#!/usr/bin/env -S node '*)
      [[ $flags =~ ^[[:alnum:][:space:]=._,:/-]*$ ]] || { echo "link-node.sh: cannot pass on $f's shebang: $line" >&2; exit 1; }
      printf '#!/bin/sh\nexec /opt/agent/node/bin/node%s %s "$@"\n' "$flags" "$f" > "/usr/local/bin/$b"
      chmod 755 "/usr/local/bin/$b" ;;
    '#!'*node*) echo "link-node.sh: cannot tell how $f starts node: $line" >&2; exit 1 ;;
    *) ln -s "$f" "/usr/local/bin/$b" ;;
  esac
done
L

# Default skeletons: subclass agent Dockerfiles overwrite install.sh and /run.sh.
RUN cat > /opt/agent/install.sh <<'I' && chmod +x /opt/agent/install.sh
#!/bin/bash
exec /opt/agent/link-node.sh
I

RUN printf '#!/bin/bash\necho "ERROR: agent-base entrypoint not overridden by subclass" >&2\nexit 1\n' > /run.sh && chmod +x /run.sh
