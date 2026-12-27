# Delivery

**Status:** Active
**Date:** June 2026

## Abstract

How Eval Containers is published. Every image is named immutably by its
build-input hash; `latest` and each SemVer release, set by the git tag, are
aliases of those digests, and the SemVer spans the per-benchmark
`eval-<benchmark>` compose artifacts, the Helm chart, and the Rust CLI
(top-level principle 9). These rules govern how a single tag releases fleet and
CLI together, which workflow owns which artifact, what the nightly channel
publishes, and the gates that keep a release honest.

## Terminology

The key words "MUST", "MUST NOT", "REQUIRED", "SHALL", "SHALL NOT", "SHOULD",
"SHOULD NOT", "RECOMMENDED", "MAY", and "OPTIONAL" in this document are to be
interpreted as described in [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119).
A *hash tag* is an image tag equal to the image's recorded build-input hash
(rule 12).

## Principles

1. **One tag, one release.** A release MUST be a single `vX.Y.Z` git tag that triggers both the image-fleet release and the CLI release.

2. **CLI release home.** The CLI release — binaries, installers, and the crates.io publish — MUST be produced by `.github/workflows/release.yml`.

3. **Fleet release home.** The image-fleet release — every fleet image and the per-benchmark `eval-<benchmark>` compose artifacts (one per benchmark) — MUST be produced by `.github/workflows/release-images.yml`.

4. **One Release owner.** A tag's GitHub Release object MUST be created and owned solely by the CLI release workflow.

5. **Tag-gated publishing.** The crate and any SemVer-tagged image fleet MUST be published only by a `vX.Y.Z` tag push or an explicit `workflow_dispatch`, never by a branch push.

6. **Version-agreement gate.** A tagged release MUST abort unless the git tag equals both the `Cargo.toml` and `Chart.yaml` versions.

7. **Immutable crate versions.** A published crates.io version MUST NOT be reused or republished.

8. **Release-curated changelog.** `CHANGELOG.md` MUST be updated only when cutting a release tag.

9. **Standard sections only.** `CHANGELOG.md` MUST contain only the Keep a Changelog sections: Added, Changed, Deprecated, Removed, Fixed, and Security.

10. **Consumer-visible entries only.** A `CHANGELOG.md` entry MUST record a change visible to a consumer of a release.

11. **Build inputs.** An image's build inputs MUST comprise its build context, the build inputs of every in-repo base image, and the resolved digests of its external base images.

12. **Recorded inputs.** Every published image MUST record a hash of its build inputs in its image configuration.

13. **Carried-forward images.** A released image whose build inputs are unchanged from a prior release MUST be retagged from that release's digest rather than rebuilt.

14. **Fail dirty.** An image whose recorded build-input hash is absent, unreadable, or different from the repository's computed hash MUST be treated as changed, as MUST an image that is missing any platform it is expected to publish.

14a. **Expected platforms are what the inputs can produce.** The platforms an image is expected to publish MUST be the platforms its own inputs can produce: declared in this repository where the choice is ours (`LABEL eval.platforms`), and otherwise inherited from the platforms its external base image actually publishes. They MUST NOT be read from the built image, which would let a half-built one certify itself complete, and MUST NOT be kept as a committed copy of a platform set an upstream owns, which goes stale the day that upstream adds one.

14b. **A failure is not a narrower expectation.** An image that failed to build for a platform its inputs can produce MUST remain changed until it is built. Publishing what did build is expected — a consumer on that platform can run it — but doing so MUST NOT narrow what the image is expected to publish, and its incompleteness MUST stay visible. Only what an input cannot produce may narrow the expectation.

15. **Gate parity.** A carried-forward image MUST pass every release gate that a freshly built image passes.

16. **Nightly channel.** The `latest` fleet channel MUST be published from the default branch at least once a day, publishing only images whose build inputs changed and, for a benchmark's images, only a benchmark listed in `containers/PUBLIC_BENCHMARKS` (`.agents/benchmarks/RULES.md:30a`). The same list gates every other step that publishes or promotes an image to `latest`, including a dispatch, a tag run and the stitching of per-arch tags. A run called from another repository publishes only that repository's benchmarks (`.agents/benchmarks/RULES.md:30a`).

