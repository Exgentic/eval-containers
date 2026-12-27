#!/bin/bash
# rocket-chip's sbt, for the agent too, offline (#959).
#
# The rocket-chip bases set sbt up for root: their ENV points sbt's boot, ivy
# and global directories at /tools/sbt (root's) and coursier at /tools/coursier.
# run-agent starts the agent with `env -i`, so its `sbt` falls back to the
# wrapper's defaults, the same /tools/sbt, and fails on its root-owned lock; and
# nothing a build needs is cached anywhere the agent can write. Agents got by
# pointing sbt elsewhere and downloading sbt and every dependency again, which
# worked only because offline pods could still reach the internet.
#
# So the wrapper's defaults become the caller's own home for anyone but root
# (root's ENV sets all three, so the grader resolves exactly what it did), and
# its java the agent's JAVA_HOME, else the JDK the base's tools script names:
# upstream's agent gets both through BASH_ENV, and the agent, under `env -i`,
# would get neither: its PATH finds the system default, 17, which no build here
# runs on. Some graders build on /opt/jdk8 where the tools script names 11; an
# agent there sets JAVA_HOME, as upstream's must. And the agent's first build
# runs here, as the agent's would — its HOME, and that JDK — on a scratch copy
# of the repo, so the agent's caches hold what that build fetches. They are
# in /home/agent, which core/combination.Dockerfile chowns to the agent, and
# root never reads them. Run before patch-log4j.sh, which patches them too. Any
# other base is untouched, and a Mill-built repo gets no sbt build.
set -euo pipefail
[ -f /etc/rocket_chip_tools_path.sh ] || exit 0

# shellcheck disable=SC2016  # the inner shell's
jdk=$(env -i bash -c '. /etc/rocket_chip_tools_path.sh && echo "$JAVA_HOME"')
# shellcheck disable=SC2016  # the inner shell's
repo=$(env -i bash -c '. /etc/rocket_chip_tools_path.sh && echo "$ROCKETCHIP_HOME"')
[ -x "$jdk/bin/java" ] && [ -d "$repo" ] ||
  { echo "hwe-bench: the tools script names no JDK ($jdk) or repo ($repo)" >&2; exit 1; }

# shellcheck disable=SC2016  # the wrapper's, when it runs
sed -i '0,/^set -euo pipefail$/s//&\
if [ "$(id -u)" != 0 ]; then\
  export SBT_BOOT_DIR="${SBT_BOOT_DIR:-$HOME\/.sbt\/boot}" SBT_IVY_HOME="${SBT_IVY_HOME:-$HOME\/.ivy2}" \\\
    SBT_GLOBAL_BASE="${SBT_GLOBAL_BASE:-$HOME\/.sbt\/1.0}" PATH="${JAVA_HOME:-'"${jdk//\//\\/}"'}\/bin:$PATH"\
fi/' /usr/local/bin/sbt
grep -qF "PATH=\"\${JAVA_HOME:-$jdk}/bin:\$PATH\"" /usr/local/bin/sbt ||
  { echo "hwe-bench: /usr/local/bin/sbt is not the wrapper this expects" >&2; exit 1; }
# An sbt build is a build.sbt or, before sbt 1, project/*.scala alone; a Mill
# one has neither.
compgen -G "$repo/build.sbt" >/dev/null || compgen -G "$repo/project/*.scala" >/dev/null || exit 0

# sbt 0.13 runs on Java 8 alone, which those bases' graders build on; what a
# later sbt fetches does not depend on the JDK.
warm=$jdk
if grep -qs '^sbt\.version *= *0\.13\.' "$repo/project/build.properties" && [ -x /opt/jdk8/bin/java ]; then
  warm=/opt/jdk8
fi

scratch=$(mktemp -d)
cp -a "$repo/." "$scratch"
mkdir -p /home/agent
# Root, standing in for the agent: the agent's directories are named outright,
# as the wrapper names them for it and as its JVM's user.home (its passwd
# home, not $HOME) puts coursier's. Some old bases pin snapshots their
# repositories no longer serve, so their build fails online as well: once
# more for a passing network error, then the agent keeps what was fetched,
# which is what its own first build would have had. A build that hangs on a
# resolver stops at the timeout, once: a second try would hang again.
for try in 1 2; do
  rc=0
  (cd "$scratch" && timeout -k 30 2400 env -i HOME=/home/agent LANG=C.UTF-8 JAVA_HOME="$warm" \
    PATH="$warm/bin:/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin" \
    SBT_BOOT_DIR=/home/agent/.sbt/boot SBT_IVY_HOME=/home/agent/.ivy2 \
    SBT_GLOBAL_BASE=/home/agent/.sbt/1.0 COURSIER_CACHE=/home/agent/.cache/coursier/v1 \
    JAVA_TOOL_OPTIONS=-Duser.home=/home/agent \
    sbt compile test:compile </dev/null) || rc=$?
  [ "$rc" = 0 ] && break
  if [ "$try" = 2 ] || [ "$rc" = 124 ]; then
    echo "hwe-bench: this base's own sbt build fails online too (rc $rc); the agent keeps what it fetched" >&2
    break
  fi
done
rm -rf "$scratch"
