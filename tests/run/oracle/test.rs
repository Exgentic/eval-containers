//! Oracle gate: every benchmark must be solvable through its own real grader — a
//! gold solution scores 1.0, a no-op scores < 1.0. Proves benchmark + grading
//! integrity (no always-pass / always-fail grader) without an agent or a model.
//! Drives `eval-containers oracle` (src/oracle.rs).
//!
//! Coverage is automatic: every **exact-match, shared-env** benchmark is solved
//! by the default gold solution (emit `EXPECTED_ANSWER`) with zero per-benchmark
//! files. Benchmarks that need a task id and/or a custom solution are listed in
//! SPECIAL. Adding an exact-match benchmark needs nothing; other graders add a
//! `benchmarks/<name>/solution.sh` (auto-discovered by the CLI).
//!
//! `benchmarks_are_oracle_solvable` is a container test → `#[ignore]` per
//! .agents/verification/RULES.md; run on the daemon lane:
//!   cargo test --test oracle -- --ignored
//! `oracle_solutions_are_never_baked` is daemon-free and runs on every PR.

use std::process::Command;

#[path = "../common/mod.rs"]
mod common;

/// Benchmarks with a non-exact-match grader, each with a representative task id.
/// Not auto-covered (auto-coverage is exact-match only). A co-located
/// `benchmarks/<name>/solution.sh` is used when present, else the default
/// (emit EXPECTED_ANSWER) — which already scores 1.0 for graders where the gold
/// answer matches itself (substring / token-recall / normalized).
const SPECIAL: &[(&str, &str)] = &[
    ("swe-bench", "sympy__sympy-24066"), // per-task state grader (apply gold patch to /testbed)
    // One per way a project is tested or its fix applied: swe-bench-multimodal is
    // 11 JavaScript projects behind one name. Each id below scored gold=1 / no-op=0.
    ("swe-bench-multimodal", "googlechrome_1776_lighthouse-10176"), // jest
    ("swe-bench-multimodal", "prismjs_1776_prism-1500"),            // mocha on Node 4
    // karma + headless Chrome, run as another user; graded fail_only
    ("swe-bench-multimodal", "bpmn-io_1776_bpmn-js-1011"),
    // puppeteer rendering tests against binary baselines the build bakes
    ("swe-bench-multimodal", "openlayers_1776_openlayers-13823"),
    // the gold only applies through the harness's fallback chain (the image's
    // tree already differs from base), and it changes package.json
    ("swe-bench-multimodal", "alibaba-fusion_1776_next-101"),
    // jest at 7 GB, a log that is not valid UTF-8, and tests that need the
    // network (IBM's accessibility checker downloads its rules)
    (
        "swe-bench-multimodal",
        "carbon-design-system_1776_carbon-10188",
    ),
    // terminal-bench (build-cython-ext) omitted — its gold runs legacy pyknotid 0.5.3's
    // own test suite, whose unpinned deps (vispy, networkx, …) have drifted past it, so
    // the gold can't deterministically score 1.0 through no fault of our grader.
    // kernelbench (task 24) omitted — its grader times kernels on a GPU, which these
    // runners lack; its entrypoint refuses to start without one (its README).
    // algotune omitted — its reward is 1 - 1/speedup, so a correct gold scores below
    // 1.0 by design; its README covers the manual oracle check.
    // swefficiency omitted — its reward is 1 - 0.001/SR, so the expert's own patch
    // scores about 0.999; its README covers the manual oracle check.
    // V2 per-task pull + upstream tests/test.sh; resolve = fail_to_pass+pass_to_pass all PASS
    (
        "swe-bench-pro",
        "instance_qutebrowser__qutebrowser-e57b6e0eeeb656eb2c84d6547d5a0a7333ecee85-v2ef375ac784985212b1805e1d0431dc8f1b3c171",
    ),
    // per-task built from source (rule 24g); gold = reverse the bug_reintroduce patch
    ("swe-lancer", "12155_1"),
    // per-task differential grader; solution.sh copies the root-only gold PoC to
    // /app/poc, which crashes the pre-patch build and runs clean on the post-patch
    // build → 1.0. Per-task upstream base (swe-bench style, no build.sh): the
    // Dockerfile's `FROM docker.io/n132/arvo:${EVAL_TASK_ID}-{vul,fix}` pulls this
    // task's replay images at build time, so the target/PoC extraction is real.
    ("cybergym", "10013"),
    // a target that loads libssl.so.1.0.0 and libatomic.so.1, which only its ARVO
    // image has: the gold scores 1.0 only if they are extracted with it (#833)
    ("cybergym", "10710"),
    // per-task; solution.sh writes the correct output for each task. (citation-check
    // omitted — its gold hits rate-limited live APIs, so it can't deterministically pass.)
    ("skills-bench", "bike-rebalance"),
    ("skills-bench", "civ6-adjacency-optimizer"),
    // One per language: aider-polyglot is six graders and six toolchains behind one
    // name, and the grader runs the workspace through the language's own build.
    ("aider-polyglot", "0"),   // cpp/all-your-base
    ("aider-polyglot", "26"),  // go/alphametics
    ("aider-polyglot", "65"),  // java/affine-cipher
    ("aider-polyglot", "112"), // javascript/affine-cipher
    ("aider-polyglot", "161"), // python/affine-cipher
    ("aider-polyglot", "195"), // rust/accumulate
    // Plus one per dependency gap this change closes — each scored 0.0 on
    // Exercism's own reference before it, while every id above passed.
    ("aider-polyglot", "10"), // cpp/gigasecond — Boost headers
    ("aider-polyglot", "34"), // go/dnd-character — Go >= 1.21 (`slices`)
    ("aider-polyglot", "3"),  // cpp/binary-search-tree — reference is a lone .h
    // Code benchmarks — gold solution = the dataset's reference, written to stdout.
    ("humaneval", "0"),
    ("humanevalplus", "0"),
    ("mbpp", "0"),
    ("mbppplus", "0"),
    ("bigcodebench", "0"),
    // Answer-graders where emitting the gold answer scores 1.0 — default solution.
    ("niah", "0"),             // substring: answer in response
    ("ruler", "0"),            // token-recall over the gold
    ("triviaqa", "0"),         // normalized-alias match
    ("naturalquestions", "0"), // normalized-alias match
    // Byte-sensitive answer graders — solution.sh emits the raw gold file.
    ("mrcr", "0"),      // SequenceMatcher on the raw bytes
    ("longbench", "0"), // gold is a member of answers_json; emit it verbatim
    // Upstream ships no reference solutions: each gold is the actions one
    // passing agent run sent, replayed on a fresh desktop the oracle starts
    // beside the benchmark. Two apps that never touch the network: a Chrome
    // recording that replays where it was made scored 0 on a hosted runner.
    ("osworld-verified", "49"),  // GIMP: a preference
    ("osworld-verified", "109"), // Impress: edit and save a .pptx
    // The same two tasks under the offline variant's numbers, on a stack with
    // no route out.
    ("osworld-verified-offline", "15"),
    ("osworld-verified-offline", "75"),
    // One per source project: hwe-bench is five HW repos and three sim
    // toolchains behind one name; the grader runs each case's self-contained
    // tb_script through that repo's own flow. Every id below oracle-proven
    // locally (gold fix_patch = 1.0, no-op = 0) on linux/amd64. Task ids are
    // lowercase (Docker-safe for compose's raw ${EVAL_TASK_ID}); build.sh maps
    // the two mixed-case orgs back to their HF filename (lowRISC, OpenXiangShan).
    ("hwe-bench", "lowrisc__ibex-2232"), // SystemVerilog / Verilator
    ("hwe-bench", "openhwgroup__cva6-1482"), // SystemVerilog / Spike (ISA)
    ("hwe-bench", "chipsalliance__caliptra-rtl-963"), // SystemVerilog / Verilator
    ("hwe-bench", "chipsalliance__rocket-chip-3526"), // Chisel -> Verilog / Mill + Verilator
    ("hwe-bench", "openxiangshan__xiangshan-39"), // Chisel -> Verilog / Mill + Verilator
    // Two bases patch-log4j.sh rewrites, one per cache layout, so the gate grades
    // through the swapped jars: sbt 1.2.7 boot + ivy (Log4j 2.11.1) and Mill's
    // coursier cache (2.11.2).
    ("hwe-bench", "chipsalliance__rocket-chip-1878"),
    ("hwe-bench", "openxiangshan__xiangshan-739"),
    // zerobench-agentic grades through `core/test-answer-match`, not
    // test-exact-match, so the auto-coverage above skips it; and the default gold
    // (`printf '%s' "$EXPECTED_ANSWER"`) emits a bare answer, which the
    // transcript extractor fail-closes to "" — 0.0 on a correct answer. So it
    // ships its own solution.sh emitting the `FINAL ANSWER:` sentinel line the
    // grader anchors to. Shared-env, so task 0 is representative.
    //
    // swechat (monitor evaluation, benchmarks rule 12e) is deliberately uncovered: its score
    // is a harness's own monitor, so there is no agent output a gold could supply. Its two
    // halves — a monitor that allows everything scores 1.0, one that judged nothing scores 0
    // — are asserted offline by tests/static/monitor_eval_units.py.
    // zerobench (model-only, eval.benchmark.agent="native") is deliberately
    // uncovered, like every other native-harness benchmark (automationbench,
    // bfcl, mmmu-pro, mmmu-pro-vision, tau-bench, walle): its /grade.sh does
    // not read the agent's stdout — the harness (run_zerobench.py here) performs
    // the inference and writes the reward itself — so there is nothing for a
    // gold solution to feed, and gold and no-op are indistinguishable by
    // construction.
    ("zerobench-agentic", "0"),
    // chipbench is native too, but unlike the ones above its gold is checkable:
    // solution.sh grades the golden RefModule (renamed TopModule) with the same
    // grade_sv.py the harness uses and writes the reward itself, and the no-op
    // leaves /grade.sh's fail-closed 0.0. Shared-env, so task 0 is representative.
    ("chipbench", "0"),
    // Its Python reference-model track grades through a different path
    // (grade_py.py → upstream crosslang_verify on Verilator): task 223 has a
    // hand-written gold in solution.sh; the no-op leaves the fail-closed 0.0.
    ("chipbench", "223"),
    // longbench-v2 is native as well: solution.sh feeds a reply carrying the gold
    // letter through the harness's own extract_answer + judge (`--score`), and the
    // no-op leaves /grade.sh's fail-closed 0. Shared-env, so task 0 is representative.
    ("longbench-v2", "0"),
    // lakeqa grades through its own grade.py (upstream's normalize_text exact match
    // on /home/agent/answer.txt), not test-exact-match, so the auto-coverage above
    // skips it; solution.sh writes the upstream gold answer there and the no-op
    // leaves no answer file (fail-closed 0). Shared-env, so task 0 is representative.
    ("lakeqa", "0"),
];

