#!/usr/bin/env bash
# overlay.sh SRC — add a private repository's benchmarks to this tree, for a
# release-images.yml run called from that repository (benchmarks/RULES.md 30a).
#
# Copies every SRC/benchmarks/<name>/ to containers/benchmarks/<name>/ and
# commits them locally (never pushed): fleet-hash.sh hashes the committed tree at
# HEAD, so a folder that is only in the worktree is invisible to it. Before
# anything is copied, a name this repository already has, or one that starts
# with one of its names and `-` (its per-task images), fails: it would push the
# private image over a public package. So does a bake file with any line but the
# ones this repository's benchmarks use, a second bake file and a link: the run
# that builds them holds a token that can push this repository's packages, and
# the bake file decides what is built, from where, and where it is pushed.
#
# SRC without a benchmarks/ directory adds nothing: a fork of this repository
# runs the same jobs, and its root has no benchmarks/. A caller whose list names a
# benchmark that is not there still fails, at the enumerate job's own check.
set -euo pipefail

src=${1:?usage: overlay.sh SRC}
root=$(git rev-parse --show-toplevel)

if [ ! -d "$src/benchmarks" ]; then
  echo "overlay: $src has no benchmarks/ — nothing to add"
  exit 0
fi
names=$(find "$src/benchmarks" -mindepth 1 -maxdepth 1 -type d -exec basename {} \; | LC_ALL=C sort)
if [ -z "$names" ]; then
  echo "overlay: $src/benchmarks is empty — nothing to add"
  exit 0
fi

die() { echo "::error::overlay: $*"; exit 1; }

# bake_ok FILE NAME — FILE holds, in this order, only: the target benchmark-NAME,
# its context containers/benchmarks/NAME, optional `target:` contexts of core
# images, the optional HF_TOKEN secret, and the one tag benchmarks/NAME:${TAG}.
# Spacing and comments are free: no value it allows holds a space, so every
# space is dropped before comparing. Prints the first line that does not fit.
bake_ok() {
  local f=$1 n=$2 raw line state=target re='^"\$\{REGISTRY\}/core/([a-z0-9-]+)"="target:([a-z0-9-]+)"$'
  # shellcheck disable=SC2016  # ${REGISTRY} and ${TAG} are bake variables, literally
  local tags='tags=["${REGISTRY}/benchmarks/'"$n"':${TAG}"]'
  while IFS= read -r raw || [ -n "$raw" ]; do
    line=$(printf '%s' "$raw" | tr -d '[:space:]')
    case $line in '' | '#'*) continue ;; esac
    case $state:$line in
      "target:target\"benchmark-$n\"{") state=context ;;
      "context:context=\"containers/benchmarks/$n\"") state=extras ;;
      'extras:contexts={') state=contexts ;;
      'contexts:}') state=secret ;;
      'extras:secret=["id=HF_TOKEN,env=HF_TOKEN"]' | 'secret:secret=["id=HF_TOKEN,env=HF_TOKEN"]') state=tags ;;
      "extras:$tags" | "secret:$tags" | "tags:$tags") state=close ;;
      'close:}') state=end ;;
      contexts:*)
        [[ $line =~ $re ]] && [ "${BASH_REMATCH[1]}" = "${BASH_REMATCH[2]}" ] \
          || { echo "$raw"; return 1; } ;;
      *) echo "$raw"; return 1 ;;
    esac
  done < "$f"
  [ "$state" = end ] || { echo "(ends before its target does)"; return 1; }
}
for n in $names; do
  # A benchmark name becomes an image name, part of a Job name, and eval-<n>.
  [[ "$n" =~ ^[a-z0-9][a-z0-9-]*$ ]] || die "'$n' is not a valid benchmark name: use a-z, 0-9 and -"
  for d in "$root"/containers/benchmarks/*/; do
    e=$(basename "$d")
    [ "$n" != "$e" ] || die "benchmark $n already exists in eval-containers"
    # <benchmark>-<task> names a benchmark's per-task images and their combos.
    [[ "$n" != "$e"-* ]] || die "'$n' starts with '$e-', which names $e's per-task images"
  done
  # Leaves load every docker-bake.hcl under containers/: one more adds its targets.
  extra=$(find "$src/benchmarks/$n" \( -type l -o \( -name '*.hcl' -not -path "$src/benchmarks/$n/docker-bake.hcl" \) \) -print | head -1)
  [ -z "$extra" ] || die "$n holds ${extra#"$src/benchmarks/"}: a benchmark holds no link and no bake file but its docker-bake.hcl"
  bake="$src/benchmarks/$n/docker-bake.hcl"
  [ -f "$bake" ] || die "$n has no docker-bake.hcl"
  why=$(bake_ok "$bake" "$n") \
    || die "$n/docker-bake.hcl may hold only target \"benchmark-$n\" with context \"containers/benchmarks/$n\", target: contexts of core images, the HF_TOKEN secret and the tag \${REGISTRY}/benchmarks/$n:\${TAG}, not: $why"
done
for n in $names; do
  cp -R "$src/benchmarks/$n" "$root/containers/benchmarks/$n"
  git -C "$root" add -- "containers/benchmarks/$n"
done
list=$(printf '%s ' $names); list=${list% }
git -C "$root" -c user.name=overlay -c user.email=overlay@localhost \
  commit -q --no-verify -m "overlay: $list"
echo "overlay: $list"
