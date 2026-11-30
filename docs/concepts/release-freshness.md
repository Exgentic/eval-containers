# Release freshness

*Concept · for operators · derives from [`.agents/delivery/RULES.md`](../../.agents/delivery/RULES.md) rules 11–15, [`.agents/RULES.md`](../../.agents/RULES.md) principle 9.*

Every fleet image carries a label, `eval.input-hash`, recording a hash of its
build inputs: the git tree of its build context and of every in-repo base it
builds on, plus (for per-task images) the task id. The hash is a pure function
of the repository at a commit — computable offline, identically, by anyone:

```bash
containers/scripts/fleet-hash.sh                  # every image's expected hash
containers/scripts/fleet-status.sh v0.2.0         # compare a published tag
```

`fleet-status` classifies every image at a tag as **fresh** (recorded hash
matches the repo), **stale**, **unlabeled**, or **absent** — everything
non-fresh counts as *changed*, and absent/unreadable fails dirty rather than
fresh. The dispatchable **Fleet status** workflow runs the same sweep against
any tag and summarizes the fleet's freshness in one page.

## What a version tag means

Image builds are not bit-reproducible (package resolution moves under
identical inputs), so rebuilding an *unchanged* image would silently ship
different bits under the new version. The release therefore does the safer
thing: **an image whose inputs are unchanged from the prior release is
retagged from that release's digest — same bits, new tag — instead of being
rebuilt.** A version tag pins a *coherent, tested set of inputs*, not a build
timestamp; two consecutive versions may share digests for images whose inputs
did not change, and each image's SLSA provenance honestly names the run that
actually built it.

Only images work this way. Artifacts that embed the version in their own bytes
— the per-benchmark `eval-<benchmark>` compose artifacts, the Helm chart, the
CLI — are republished fresh on every release by definition.

## The nightly `latest` channel

`:latest` is published from `main` once a night
([delivery rule 16](../../.agents/delivery/RULES.md)) — and publishes **only
what changed** since the last publish. The release workflow computes the stale
set up front and prunes every build matrix to it: a day that touched one
benchmark rebuilds that benchmark (and its combos), a day that touched a
shared base rebuilds the base and everything the cascade reaches, and a quiet
night publishes nothing. Per-task images ride the same channel, pruned the
same way. Every image is published under its hash tag first and `latest` is
repointed after ([rules 18–20](../../.agents/delivery/RULES.md)), so a run
that dies midway leaves `latest` a complete snapshot of an earlier tip, never
a mix (a build that fails on one architecture is covered below), and the next
night lands the same names. Versioned `vX.Y.Z` releases
remain separate, deliberate, tag-triggered events — they process the full
fleet so every image gains the new tag (built or carried forward), pass the
CVE gate, and are what consumers should pin. Need something before tonight?
[Publish on demand](../guides/publish-on-demand.md).

**When one architecture fails to build.** An image's hash tag holds only
builds that record the image's expected hash; a leftover build from an earlier
run is never joined in, and a published hash tag is never shrunk. So when one
architecture fails, the hash tag, and `latest` with it, holds only the
architecture that built until a later run builds the other; `latest` stays
where it was only when no architecture built
([delivery rules 14b and 19–20](../../.agents/delivery/RULES.md)). It is not
held on the previous image instead: runs pull combos and model gateways by
`latest`, and a held `latest` would keep them on the old image with no error,
while a missing architecture fails visibly ("no matching manifest"). Combos are
built from their parents' hash tags, never from `latest`, so a parent that
failed to build fails its combos rather than shipping them on the old parent
(#837).

## Refreshing upstream bases

The input hash sees the repository only, so the digest of every external base
image (`python:3.12-slim`, …) lives in the repository too:
`containers/externals.tsv`, one `ref<TAB>digest` line per base the fleet builds
`FROM`. To pick up upstream fixes, refresh it and commit — the next nightly
(or a [dispatch](../guides/publish-on-demand.md)) then rebuilds exactly the
images whose base moved:

```bash
containers/scripts/external-drift.sh containers/externals.tsv > /tmp/externals.tsv; mv /tmp/externals.tsv containers/externals.tsv
```

Nothing rebuilds under an unchanged hash ([delivery rule 19](../../.agents/delivery/RULES.md)):
an image's hash tag names one set of bytes for good, so a refresh is always a
new input, never a repoint. The CVE gate scans whatever the release tag points
to, carried-forward or freshly built, so a stale-but-carried base cannot slip
through a gated release unscanned.
