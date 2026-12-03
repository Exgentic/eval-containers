#!/usr/bin/env bash
# fleet-tag — publish an image's manifest list under its hash tag, then under
# TAG (delivery/RULES.md rules 18–20).
#
# The hash tag is EXPECT_HASH when the caller knows it (see below), else the
# recorded eval.input-hash of the first source (the label is arch-independent,
# so every source built from one set of inputs carries the same one), read
# through fleet-status.sh so the read logic keeps its one home. A hash tag is
# never repointed and never shrinks (rule 19): when it already exists, it is
# the base of what is published — a second build of the same inputs (two runs
# racing on one image) is discarded with a warning, and only a platform the
# published tag lacks is added (rule 14 calls a half-built image changed, and
# completing it is the fix). The TAG alias is written only after the hash tag,
# and always to what the hash tag holds, so a digest reachable by name is always
# reachable by hash (rule 20).
#
# TAG follows whatever of this run's inputs built, and stays where it was only
# when nothing did (exit 3 below). So when one arch builds and another fails,
# the hash tag, and TAG with it, holds only the arch that built until a later run
# builds the other (rule 14b: publishing what did build is expected). TAG is not
# held on the previous image instead: runs pull combos and model gateways by TAG
# on an amd64 cluster, and holding it would keep them on the old image with no
# error, while a missing arch fails loudly, and only for that arch ("no matching
# manifest").
#
# Usage: fleet-tag.sh <ref> <tag> <src-ref>…   (<ref> is the image path, no tag)
# Env: BUILD_RETRIES (default 4); EXPECT_HASH (publish only sources recording it)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
[ $# -ge 3 ] || { echo "usage: fleet-tag.sh <ref> <tag> <src-ref>…" >&2; exit 2; }
ref=$1 tag=$2; shift 2
die() { echo "fleet-tag: $*" >&2; exit 1; }
retry() {
  local n=0 max="${BUILD_RETRIES:-4}"
  until "$@"; do n=$((n+1)); [ "$n" -ge "$max" ] && return 1; sleep $(( n*10 + (RANDOM % 10) )); done
}
# platform<TAB>digest per real platform (attestations ride at unknown/unknown)
plat_digests() {
  jq -r '.manifests[]? | select(.platform.os != "unknown")
         | "\(.platform.os)/\(.platform.architecture)\t\(.digest)"' | LC_ALL=C sort
}

# Read-after-write: this image was pushed seconds ago, and GHCR can answer with
# a manifest whose config blob it has not caught up on yet — run 35104442593
# lost a whole 25-combo shard to "no readable input-hash" on an image that had
# all 17 of its labels a minute later. Every other registry call in this script
# already goes through retry; this one did not.
read_hash() { h=$(bash "$HERE/fleet-status.sh" hash "$1"); }
# Every source is pinned to its digest before its hash is read, and only digests
# are read and published from here on. A source tag (:TAG-<arch>, a combo's
# :TAG-build) is mutable, and a dispatch run has its own concurrency lane: read
# by name, another run could overwrite it between the hash check and the publish,
# putting that run's image under this hash. With EXPECT_HASH a source that can't
# be resolved is left out, like one whose hash can't be read.
digest_of() { d=$(docker buildx imagetools inspect "$1" --format '{{json .Manifest}}' | jq -r '.digest // empty') && [ -n "$d" ]; }
pinned=()
for src in "$@"; do
  case "$src" in *@sha256:*) pinned+=("$src"); continue ;; esac
  if retry digest_of "$src"; then pinned+=("${src%:*}@${d}")
  elif [ -n "${EXPECT_HASH:-}" ]; then echo "::warning::${src} cannot be resolved to a digest: left out of ${ref}:${EXPECT_HASH:0:12}"
  else die "cannot resolve $src to a digest"
  fi
