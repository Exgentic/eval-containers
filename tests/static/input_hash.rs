//! Build-input hash primitive — the "repository's computed hash" side of the
//! carried-forward contract (delivery/RULES.md rules 11–14).
//!
//! `containers/scripts/fleet-hash.sh` must be a pure function of the committed
//! tree at REF: deterministic, sensitive to any context change, cascading
//! through the *transitive* bake graph (a base-of-base edit dirties the leaf),
//! and blind to uncommitted worktree state. These are the properties the
//! selective-release machinery will trust, so they are proven on synthetic git
//! fixtures (where mutations are committed like the real tree) and the script
//! is exercised over the real repo. Offline, daemon-free (tests/static/RULES.md
//! rule 1): only `git`, `bash`, and awk/sed run. The graph parse itself is
//! separately gated against `docker buildx bake --print` by
//! `tests/static/fleet-hash.sweep.sh` (the static-composition CI job).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};
use test_support::repo_root;

fn script() -> PathBuf {
    repo_root().join("containers/scripts/fleet-hash.sh")
}

fn run(repo: &Path, git_ref: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new("bash");
    cmd.arg(script())
        .args(args)
        .env("REPO_ROOT", repo)
        .env("REF", git_ref)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("SKILLS_BENCH_REF");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().expect("run fleet-hash.sh")
}

fn fleet_hash_at(repo: &Path, git_ref: &str, args: &[&str]) -> String {
    let out = run(repo, git_ref, args, &[]);
    assert!(
        out.status.success(),
        "fleet-hash {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("fleet-hash output is utf8")
}

fn fleet_hash(repo: &Path, args: &[&str]) -> String {
    fleet_hash_at(repo, "HEAD", args)
}

/// Expect a loud failure: non-zero exit and the given stderr fragment.
fn expect_die(repo: &Path, args: &[&str], env: &[(&str, &str)], msg: &str) {
    let out = run(repo, "HEAD", args, env);
    assert!(
        !out.status.success(),
        "fleet-hash {args:?} unexpectedly succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(msg),
        "stderr for {args:?} lacks {msg:?}:\n{stderr}"
    );
}

/// target -> (hash, context-hash, bases-hash, externals)
fn rows(output: &str) -> HashMap<String, (String, String, String, String)> {
    output
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 5, "malformed row: {l}");
            (
                f[0].to_string(),
                (
                    f[1].to_string(),
                    f[2].to_string(),
                    f[3].to_string(),
                    f[4].to_string(),
                ),
            )
        })
        .collect()
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn is_tree_hash(s: &str) -> bool {
    s.len() == 40 && s.chars().all(|c| c.is_ascii_hexdigit())
}

// ── synthetic fixtures ──────────────────────────────────────────────────────