17. **Verified publish.** A step that publishes an artifact MUST confirm the artifact is in the registry; a zero exit is not evidence. An artifact a stack cannot produce MUST be declared as such by the stack, never inferred from the text of a tool's error.

18. **Version tag.** Every published image MUST carry its hash tag.

19. **Immutable version tag.** A hash tag MUST NOT be repointed to a different digest.

20. **`latest` alias.** `latest` MUST resolve to the digest that carries the hash tag of the default-branch tip as of the channel's most recent publish.

21. **Pinned artifacts.** A published `eval-<benchmark>` compose artifact or `charts/eval` chart MUST default every image reference to a hash tag.

22. **Retention.** A published digest MUST be retained while `latest`, a `vX.Y.Z` release, or a published artifact resolves to it, and for 90 days after that ceases.

## References

- [Process](../RULES.md) — principle 9 (the one-version policy and version knobs); principle 13 (self-contained repo).
- [Repository, Naming & Compose](../compose/RULES.md) — rule 5 (version tags).
- [`release` skill](release/SKILL.md) — the procedure these outcomes constrain.
- [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/) — the format principles 10–11 constrain `CHANGELOG.md` to.

## Changelog

| Date | Change |
|------|--------|
| 2026-06-11 | Initial version. Lifts the unified fleet + CLI release outcomes out of the root `RELEASE.md` into the delivery topic, which had skills but no `RULES.md`. |
| 2026-06-11 | Rule 5: permit an explicit `workflow_dispatch` (manual re-run with a version input) alongside a tag push — the fleet workflow's escape hatch; still forbids branch-push publishes. |
| 2026-06-14 | Added principles 8–10: the changelog is edited only when cutting a release tag, restricted to the Keep a Changelog sections, and limited to consumer-visible changes. |
| 2026-08-09 | Added rules 11–15 (build inputs, recorded inputs, carried-forward images, fail dirty, gate parity): a release carries an unchanged image's digest forward instead of rebuilding it, keyed on a recorded build-input hash that fails dirty and exempts nothing from release gates. Defining inputs to include resolved external-base digests makes an upstream base bump a *changed* input, so CVE refreshes rebuild naturally. Supersedes the judgment-based `skip_published` dispatch knob (#227); answers the silent-staleness objection that closed #241 (content hash, not path mapping) and implements the change-detection follow-up blessed in #168. |
| 2026-06-14 | Rule 3 + Abstract: the single shared `evaluate` compose artifact is replaced by per-benchmark `eval-<benchmark>` artifacts (one self-contained compose per benchmark, flattened at publish). A published artifact can't carry a dynamic per-benchmark `include:` (publish flattens includes), so per-benchmark sidecars (EnterpriseOps-Gym, WebArena, …) are baked in at publish and consumed with a single `-f`. |
| 2026-08-10 | Added rule 17 (Verified publish). Three bugs of one shape surfaced in a single release: arch-partial images read fresh, the merge silently skipped refs whose names it had mangled, and `docker compose publish` declined osworld's host-bind-mounted stack while exiting 0 — every one trusted a process instead of confirming the artifact. The second sentence closes the door the third came through: tau-bench's un-publishable stack was recognised by matching a substring of an error message, so a stack that failed *differently* (or silently) fell through. A stack now declares `x-eval-publish: false` itself. |
| 2026-08-10 | Rule 14 extended to platform completeness: an image missing an expected platform is *changed*, not fresh. A hash-only test cannot see a half-built image — when one arch's leaf fails, the merge still stitches a `:latest` from the surviving arch, whose config carries the matching hash, so the image reads fresh forever and the missing arch never self-retries (found when the first cold full-fleet rebuild left `benchmarks/appworld` amd64-only yet green). Expected platforms default to `linux/amd64,linux/arm64`; an image that is single-arch by necessity declares its own set with `LABEL eval.platforms`, read from the committed source rather than from the registry so a broken image cannot vouch for itself. |
| 2026-09-14 | Added rules 14a (expected platforms are what the inputs can produce) and 14b (a failure is not a narrower expectation). Rule 14 asked whether an image has every platform it is *expected* to publish and left the expectation implicitly amd64+arm64 for anything that had not declared otherwise — so an image whose upstream base exists only for amd64 read as incomplete for ever. Measured across two consecutive releases: the same 104 images failed in both, identically — 80 swe-bench tasks whose Epoch base publishes no arm64 (`swe-bench.eval.arm64.<task>: not found`), 5 arch-pinned upstream images (`exec format error`), and 19 builds that are simply broken (10 of them on amd64). Rebuilt every release, failing the same way, for ever. 14a restores the distinction the pipeline had lost — impossible stops being retried, failed keeps being retried — and puts each fact where its owner keeps it: ours in the tree, upstream's read from upstream, never copied and never taken from the built image. 14b closes the other half: the 24 genuinely broken builds still publish what did build, because an amd64 image is runnable on amd64 and withholding it helps nobody, but they stay *changed* and visibly incomplete rather than being counted as finished. Nothing publishes less than before this rule; what changes is only which images stop being rebuilt for ever. |
| 2026-08-10 | Rule 5 rescoped from "the tagged image fleet" to "any versioned image fleet" — it gates *versioned* publishes, which a continuous `latest` publish is not. Added rule 16 (Continuous channel): a default-branch push MAY publish `latest`, and MUST publish only images whose build inputs changed — affordable exactly because rules 12–14 make "what changed" mechanical and rule 13 carries the rest forward. Versioned releases remain deliberate per rule 5; principle 9's "`latest` on `main`" becomes continuously true. |
| 2026-09-08 | Added rules 18–22 (version tag, immutable version tag, `latest` alias, pinned artifacts, retention) and the *hash tag* term; rule 5 rescoped from "any versioned" to "any SemVer-tagged" fleet, since a hash tag is a version every channel publishes. The recorded build-input hash (rule 12) becomes each image's immutable name; `latest` and each SemVer are aliases of hash-tagged digests; deploy artifacts pin hash tags, so a consumer's view stays consistent even when a default-branch publish is cancelled midway — the name is fixed by the source, and a later run lands the same tag. Why: no `vX.Y.Z` has ever completed (#501), `latest` is the only shipping channel yet neither pinnable nor atomic, and the registry already keeps every superseded digest untagged. Rule 19 retires `force_rebuild` (rule 13 already forbade rebuilding under an unchanged hash) and needs rule 12's hash to cover rule 11's external base digests, which it omits today. Abstract updated. #506 |
| 2026-09-09 | Rule 16 renamed Continuous → Nightly channel: `latest` is published from the default branch on a schedule, at least daily, instead of on every push — five consecutive per-push runs were cancelled by supersession on 2026-09-09 while `main` merged faster than the fleet could publish, and with hash tags (rules 18–20) a batched run costs only what changed. Rule 20 anchored to the channel's most recent publish: `latest` is always a complete snapshot of one `main` tip, never a mix, though not necessarily the newest tip. The on-demand route is unchanged — `workflow_dispatch` narrows to leaves, agents' combos, per-task and standalone — and rule 5 still gates SemVer. Abstract updated. #530 |
| 2026-09-14 | References: the compose document was renamed *Repository, Naming & Compose* when run outputs moved to the new [output](../output/RULES.md) topic (#467). No rule in this file changed. |
| 2026-12-03 | Rule 16: a benchmark's images are published only if the benchmark is on `containers/PUBLIC_BENCHMARKS` (benchmarks rule 30a). The nightly run republished about 1,700 benchmark images that had just been taken down from the public registry, because it enumerated every benchmark directory. |
| 2026-12-22 | Rule 16: a run called from another repository publishes only that repository's benchmarks (benchmarks rule 30a), so a private repository can build its own benchmarks with this pipeline. |