done
[ "${#pinned[@]}" -gt 0 ] || { echo "fleet-tag: no source of ${ref} resolves to a digest" >&2; exit 3; }
set -- "${pinned[@]}"
# EXPECT_HASH, when set, is the hash the sources were built for. Only the sources
# that record it are published: a per-arch tag a failed build left behind from an
# earlier run records other inputs, and joining it would put an old image under
# this hash for good (rule 19, #837). It is dropped — as is a source whose hash
# cannot be read, which cannot be shown to hold these inputs — so the hash tag
# reads `partial` and the next run builds that arch. Exit 3 when no source
# records it: there is nothing of this run's inputs to publish, and :TAG is left
# as it was.
if [ -n "${EXPECT_HASH:-}" ]; then
  keep=()
  for src in "$@"; do
    if ! retry read_hash "$src"; then
      echo "::warning::${src} has no readable input-hash: left out of ${ref}:${EXPECT_HASH:0:12}"
    elif [ "$h" = "$EXPECT_HASH" ]; then keep+=("$src")
    else echo "::warning::${src} records input-hash ${h:0:12}, not ${EXPECT_HASH:0:12}: left out of ${ref}:${EXPECT_HASH:0:12}"
    fi
  done
  [ "${#keep[@]}" -gt 0 ] || { echo "fleet-tag: no source of ${ref} records input-hash ${EXPECT_HASH}" >&2; exit 3; }
  set -- "${keep[@]}"; h=$EXPECT_HASH
else
  retry read_hash "$1" || die "no readable input-hash on $1"
fi
new=$(docker buildx imagetools create --dry-run "$@" | plat_digests)
old=""
# Whether the hash tag exists decides everything below, so a registry read error
# must not pass for "absent": that would re-create the tag from this run's
# sources, which can lack an arch the published tag has (rule 19).
for n in 1 2 3; do
  rc=0; bash "$HERE/fleet-status.sh" exists "${ref}:${h}" >/dev/null || rc=$?
  [ "$rc" -eq 2 ] || break; [ "$n" -eq 3 ] || sleep $(( n * 10 ))
done
[ "$rc" -le 1 ] || die "cannot tell whether ${ref}:${h} is published"
if [ "$rc" -eq 0 ]; then
  raw=$(retry docker buildx imagetools inspect "${ref}:${h}" --raw) || die "cannot read ${ref}:${h}"
  old=$(plat_digests <<< "$raw")
  clash=$(join -t "$(printf '\t')" <(printf '%s\n' "$old") <(printf '%s\n' "$new") | awk -F'\t' '$2 != $3')
  [ -z "$clash" ] || echo "::warning::${ref}:${h} is already published; keeping its digests (rule 19), this run's build of the same inputs is discarded:"$'\n'"$clash"
  # The published hash tag is the base, plus each platform it lacks: a clashing
  # build is discarded, and a source set smaller than the tag (an arch dropped
  # above) never shrinks it. A source whose platforms are all missing joins
  # whole, attestations included; one that shares a platform with the tag (a
  # combo's two-platform :TAG-build over a one-arch tag) adds only its missing
  # platforms, by digest, rather than being skipped for the one it shares. A
  # platform added by digest comes without its attestation manifest, so that
  # arch of the hash tag carries no provenance (#838).
  published=$(cut -f1 <<< "$old"); srcs=("${ref}:${h}")
  for src in "$@"; do
    add=(); shared=0
    while IFS=$'\t' read -r p d; do
      [ -n "$p" ] || continue
      if grep -qxF "$p" <<< "$published"; then shared=1; else add+=("${ref}@${d}"); fi
    done < <(docker buildx imagetools create --dry-run "$src" | plat_digests)
    [ "${#add[@]}" -gt 0 ] || continue
    if [ "$shared" -eq 0 ]; then srcs+=("$src"); else srcs+=("${add[@]}"); fi
    published+=$'\n'$(docker buildx imagetools create --dry-run "$src" | plat_digests | cut -f1)
  done
  set -- "${srcs[@]}"
  new=$(docker buildx imagetools create --dry-run "$@" | plat_digests)
fi
if [ "$old" = "$new" ]; then echo "hash tag current: ${ref}:${h}"
else retry docker buildx imagetools create --tag "${ref}:${h}" "$@" || die "creating ${ref}:${h} failed"
fi
# The single source may already be the alias itself (combos push :TAG directly).
if [ "$tag" != "$h" ] && ! { [ $# -eq 1 ] && [ "$1" = "${ref}:${tag}" ]; }; then
  retry docker buildx imagetools create --tag "${ref}:${tag}" "$@" || die "creating ${ref}:${tag} failed"
fi
echo "${ref}:${h} -> :${tag}"