/// A throwaway git repo; the directory is removed on drop even when an
/// assertion fails mid-test.
struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Fixture {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("fleet-hash-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        Fixture(dir)
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, content).unwrap();
    }

    fn artifact(&self, kind: &str, name: &str, target: &str, deps: &[&str], dockerfile: &str) {
        let dir = format!("containers/{kind}/{name}");
        self.write(&format!("{dir}/Dockerfile"), dockerfile);
        let contexts = if deps.is_empty() {
            String::new()
        } else {
            let entries: String = deps
                .iter()
                .map(|d| format!("    \"${{REGISTRY}}/core/{d}\" = \"target:{d}\"\n"))
                .collect();
            format!("  contexts = {{\n{entries}  }}\n")
        };
        self.write(
            &format!("{dir}/docker-bake.hcl"),
            &format!(
                "target \"{target}\" {{\n  context = \"{dir}\"\n{contexts}  tags = [\"${{REGISTRY}}/{kind}/{name}:${{TAG}}\"]\n}}\n"
            ),
        );
    }

    fn commit(&self, msg: &str) {
        git(&self.0, &["add", "."]);
        git(&self.0, &["commit", "-q", "-m", msg]);
    }
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.email=test@test",
            "-c",
            "user.name=test",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Depth-2 chain with a diamond: leaf-a → base-y → base-x, leaf-c → {base-x,
/// base-y}, leaf-b independent. Deep enough that a non-transitive walk is
/// observably wrong (91/153 real targets sit at depth 2).
fn fleet_fixture(name: &str) -> Fixture {
    let fx = Fixture::new(name);
    fx.artifact(
        "core",
        "base-x",
        "base-x",
        &[],
        "FROM alpine:3.20\nRUN echo x\n",
    );
    fx.artifact(
        "core",
        "base-y",
        "base-y",
        &["base-x"],
        "FROM ${REGISTRY}/core/base-x:latest\nRUN echo y\n",
    );
    fx.artifact(
        "benchmarks",
        "leaf-a",
        "benchmark-leaf-a",
        &["base-y"],
        "FROM ${REGISTRY}/core/base-y:latest\nRUN echo a\n",
    );
    fx.artifact(
        "benchmarks",
        "leaf-b",
        "benchmark-leaf-b",
        &[],
        "FROM debian:12-slim\nRUN echo b\n",
    );
    fx.artifact(
        "benchmarks",
        "leaf-c",
        "benchmark-leaf-c",
        &["base-x", "base-y"],
        "FROM ${REGISTRY}/core/base-x:latest\nRUN echo c\n",
    );
    fx.commit("fixture");
    fx
}

/// Deterministic; a leaf edit moves only that leaf (context component); a
/// base-of-base edit cascades transitively through the diamond (bases
/// component) and spares independent leaves; REF pins the computation; the
/// uncommitted worktree is invisible.
#[test]
fn hash_is_deterministic_transitive_and_pure() {
    let fx = fleet_fixture("props");
    let repo = &fx.0;

    let first = fleet_hash(repo, &[]);
    assert_eq!(first, fleet_hash(repo, &[]), "two runs must be identical");
    let v0 = rows(&first);
    assert_eq!(v0.len(), 5);
    for (t, (hash, ctxh, basesh, _)) in &v0 {
        assert!(is_sha256(hash), "{t}: hash not sha256");
        assert!(is_tree_hash(ctxh), "{t}: context hash not a git tree hash");
        assert!(is_sha256(basesh), "{t}: bases hash not sha256");
    }
    assert_eq!(v0["base-x"].3, "alpine:3.20", "external FROM must surface");
    assert_eq!(v0["base-y"].3, "-", "in-repo FROM is not external");
    assert_eq!(v0["benchmark-leaf-b"].3, "debian:12-slim");

    // Leaf edit: only leaf-a moves, and only its context component.
    fx.write("containers/benchmarks/leaf-a/extra.txt", "changed\n");
    fx.commit("edit leaf-a");
    let v1 = rows(&fleet_hash(repo, &[]));
    assert_ne!(v1["benchmark-leaf-a"].0, v0["benchmark-leaf-a"].0);
    assert_ne!(v1["benchmark-leaf-a"].1, v0["benchmark-leaf-a"].1);
    assert_eq!(v1["benchmark-leaf-a"].2, v0["benchmark-leaf-a"].2);
    for t in ["base-x", "base-y", "benchmark-leaf-b", "benchmark-leaf-c"] {
        assert_eq!(v1[t], v0[t], "{t} must not move on a leaf-a edit");
    }

    // Base-of-base edit: base-x moves, and the cascade reaches base-y,
    // leaf-a (TRANSITIVELY — its direct dep is base-y), and diamond leaf-c,
    // in every case through the bases component only. leaf-b is untouched.
    fx.write("containers/core/base-x/extra.txt", "changed\n");
    fx.commit("edit base-x");
    let v2 = rows(&fleet_hash(repo, &[]));
    assert_ne!(v2["base-x"].0, v1["base-x"].0);
    for t in ["base-y", "benchmark-leaf-a", "benchmark-leaf-c"] {
        assert_ne!(v2[t].0, v1[t].0, "{t} must cascade on a base-x edit");
        assert_eq!(v2[t].1, v1[t].1, "{t}: context component must not move");
        assert_ne!(v2[t].2, v1[t].2, "{t}: bases component must move");
    }
    assert_eq!(v2["benchmark-leaf-b"], v1["benchmark-leaf-b"]);

    // REF pins the computation: hashing HEAD~1 reproduces the prior state.
    assert_eq!(rows(&fleet_hash_at(repo, "HEAD~1", &[])), v1);

    // Purity: uncommitted edits and uncommitted new artifacts are invisible.
    fx.write("containers/core/base-x/Dockerfile", "FROM busybox\n");
    fx.artifact(
        "benchmarks",
        "leaf-new",
        "benchmark-leaf-new",
        &[],
        "FROM scratch\n",
    );
    let v3 = rows(&fleet_hash(repo, &[]));
    assert_eq!(
        v3, v2,
        "uncommitted worktree state must not affect the hash"
    );
    assert!(!v3.contains_key("benchmark-leaf-new"));
}

/// The externals awk is a Dockerfile FROM parser; pin every branch: stage
/// aliases, --platform, scratch, ARG-default expansion, backslash-continued
/// SQL FROM, and heredoc `from … import` bodies.
#[test]
fn externals_parse_every_dockerfile_shape() {
    let fx = Fixture::new("externals");
    fx.artifact(
        "benchmarks",
        "shapes",
        "benchmark-shapes",
        &[],
        concat!(
            "ARG GO_VERSION=1.23\n",
            "FROM golang:${GO_VERSION} AS build\n",
            "FROM --platform=$BUILDPLATFORM alpine:3.20 AS helper\n",
            "FROM redis:7 AS redis\n",
            "FROM redis\n",
            "FROM build\n",
            "FROM scratch\n",
            "RUN duckdb -c \"COPY (SELECT 1) TO 'x' \\\n",
            "     FROM 'hf://datasets/fake@~parquet/x.parquet'\"\n",
            "RUN python3 <<'PYEOF'\n",
            "from difflib import SequenceMatcher\n",
            "from collections import Counter\n",
            "PYEOF\n",
        ),
    );
    fx.commit("shapes");
    let ext = &rows(&fleet_hash(&fx.0, &[]))["benchmark-shapes"].3;
    assert_eq!(
        ext, "alpine:3.20,golang:1.23,redis:7",
        "externals must expand ARG defaults, keep aliased first-use images, and \
         ignore stage reuse, scratch, SQL FROM continuations, and heredoc imports"
    );
}

/// The lockfile pins what every external resolves to, and that digest is a
/// build input (delivery rule 11): a change cascades exactly like a base edit
/// — through every closure that builds FROM it, via the bases component — and
/// spares the rest; a `local` mark, an unresolved entry, or a ref nothing
/// builds FROM folds nothing.
#[test]
fn lockfile_digests_are_build_inputs() {
    let fx = fleet_fixture("lockfile");
    let sha = |c: char| format!("sha256:{}", c.to_string().repeat(64));
    let v0 = rows(&fleet_hash(&fx.0, &[]));

    fx.write(
        "containers/externals.tsv",
        &format!(
            "alpine:3.20\t{}\nredis:7\t{}\nmlebench-env:latest\tlocal\n",
            sha('a'),
            sha('b')
        ),
    );
    fx.commit("lock alpine");
    let v1 = rows(&fleet_hash(&fx.0, &[]));
    for t in ["base-x", "base-y", "benchmark-leaf-a", "benchmark-leaf-c"] {
        assert_ne!(
            v0[t].0, v1[t].0,
            "{t} builds FROM alpine (itself or via a base) and must move"
        );
    }
    assert_eq!(
        v0["benchmark-leaf-b"].0, v1["benchmark-leaf-b"].0,
        "leaf-b never touches alpine"
    );
    assert_eq!(
        v0["base-x"].3, v1["base-x"].3,
        "the externals column lists refs, not digests"
    );

    fx.write(
        "containers/externals.tsv",
        &format!("alpine:3.20\t{}\n", sha('c')),
    );
    fx.commit("bump alpine");
    let v2 = rows(&fleet_hash(&fx.0, &[]));
    assert_ne!(
        v1["base-x"].0, v2["base-x"].0,
        "a moved digest is a changed input"
    );
    assert_eq!(
        v1["base-y"].1, v2["base-y"].1,
        "base-y's own context did not change"
    );
    assert_ne!(
        v1["base-y"].2, v2["base-y"].2,
        "the move rides base-y's bases component"
    );

    fx.write("containers/externals.tsv", "alpine:3.20\tunresolved\n");
    fx.commit("unresolved");
    let v3 = rows(&fleet_hash(&fx.0, &[]));
    assert_eq!(
        v0["base-x"].0, v3["base-x"].0,
        "only a sha256 digest is an input"
    );
}

/// containers/externals.tsv must name exactly the externals the fleet builds
/// FROM (fleet-hash column 5, minus per-build `${…}` refs), each pinned to a
/// digest or marked `local` — a missing or unresolved entry would silently
/// drop an input (delivery rule 14, fail dirty).
#[test]
fn lockfile_covers_every_external_base() {
    let repo = repo_root();
    let mut want: Vec<String> = rows(&fleet_hash(&repo, &[]))
        .values()
        .flat_map(|r| r.3.split(',').map(str::to_string).collect::<Vec<_>>())
        .filter(|e| e != "-" && !e.contains("${"))
        .collect();
    want.sort();
    want.dedup();
    let lock = std::fs::read_to_string(repo.join("containers/externals.tsv"))
        .expect("read containers/externals.tsv");
    let mut have = Vec::new();
    for line in lock.lines() {
        let (r, d) = line
            .split_once('\t')
            .unwrap_or_else(|| panic!("externals.tsv: not ref<TAB>digest: {line}"));
        assert!(
            d == "local" || d.strip_prefix("sha256:").is_some_and(is_sha256),
            "externals.tsv: {r} is not pinned: {d} — refresh with external-drift.sh"
        );
        have.push(r.to_string());
    }
    have.sort();
    assert_eq!(
        have, want,
        "containers/externals.tsv must list exactly the fleet's external bases — \
         refresh it with `external-drift.sh containers/externals.tsv`"
    );
}

/// Malformed inputs and misuse must fail loudly (exit 2 + a named cause),
/// never produce a hash — a wrong hash fails open into a stale release.
#[test]
fn error_paths_fail_loud() {
    let two = Fixture::new("two-targets");
    two.artifact("core", "ok", "ok", &[], "FROM scratch\n");
    two.write(
        "containers/core/ok/docker-bake.hcl",
        "target \"ok\" {\n  context = \"containers/core/ok\"\n}\ntarget \"sneaky\" {\n  context = \"containers/core/ok\"\n}\n",
    );
    two.commit("two targets");
    expect_die(&two.0, &[], &[], "declares a second target");

    let noctx = Fixture::new("no-context");
    noctx.artifact("core", "ok", "ok", &[], "FROM scratch\n");
    noctx.write(
        "containers/core/ok/docker-bake.hcl",
        "target \"ok\" {\n  tags = [\"x\"]\n}\n",
    );
    noctx.commit("no context");
    expect_die(&noctx.0, &[], &[], "has no context line");

    let unknown = Fixture::new("unknown-dep");
    unknown.artifact("core", "ok", "ok", &["ghost"], "FROM scratch\n");
    unknown.commit("unknown dep");
    expect_die(&unknown.0, &[], &[], "depends on unknown target ghost");

    let nodf = Fixture::new("no-dockerfile");
    nodf.artifact("core", "ok", "ok", &[], "FROM scratch\n");
    std::fs::remove_file(nodf.0.join("containers/core/ok/Dockerfile")).unwrap();
    nodf.commit("no dockerfile");
    expect_die(&nodf.0, &[], &[], "Dockerfile missing");

    let ok = fleet_fixture("misuse");
    expect_die(&ok.0, &["frobnicate"], &[], "unknown command");
    expect_die(&ok.0, &["per-task", "leaf-a", ""], &[], "usage:");
    expect_die(&ok.0, &["per-task", "leaf-a", "a b"], &[], "whitespace");
    expect_die(
        &ok.0,
        &["per-task", "leaf-a", "t0"],
        &[("SKILLS_BENCH_REF", "x")],
        "out-of-tree ref override",
    );
}

/// The real repo: every per-artifact bake file yields exactly one row,
/// byte-identically across runs, and the combo/per-task providers are
/// sensitive to each of their inputs.
#[test]
fn real_repo_hashes_every_target() {
    let root = repo_root();
    let bake_files: usize = ["core", "gateways", "agents", "benchmarks", "models"]
        .iter()
        .map(|kind| {
            std::fs::read_dir(root.join("containers").join(kind))
                .expect("read kind dir")
                .filter_map(Result::ok)
                .filter(|e| e.path().join("docker-bake.hcl").is_file())
                .count()
        })
        .sum();

    let raw = fleet_hash(&root, &[]);
    assert_eq!(
        raw,
        fleet_hash(&root, &[]),
        "real-repo runs must be byte-identical"
    );
    let all = rows(&raw);
    assert_eq!(
        all.len(),
        bake_files,
        "one row per per-artifact bake file (note: this mirrors the script's \
         own glob; the independent oracle is fleet-hash.sweep.sh vs bake --print)"
    );
    for (t, (hash, ctxh, _, _)) in &all {
        assert!(is_sha256(hash), "{t}: hash not sha256");
        assert!(is_tree_hash(ctxh), "{t}: context hash not a git tree hash");
    }
    assert!(all.contains_key("benchmark-aime") && all.contains_key("entrypoint"));

    // Combo: sensitive to the agent axis, and standalone differs from lean.
    let cc = rows(&fleet_hash(&root, &["combo", "aime", "claude-code"]));
    let cx = rows(&fleet_hash(&root, &["combo", "aime", "codex"]));
    let lean = &cc["evals/aime--claude-code"];
    assert_ne!(
        lean.0, cx["evals/aime--codex"].0,
        "combo must track the agent"
    );
    assert_ne!(
        lean.0, cc["evals/aime--claude-code-standalone"].0,
        "standalone must differ from the lean combo"
    );

    // Per-task combo: rows follow the <bench>-<tid> naming, the hash tracks
    // the task id, and the no-task hashes above stay the definition-frozen ones.
    let ct0 = rows(&fleet_hash(&root, &["combo", "aime", "claude-code", "T-0"]));
    let ct1 = rows(&fleet_hash(&root, &["combo", "aime", "claude-code", "T-1"]));
    let p0 = &ct0["evals/aime-t-0--claude-code"];
    assert_ne!(
        p0.0, ct1["evals/aime-t-1--claude-code"].0,
        "per-task combo hash must track the task id"
    );
    assert_ne!(
        p0.0, lean.0,
        "per-task combo must differ from the shared combo"
    );
    assert_ne!(
        p0.0, ct0["evals/aime-t-0--claude-code-standalone"].0,
        "per-task standalone must differ from its lean variant"
    );
    // …and a long id is named by its task image name (benchmarks/RULES.md 24j).
    let long = rows(&fleet_hash(
        &root,
        &[
            "combo",
            "aime",
            "claude-code",
            &format!("T-{}_Z", "x".repeat(77)),
        ],
    ));
    let cut = format!("evals/aime-t-{}--claude-code", "x".repeat(77));
    assert!(
        long.contains_key(&cut),
        "a per-task combo must be named by its task image name, not {:?}",
        long.keys()
    );

    // Per-task: sensitive to the task id, sharing the benchmark's components.
    let t0 = rows(&fleet_hash(
        &root,
        &["per-task", "terminal-bench", "task-0"],
    ));
    let t1 = rows(&fleet_hash(
        &root,
        &["per-task", "terminal-bench", "task-1"],
    ));
    let (r0, r1) = (
        &t0["per-task/terminal-bench/task-0"],
        &t1["per-task/terminal-bench/task-1"],
    );
    assert_ne!(r0.0, r1.0, "per-task hash must track the task id");
    let bench = &all["benchmark-terminal-bench"];
    assert_ne!(
        r0.0, bench.0,
        "per-task hash must differ from the benchmark's"
    );
    assert_eq!(
        (&r0.1, &r0.2, &r0.3),
        (&bench.1, &bench.2, &bench.3),
        "per-task rows share the benchmark's components"
    );
}

/// A whole benchmark's task list costs one pass, not one per task (#452): every
/// per-task image shares its benchmark's closure and differs only by the id
/// mixed in, so the batch and stdin forms MUST be byte-identical to repeating
/// the single form. That identity is what makes pricing ~660 per-task images'
/// freshness affordable on every push to the default branch.
#[test]
fn per_task_hashes_in_batch_match_the_single_form() {
    let root = repo_root();
    let (t0, t1) = ("task-0", "task-1");
    let one_by_one = format!(
        "{}{}",
        fleet_hash(&root, &["per-task", "terminal-bench", t0]),
        fleet_hash(&root, &["per-task", "terminal-bench", t1])
    );

    assert_eq!(
        fleet_hash(&root, &["per-task", "terminal-bench", t0, t1]),
        one_by_one,
        "the batch form must emit exactly the rows the single form does"
    );

    let piped = Command::new("bash")
        .arg("-c")
        .arg(format!(
            "printf '%s\\n%s\\n\\n' {t0} {t1} | bash {} per-task terminal-bench",
            script().display()
        ))
        .current_dir(&root)
        .output()
        .expect("run fleet-hash.sh per-task via stdin");
    assert!(
        piped.status.success(),
        "stdin form failed:\n{}",
        String::from_utf8_lossy(&piped.stderr)
    );
    assert_eq!(
        String::from_utf8(piped.stdout).expect("utf8"),
        one_by_one,
        "ids on stdin must hash identically, and a blank line is noise, not a task"
    );
}

/// `combo` with no arguments reads `<benchmark> <agent> [task]` triples on stdin
/// and must print exactly what the same single calls print, in order: the
/// release computes every combo's hash in one such call (enumerate ships
/// `hashes.tsv`), so a divergence here would publish an image under a hash no
/// single call would ever reproduce.
#[test]
fn combo_stdin_form_matches_the_single_calls() {
    let root = repo_root();
    let singles = [
        fleet_hash(&root, &["combo", "aime", "claude-code"]),
        fleet_hash(&root, &["combo", "aime", "codex"]),
        fleet_hash(
            &root,
            &["combo", "skills-bench", "claude-code", "Citation-Check"],
        ),
    ]
    .concat();
    let piped = Command::new("bash")
        .arg("-c")
        .arg(format!(
            "printf '%s\\n' 'aime claude-code' 'aime codex' 'skills-bench claude-code Citation-Check' | bash {} combo",
            script().display()
        ))
        .current_dir(&root)
        .output()
        .expect("run fleet-hash.sh combo via stdin");
    assert!(
        piped.status.success(),
        "stdin form failed:\n{}",
        String::from_utf8_lossy(&piped.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&piped.stdout),
        singles,
        "combo stdin form must print exactly the single-call rows, in order"
    );
}

/// Every in-repo base image the combo targets COPY from MUST be folded into the
/// combo's closure (delivery/RULES.md rule 11) — including the edge, whose
/// omission let a changed `containers/core/edge/**` leave every combo hash
/// unmoved, so `carry()` retagged the previous digest forever and the edge could
/// never propagate into an otherwise-unchanged eval image (#559: per-task
/// benchmarks shipped with no `/opt/edge` and recorded zero LLM calls).
///
/// The required parent set is DERIVED from the real
/// `containers/core/combination.docker-bake.hcl` — each target's `args` block
/// names the `*_IMAGE` variables it consumes, and each variable's default names
/// the in-repo target it points at — so a parent added tomorrow is held to this
/// without editing the test. The real HCL and Dockerfile are copied into a
/// fixture, the one place each parent's context can be mutated and the cascade
/// observed (the checked-out tree is read-only here).
#[test]
fn combo_closure_folds_in_every_in_repo_base() {
    let root = repo_root();
    let hcl = std::fs::read_to_string(root.join("containers/core/combination.docker-bake.hcl"))
        .expect("read combination.docker-bake.hcl");

    // variable "X_IMAGE" { default = "${REGISTRY}/<dir>:${TAG}" } -> (X_IMAGE, dir).
    // This is the same derivation fleet-hash.sh's `parent_target` performs.
    let mut points_at: HashMap<String, String> = HashMap::new();
    for line in hcl.lines() {
        let Some(rest) = line.trim().strip_prefix("variable \"") else {
            continue;
        };
        let Some((var, rest)) = rest.split_once('"') else {
            continue;
        };
        let Some((_, rest)) = rest.split_once("\"${REGISTRY}/") else {
            continue;
        };
        let Some((dir, _)) = rest.split_once(":${TAG}\"") else {
            continue;
        };
        points_at.insert(var.to_string(), dir.to_string());
    }
    assert!(
        points_at.contains_key("EDGE_IMAGE"),
        "combination.docker-bake.hcl must default EDGE_IMAGE to an in-repo core/edge \
         ref — the closure this test demands is derived from these defaults"
    );

    // Which of those does each combo target consume? The lean row (`eval`) and
    // the standalone row (`eval-standalone`) hash separately, and standalone
    // builds ON the lean base via the eval-base context, so it owes the union.
    let args_of = |target: &str| -> Vec<String> {
        let body = hcl
            .split(&format!("target \"{target}\" {{"))
            .nth(1)
            .unwrap_or_else(|| panic!("no `{target}` target in combination.docker-bake.hcl"))
            .split("\n}")
            .next()
            .expect("target body");
        points_at
            .keys()
            .filter(|v| {
                body.lines()
                    .any(|l| l.trim_end().ends_with(&format!("= {v}")))
            })
            .cloned()
            .collect()
    };
    let lean = args_of("eval");
    let mut standalone = args_of("eval-standalone");
    standalone.extend(lean.iter().cloned());
    assert!(
        lean.contains(&"EDGE_IMAGE".to_string()),
        "the lean `eval` target must pass EDGE_IMAGE — combination.Dockerfile COPYs \
         /opt/edge from that stage"
    );
    // Not vacuous: the lean row must NOT claim every parent, or the negative
    // half below (a parent it does not consume must leave its hash still) never
    // runs and the test would pass on a closure that folds in everything blindly.
    assert!(
        lean.len() < points_at.len(),
        "at least one parent must be standalone-only, or this test proves nothing \
         about over-inclusion: lean={lean:?} all={:?}",
        points_at.keys().collect::<Vec<_>>()
    );

    // A fixture carrying the REAL combination files, one benchmark, one agent,
    // and a stub context for every in-repo parent the HCL points at.
    let fx = Fixture::new("combo-bases");
    for f in [
        "containers/core/combination.docker-bake.hcl",
        "containers/core/combination.Dockerfile",
        "containers/core/standalone.Dockerfile",
    ] {
        fx.write(
            f,
            &std::fs::read_to_string(root.join(f)).expect("read real combination file"),
        );
    }
    // combination.Dockerfile COPYs from these two trees; they are combo context.
    fx.write("containers/core/runner/run", "#!/bin/sh\n");
    fx.write("containers/core/entrypoint/entrypoint.sh", "#!/bin/sh\n");
    fx.artifact("benchmarks", "b", "benchmark-b", &[], "FROM scratch\n");
    fx.artifact("agents", "a", "agent-a", &[], "FROM scratch\n");
    for dir in points_at.values() {
        let (kind, name) = dir.split_once('/').expect("kind/name in the default ref");
        // fleet-hash's target_for_dir keys on the context path, so the stub's
        // target name is free; use the dir's own leaf.
        fx.artifact(kind, name, name, &[], "FROM scratch\n");
    }
    fx.commit("fixture");

    let combo = |fx: &Fixture| rows(&fleet_hash(&fx.0, &["combo", "b", "a"]));
    let base = combo(&fx);

    // Each parent in turn: editing its context must move the hash of every row
    // that consumes it, through the BASES component, never the context one.
    for (var, dir) in &points_at {
        let probe = format!("containers/{dir}/probe.txt");
        fx.write(&probe, "changed\n");
        fx.commit("probe");
        let now = combo(&fx);
        for (target, owed) in [
            ("evals/b--a", &lean),
            ("evals/b--a-standalone", &standalone),
        ] {
            let (was, is) = (&base[target], &now[target]);
            if owed.contains(var) {
                assert_ne!(
                    was.0, is.0,
                    "{target} passes {var} (-> containers/{dir}) but its hash did not move \
                     when that context changed: the closure omits it, so an unchanged combo \
                     is carried forward with the stale base forever (delivery/RULES.md \
                     rules 11/13, #559)"
                );
                assert_ne!(
                    was.2, is.2,
                    "{target}: a {var} change must ride the bases component"
                );
                assert_eq!(
                    was.1, is.1,
                    "{target}: a {var} change must not move the context component"
                );
            } else {
                assert_eq!(
                    was.0, is.0,
                    "{target} does not pass {var}; its hash must not move"
                );
            }
        }
        // Roll back so every parent is measured against the same baseline.
        std::fs::remove_file(fx.0.join(&probe)).unwrap();
        fx.commit("revert probe");
        assert_eq!(combo(&fx), base, "rollback must restore the baseline");
    }
}