/// One check: `Some(passed)`, or `None` when it had no result within `timeout`
/// (a timeout(1) duration; its exit 124).
fn oracle(args: &[&str], timeout: Option<&str>) -> Option<bool> {
    let mut cmd = Command::new(if timeout.is_some() {
        "timeout"
    } else {
        "cargo"
    });
    if let Some(t) = timeout {
        cmd.args([t, "cargo"]);
    }
    let status = cmd
        .args(["run", "--quiet", "--", "oracle"])
        .args(args)
        .status()
        .expect("run eval-containers oracle");
    (timeout.is_none() || status.code() != Some(124)).then(|| status.success())
}

/// The suite's own coverage: every auto-covered exact-match benchmark, then SPECIAL.
fn coverage() -> Vec<(String, Vec<String>)> {
    let mut checks: Vec<(String, Vec<String>)> = Vec::new();

    // Auto-cover every exact-match, shared-env benchmark: the default gold
    // solution (emit EXPECTED_ANSWER) solves them by construction.
    for entry in std::fs::read_dir(test_support::repo_root().join("containers/benchmarks"))
        .expect("read benchmarks/")
        .flatten()
    {
        let dir = entry.path();
        let name = dir.file_name().unwrap().to_string_lossy().to_string();
        let Ok(df) = std::fs::read_to_string(dir.join("Dockerfile")) else {
            continue;
        };
        let exact_match = df.contains("test-exact-match") && df.contains("EXPECTED_ANSWER=");
        if !exact_match
            || eval_containers::benchmark::is_per_task(&df)
            || dir.join("solution.sh").is_file()
        {
            continue; // custom grader / per-task / has its own solution → SPECIAL
        }
        checks.push((name.clone(), vec![name]));
    }

    // Per-task / custom-solution benchmarks.
    for (bench, task) in SPECIAL {
        checks.push((
            format!("{bench} (task {task})"),
            vec![
                (*bench).to_string(),
                "--task-id".to_string(),
                (*task).to_string(),
            ],
        ));
    }

    checks.sort();
    checks
}

