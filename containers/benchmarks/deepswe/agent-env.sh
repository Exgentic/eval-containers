#!/bin/bash
# Give the agent, offline, what the task's base pre-fetched only for root (#959).
#
# Each upstream base is set up as root: what it pre-fetches lands under /root
# (0700) or is found through the image's ENV, and the agent sees neither —
# run-agent starts it as uid 1002 with `env -i`, its own PATH and HOME. So the
# agent fetched it all again, which only worked because offline pods could
# still reach the internet. Here, at build, as root, it gets the same things:
#   - Go: the base's module download cache, as a read-only file proxy ahead of
#     the network one, and the image's Go settings, in the agent's go env file;
#   - pnpm: the pnpm version each project pins (through corepack or pnpm's
#     own version switch), fetched for the agent's HOME;
#   - Deno: the base's DENO_DIR, copied to the agent's default one;
#   - bun: a real binary where the base left /usr/local/bin/bun a link into
#     /root, for a project that uses bun;
#   - Python: the image's PYTHONPATH and a venv on its PATH, through a .pth
#     file in the agent's user site and links to the venv's commands.
# Nothing root reads changes, so the grader runs as before. What is shared is
# root-owned and writable by no one else (the agent's gid is 0, so not by group
# either); what is the agent's own sits in /home/agent, which
# core/combination.Dockerfile chowns to it.
set -euo pipefail

home=/home/agent
# run-agent's PATH for the agent.
agent_path=/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin
as_agent() { env -i PATH="$agent_path" HOME="$home" "$@"; }
mkdir -p "$home"

# The projects: /app, or its first-level directories (arcane's backend/, cli/).
projects=()
for d in /app /app/*/; do
  d=${d%/}
  for f in go.mod package.json deno.json deno.jsonc; do
    if [ -f "$d/$f" ]; then projects+=("$d"); break; fi
  done
done

if command -v go >/dev/null; then
  # From /, so no go.mod switches the toolchain while asking.
  cache=$(cd / && go env GOMODCACHE)/cache/download
  gopath=$(cd / && go env GOPATH)
  goenv=()
  if [ -d "$cache" ]; then
    # The download cache (zips, .mod and .info files, the checksum database's
    # tiles): the agent extracts what it uses into its own module cache.
    cp -a "$cache" /usr/local/share/go-proxy
    chown -R root:root /usr/local/share/go-proxy
    chmod -R go-w,a+rX /usr/local/share/go-proxy
    goenv+=("GOPROXY=file:///usr/local/share/go-proxy,$(cd / && go env GOPROXY)")
    # And what root's checksum-database client cached, into the agent's
    # default GOMODCACHE and GOPATH, so it verifies offline what root verified
    # online: a toolchain the go.mod asks for is in no go.sum.
    if [ -d "$cache/sumdb" ]; then
      mkdir -p "$home/go/pkg/mod/cache/download"
      cp -a "$cache/sumdb" "$home/go/pkg/mod/cache/download/"
    fi
    if [ -d "${gopath%%:*}/pkg/sumdb" ]; then
      mkdir -p "$home/go/pkg/sumdb"
      cp -a "${gopath%%:*}/pkg/sumdb/." "$home/go/pkg/sumdb"
    fi
  fi
  # Not GOCACHE or GOMODCACHE: those name root's directories, and the agent's
  # defaults are its own. Nor GONOSUMCHECK, which Go does not read.
  for v in GOFLAGS GOTOOLCHAIN GONOSUMDB GONOPROXY GOPRIVATE GOSUMDB GOINSECURE; do
    [ -z "${!v:-}" ] || goenv+=("$v=${!v}")
  done
  # Go refuses -mod=mod in a workspace, so with it root's settings never used
  # one: the base pre-fetched, and its grader builds, with the workspace off
  # (prometheus' /app/go.work).
  if [[ " ${GOFLAGS:-} " == *" -mod=mod "* ]] && [ -f /app/go.work ]; then
    goenv+=("GOWORK=off")
  fi
  if [ ${#goenv[@]} -gt 0 ]; then
    mkdir -p "$home/.config/go"
    printf '%s\n' "${goenv[@]}" > "$home/.config/go/env"
  fi
fi

if command -v pnpm >/dev/null; then
  # pnpm downloads the version a project runs with on its first run, through
  # corepack or its own version switch. Root's downloads first, so the agent
  # runs the pnpm the base installed with: valibot's corepack pins one that
  # package.json does not, and without it the agent's would pick the latest.
  for d in "${COREPACK_HOME:-/root/.cache/node/corepack}:.cache/node/corepack" \
           "${PNPM_HOME:-/root/.local/share/pnpm}/.tools:.local/share/pnpm/.tools"; do
    if [ -d "${d%%:*}" ]; then
      mkdir -p "$home/${d#*:}"
      cp -a "${d%%:*}/." "$home/${d#*:}"
    fi
  done
  # Then run it once as the agent, to fetch what root never did (arcane pins
  # a pnpm for a frontend its base did not install).
  for d in "${projects[@]}"; do
    if [ -f "$d/pnpm-lock.yaml" ] || grep -qs '"packageManager": *"pnpm@' "$d/package.json"; then
      (cd "$d" && as_agent pnpm --version >/dev/null) ||
        echo "deepswe: the agent's first pnpm in $d failed; offline it has only root's" >&2
    fi
  done
fi

if command -v deno >/dev/null && [ -d "${DENO_DIR:-/root/.cache/deno}" ]; then
  mkdir -p "$home/.cache/deno"
  cp -a "${DENO_DIR:-/root/.cache/deno}/." "$home/.cache/deno"
fi

if [ -L /usr/local/bin/bun ] && [[ $(readlink -f /usr/local/bin/bun) == /root/* ]] &&
   [ -n "$(find /app -maxdepth 3 -name node_modules -prune -o -name 'bun.lock*' -print -quit)" ]; then
  cp --remove-destination "$(readlink -f /usr/local/bin/bun)" /usr/local/bin/bun
fi

pth=()
IFS=: read -ra entries <<< "${PYTHONPATH:-}"
for p in "${entries[@]}"; do
  [ -z "$p" ] || [[ $p == /root* ]] || pth+=("$p")
done
IFS=: read -ra entries <<< "$PATH"
for d in "${entries[@]}"; do
  [ -f "$d/../pyvenv.cfg" ] && [[ :$agent_path: != *:$d:* && $d != /root* ]] || continue
  ver=$(as_agent python3 -c 'import sys; print("%d.%d" % sys.version_info[:2])')
  site=$(cd "$d/.." && pwd)/lib/python$ver/site-packages
  [ ! -d "$site" ] || pth+=("$site")
  # Links for the venv's commands the agent's PATH lacks; never over a file.
  for f in "$d"/*; do
    n=/usr/local/bin/${f##*/}
    # shellcheck disable=SC2016  # $1 is the inner shell's
    if [ -f "$f" ] && [ -x "$f" ] && [ ! -e "$n" ] && [ ! -L "$n" ] &&
       ! as_agent sh -c 'command -v "$1"' _ "${f##*/}" >/dev/null; then
      ln -s "$f" "$n"
    fi
  done
done
if [ ${#pth[@]} -gt 0 ]; then
  site=$(as_agent python3 -c 'import site; print(site.getusersitepackages())')
  mkdir -p "$site"
  printf '%s\n' "${pth[@]}" > "$site/deepswe-env.pth"
fi