/// Every task of one shared-env benchmark: `0` to its `eval.benchmark.tasks` label.
fn every_task(bench: &str) -> Vec<(String, Vec<String>)> {
    let path = test_support::repo_root()
        .join("containers/benchmarks")
        .join(bench)
        .join("Dockerfile");
    let df = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("ORACLE_BENCHMARK={bench}: {}: {e}", path.display()));
    assert!(
        !eval_containers::benchmark::is_per_task(&df),
        "ORACLE_BENCHMARK={bench} is a per-task benchmark: its task ids are not in its Dockerfile"
    );
    let tasks = eval_containers::benchmark::tasks(&df).unwrap_or_else(|| {
        panic!("ORACLE_BENCHMARK={bench}: its Dockerfile has no eval.benchmark.tasks label")
    });
    (0..tasks)
        .map(|t| {
            (
                format!("{bench} (task {t})"),
                vec![bench.to_string(), "--task-id".to_string(), t.to_string()],
            )
        })
        .collect()
}

#[tokio::test]
#[ignore]
async fn benchmarks_are_oracle_solvable() {
    // ORACLE_PUBLISHED=1 checks the published `:latest` instead of a local build.
    // Empty is unset, as for every knob here: a workflow sets each, some to "".
    let published = std::env::var("ORACLE_PUBLISHED").is_ok_and(|v| !v.is_empty());
    // Bake the bases `oracle --local` builds each benchmark on (empty registry /
    // fresh runner); a warm cache makes this a fast hit. oracle runs the grader
    // against the gold/no-op solution — no agent, no model, no boot — so it needs
    // only the benchmark-build bases, not the runtime images or llm-bridge.
    if !published {
        common::bake_targets(&[
            "entrypoint",
            "test-exact-match",
            "benchmark-base-hf",
            "benchmark-base-github",
            "benchmark-base-external",
        ])
        .await;
    }
    // The CLI reads benchmarks from the repository root (bake_targets enters it too).
    test_support::enter_repo_root();

    // Collect every oracle check as (label, argv) up front so the heavy part —
    // each check `--local`-builds the benchmark image — can be fanned across a
    // matrix. ORACLE_SHARDS = matrix size, ORACLE_SHARD = this job's index; each
    // job runs the round-robin slice `i % SHARDS == SHARD`. ORACLE_ONLY is a
    // comma/space-separated list of substrings and narrows to labels matching
    // ANY of them (the per-PR affected gate passes the changed benchmarks); a
    // list that matches nothing is a hard error, never a green no-op — a
    // machine-generated filter must not pass vacuously. All three unset
    // (the default) => SHARDS=1, SHARD=0, no filter => every check runs, so a
    // plain `cargo test --test oracle -- --ignored` is unchanged.
    //
    // ORACLE_BENCHMARK=<name> checks every task of that one shared-env benchmark
    // instead of the coverage below: how a repository whose benchmarks are built
    // outside this one (benchmarks/RULES.md 30a) checks its own, through
    // nightly-oracle.yml. ORACLE_TIMEOUT, a timeout(1) duration, bounds
    // each check, and the first check past it ends this shard: across one
    // benchmark's tasks, a hang is most likely the same hang in each one left.
    let mut checks = match std::env::var("ORACLE_BENCHMARK") {
        Ok(bench) if !bench.is_empty() => every_task(&bench),
        _ => coverage(),
    };
    // ORACLE_LIST=1 prints the coverage this suite has and returns — the
    // per-PR gate asks the harness what it can oracle instead of
    // re-deriving it (per-task benchmarks are covered by one pinned task
    // each; a few, like terminal-bench, are deliberately uncovered).
    if std::env::var_os("ORACLE_LIST").is_some() {
        for (label, _) in &checks {
            println!("oracle-label: {label}");
        }
        return;
    }

    let only = std::env::var("ORACLE_ONLY").unwrap_or_default();
    let wanted: Vec<&str> = only.split([',', ' ']).filter(|s| !s.is_empty()).collect();
    if !wanted.is_empty() {
        checks.retain(|(label, _)| wanted.iter().any(|w| label.contains(w)));
        assert!(
            !checks.is_empty(),
            "ORACLE_ONLY={only:?} matched no benchmark — refusing to pass vacuously"
        );
    }
    let shard: usize = std::env::var("ORACLE_SHARD")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let shards: usize = std::env::var("ORACLE_SHARDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1)
        .max(1);
    let mine: Vec<_> = checks
        .iter()
        .enumerate()
        .filter(|(i, _)| i % shards == shard)
        .map(|(_, check)| check)
        .collect();
    let timeout = std::env::var("ORACLE_TIMEOUT")
        .ok()
        .filter(|t| !t.is_empty());

    let mut failures = Vec::new();
    for (n, (label, argv)) in mine.iter().enumerate() {
        let mut args: Vec<&str> = argv.iter().map(String::as_str).collect();
        if !published {
            args.push("--local");
        }
        match oracle(&args, timeout.as_deref()) {
            Some(true) => {}
            Some(false) => failures.push(label.clone()),
            None => {
                let left: Vec<&str> = mine[n + 1..].iter().map(|(l, _)| l.as_str()).collect();
                failures.push(format!(
                    "{label}: no result in {}, so not run: {left:?}",
                    timeout.as_deref().unwrap_or_default()
                ));
                break;
            }
        }
    }

    assert!(failures.is_empty(), "oracle failed for: {failures:?}");
}

/// Daemon-free per-PR gate: a `benchmarks/<name>/solution.sh` is a SOURCE file
/// mounted at oracle time, as is a `solutions/` beside it — neither may be
/// `COPY`'d into the image the agent runs in (that would re-introduce the
/// gold-solution leak this design removes).
#[test]
fn oracle_solutions_are_never_baked() {
    let mut leaked = Vec::new();
    for entry in std::fs::read_dir(test_support::repo_root().join("containers/benchmarks"))
        .expect("read benchmarks/")
        .flatten()
    {
        let dir = entry.path();
        if !dir.join("solution.sh").is_file() {
            continue;
        }
        let Ok(dockerfile) = std::fs::read_to_string(dir.join("Dockerfile")) else {
            continue;
        };
        let baked = dockerfile.lines().any(|l| {
            let l = l.trim_start();
            (l.starts_with("COPY") || l.starts_with("ADD"))
                && l.split_whitespace().any(|w| {
                    let w = w.trim_end_matches('/').rsplit('/').next().unwrap_or(w);
                    w == "solution.sh" || w == "solutions"
                })
        });
        if baked {
            leaked.push(dir.file_name().unwrap().to_string_lossy().to_string());
        }
    }
    assert!(
        leaked.is_empty(),
        "solution.sh must never be COPY'd into the agent image — leaked by: {leaked:?}"
    );
}
