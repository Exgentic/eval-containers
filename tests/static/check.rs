//! Mechanical fast checks — always run on `cargo test`.
//!
//! This test file collects the cheap, pure-file-I/O gates that belong
//! in the "sanity" phase of [VERIFY.md](VERIFY.md) AND have no standard
//! tool — bespoke repo-meta invariants:
//!
//! - step 6: structural validation (triple-mode files present)
//! - step 10: count reconciliation (README claims vs. filesystem)
//! - step 30/31: every benchmark / agent has a README.md
//! - the OpenShift overlay, otelcol health gate, eval-image launch,
//!   agent-env task-id exclusion, and Cargo/Chart version-alignment gates.
//!
//! The structural checks that DO have a standard tool moved out for issue #114:
//!   - Dockerfile LABEL contract → conftest (tests/static/policy/dockerfile/labels.rego)
//!     plus the built image's labels via container-structure-test
//!     (tests/build/structure.release.sweep.sh);
//!   - compose markers + image-tag-axis → conftest (tests/static/policy/compose/), swept
//!     by tests/static/compose.sweep.sh;
//!   - Dockerfile health → conftest/hadolint/gitleaks (see dockerfile_inspection.rs);
//!   - trajectory health → tests/task_inspection.rs.
//!
//! What stays here is pure file I/O, no docker daemon.
//!
//! Run just this file: `cargo test --test check`
//! Run a single gate:  `cargo test --test check structural`

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use test_support::repo_root;

// ─── Small helpers ────────────────────────────────────────────────

fn sibling_dirs(root: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    // The catalog lives under containers/ (containers/benchmarks, …); resolve it
    // against the repo root so the test is independent of the cwd cargo sets.
    let Ok(entries) = fs::read_dir(repo_root().join("containers").join(root)) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // Skip underscore-prefixed dirs and any dotfiles
        if name.starts_with('_') || name.starts_with('.') {
            continue;
        }
        out.push((name.to_string(), path));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn contains_line(path: &Path, needle: &str) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    text.lines().any(|l| l.contains(needle))
}

// ─── step 6: structural validation ────────────────────────────────
//
// File-presence only. The Dockerfile LABEL contract and the compose markers
// that this gate used to assert moved to standard tools for issue #114 (conftest
// tests/static/policy/dockerfile/labels.rego + tests/static/policy/compose/, and the built
// image's labels via container-structure-test) — see the module header.

// Rule 24 (triple-mode contract): every benchmark ships compose.yaml — the
// compose surface, and the only per-benchmark deployment file. The
// single-container surface is the ONE generic core/standalone.Dockerfile (the
// standalone bundle, FROM the lean base — no per-benchmark stub, rule 24a). The
// k8s surface is the shared Helm chart (benchmarks/_chart), selected with `--set
// benchmark=<name>` plus an optional `presets/<name>.yaml` for bespoke topology.
// Neither the single nor the k8s surface needs a per-benchmark file.
const REQUIRED_TRIPLE_MODE_FILES: &[&str] = &["compose.yaml"];

/// A test-only carrier benchmark (`eval.benchmark.env="test"`, e.g. agents-smoke)
/// is internal: it exists to drive tests/run/agents/ and runs ONLY via compose. It
/// is not a catalog entry, so it is exempt from the human-facing README. It still
/// ships compose.yaml (the surface its tests use), so its required-file set is the
/// same as everyone's; the distinction matters only for the README gate below.
fn is_test_benchmark(dir: &Path) -> bool {
    contains_line(
        &dir.join("Dockerfile"),
        r#"LABEL eval.benchmark.env="test""#,
    )
}

fn check_benchmark_structure(name: &str, dir: &Path) -> Vec<String> {
    let mut issues = Vec::new();
    let dockerfile = dir.join("Dockerfile");

    if !dockerfile.is_file() {
        issues.push(format!("{name}: no Dockerfile"));
        return issues;
    }

    for file in REQUIRED_TRIPLE_MODE_FILES {
        if !dir.join(file).is_file() {
            issues.push(format!("{name}: no {file} (rule 24 triple-mode contract)"));
        }
    }

    issues
}

fn check_agent_structure(name: &str, dir: &Path) -> Vec<String> {
    let mut issues = Vec::new();
    let dockerfile = dir.join("Dockerfile");
    if !dockerfile.is_file() {
        issues.push(format!("{name}: no Dockerfile"));
    }
    issues
}

#[test]
fn structural_validation() {
    let benchmarks = sibling_dirs("benchmarks");
    let agents = sibling_dirs("agents");
    assert!(!benchmarks.is_empty(), "no benchmarks/");
    assert!(!agents.is_empty(), "no agents/");

    let mut issues: Vec<String> = Vec::new();
    for (name, dir) in &benchmarks {
        issues.extend(check_benchmark_structure(name, dir));
    }
    for (name, dir) in &agents {
        issues.extend(check_agent_structure(name, dir));
    }

    if !issues.is_empty() {
        let mut msg = format!(
            "{} structural issues across {} benchmarks + {} agents:\n",
            issues.len(),
            benchmarks.len(),
            agents.len()
        );
        for i in &issues {
            msg.push_str(&format!("  {i}\n"));
        }
        panic!("{msg}");
    }

    eprintln!(
        "✓ structure: {} benchmarks + {} agents pass",
        benchmarks.len(),
        agents.len()
    );
}

// ─── step 10: README count reconciliation ─────────────────────────

fn readme_counts() -> BTreeMap<&'static str, u32> {
    // Extract "N benchmarks, M agents" claims from README.md. Keeping
    // this brittle on purpose: if the README's headline sentence stops
    // containing these exact tokens, the test should fail so we notice
    // that the claim moved.
    let text = fs::read_to_string(repo_root().join("README.md")).expect("README.md missing");
    let mut claims = BTreeMap::new();
    for (key, suffix) in [("benchmarks", "benchmarks"), ("agents", "agents")] {
        if let Some(n) = extract_count_before(&text, suffix) {
            claims.insert(key, n);
        }
    }
    claims
}

/// Look for `<digits> <suffix>` anywhere in the file and return the first match.
fn extract_count_before(text: &str, suffix: &str) -> Option<u32> {
    for line in text.lines() {
        let mut rest = line;
        while let Some(pos) = rest.find(suffix) {
            let before = &rest[..pos];
            // Strip trailing whitespace/punct, read a number from the right
            let trimmed = before.trim_end_matches(|c: char| !c.is_ascii_digit());
            if trimmed.len() < before.len() || before.ends_with(' ') {
                let digits: String = trimmed
                    .chars()
                    .rev()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                if let Ok(n) = digits.parse::<u32>() {
                    return Some(n);
                }
            }
            rest = &rest[pos + suffix.len()..];
        }
    }
    None
}

/// A preset is mergeOverwrite'd ON TOP of .Values, so `--set timeout=` loses to any
/// benchmark that pins one — the override renders as applied but the Job keeps the
/// preset value, which silently runs an agent on the wrong budget. `timeoutOverride`
/// is the escape hatch; this pins the three pieces that make it work so a refactor
/// cannot quietly drop it.
#[test]
fn timeout_override_beats_a_preset() {
    let read =
        |p: &str| fs::read_to_string(repo_root().join(p)).unwrap_or_else(|_| panic!("missing {p}"));
    let helpers = read("containers/benchmarks/_chart/templates/_helpers.tpl");
    assert!(
        helpers.contains("timeoutOverride"),
        "_helpers.tpl eval.values must honour timeoutOverride — without it a preset's \
         timeout cannot be overridden per run"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("timeoutOverride: \"\""),
        "_chart/values.yaml must ship `timeoutOverride: \"\"` — empty default, preset applies"
    );
    // The comment inside eval.values must be trimmed: that define's output is parsed
    // as YAML by its callers, so an untrimmed {{/* … */}} injects a blank line and
    // breaks `helm lint` (observed).
    assert!(
        !helpers.contains("{{/* `timeout` is the one preset key"),
        "the timeoutOverride comment must use {{- /* … */ -}}; an untrimmed comment in \
         eval.values emits a newline into YAML the callers parse"
    );

    eprintln!("✓ timeoutOverride: helper honours it, values.yaml defaults empty, comment trimmed");
}

/// The three phases and the edge bring-up have one home, `run` + `run-agent`
/// (benchmarks/RULES.md 12, edge rules 1, 6, 10). Bespoke harnesses used to
/// replace the launcher on both surfaces with their own copy (#558 was one
/// missing the edge); native mode (rule 12c) removed the reason, so a surface
/// that replaces it is refused outright.
/// A launch configures the framework's EVAL_* axis; the edge reads its own
/// EDGE_* one (edge rules 2, 17). `runner/edge-env` is the only place the two
/// meet, so a knob that appears on one side and not the other is a setting
/// nobody can reach — or one reachable only under a name no launcher should
/// have to know.
#[test]
fn the_framework_axis_is_mapped_onto_the_edges_own() {
    let read =
        |p: &str| fs::read_to_string(repo_root().join(p)).unwrap_or_else(|_| panic!("missing {p}"));
    let map = read("containers/core/runner/edge-env");
    let edge = read("containers/core/edge/main.go");

    for knob in [
        "MODEL",
        "API_KEY_HEADER",
        "MAX_TOKENS",
        "MAX_COST_USD",
        "PRICE_IN",
        "PRICE_CACHE_READ",
        "PRICE_CACHE_WRITE",
        "PRICE_OUT",
        "COST_HEADER",
        "ON_LIMIT",
    ] {
        assert!(
            map.contains(knob),
            "runner/edge-env must map EVAL_{knob} onto EDGE_{knob} — otherwise no launch can set it"
        );
        assert!(
            edge.contains(&format!("EDGE_{knob}")),
            "the edge does not read EDGE_{knob}, so runner/edge-env maps into nothing"
        );
    }

    // The component keeps no foreign names, and no launcher-facing surface
    // speaks the component's.
    for foreign in ["EVAL_", "OPENAI_"] {
        assert!(
            !edge.contains(foreign),
            "containers/core/edge/main.go reads a {foreign}* variable — rule 17 makes the \
             namespace the edge's own, and the mapping runner/edge-env's"
        );
    }
    // EDGE_UPSTREAM is the one name the chart says itself, and deliberately: it
    // states whether a gateway runs beside the runner, which is the chart's own
    // topology and not a launch knob anyone types.
    let job = read("containers/benchmarks/_chart/templates/job.yaml");
    let chart_edge_names: Vec<&str> = job
        .match_indices("EDGE_")
        .map(|(i, _)| {
            job[i..]
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("")
        })
        .filter(|n| *n != "EDGE_UPSTREAM")
        .collect();
    assert!(
        job.contains("EVAL_MAX_TOKENS")
            && job.contains("EVAL_API_KEY_HEADER")
            && chart_edge_names.is_empty(),
        "the chart must set EVAL_* names (EDGE_UPSTREAM excepted): found {chart_edge_names:?}"
    );
    let cli = read("cli/src/run.rs");
    assert!(!cli.contains("EDGE_"), "the CLI must set EVAL_* names only");
    assert!(
        cli.contains("--set-string") && cli.contains("maxTokens={t}"),
        "--max-tokens must reach helm with --set-string: a bare --set makes 1000000 a float, \
         renders \"1e+06\", and the run that asked to be capped runs uncapped"
    );
    assert!(
        cli.contains("api_key_header: Option<String>")
            && cli.contains("EVAL_API_KEY_HEADER")
            && cli.contains("apiKeyHeader={h}"),
        "--api-key-header must map through EVAL_API_KEY_HEADER and reach the chart's apiKeyHeader value"
    );
    let oc_run = read("deploy/oc/run.sh");
    assert!(
        oc_run.contains("--api-key-header)") && oc_run.contains("apiKeyHeader=$API_KEY_HEADER"),
        "the OpenShift launcher must expose the chart's apiKeyHeader value"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("maxTokens: \"\""),
        "_chart/values.yaml must ship `maxTokens: \"\"` — no cap unless a run asks for one"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("apiKeyHeader: \"\""),
        "_chart/values.yaml must ship `apiKeyHeader: \"\"` — wire-native auth unless a run asks"
    );

    // The edge an eval image carries is the PUBLISHED one until it is
    // republished, so the bring-up speaks both spellings for a release. This
    // pins that the transition is deliberate and documented where it lives.
    let starter = read("containers/core/runner/start-edge");
    assert!(
        starter.contains("OPENAI_API_BASE=\"$_start_edge_upstream\"")
            == starter.contains("republished"),
        "start-edge still passes the pre-rename names without saying why — drop them once \
         the published core/edge reads EDGE_API_BASE, or keep the note that says it cannot yet"
    );

    // Both callers of the mapping, and the image that has to carry it.
    for (path, why) in [
        (
            "containers/core/runner/start-edge",
            "brings the edge up on every path that reaches a model",
        ),
        (
            "containers/core/runner/run",
            "hands the bundle to process-compose, which starts the edge itself",
        ),
    ] {
        assert!(
            read(path).contains("/usr/local/bin/edge-env"),
            "{path} must source /usr/local/bin/edge-env — it {why}"
        );
    }
    assert!(
        read("containers/core/combination.Dockerfile").contains("runner/edge-env"),
        "combination.Dockerfile must COPY runner/edge-env into the eval image"
    );
}

#[test]
fn no_surface_replaces_the_launcher() {
    const START_EDGE: &str = "/usr/local/bin/start-edge";
    // `run` is what makes every path conform, so pin that it still brings the
    // edge up via the shared starter, and that the starter lands in the image.
    let run = fs::read_to_string(repo_root().join("containers/core/runner/run"))
        .expect("missing containers/core/runner/run");
    assert!(
        run.contains(START_EDGE),
        "core/runner/run must source {START_EDGE} — the one home for the edge bring-up \
         (edge rules 1, 6, 10)"
    );
    assert!(
        repo_root()
            .join("containers/core/runner/start-edge")
            .is_file(),
        "containers/core/runner/start-edge must exist — `run` sources it"
    );
    let combo = fs::read_to_string(repo_root().join("containers/core/combination.Dockerfile"))
        .expect("missing containers/core/combination.Dockerfile");
    assert!(
        combo.contains("runner/start-edge"),
        "combination.Dockerfile must COPY runner/start-edge into the eval image"
    );

    let mut offenders: Vec<String> = Vec::new();

    // k8s surface: a preset's `runnerArgs` replaces the runner command.
    let presets = repo_root().join("containers/benchmarks/_chart/presets");
    for entry in fs::read_dir(&presets)
        .expect("missing _chart/presets")
        .flatten()
    {
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "yaml") {
            continue;
        }
        let text = fs::read_to_string(&path).expect("read preset");
        if text.lines().any(|l| l.starts_with("runnerArgs:")) {
            let name = path.file_name().unwrap().to_string_lossy();
            offenders.push(format!(
                "_chart/presets/{name}: runnerArgs replaces the launcher"
            ));
        }
    }

    // compose surface: the runner service's `entrypoint`/`command`. Only the
    // runner matters — a bespoke sidecar (tau-bench's `harness`, its `bridge`)
    // is the environment, not the system under test.
    for (name, dir) in sibling_dirs("benchmarks") {
        let Ok(text) = fs::read_to_string(dir.join("compose.yaml")) else {
            continue;
        };
        for key in ["entrypoint:", "command:"] {
            if compose_runner_service(&text)
                .lines()
                .any(|l| l.trim_start().starts_with(key))
            {
                offenders.push(format!(
                    "benchmarks/{name}/compose.yaml: the runner's {key} replaces the launcher"
                ));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "no surface may replace the framework launcher: the three phases, the edge \
         bring-up, the timeout and the exit-status record have one home in `run` + \
         `run-agent` (benchmarks/RULES.md 12). A benchmark whose own harness is the \
         agent declares `LABEL eval.benchmark.agent=\"native\"` and ships /harness.sh \
         instead (rule 12a):\n  {}",
        offenders.join("\n  ")
    );
    eprintln!("✓ no preset runnerArgs, no compose runner entrypoint/command");
}

/// The `runner` service's live (uncommented) lines; empty when there is none.
fn compose_runner_service(text: &str) -> String {
    let Some(at) = text.find("\n  runner:") else {
        return String::new();
    };
    let body = &text[at + 1..];
    let end = body
        .lines()
        .skip(1)
        .position(|l| l.starts_with("  ") && !l.starts_with("   ") && l.trim_end().ends_with(':'))
        .map(|i| body.lines().take(i + 1).map(|l| l.len() + 1).sum::<usize>())
        .unwrap_or(body.len());
    body[..end]
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `LABEL eval.benchmark.agent="native"` (rule 12a); mirrors the CLI's
/// `benchmark::is_native`, which this crate deliberately does not depend on.
fn is_native_dockerfile(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with("LABEL ") && t.contains(r#"eval.benchmark.agent="native""#)
    })
}

/// The native label (rule 12a) and every surface must agree: compose extends
/// `runner-native.yaml` and names `evals/<b>--native`, the preset pins
/// `agent: native`, the image ships `/harness.sh` — and no other benchmark
/// borrows any of them. The marker run-agent keys on has one home too.
#[test]
fn native_harness_benchmarks_pin_the_native_agent_on_every_surface() {
    let agent = fs::read_to_string(repo_root().join("containers/agents/native/Dockerfile"))
        .expect("missing containers/agents/native/Dockerfile");
    for needle in ["/opt/agent/native", "exec /harness.sh"] {
        assert!(
            agent.contains(needle),
            "agents/native/Dockerfile must ship `{needle}` — the marker run-agent keys on, \
             and the exec of the benchmark's harness"
        );
    }
    let run_agent = fs::read_to_string(repo_root().join("containers/core/runner/run-agent"))
        .expect("missing containers/core/runner/run-agent");
    assert!(
        run_agent.contains("/opt/agent/native"),
        "core/runner/run-agent must key the privileged native launch off /opt/agent/native"
    );

    let presets = repo_root().join("containers/benchmarks/_chart/presets");
    let mut issues: Vec<String> = Vec::new();
    let mut natives = 0;
    for (name, dir) in sibling_dirs("benchmarks") {
        let Ok(dockerfile) = fs::read_to_string(dir.join("Dockerfile")) else {
            continue;
        };
        let native = is_native_dockerfile(&dockerfile);
        let compose = fs::read_to_string(dir.join("compose.yaml")).unwrap_or_default();
        let preset = fs::read_to_string(presets.join(format!("{name}.yaml"))).unwrap_or_default();
        let extends_native = compose.contains("compose/runner-native.yaml");
        let names_native = compose.contains(&format!("/evals/{name}--native:"));
        let preset_pins = preset.lines().any(|l| l.trim_end() == "agent: native");
        let preset_sets_agent = preset.lines().any(|l| l.starts_with("agent:"));
        let ships_harness = dockerfile.contains("/harness.sh");
        let checks: [(bool, &str); 4] = if native {
            natives += 1;
            [
                (
                    extends_native,
                    "compose.yaml must extend compose/runner-native.yaml",
                ),
                (names_native, "compose.yaml must name evals/<name>--native"),
                (
                    preset_pins,
                    "_chart/presets/<name>.yaml must pin `agent: native`",
                ),
                (
                    ships_harness,
                    "Dockerfile must ship the harness at /harness.sh",
                ),
            ]
        } else {
            [
                (
                    !extends_native,
                    "compose.yaml extends runner-native.yaml without the label",
                ),
                (
                    !names_native,
                    "compose.yaml names evals/<name>--native without the label",
                ),
                (
                    !preset_sets_agent,
                    "a preset may not pin the agent axis (rule 24b) — only a native harness does",
                ),
                (
                    !ships_harness,
                    "Dockerfile ships /harness.sh without the label",
                ),
            ]
        };
        for (ok, what) in checks {
            if !ok {
                issues.push(format!("{name}: {what}"));
            }
        }
    }
    assert!(issues.is_empty(), "{}", issues.join("\n"));
    assert!(
        natives > 0,
        "expected at least one native-harness benchmark"
    );
    eprintln!("✓ {natives} native-harness benchmark(s) pin `native` on every surface");
}

#[test]
fn count_reconciliation() {
    let claims = readme_counts();
    // Test carriers (env="test") are internal, not catalog entries, so they
    // don't count toward the README's headline benchmark total.
    let bench_on_disk = sibling_dirs("benchmarks")
        .into_iter()
        .filter(|(_, dir)| !is_test_benchmark(dir))
        .count() as u32;
    let agent_on_disk = sibling_dirs("agents").len() as u32;

    let mut mismatches = Vec::new();
    if let Some(&claimed) = claims.get("benchmarks") {
        if claimed != bench_on_disk {
            mismatches.push(format!(
                "README claims {claimed} benchmarks, filesystem has {bench_on_disk}"
            ));
        }
    } else {
        mismatches.push("README has no `<N> benchmarks` claim".into());
    }
    if let Some(&claimed) = claims.get("agents") {
        if claimed != agent_on_disk {
            mismatches.push(format!(
                "README claims {claimed} agents, filesystem has {agent_on_disk}"
            ));
        }
    } else {
        mismatches.push("README has no `<N> agents` claim".into());
    }

    if !mismatches.is_empty() {
        panic!("count mismatch:\n  {}", mismatches.join("\n  "));
    }

    eprintln!("✓ counts: {bench_on_disk} benchmarks + {agent_on_disk} agents match README");
}

// ─── step 3 / FLEET.md Q3: released benchmarks have a fixture ────
//
// Every benchmark whose Dockerfile declares `LABEL eval.benchmark.released="true"`
// MUST have at least one replay fixture under tests/run/replay/fixtures/. Unreleased
// benchmarks are allowed to be fixture-less — they're in the source tree as
// the full catalog of what Eval Containers could support, but they haven't graduated
// to the release gate. See benchmarks/RULES.md principle 21a.

fn released_benchmarks() -> Vec<String> {
    let needle = r#"LABEL eval.benchmark.released="true""#;
    let mut out = Vec::new();
    for (name, dir) in sibling_dirs("benchmarks") {
        let dockerfile = dir.join("Dockerfile");
        if contains_line(&dockerfile, needle) {
            out.push(name);
        }
    }
    out.sort();
    out
}

fn fixture_benchmarks() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(repo_root().join("tests/run/replay/fixtures")) else {
        return out;
    };
    // Filename convention: <benchmark>-<task-id>-<agent>.{calls,traces}.jsonl
    // (rule 5, tests/run/replay/RULES.md) — a fixture is one or the other, and
    // calls is what new ones are recorded as. Task ids are free-form and may themselves
    // contain "-<digits>-" (e.g. hwe-bench's "lowrisc__ibex-2232"), so the
    // benchmark name can't be recovered from the filename alone — match it
    // against the known benchmark directories instead, picking the longest
    // one that prefixes the stem.
    let known: Vec<String> = sibling_dirs("benchmarks")
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(stem) = name
            .strip_suffix(".calls.jsonl.zst")
            .or_else(|| name.strip_suffix(".calls.jsonl"))
            .or_else(|| name.strip_suffix(".traces.jsonl"))
        else {
            continue;
        };
        let bench = known
            .iter()
            .filter(|b| stem.starts_with(b.as_str()) && stem[b.len()..].starts_with('-'))
            .max_by_key(|b| b.len())
            .cloned()
            .unwrap_or_else(|| stem.to_string());
        out.push(bench);
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn released_benchmarks_have_fixtures() {
    let released = released_benchmarks();
    let fixtures = fixture_benchmarks();
    let covered: std::collections::HashSet<&String> = fixtures.iter().collect();
    let missing: Vec<&String> = released.iter().filter(|b| !covered.contains(b)).collect();
    if !missing.is_empty() {
        panic!(
            "{} released benchmarks have no fixture under tests/run/replay/fixtures/:\n  {}",
            missing.len(),
            missing
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join("\n  ")
        );
    }
    eprintln!(
        "✓ fixture coverage: {} released benchmarks, all have ≥1 fixture",
        released.len()
    );
}

// ─── benchmarks/RULES.md 30b: published data carries its license ──
//
// A published image that carries a benchmark's data contains /licenses/LICENSE
// and /licenses/ATTRIBUTION.md. Published means every benchmark on
// containers/PUBLIC_BENCHMARKS (rule 30a) — its evals/ and -standalone images
// are built FROM it and inherit the files — and every core base, which publishes
// whatever the list says; a core base carries a benchmark's data when it pins one
// (`eval.benchmark.data_revision`).

const ATTRIBUTION_FIELDS: &[&str] = &["Source", "Authors", "Version", "License", "Changes"];

fn public_benchmarks() -> Vec<String> {
    let text = fs::read_to_string(repo_root().join("containers/PUBLIC_BENCHMARKS"))
        .expect("missing containers/PUBLIC_BENCHMARKS");
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// The revision a Dockerfile's `eval.benchmark.data_revision` label pins, read
/// through the `ARG` default it expands; none where a build script supplies it.
fn pinned_revision(dockerfile: &str) -> Option<&str> {
    let label = dockerfile.lines().find_map(|l| {
        l.strip_prefix(r#"LABEL eval.benchmark.data_revision=""#)?
            .trim_end()
            .strip_suffix('"')
    })?;
    let rev = match label.strip_prefix("${").and_then(|v| v.strip_suffix('}')) {
        Some(arg) => dockerfile
            .lines()
            .find_map(|l| l.strip_prefix("ARG ")?.strip_prefix(arg)?.strip_prefix('='))?,
        None => label,
    };
    Some(rev.trim()).filter(|v| !v.is_empty() && !v.contains('$'))
}

/// The `REF=` a per-task build script pins its upstream checkout at.
fn script_revision(script: &str) -> Option<&str> {
    script
        .lines()
        .find_map(|l| l.strip_prefix("REF="))
        .map(|v| v.trim().trim_matches('"'))
        .filter(|v| !v.is_empty() && !v.contains('$'))
}

/// The core base an image's final stage is built `FROM`.
fn core_base(dockerfile: &str) -> Option<&str> {
    let from = dockerfile.lines().rfind(|l| l.starts_with("FROM "))?;
    from.split("core${REGISTRY_SUFFIX}")
        .nth(1)?
        .split([':', ' '])
        .next()
}

/// The revision an image's data is pinned at: its own label, else the `REF=` its
/// build.sh passes, else the pin of the core base it is built `FROM`.
fn image_revision(dir: &Path, dockerfile: &str) -> Option<String> {
    if let Some(rev) = pinned_revision(dockerfile) {
        return Some(rev.to_string());
    }
    let script = fs::read_to_string(dir.join("build.sh")).unwrap_or_default();
    if let Some(rev) = script_revision(&script) {
        return Some(rev.to_string());
    }
    let base = repo_root()
        .join("containers/core")
        .join(core_base(dockerfile)?);
    pinned_revision(&fs::read_to_string(base.join("Dockerfile")).ok()?).map(String::from)
}

fn license_issues(
    dockerfile: &str,
    pin: Option<&str>,
    license: Option<&str>,
    attribution: Option<&str>,
) -> Vec<String> {
    let mut issues = Vec::new();
    if pin.is_none() {
        issues.push("no pinned revision to hold ATTRIBUTION.md's Version to".to_string());
    }
    if license.is_none_or(|t| t.trim().is_empty()) {
        issues.push("no LICENSE".to_string());
    }
    match attribution {
        None => issues.push("no ATTRIBUTION.md".to_string()),
        Some(text) => {
            for field in ATTRIBUTION_FIELDS {
                let prefix = format!("- **{field}:**");
                let value = text
                    .lines()
                    .find_map(|l| l.trim().strip_prefix(prefix.as_str()))
                    .map(str::trim)
                    .unwrap_or("");
                if value.is_empty() {
                    issues.push(format!("ATTRIBUTION.md has no `{prefix}` line"));
                } else if *field == "Version"
                    && let Some(rev) = pin
                    && !value.contains(rev)
                {
                    issues.push(format!(
                        "ATTRIBUTION.md's Version does not name the pinned revision {rev}"
                    ));
                }
            }
        }
    }
    if !copies_licenses(dockerfile) {
        issues.push("the final stage does not COPY LICENSE ATTRIBUTION.md /licenses/".to_string());
    }
    issues
}

/// Whether a Dockerfile's final stage copies both files to /licenses/; a COPY in
/// a builder stage never reaches the image.
fn copies_licenses(dockerfile: &str) -> bool {
    let final_stage = dockerfile
        .rsplit_once("\nFROM ")
        .map_or(dockerfile, |(_, s)| s);
    final_stage.lines().any(|l| {
        l.starts_with("COPY ")
            && l.contains(" LICENSE ")
            && l.contains(" ATTRIBUTION.md ")
            && l.trim_end().ends_with(" /licenses/")
    })
}

#[test]
fn published_images_carry_license_and_attribution() {
    let root = repo_root();
    let mut dirs: Vec<PathBuf> = public_benchmarks()
        .iter()
        .map(|b| root.join("containers/benchmarks").join(b))
        .collect();
    dirs.extend(
        sibling_dirs("core")
            .into_iter()
            .map(|(_, d)| d)
            .filter(|d| {
                contains_line(&d.join("Dockerfile"), "LABEL eval.benchmark.data_revision=")
            }),
    );
    let mut issues = Vec::new();
    for dir in &dirs {
        let rel = dir.strip_prefix(&root).unwrap_or(dir).display().to_string();
        let read = |f: &str| fs::read_to_string(dir.join(f)).ok();
        let Some(dockerfile) = read("Dockerfile") else {
            issues.push(format!("{rel}: no Dockerfile"));
            continue;
        };
        let found = license_issues(
            &dockerfile,
            image_revision(dir, &dockerfile).as_deref(),
            read("LICENSE").as_deref(),
            read("ATTRIBUTION.md").as_deref(),
        );
        issues.extend(found.into_iter().map(|i| format!("{rel}: {i}")));
        // A verifier published as an image of its own carries the task's tests.
        if read("Dockerfile.verifier").is_some_and(|v| !copies_licenses(&v)) {
            issues.push(format!(
                "{rel}: Dockerfile.verifier does not COPY LICENSE ATTRIBUTION.md /licenses/"
            ));
        }
    }
    assert!(
        issues.is_empty(),
        "{} license/attribution issues (benchmarks/RULES.md 30b):\n  {}",
        issues.len(),
        issues.join("\n  ")
    );
    eprintln!(
        "✓ license + attribution: {} published images carry both",
        dirs.len()
    );
}

#[test]
fn license_check_fires_on_each_gap() {
    let attribution = "# Attribution\n\n- **Source:** https://example.org\n- **Authors:** A. Author\n- **Version:** `abc123`\n- **License:** MIT; full text in `LICENSE`.\n- **Changes:** none.\n";
    let good = "ARG BENCHMARK_VERSION=abc123\nFROM a AS data\nFROM b\nLABEL eval.benchmark.data_revision=\"${BENCHMARK_VERSION}\"\nCOPY --chmod=0600 LICENSE ATTRIBUTION.md /licenses/\n";
    assert_eq!(
        license_issues(good, Some("abc123"), Some("MIT License"), Some(attribution)),
        Vec::<String>::new()
    );

    // The COPY sits in a builder stage, the pin moved on, a field and LICENSE are gone.
    let bad = "FROM a AS data\nCOPY LICENSE ATTRIBUTION.md /licenses/\nFROM b\nLABEL eval.benchmark.data_revision=\"def456\"\n";
    let issues = license_issues(
        bad,
        pinned_revision(bad),
        None,
        Some(&attribution.replace("- **Authors:** A. Author\n", "")),
    );
    assert_eq!(issues.len(), 4, "{issues:#?}");
    // No LICENSE, no ATTRIBUTION.md, and no pin to hold a Version to.
    assert_eq!(license_issues(good, None, Some(""), None).len(), 3);
    let no_license_line = attribution.replace("- **License:** MIT; full text in `LICENSE`.\n", "");
    assert_eq!(
        license_issues(good, Some("abc123"), Some("MIT"), Some(&no_license_line)).len(),
        1
    );

    // A pin a build script supplies is read from its `REF=`, and an inherited
    // one from the core base the final stage is built FROM.
    let per_task = "LABEL eval.benchmark.data_revision=\"${REF}\"\n";
    assert_eq!(pinned_revision(per_task), None);
    assert_eq!(script_revision("set -e\nREF=def456\n"), Some("def456"));
    assert_eq!(script_revision("REF=\"${1}\"\n"), None);
    let derived = "FROM ${REGISTRY}/core${REGISTRY_SUFFIX}entrypoint:latest AS e\nFROM ${REGISTRY}/core${REGISTRY_SUFFIX}osworld-harness:latest\n";
    assert_eq!(core_base(derived), Some("osworld-harness"));
    assert_eq!(core_base("FROM python:3.12-slim\n"), None);
}

/// A chart helper named anywhere in the repo must exist in the chart.
///
/// One such helper (`modelSlug`) outlived its `define` by a whole PR: it was deleted
/// when the Job's `model` label went back to the handle's last segment, and two
/// shell comments kept promising the chart stamped it — a claim the same PR's
/// own test contradicted. Prose drifts silently, but a helper NAME is a
/// resolvable fact, so resolve it.
///
/// camelCase after the `eval.` prefix is what separates a template helper from
/// an image label (`eval.model.provider`, `eval.benchmark.env`), which are
/// dotted and lowercase and have nothing to do with the chart. Spell a *dead*
/// helper without the prefix in prose, or this gate rightly flags the mention.
#[test]
fn every_chart_helper_named_in_the_repo_is_defined() {
    let tpl_dir = repo_root().join("containers/benchmarks/_chart/templates");
    let mut defined: Vec<String> = Vec::new();
    for entry in fs::read_dir(&tpl_dir)
        .expect("missing chart templates dir")
        .flatten()
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("tpl") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        // Plain string scan: this crate stays dependency-light (tests/static/RULES.md).
        for rest in text.split(r#"define ""#).skip(1) {
            if let Some(name) = rest.split('"').next() {
                if name.starts_with("eval.") {
                    defined.push(name.to_string());
                }
            }
        }
    }
    assert!(
        !defined.is_empty(),
        "found no `define \"eval.*\"` in {tpl_dir:?} — the pattern moved, so this gate is asleep"
    );

    let out = std::process::Command::new("git")
        .args(["grep", "-ohE", r"eval\.[a-z]+[A-Z][A-Za-z]*"])
        .current_dir(repo_root())
        .output()
        .expect("failed to run git grep");
    let referenced = String::from_utf8_lossy(&out.stdout);

    let mut dangling: Vec<&str> = referenced
        .lines()
        .map(str::trim)
        .filter(|name| !defined.iter().any(|d| d == name))
        .collect();
    dangling.sort_unstable();
    dangling.dedup();
    assert!(
        dangling.is_empty(),
        "these chart helpers are named in the repo but defined nowhere in {tpl_dir:?}: {dangling:?}\n\
         Either the `define` was renamed/removed and its callers and comments were left behind, or the name is a typo."
    );
    eprintln!(
        "✓ {} chart helpers named in the repo, all defined",
        defined.len()
    );
}

// ─── steps 30, 31: README presence ────────────────────────────────
//
// All 96 benchmark + 17 agent READMEs were written by the 2026-04-15
// repo-healing sub-agent dispatch. Now enforced on every `cargo test`
// — any new benchmark or agent missing README.md fails CI immediately.

#[test]
fn every_benchmark_has_readme() {
    let mut missing = Vec::new();
    for (name, dir) in sibling_dirs("benchmarks") {
        // Test carriers are internal (see is_test_benchmark) — no catalog README.
        if is_test_benchmark(&dir) {
            continue;
        }
        if !dir.join("README.md").is_file() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        panic!(
            "{} benchmarks missing README.md:\n  {}",
            missing.len(),
            missing.join("\n  ")
        );
    }
    eprintln!("✓ all benchmarks have README.md");
}

// NOTE: `shared_entrypoint_reads_version_vars` used to live here, guarding that
// core/entrypoint/eval-entrypoint.sh reads EVAL_*_VERSION and writes the
// version.json files (RULES.md principle 9). PR #50 deleted that script as
// "dead code", and the version-override implementation no longer exists
// anywhere in the repo — so the test was guarding a removed file. Removed here
// to unblock the gate. Whether principle 9 is intentionally retired or #50
// dropped a live contract is tracked separately (see PR #51 discussion).

#[test]
fn every_agent_has_readme() {
    let mut missing = Vec::new();
    for (name, dir) in sibling_dirs("agents") {
        if !dir.join("README.md").is_file() {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        panic!(
            "{} agents missing README.md:\n  {}",
            missing.len(),
            missing.join("\n  ")
        );
    }
    eprintln!("✓ all agents have README.md");
}

#[test]
fn openshift_values_overlay_is_present() {
    // The OpenShift platform overlay is consumed via `run --overlay` (layered
    // onto the chart as an extra `-f`); if it's deleted or mangled, that path
    // silently stops working. This gate keeps it honest.
    let values = repo_root().join("deploy/values-openshift.yaml");
    let text = fs::read_to_string(&values).unwrap_or_else(|_| {
        panic!(
            "missing {} — the OpenShift values overlay for `run --overlay` must exist",
            values.display()
        )
    });
    // It sets the anyuid service account OpenShift needs.
    assert!(
        text.contains("serviceAccountName: anyuid-sa"),
        "{} must set serviceAccountName: anyuid-sa",
        values.display()
    );
    // And the ServiceAccount it names ships so users can apply it once.
    assert!(
        repo_root()
            .join("deploy/openshift-service-account.yaml")
            .is_file(),
        "deploy/openshift-service-account.yaml must exist (the anyuid-sa ServiceAccount)"
    );
    eprintln!("✓ deploy/values-openshift.yaml is present and sets anyuid-sa");
}

/// Issue #45: otelcol's readiness was gated on :13133, but the otel image
/// enabled no `health_check` extension there — the probe never passed until the
/// failure_threshold elapsed, a latent race that could silently drop spans into
/// a not-yet-listening collector.
///
/// The fix makes otelcol readiness a *real, verified* signal and gates on it in
/// all three orchestration modes: the image enables the health_check extension
/// on :13133, compose waits via `service_healthy`, the k8s sidecar via its
/// `startupProbe`, and single-image (process-compose) via its `http_get` probe
/// + `process_healthy`. This pins the contract.
#[test]
fn otelcol_health_gate_is_consistent_across_modes() {
    let read = |p: &str| {
        fs::read_to_string(repo_root().join(p))
            .unwrap_or_else(|_| panic!("missing {p} — expected by #45 gate"))
    };

    // 1. The image serves a health endpoint: health_check extension enabled
    //    and wired into the collector config.
    let cfg = read("containers/core/otel/config.yaml");
    assert!(
        cfg.contains("health_check:") && cfg.contains("extensions: [health_check]"),
        "containers/core/otel/config.yaml must enable + wire the health_check extension (#45)"
    );

    // 2. Compose: services.yaml healthchecks otelcol on :13133; the gateway no
    //    longer gates on it (parallel boot) — each benchmark runner does (#45).
    let svc = read("containers/compose/services.yaml");
    assert!(
        svc.contains("13133"),
        "containers/compose/services.yaml must healthcheck otelcol on :13133 (#45)"
    );
    let runner = read("containers/benchmarks/gsm8k/compose.yaml");
    assert!(
        runner.contains("otelcol:") && runner.contains("condition: service_healthy"),
        "benchmark runners must gate on otelcol service_healthy (#45 — moved from the gateway)"
    );

    // 3. k8s: the otelcol sidecar has a startupProbe on :13133.
    let job = read("containers/benchmarks/_chart/templates/job.yaml");
    let otelcol_block = job
        .split("- name: gateway")
        .next()
        .expect("job.yaml has an otelcol section before the gateway");
    assert!(
        otelcol_block.contains("startupProbe:") && otelcol_block.contains("port: 13133"),
        "job.yaml otelcol sidecar must define a startupProbe on :13133 (#45)"
    );

    // 4. Single-image (process-compose): otelcol probes :13133, the gateway
    //    gates on process_healthy.
    let pc = read("containers/core/runner/process-compose.yaml");
    assert!(
        pc.contains("port: 13133") && pc.contains("condition: process_healthy"),
        "process-compose.yaml must probe otelcol :13133 and gate on process_healthy (#45)"
    );

    eprintln!("✓ otelcol health gate consistent across all three modes (#45)");
}

/// The model axis supports BOTH paths, with the generic gateway as the default
/// (models/RULES.md rule 1, #187):
///   - **Generic** (default): `EVAL_GATEWAY=bifrost` routes whatever
///     `EVAL_MODEL=<provider>/<model>` you set — any LiteLLM model, zero build.
///     The generic image errors on an empty handle, so there is no compose-level
///     default model (no silent fallback).
///   - **Pinned** (opt-in): a per-model image (`EVAL_GATEWAY=<model>`) bakes
///     its model + custom config — a shared, versioned artifact. Allowed, not forbidden.
#[test]
fn model_axis_generic_default_no_silent_model() {
    let svc = fs::read_to_string(repo_root().join("containers/compose/services.yaml"))
        .expect("missing containers/compose/services.yaml");

    // Generic gateway is the DEFAULT proxy.
    assert!(
        svc.contains("${EVAL_GATEWAY:-bifrost}"),
        "services.yaml gateway must default to the generic `bifrost` proxy (#187)"
    );
    // No silent fallback model: the compose never bakes a default EVAL_MODEL — an
    // unset handle surfaces as the generic gateway's own startup error, never a
    // stale default route. (Pinned per-model images bake their model and ignore it.)
    assert!(
        !svc.contains("${EVAL_MODEL:-"),
        "services.yaml must not default EVAL_MODEL to a baked handle — no silent fallback model (#187)"
    );
    // The gateway is the model authority: it must receive EVAL_MODEL to pin
    // (agents send a placeholder). Dropping this env is the passthrough-no-pin regression.
    assert!(
        svc.contains("EVAL_MODEL: ${EVAL_MODEL}"),
        "services.yaml gateway must pass EVAL_MODEL through so it can pin the model (#269)"
    );

    // Both paths exist. The generic gateways are present…
    for g in ["bifrost", "litellm", "portkey"] {
        assert!(
            repo_root().join("containers/models").join(g).is_dir(),
            "generic gateway containers/models/{g} must exist (#187)"
        );
    }
    // …and the k8s chart likewise carries no hardcoded default handle.
    let vals = fs::read_to_string(repo_root().join("containers/benchmarks/_chart/values.yaml"))
        .expect("missing _chart/values.yaml");
    assert!(
        vals.contains("model: \"\""),
        "_chart/values.yaml must ship `model: \"\"` — the routing handle, no hardcoded default (#187)"
    );

    eprintln!(
        "✓ generic gateway is the default; no silent fallback model; per-model images allowed (#187)"
    );
}

/// Instruction lines in a Dockerfile that mention /grade.sh. Comments are skipped:
/// the stitch explains the file in prose, and a mention there changes nothing.
fn grade_sh_instructions(dockerfile: &str) -> Vec<String> {
    dockerfile
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && l.contains("/grade.sh"))
        .map(String::from)
        .collect()
}

/// /grade.sh names the test entrypoint, the reward bridge and, for some
/// benchmarks, the pass criterion; agents that read it game or probe the grader
/// (rule 5, #760). The agent's primary gid is 0, so only 0700 root:root hides it.
/// The one place every eval image passes through is the combination, and the
/// standalone bundle is built FROM it, so nothing after the tightening in either
/// may touch the file again: a later COPY or chmod would quietly undo it.
#[test]
fn eval_image_makes_grade_sh_root_only() {
    let combo = fs::read_to_string(repo_root().join("containers/core/combination.Dockerfile"))
        .expect("missing containers/core/combination.Dockerfile");
    let tighten = "RUN chown root:root /grade.sh && chmod 0700 /grade.sh";
    assert!(
        combo.contains(tighten),
        "combination.Dockerfile must `{tighten}`: the agent's gid is 0, so any \
         group-readable mode still exposes the grader (#760)"
    );
    let after = &combo[combo.find(tighten).unwrap() + tighten.len()..];
    assert_eq!(
        grade_sh_instructions(after),
        Vec::<String>::new(),
        "no instruction after the /grade.sh tightening in combination.Dockerfile may touch it"
    );
    let standalone = fs::read_to_string(repo_root().join("containers/core/standalone.Dockerfile"))
        .expect("missing containers/core/standalone.Dockerfile");
    assert_eq!(
        grade_sh_instructions(&standalone),
        Vec::<String>::new(),
        "standalone.Dockerfile builds FROM the stitched image; it must not touch /grade.sh"
    );
}

/// The check above must fire on a layer that loosens the file and stay quiet on
/// prose, so a comment explaining /grade.sh never trips it.
#[test]
fn grade_sh_instruction_scan_flags_a_loosening_layer() {
    let bad = "FROM x\nCOPY grade.sh /grade.sh\nRUN chmod 0755 /grade.sh\n";
    assert_eq!(grade_sh_instructions(bad).len(), 2);
    let good = "FROM x\n# /grade.sh is root-only; see the stitch\nCMD [\"/usr/local/bin/run\"]\n";
    assert!(grade_sh_instructions(good).is_empty());
}

/// The stitched eval image must launch the pipeline (rule 12): the combination
/// overrides CMD to /usr/local/bin/run and copies the agent's /run.sh (it lives
/// at the image root, not /opt/agent/); the k8s Job invokes the launcher via
/// runnerArgs. All three were dropped by #39 and are pinned here.
#[test]
fn eval_image_launches_the_pipeline() {
    let combo = fs::read_to_string(repo_root().join("containers/core/combination.Dockerfile"))
        .expect("missing containers/core/combination.Dockerfile");
    assert!(
        combo.contains(r#"CMD ["/usr/local/bin/run"]"#),
        "combination.Dockerfile must set `CMD [\"/usr/local/bin/run\"]` so the stitched \
         eval image launches the pipeline (rule 12) instead of inheriting `CMD /grade.sh`"
    );
    assert!(
        // `--link` (or any other COPY flag) may sit between COPY and --from; what
        // this pins is the SOURCE path, not the flags.
        combo.contains("--from=agent /run.sh"),
        "combination.Dockerfile must `COPY --from=agent /run.sh` — the agent entrypoint \
         lives at the image root, not under /opt/agent/, so process-compose's `/run.sh` exists"
    );

    let values = fs::read_to_string(repo_root().join("containers/benchmarks/_chart/values.yaml"))
        .expect("missing containers/benchmarks/_chart/values.yaml");
    let runner_args = values
        .lines()
        .find(|l| l.trim_start().starts_with("runnerArgs:"))
        .expect("values.yaml must define runnerArgs");
    assert!(
        runner_args.contains("/usr/local/bin/run"),
        "the Job overrides the image command, so runnerArgs must invoke /usr/local/bin/run \
         (the inherited CMD is dropped by `command:`) — else the agent never runs in k8s"
    );

    eprintln!("✓ eval image launches the pipeline across all three modes (rule 12)");
}

/// Eval integrity (rule 7): the agent process MUST NOT receive the task
/// identity. The agent runs via `gosu agent env -i <allow-list> /run.sh`; that
/// allow-list must not pass TASK_ID/EVAL_TASK_ID — a model that recognizes a
/// benchmark instance id can recall a memorized solution and inflate the score.
/// The verifier/result steps read the id from the inherited container env, not
/// the agent's, so grading is unaffected. The launch (and its allow-list) lives
/// in run-agent now — the single home shared by process-compose.yaml (the
/// single-container bundle) and the runner sequence in `run` (compose/k8s).
#[test]
fn agent_env_excludes_the_task_id() {
    let ra = fs::read_to_string(repo_root().join("containers/core/runner/run-agent"))
        .expect("read run-agent");
    assert!(
        ra.contains("gosu agent") && ra.contains("env -i"),
        "run-agent must launch the agent via `gosu agent env -i <allow-list>` (rules 13, 7)"
    );
    // Scan the actual allow-list (non-comment lines): no TASK_ID may be passed in.
    for line in ra.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        assert!(
            !line.contains("TASK_ID="),
            "run-agent's env -i allow-list leaks the task id to the agent process:\n{line}"
        );
    }
    eprintln!("✓ run-agent env -i allow-list excludes the task id (rule 7)");
}

/// A launch's env vars for the agent (`agentEnv`) reach it. `runnerExtraEnv` lands
/// on the runner container and `env -i` drops it, so before this a run launched
/// with `CLAUDE_CODE_MAX_OUTPUT_TOKENS=32000` still sent 128000 on every call. The
/// chart names the vars in EVAL_AGENT_ENV; run-agent forwards those names, and
/// refuses the task id (rule 7) and credentials (models rule 4).
#[test]
fn agent_env_reaches_the_agent() {
    let read =
        |p: &str| fs::read_to_string(repo_root().join(p)).unwrap_or_else(|_| panic!("missing {p}"));
    let ra = read("containers/core/runner/run-agent");
    assert!(
        ra.contains("for name in ${EVAL_AGENT_ENV:-}")
            && ra.contains("\"${forward[@]}\" \\\n    /run.sh"),
        "run-agent must pass the vars EVAL_AGENT_ENV names into the agent's `env -i`"
    );
    // The runner env holds the task id (EVAL_TASK_ID, JOB_COMPLETION_INDEX), the
    // gold answer (EXPECTED_ANSWER) and credentials (…_AUTH_TOKEN, …_API_KEY).
    for refused in [
        "EVAL_*",
        "JOB_*",
        "EXPECTED_*",
        "*TASK*",
        "*ANSWER*",
        "*KEY*",
        "*TOKEN",
        "*SECRET*",
        "*AUTH*",
    ] {
        assert!(
            ra.contains(refused),
            "run-agent must refuse to forward {refused} — the agent must not receive it"
        );
    }
    // Forwarded vars come last in `env -i`, so they would override what run-agent
    // sets itself: the gateway URLs (every token count and budget is read there),
    // and the runtime the agent runs on (rule 7).
    assert!(
        ra.contains(
            "PATH|HOME|USER|LANG|MODEL|TIMEOUT|*_BASE_URL|*_API_BASE|*LLM*_BASE|OPENAI_*BASE|ANTHROPIC_*BASE|GOOGLE_*BASE|GEMINI_*BASE|AZURE_*BASE|*_ENDPOINT|*PROXY*|LD_*|NODE_OPTIONS|NODE_PATH|PYTHON*|BASH_ENV|ENV)"
        ),
        "run-agent must refuse to forward a name it sets for the agent itself — \
         a forwarded var would override it"
    );
    let job = read("containers/benchmarks/_chart/templates/job.yaml");
    assert!(
        job.contains("with $v.agentEnv") && job.contains("name: EVAL_AGENT_ENV"),
        "job.yaml must render agentEnv onto the runner and name it in EVAL_AGENT_ENV"
    );
    // Values, not just names, under EVAL_*: a changed value changes the run's
    // config fingerprint (rule 23), and the result records them.
    assert!(
        job.contains("name: EVAL_AGENT_LAUNCH")
            && read("containers/core/runner/write-result").contains("EVAL_AGENT_LAUNCH"),
        "agentEnv's values must reach EVAL_AGENT_LAUNCH and be recorded by write-result"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("agentEnv: []"),
        "_chart/values.yaml must ship `agentEnv: []` — nothing forwarded unless a launch asks"
    );
}

/// run-agent's EVAL_AGENT_ENV filter, run for real: a task's own service-URL names
/// (terminal-bench-4.1 CUSTOMER_BASE, API_BASE) are forwarded; every spelling that
/// could redirect the model gateway, a proxy, or the runtime is still refused.
#[test]
fn agent_env_filter_forwards_service_urls_and_refuses_gateway_names() {
    let ra = fs::read_to_string(repo_root().join("containers/core/runner/run-agent"))
        .expect("read run-agent");
    let start = ra.find("forward=()\n").expect("forward loop");
    let end = ra[start..].find("done\n").expect("end of loop") + start + "done\n".len();
    let block = &ra[start..end];
    // run-agent needs bash >= 4 (`${name^^}`); a bash 3.2 host (macOS) skips.
    let bash_ok = std::process::Command::new("bash")
        .args(["-c", "x=a; [ \"${x^^}\" = A ]"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !bash_ok {
        eprintln!("skip: bash < 4");
        return;
    }
    let run = |name: &str| {
        let script = format!("{block}\nprintf '%s\\n' \"${{forward[@]}}\"");
        // (a refused name is never read, so its value is not set: PATH=v would stop
        // `bash` being found, LD_PRELOAD=v would break the child)
        let mut cmd = std::process::Command::new("bash");
        cmd.arg("-c").arg(script).env("EVAL_AGENT_ENV", name);
        if !matches!(name, "PATH" | "LD_PRELOAD") {
            cmd.env(name, "v");
        }
        cmd.output().expect("run bash")
    };
    for ok in [
        "CUSTOMER_BASE",
        "API_BASE",
        "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
        "ANTHROPIC_MODEL",
    ] {
        let o = run(ok);
        assert!(
            o.status.success(),
            "{ok} must be forwarded: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), format!("{ok}=v"));
    }
    for bad in [
        "OPENAI_API_BASE",
        "ANTHROPIC_BASE_URL",
        "OPENAI_BASE_URL",
        "LLM_BASE_URL",
        "LLM_BASE",
        "ANTHROPIC_API_BASE",
        "AZURE_OPENAI_ENDPOINT",
        "HTTP_PROXY",
        "https_proxy",
        "OPENAI_API_KEY",
        "PATH",
        "LD_PRELOAD",
    ] {
        let o = run(bad);
        assert_eq!(o.status.code(), Some(2), "{bad} must be refused");
    }
}

/// A task's own environment names (/.meta/agent-env-names, baked into the task image)
/// reach the agent through run-agent, credential-like fixture names included, while a
/// launch can neither smuggle such a name through EVAL_AGENT_ENV nor populate the baked
/// list through a variable; the task id, the gold answer, the gateway and the
/// provider namespaces stay refused even when the baked file lists them.
#[test]
fn baked_task_env_names_are_forwarded_and_launch_names_are_not() {
    let ra = fs::read_to_string(repo_root().join("containers/core/runner/run-agent"))
        .expect("read run-agent");
    let start = ra.find("forward=()\n").expect("forward loop");
    let end = ra
        .find("# stdout/stderr go straight")
        .expect("end of the loops");
    let dir = std::env::temp_dir().join(format!("baked-env-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let names = dir.join("agent-env-names");
    // the file path is the only thing the real script hardcodes
    let block = ra[start..end].replace("/.meta/agent-env-names", names.to_str().unwrap());
    let bash_ok = std::process::Command::new("bash")
        .args(["-c", "x=a; [ \"${x^^}\" = A ]"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !bash_ok {
        eprintln!("skip: bash < 4");
        return;
    }
    let run = |baked: &str, launch: &str, extra: &[(&str, &str)]| {
        fs::write(&names, baked).unwrap();
        let mut cmd = std::process::Command::new("bash");
        cmd.arg("-c")
            .arg(format!("{block}\nprintf '%s\\n' \"${{forward[@]}}\""))
            .env("EVAL_AGENT_ENV", launch);
        for (k, v) in extra {
            cmd.env(k, v);
        }
        cmd.output().expect("run bash")
    };
    let text = |o: &std::process::Output| String::from_utf8_lossy(&o.stdout).to_string();
    let vars = [
        ("MYSQL_PASSWORD", "app_pw"),
        ("POSTGRES_PASSWORD", "pg_pw"),
        ("CUSTOMER_BASE", "http://customer:9000"),
    ];
    // baked: forwarded
    let o = run(
        "MYSQL_PASSWORD POSTGRES_PASSWORD CUSTOMER_BASE\n",
        "",
        &vars,
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    for (k, v) in vars {
        assert!(text(&o).contains(&format!("{k}={v}")), "{k} not forwarded");
    }
    // the same credential-like name via the launch-supplied EVAL_AGENT_ENV: refused
    for n in ["MYSQL_PASSWORD", "POSTGRES_PASSWORD"] {
        let o = run("", n, &vars);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{n} via EVAL_AGENT_ENV must be refused"
        );
    }
    // a launch naming the baked list through a variable is not honoured
    let mut inject = vars.to_vec();
    inject.push(("EVAL_TASK_AGENT_ENV", "MYSQL_PASSWORD"));
    inject.push(("TBENCH_AGENT_ENV_NAMES", "MYSQL_PASSWORD"));
    let o = run("", "", &inject);
    assert!(o.status.success());
    assert_eq!(
        text(&o).trim(),
        "",
        "a launch-supplied variable populated the baked list"
    );
    // even a baked list cannot hand over the task id, the answer, the gateway or a provider
    for bad in [
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_BASE_URL",
        "OPENAI_API_BASE",
        "HTTP_PROXY",
        "LD_PRELOAD",
        "EVAL_TASK_ID",
        "EXPECTED_ANSWER",
        "JOB_COMPLETION_INDEX",
        "TASK_ID",
    ] {
        let o = run(bad, "", &[(bad, "v")]);
        assert_eq!(
            o.status.code(),
            Some(2),
            "{bad} in the baked list must be refused"
        );
    }
    fs::remove_dir_all(&dir).ok();
}

/// `EVAL_AGENT_REASONING_EFFORT`: a supporting agent applies it via `${VAR:+…}`
/// (unset = default); run-agent forwards it and rejects it for an agent whose
/// /run.sh doesn't use it.
#[test]
fn reasoning_effort_wired_through_to_agents() {
    let root = repo_root();
    let read =
        |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("read {p}: {e}"));
    let run_agent = read("containers/core/runner/run-agent");

    assert!(
        run_agent.contains("EVAL_AGENT_REASONING_EFFORT="),
        "run-agent's `env -i` allow-list must pass EVAL_AGENT_REASONING_EFFORT or the agent can't read it"
    );
    assert!(
        run_agent.contains("grep -q EVAL_AGENT_REASONING_EFFORT /run.sh")
            && run_agent.contains("exit 2"),
        "run-agent must reject EVAL_AGENT_REASONING_EFFORT loudly when the agent's /run.sh doesn't use it"
    );
    for a in ["codex", "claude-code"] {
        assert!(
            read(&format!("containers/agents/{a}/Dockerfile"))
                .contains("${EVAL_AGENT_REASONING_EFFORT:+"),
            "{a} /run.sh must apply EVAL_AGENT_REASONING_EFFORT only when set"
        );
    }

    assert!(
        read("containers/compose/runner.yaml")
            .contains("EVAL_AGENT_REASONING_EFFORT: ${EVAL_AGENT_REASONING_EFFORT:-}"),
        "compose runner.yaml must forward EVAL_AGENT_REASONING_EFFORT (optional, no default)"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("reasoningEffort: \"\""),
        "_chart/values.yaml must ship `reasoningEffort: \"\"` — empty default, agent decides"
    );
    let job = read("containers/benchmarks/_chart/templates/job.yaml");
    assert!(
        job.contains("with $v.reasoningEffort") && job.contains("EVAL_AGENT_REASONING_EFFORT"),
        "job.yaml must render EVAL_AGENT_REASONING_EFFORT from .reasoningEffort only when set"
    );

    eprintln!(
        "✓ EVAL_AGENT_REASONING_EFFORT: agent-side `${{VAR:+…}}` + run-agent grep-based loud-reject + compose/chart"
    );
}

/// `EVAL_MODEL_CONTEXT_WINDOW` (agents/RULES.md 25-28, output/RULES.md 9):
/// run-agent forwards it, refuses a malformed value (27), records it for an agent
/// that reads it and only warns for one that doesn't (28), and write-result puts
/// it in model/result.json (output 9); compose, the chart and the CLI each set it
/// only when asked.
#[test]
fn model_context_window_wired_through_to_agents() {
    let root = repo_root();
    let read =
        |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("read {p}: {e}"));
    let run_agent = read("containers/core/runner/run-agent");
    assert!(
        run_agent.contains(r#"EVAL_MODEL_CONTEXT_WINDOW="${EVAL_MODEL_CONTEXT_WINDOW:-}""#),
        "run-agent's `env -i` allow-list must pass EVAL_MODEL_CONTEXT_WINDOW or the agent can't read it"
    );
    assert!(
        run_agent.contains(r#"[[ "$EVAL_MODEL_CONTEXT_WINDOW" =~ ^[1-9][0-9]*$ ]]"#),
        "run-agent must refuse an EVAL_MODEL_CONTEXT_WINDOW that is not a positive integer (rule 27)"
    );
    assert!(
        run_agent.contains(
            "if grep -q EVAL_MODEL_CONTEXT_WINDOW /run.sh; then\n    echo \"$EVAL_MODEL_CONTEXT_WINDOW\" > /output/agent/.context-window\n  else\n    echo"
        ),
        "run-agent must record the window only for an agent whose /run.sh reads EVAL_MODEL_CONTEXT_WINDOW, and warn, not exit, for one that doesn't (rule 28, output rule 9)"
    );
    let write_result = read("containers/core/runner/write-result");
    assert!(
        write_result.contains("/output/agent/.context-window")
            && write_result.contains(r#""context_window":%s}"#),
        "write-result must record the window in model/result.json (output rule 9)"
    );
    assert!(
        read("containers/compose/runner.yaml")
            .contains("EVAL_MODEL_CONTEXT_WINDOW: ${EVAL_MODEL_CONTEXT_WINDOW:-}"),
        "compose runner.yaml must forward EVAL_MODEL_CONTEXT_WINDOW (optional, no default)"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("modelContextWindow: \"\""),
        "_chart/values.yaml must ship `modelContextWindow: \"\"` — empty default, agent's own window"
    );
    let job = read("containers/benchmarks/_chart/templates/job.yaml");
    assert!(
        job.contains("with $v.modelContextWindow")
            && job.contains("name: EVAL_MODEL_CONTEXT_WINDOW, value: {{ . | int64 | quote }}"),
        "job.yaml must render EVAL_MODEL_CONTEXT_WINDOW from .modelContextWindow, as an integer, only when set"
    );
}

/// `EVAL_MODEL_IMAGE_INPUT`, whether the model takes images: run-agent forwards it
/// and refuses anything but true, false or unset; compose passes it only when the
/// shell sets it, so a run directory recorded before it still resumes (output rule
/// 23); the chart's value and the CLI's flag are documented. tests/static/helm.sweep.sh
/// renders the chart's.
#[test]
fn model_image_input_wired_through_to_agents() {
    let read = |p: &str| {
        fs::read_to_string(repo_root().join(p)).unwrap_or_else(|e| panic!("read {p}: {e}"))
    };
    let run_agent = read("containers/core/runner/run-agent");
    assert!(
        run_agent.contains(r#"EVAL_MODEL_IMAGE_INPUT="${EVAL_MODEL_IMAGE_INPUT:-}""#),
        "run-agent's `env -i` allow-list must pass EVAL_MODEL_IMAGE_INPUT or the agent can't read it"
    );
    let start = run_agent
        .find("case \"${EVAL_MODEL_IMAGE_INPUT:-}\" in\n")
        .expect("run-agent must check EVAL_MODEL_IMAGE_INPUT");
    let check = &run_agent[start..start + run_agent[start..].find("esac\n").unwrap() + 4];
    for (value, code) in [
        (None, 0),
        (Some(""), 0),
        (Some("true"), 0),
        (Some("false"), 0),
        (Some("False"), 2),
        (Some("yes"), 2),
        (Some("1"), 2),
    ] {
        let mut cmd = std::process::Command::new("bash");
        cmd.args(["-c", check]).env_remove("EVAL_MODEL_IMAGE_INPUT");
        if let Some(v) = value {
            cmd.env("EVAL_MODEL_IMAGE_INPUT", v);
        }
        assert_eq!(
            cmd.output().unwrap().status.code(),
            Some(code),
            "run-agent given EVAL_MODEL_IMAGE_INPUT={value:?}"
        );
    }
    assert!(
        read("containers/compose/runner.yaml").contains("      EVAL_MODEL_IMAGE_INPUT:\n"),
        "compose runner.yaml must pass EVAL_MODEL_IMAGE_INPUT only when the shell sets it"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("modelImageInput: \"\""),
        "_chart/values.yaml must ship `modelImageInput: \"\"` — not known, every agent as shipped"
    );
    let cli = read("cli/src/run.rs");
    assert!(
        cli.contains(r#"envs.push(("EVAL_MODEL_IMAGE_INPUT", v.to_string()))"#)
            && cli.contains("modelImageInput={i}"),
        "--model-image-input must reach both the container (EVAL_MODEL_IMAGE_INPUT) and the chart (modelImageInput)"
    );
    assert!(
        read("docs/reference/env-vars.md").contains("| `EVAL_MODEL_IMAGE_INPUT` |")
            && read("docs/reference/cli.md").contains(r"| `--model-image-input <true\|false>` |")
            && read("docs/reference/chart-values.md").contains("| `modelImageInput` |"),
        "EVAL_MODEL_IMAGE_INPUT, --model-image-input and modelImageInput must be documented"
    );
}

/// Run a claude-code `/run.sh` fragment in bash with every variable it reads
/// cleared first, so the developer's own Claude Code settings can't leak in;
/// `env` adds back what a case needs.
fn claude_bash(script: &str, env: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = std::process::Command::new("bash");
    cmd.args(["-c", &format!("set -euo pipefail\n{script}")]);
    for v in [
        "MODEL",
        "ANTHROPIC_MODEL",
        "EVAL_MODEL_CONTEXT_WINDOW",
        "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
        "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
        "CLAUDE_AUTOCOMPACT_PCT_OVERRIDE",
        "CLAUDE_CODE_MAX_CONTEXT_TOKENS",
        "CLAUDE_CODE_DISABLE_1M_CONTEXT",
    ] {
        cmd.env_remove(v);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().expect("run bash")
}

/// A claude-code `/run.sh`'s model choice and window block: from the model
/// recogniser to the end of the `EVAL_MODEL_CONTEXT_WINDOW` block.
fn claude_code_window_script(agent: &str) -> String {
    let df = fs::read_to_string(repo_root().join(format!("containers/agents/{agent}/Dockerfile")))
        .unwrap_or_else(|e| panic!("read {agent}: {e}"));
    let model = df
        .find("claude_knows() {\n")
        .unwrap_or_else(|| panic!("{agent}'s /run.sh doesn't pick a model from MODEL"));
    let model_end_mark = "else CC_KNOWS=0; fi\nfi\n";
    let model_end = model
        + df[model..]
            .find(model_end_mark)
            .expect("model block ends in `fi`")
        + model_end_mark.len();
    let effort = df
        .find("if [ -n \"${EVAL_AGENT_REASONING_EFFORT:-}\" ] && [ \"$REAL_KNOWN\" = 1 ]; then\n")
        .unwrap_or_else(|| {
            panic!("{agent}'s /run.sh doesn't warn when a Claude model may lower the effort")
        });
    let effort_end = effort + df[effort..].find("\nfi\n").expect("block ends in `fi`") + 4;
    let native = df
        .find("if [ \"$REAL_KNOWN\" = 1 ] && [[ \"${EVAL_MODEL_CONTEXT_WINDOW:-}\"")
        .unwrap_or_else(|| {
            panic!("{agent}'s /run.sh doesn't run a Claude model told its full window natively")
        });
    let told = df
        .find("if [ -n \"${EVAL_MODEL_CONTEXT_WINDOW:-}\" ]; then\n")
        .unwrap_or_else(|| panic!("{agent}'s /run.sh doesn't read EVAL_MODEL_CONTEXT_WINDOW"));
    assert!(
        native < told,
        "{agent}: the native block must come before the told one"
    );
    let told_end = told + df[told..].find("\nfi\n").expect("block ends in `fi`") + 4;
    format!(
        "{}{}{}",
        &df[model..model_end],
        &df[effort..effort_end],
        &df[native..told_end]
    )
}

/// claude-code and claude-code-rtk fit the window they are told (agents/RULES.md
/// 26): both `/run.sh`s carry the same model and window blocks, and for each
/// window they are run and the settings put through Claude Code's own
/// compaction rule. A model Claude Code knows (its default included) keeps its
/// window and the told one lowers it (window = min(1M, max(100k,
/// CLAUDE_CODE_AUTO_COMPACT_WINDOW)) less min(reply cap, 20k), compaction at that
/// less 13k, or the CLAUDE_AUTOCOMPACT_PCT_OVERRIDE share of it if lower). A model
/// it doesn't know is given the window (CLAUDE_CODE_MAX_CONTEXT_TOKENS), lowered
/// the same way, and compacts at window - min(cap, 20k) - 13k. Point plus cap must
/// leave HEADROOM: since 2.1.3xx the compaction request is the whole context plus
/// its prompt at the full cap, sent after the turn that crossed the point. A
/// 32000 cap on an unlowered window left 1k, and a 131k window was overrun
/// (#765), so a cap past 20k comes off the compaction window.
#[test]
fn claude_code_fits_the_window_it_is_told() {
    /// The compaction prompt (~1.6k) plus a turn of tool output (~10k).
    const HEADROOM: u64 = 12_000;
    /// The context a 2.1.329 compaction leaves (~25k) plus a few turns: a point
    /// under it compacts on every request.
    const MIN_POINT: u64 = 32_000;
    let cc = claude_code_window_script("claude-code");
    assert_eq!(
        cc,
        claude_code_window_script("claude-code-rtk"),
        "the two claude-code blocks drifted apart"
    );
    let run = |window: &str, extra: &[(&str, &str)], tail: &str| {
        let mut env = vec![("EVAL_MODEL_CONTEXT_WINDOW", window)];
        env.extend_from_slice(extra);
        let out = claude_bash(&format!("{cc}{tail}"), &env);
        assert!(
            out.status.success(),
            "window {window} {extra:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let known = r#"w=$(( CLAUDE_CODE_AUTO_COMPACT_WINDOW < 1000000 ? CLAUDE_CODE_AUTO_COMPACT_WINDOW : 1000000 ))
o=$CLAUDE_CODE_MAX_OUTPUT_TOKENS; cl=$(( w - (o < 20000 ? o : 20000) )); pt=$(( cl - 13000 ))
if [ -n "${CLAUDE_AUTOCOMPACT_PCT_OVERRIDE:-}" ]; then p=$(( cl * CLAUDE_AUTOCOMPACT_PCT_OVERRIDE / 100 )); pt=$(( p < pt ? p : pt )); fi
echo ${CLAUDE_CODE_MAX_CONTEXT_TOKENS:-unset} $(( pt + o )) $pt"#;
    let unknown = r#"w=$CLAUDE_CODE_MAX_CONTEXT_TOKENS; o=$CLAUDE_CODE_MAX_OUTPUT_TOKENS
a=${CLAUDE_CODE_AUTO_COMPACT_WINDOW:-$w}; a=$(( a > 100000 ? a : 100000 )); w=$(( a < w ? a : w ))
cl=$(( w - (o < 20000 ? o : 20000) )); pt=$(( cl - 13000 ))
if [ -n "${CLAUDE_AUTOCOMPACT_PCT_OVERRIDE:-}" ]; then p=$(( cl * CLAUDE_AUTOCOMPACT_PCT_OVERRIDE / 100 )); pt=$(( p < pt ? p : pt )); fi
echo ${CLAUDE_CODE_AUTO_COMPACT_WINDOW:-unset} ${CLAUDE_AUTOCOMPACT_PCT_OVERRIDE:-unset} $(( pt + o )) $pt"#;
    let unknown_fit = unknown;
    for window in [
        1_048_576u64,
        262_144,
        200_000,
        131_072,
        110_000,
        106_000,
        100_000,
        90_000,
        64_000,
    ] {
        let ws = window.to_string();
        let fit = |what: &str, used: u64, point: u64| {
            assert!(
                point >= MIN_POINT,
                "window {window}, {what}: compaction point {point} is under {MIN_POINT}, so it compacts on every request"
            );
            assert!(
                used + HEADROOM <= window,
                "window {window}, {what}: compaction point + reply cap = {used}, under {HEADROOM} to spare"
            );
        };
        for (what, extra) in [
            ("Claude Code's default", vec![]),
            ("a Claude model", vec![("MODEL", "claude-sonnet-4-6")]),
            ("a Claude alias", vec![("ANTHROPIC_MODEL", "opus")]),
        ] {
            // A Claude model told 1M or more runs natively: see
            // claude_code_runs_a_claude_model_natively_at_its_full_window.
            if window >= 1_000_000 && !extra.is_empty() {
                continue;
            }
            let got = run(&ws, &extra, known);
            let got: Vec<&str> = got.split_whitespace().collect();
            assert_eq!(
                got[0], "unset",
                "window {window}, {what}: a model Claude Code knows keeps its own window"
            );
            fit(what, got[1].parse().unwrap(), got[2].parse().unwrap());
        }
        // A model Claude Code doesn't know is given the window and, at a cap up
        // to 20k, compacts by its own rule on it: no compaction window or share,
        // which assume a 100k window and made a 64k one compact on every request
        // (#765). A cap past 20k lowers the compaction window, or under 100k the
        // share of the window.
        for (what, extra) in [
            ("an open model", vec![("MODEL", "glm-5-3")]),
            (
                "a non-Claude name holding claude-",
                vec![("MODEL", "claude-distill-qwen")],
            ),
        ] {
            let got = run(&ws, &extra, unknown);
            let got: Vec<&str> = got.split_whitespace().collect();
            if window / 4 <= 20_000 {
                assert_eq!(
                    got[..2],
                    ["unset", "unset"],
                    "window {window}, {what}: given the window only"
                );
            }
            fit(what, got[2].parse().unwrap(), got[3].parse().unwrap());
        }
    }
    let cap = |set: &str| {
        run(
            "200000",
            &[("CLAUDE_CODE_MAX_OUTPUT_TOKENS", set)],
            "echo $CLAUDE_CODE_MAX_OUTPUT_TOKENS",
        )
    };
    assert_eq!(cap("8000"), "8000", "a lower cap the launch set is kept");
    assert_eq!(
        cap("25000"),
        "25000",
        "a cap past 20000 the launch set is kept"
    );
    assert_eq!(
        cap("64000"),
        "64000",
        "a cap past window/4 the launch set is kept, never lowered"
    );
    assert_eq!(cap("x"), "32000", "a non-numeric cap means 32000");
    // 2^63 wraps negative in bash arithmetic: a value past 9 digits is unset.
    const HUGE: &str = "9223372036854775808";
    assert_eq!(cap(HUGE), "32000", "a cap past 9 digits means 32000");
    let set = |window: &str, model: &str, name: &str, value: &str| {
        let mut extra = vec![(name, value)];
        if !model.is_empty() {
            extra.push(("MODEL", model));
        }
        run(window, &extra, &format!("echo ${{{name}:-unset}}"))
    };
    let auto = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
    let pct = "CLAUDE_AUTOCOMPACT_PCT_OVERRIDE";
    for model in ["", "glm-5-3"] {
        let who = if model.is_empty() {
            "a known model"
        } else {
            "an unknown model"
        };
        assert_eq!(
            set("262144", model, auto, "120000"),
            "120000",
            "{who}: a lower window the launch set is kept"
        );
        assert_eq!(
            set("131072", model, auto, "200000"),
            "119072",
            "{who}: a higher window is lowered to fit, less the cap past 20000"
        );
        assert_eq!(
            set("64000", model, pct, "10"),
            "10",
            "{who}: a lower share the launch set is kept"
        );
    }
    assert_eq!(
        set("64000", "", pct, "95"),
        set("64000", "", pct, ""),
        "a known model: a higher share is lowered to fit"
    );
    // An unknown model's share is of the window it was given: at 64k with a
    // 16000 cap, (64000 - 16000 - 13000) * 100 / (64000 - 16000) = 72.
    assert_eq!(
        set("64000", "glm-5-3", pct, "95"),
        "72",
        "an unknown model: a higher share is lowered to fit"
    );
    // A cap past 20000 comes off the compaction window, so point + cap is
    // window - 13k as at 20000; under 100k, where that window can't go, a share
    // puts the point there: (100000 - 25000 - 13000) * 100 / (100000 - 20000) = 77.
    let unknown = |window: &str| {
        run(
            window,
            &[("MODEL", "glm-5-3")],
            "echo $CLAUDE_CODE_MAX_OUTPUT_TOKENS ${CLAUDE_CODE_AUTO_COMPACT_WINDOW:-unset} ${CLAUDE_AUTOCOMPACT_PCT_OVERRIDE:-unset}",
        )
    };
    assert_eq!(unknown("1048576"), "32000 1036576 unset");
    assert_eq!(unknown("200000"), "32000 188000 unset");
    assert_eq!(unknown("100000"), "25000 unset 77");
    for model in ["", "glm-5-3"] {
        assert_eq!(
            set("262144", model, auto, HUGE),
            "250144",
            "{model}: a compaction window past 9 digits is lowered to fit"
        );
        assert_eq!(
            set("64000", model, pct, HUGE),
            set("64000", model, pct, "95"),
            "{model}: a share past 9 digits is lowered to fit"
        );
    }
    // An unknown model's share is of the compaction window it was given: at 200k
    // with a 50000 cap that is 170000, (200000 - 50000 - 13000) * 100 /
    // (170000 - 20000) = 91, so a launch's 90 (point 135000) is kept.
    assert_eq!(
        run(
            "200000",
            &[
                ("MODEL", "glm-5-3"),
                ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "50000"),
                (pct, "90"),
            ],
            "echo $CLAUDE_CODE_AUTO_COMPACT_WINDOW $CLAUDE_AUTOCOMPACT_PCT_OVERRIDE",
        ),
        "170000 90",
        "an unknown model: a share that fits the lowered window is kept"
    );
    // A set cap is kept up to the most that still compacts at MIN_POINT or later
    // once the whole-percent share is applied, for a model Claude Code knows and
    // one it doesn't; one more fails before the first call.
    for window in [64_000u64, 90_000, 131_072, 200_000, 1_048_576] {
        let most = window - 13_000 - 32_000 - window / 100 - 1_000;
        let (ws, ms, over) = (window.to_string(), most.to_string(), (most + 1).to_string());
        for (model, script) in [("", known), ("glm-5-3", unknown_fit)] {
            let mut extra = vec![("CLAUDE_CODE_MAX_OUTPUT_TOKENS", ms.as_str())];
            if !model.is_empty() {
                extra.push(("MODEL", model));
            }
            let got = run(&ws, &extra, script);
            let got: Vec<u64> = got
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            let (used, point) = (got[got.len() - 2], got[got.len() - 1]);
            assert!(
                point >= MIN_POINT && used + HEADROOM <= window,
                "window {window}, model {model:?}, cap {most}: point {point}, used {used}"
            );
            extra[0].1 = over.as_str();
            let env: Vec<_> = [("EVAL_MODEL_CONTEXT_WINDOW", ws.as_str())]
                .into_iter()
                .chain(extra)
                .collect();
            assert_eq!(
                claude_bash(&cc, &env).status.code(),
                Some(2),
                "window {window}, model {model:?}: a cap of {over} must fail before the first call"
            );
        }
    }
    for window in ["63999", "1000000000", HUGE] {
        let out = claude_bash(&cc, &[("EVAL_MODEL_CONTEXT_WINDOW", window)]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "window {window}: one below 64000 or past 9 digits must fail before the first call"
        );
    }
}

/// A Claude model told a window of 1M or more runs as Claude Code runs it: no
/// Claude model has a larger window than Claude Code knows, so nothing is
/// exported, and it keeps its own reply cap (128000 on Opus 5.5) and compaction
/// (near 400k on a 1M model since 2.1.334) (#855). A smaller window, Claude
/// Code's default standing in for an unknown model, and a non-Claude model are
/// still sized, and a launch's own settings pass through untouched.
#[test]
fn claude_code_runs_a_claude_model_natively_at_its_full_window() {
    let cc = claude_code_window_script("claude-code");
    let vars = "CLAUDE_CODE_MAX_OUTPUT_TOKENS CLAUDE_CODE_AUTO_COMPACT_WINDOW \
CLAUDE_AUTOCOMPACT_PCT_OVERRIDE CLAUDE_CODE_MAX_CONTEXT_TOKENS CLAUDE_CODE_DISABLE_1M_CONTEXT";
    let show = format!("for v in {vars}; do printf '%s ' \"${{!v:-unset}}\"; done");
    let run = |extra: &[(&str, &str)]| {
        let out = claude_bash(&format!("{cc}{show}"), extra);
        assert!(
            out.status.success(),
            "{extra:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let none = "unset unset unset unset unset";
    for (what, model) in [
        ("a Claude model", ("MODEL", "claude-opus-5-5")),
        (
            "a provider-prefixed Claude model",
            ("MODEL", "anthropic/claude-sonnet-5-5"),
        ),
        ("a Claude alias", ("ANTHROPIC_MODEL", "opus")),
        (
            "a launch's 1M Claude model",
            ("ANTHROPIC_MODEL", "claude-sonnet-4-6[1m]"),
        ),
    ] {
        for window in ["1000000", "1048576", "999999999"] {
            assert_eq!(
                run(&[model, ("EVAL_MODEL_CONTEXT_WINDOW", window)]),
                none,
                "{what} told {window}: Claude Code's own cap and compaction, nothing exported"
            );
        }
        assert_eq!(
            run(&[
                model,
                ("EVAL_MODEL_CONTEXT_WINDOW", "1000000"),
                ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "64000"),
                ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "500000"),
            ]),
            "64000 500000 unset unset unset",
            "{what} told 1M: a launch's own settings pass through untouched"
        );
        assert_ne!(
            run(&[model, ("EVAL_MODEL_CONTEXT_WINDOW", "999999")]),
            none,
            "{what} told under 1M: the smaller window is honoured"
        );
    }
    for (what, extra) in [
        ("Claude Code's default", vec![]),
        ("compose's eval-model", vec![("MODEL", "eval-model")]),
        ("an open model", vec![("MODEL", "glm-5-3")]),
        (
            "a non-Claude name holding claude-",
            vec![("MODEL", "claude-distill-qwen")],
        ),
    ] {
        let mut env = extra.clone();
        env.push(("EVAL_MODEL_CONTEXT_WINDOW", "1000000"));
        let got = run(&env);
        assert!(
            got.starts_with("32000 "),
            "{what} told 1M: still sized, 32000 per reply, got {got}"
        );
    }
}

/// Both claude-code images turn telemetry off unless the launch sets it, so
/// Claude Code never fetches feature flags: every run takes the same flag-free
/// defaults wherever it runs, 2.1.334's ~400k compaction on a 1M Claude model
/// among them, rather than whatever a rollout reached it with (#855).
#[test]
fn claude_code_runs_with_telemetry_off() {
    for agent in ["claude-code", "claude-code-rtk"] {
        let df =
            fs::read_to_string(repo_root().join(format!("containers/agents/{agent}/Dockerfile")))
                .unwrap_or_else(|e| panic!("read {agent}: {e}"));
        let line = "export DISABLE_TELEMETRY=\"${DISABLE_TELEMETRY:-1}\"\n";
        let at = df
            .find(line)
            .unwrap_or_else(|| panic!("{agent}'s /run.sh must default DISABLE_TELEMETRY to 1"));
        let exec = df
            .find("exec claude ")
            .unwrap_or_else(|| panic!("{agent}: no exec claude"));
        let runsh = df
            .find("RUN cat > /run.sh")
            .unwrap_or_else(|| panic!("{agent}: no /run.sh"));
        assert!(
            runsh < at && at < exec,
            "{agent}: DISABLE_TELEMETRY must be set in /run.sh before Claude Code starts"
        );
    }
}

/// Untold, a model Claude Code knows keeps its own window and reply cap; one it
/// can't size (compose's eval-model, no MODEL, or a name it doesn't know) runs as
/// 2.1.104 did: 1M off (200k) and 32000 per reply. Its default, Opus 5.5, would
/// otherwise ask for 128000 on every call against a 1M window, the #726 failure
/// on a 262k model (#765). A launch's values win.
#[test]
fn claude_code_untold_runs_as_before_when_it_cannot_size_the_model() {
    let cc = claude_code_window_script("claude-code");
    let untold = |extra: &[(&str, &str)]| {
        let out = claude_bash(
            &format!(
                "{cc}echo ${{CLAUDE_CODE_DISABLE_1M_CONTEXT:-unset}} ${{CLAUDE_CODE_MAX_OUTPUT_TOKENS:-unset}}"
            ),
            extra,
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    for (what, extra) in [
        ("no MODEL", vec![]),
        ("compose's eval-model", vec![("MODEL", "eval-model")]),
        ("an open model", vec![("MODEL", "glm-5-3")]),
    ] {
        assert_eq!(
            untold(&extra),
            "1 32000",
            "untold, {what}: 200k and 32000 per reply"
        );
    }
    for (what, extra) in [
        ("a Claude model", vec![("MODEL", "claude-sonnet-4-6")]),
        (
            "a launch's Claude model",
            vec![("ANTHROPIC_MODEL", "claude-sonnet-4-6[1m]")],
        ),
    ] {
        assert_eq!(
            untold(&extra),
            "unset unset",
            "untold, {what}: Claude Code's own window and cap"
        );
    }
    assert_eq!(
        untold(&[
            ("MODEL", "glm-5-3"),
            ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "8000"),
            ("CLAUDE_CODE_DISABLE_1M_CONTEXT", "0")
        ]),
        "0 8000",
        "untold, a launch's values win"
    );
}

/// goose fits the window it is told (agents/RULES.md 26) with its own compaction:
/// `GOOSE_CONTEXT_LIMIT` is the window and no threshold is set, so its point is
/// 80%; the reply cap `GOOSE_MAX_TOKENS` is min(32000, window/5), so point plus
/// cap fits. A window under 20480 (a cap under 4096) fails before the first call.
#[test]
fn goose_fits_the_window_it_is_told() {
    let df = fs::read_to_string(repo_root().join("containers/agents/goose/Dockerfile")).unwrap();
    assert!(
        !df.contains("GOOSE_AUTO_COMPACT_THRESHOLD"),
        "goose keeps its own compaction threshold"
    );
    let start = df
        .find("if [ -n \"${EVAL_MODEL_CONTEXT_WINDOW:-}\" ]; then\n")
        .expect("goose's /run.sh doesn't read EVAL_MODEL_CONTEXT_WINDOW");
    let end = start + df[start..].find("\nfi\n").expect("block ends in `fi`") + 4;
    let block = &df[start..end];
    let run_cap = |window: u64, set: Option<&str>| {
        let mut cmd = std::process::Command::new("bash");
        cmd.args([
            "-c",
            &format!("set -euo pipefail\n{block}echo \"$GOOSE_CONTEXT_LIMIT $GOOSE_MAX_TOKENS\""),
        ])
        .env("EVAL_MODEL_CONTEXT_WINDOW", window.to_string());
        if let Some(v) = set {
            cmd.env("GOOSE_MAX_TOKENS", v);
        }
        cmd.output().expect("run bash")
    };
    let run = |window: u64| run_cap(window, None);
    for window in [1_048_576u64, 200_000, 131_072, 64_000, 20_480] {
        let out = run(window);
        assert!(
            out.status.success(),
            "window {window}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let cap = (window / 5).min(32_000);
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            format!("{window} {cap}"),
            "window {window}: GOOSE_CONTEXT_LIMIT and GOOSE_MAX_TOKENS"
        );
        assert!(
            window * 8 / 10 + cap <= window,
            "window {window}: 80% + reply cap overflows"
        );
    }
    let cap = |set: &str| {
        String::from_utf8_lossy(&run_cap(200_000, Some(set)).stdout)
            .trim()
            .to_string()
    };
    assert_eq!(
        cap("8000"),
        "200000 8000",
        "a lower cap the launch set is kept"
    );
    assert_eq!(
        cap("64000"),
        "200000 40000",
        "a higher cap is lowered to window/5"
    );
    assert_eq!(cap("x"), "200000 32000", "a non-numeric cap means 32000");
    assert_eq!(
        run(20_479).status.code(),
        Some(2),
        "a window too small to fit must fail before the first call"
    );
}

/// An agent's `/run.sh` (the heredoc in its Dockerfile, or its `entrypoint.sh`),
/// run under bash with the agent binary replaced by `stub`, a bash body that
/// prints what the script handed it. `window` is `EVAL_MODEL_CONTEXT_WINDOW`.
fn run_with_stub(
    agent: &str,
    binary: &str,
    stub: &str,
    window: Option<u64>,
) -> std::process::Output {
    run_with_stub_env(agent, binary, stub, window, None)
}

/// `run_with_stub`, with more variables in the script's environment.
fn run_with_stub_env<'a>(
    agent: &str,
    binary: &str,
    stub: &str,
    window: Option<u64>,
    extra: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> std::process::Output {
    run_with_stub_task(agent, binary, stub, window, extra, "t")
}

/// `run_with_stub_env`, with `task` as the task: the file `$EVAL_TASK_FILE`
/// names, as the runner hands it over (agents/RULES.md 2).
fn run_with_stub_task<'a>(
    agent: &str,
    binary: &str,
    stub: &str,
    window: Option<u64>,
    extra: impl IntoIterator<Item = (&'a str, &'a str)>,
    task: &str,
) -> std::process::Output {
    let dir = repo_root().join("containers/agents").join(agent);
    let script = match fs::read_to_string(dir.join("entrypoint.sh")) {
        Ok(s) => s,
        Err(_) => {
            let df = fs::read_to_string(dir.join("Dockerfile")).unwrap();
            let start = df
                .find("cat > /run.sh <<'E' && chmod +x /run.sh\n")
                .expect("no /run.sh heredoc")
                + "cat > /run.sh <<'E' && chmod +x /run.sh\n".len();
            df[start..start + df[start..].find("\nE\n").expect("heredoc ends in E")].to_string()
        }
    };
    // One directory per call: tests run in parallel, and two may run the same
    // agent with the same window.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "ec-{agent}-{}-{}",
        std::process::id(),
        CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(tmp.join("bin")).unwrap();
    fs::create_dir_all(tmp.join("home")).unwrap();
    // A venv binary (aider's) runs from PATH, so the stub stands in for it, and
    // swe-agent's /workspace and every script's /tmp are the sandbox's.
    fs::create_dir_all(tmp.join("tmp")).unwrap();
    let mut script = script
        .replace("/workspace/", &format!("{}/workspace/", tmp.display()))
        .replace("/tmp/", &format!("{}/tmp/", tmp.display()));
    let mut from = 0;
    while let Some(i) = script[from..].find("/opt/").map(|i| from + i) {
        let name = &script[i + 5..];
        let venv = name.find("-venv/bin/").filter(|j| {
            name[..*j]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
        match venv {
            Some(j) => script.replace_range(i..i + 5 + j + "-venv/bin/".len(), ""),
            None => from = i + 5,
        }
    }
    // The agent's own node and CLIs are the stubs; where no stub stands in for
    // its node, the script gets the host's, from PATH (cline).
    if !binary.split_whitespace().any(|b| b == "node") {
        script = script.replace("/opt/agent/node/bin/node", "node");
    }
    let script = script.replace("/opt/agent/node/bin/", &format!("{}/bin/", tmp.display()));
    fs::write(tmp.join("run.sh"), script).unwrap();
    // `binary` may name several, each the stub.
    for name in binary.split_whitespace() {
        let bin = tmp.join("bin").join(name);
        fs::write(&bin, format!("#!/bin/bash\n{stub}\n")).unwrap();
        std::process::Command::new("chmod")
            .arg("+x")
            .arg(&bin)
            .status()
            .unwrap();
    }
    fs::write(tmp.join("task"), task).unwrap();
    let mut cmd = std::process::Command::new("bash");
    cmd.arg(tmp.join("run.sh"))
        .env_clear()
        .env(
            "PATH",
            // The host PATH last, for a script that calls node (cline).
            format!(
                "{}:/usr/bin:/bin:{}",
                tmp.join("bin").display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .env("HOME", tmp.join("home"))
        .env("EVAL_TASK_FILE", tmp.join("task"))
        .env("MODEL", "m");
    if let Some(w) = window {
        cmd.env("EVAL_MODEL_CONTEXT_WINDOW", w.to_string());
    }
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run bash");
    let _ = fs::remove_dir_all(&tmp);
    out
}

/// The longest argument or environment string Linux's exec takes: its
/// MAX_ARG_STRLEN, 131,072 bytes, counts the terminating NUL. Past it the exec
/// fails and the shell exits 126. macOS has no such limit, so the tests measure
/// the strings themselves.
const LONGEST_ARG: usize = 131_071;

/// Every agent: each directory under containers/agents.
fn agent_dirs() -> Vec<String> {
    let mut agents: Vec<String> = fs::read_dir(repo_root().join("containers/agents"))
        .unwrap()
        .map(|d| d.unwrap().path())
        .filter(|d| d.is_dir())
        .map(|d| d.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    agents.sort();
    agents
}

/// A task too long to be one argument or environment string, shaped like
/// SWE-bench Multimodal's prism-2680: 135,339 bytes, one line an 82,353-character
/// URL. It begins with "-" (#342) and holds what a shell would expand.
fn long_task() -> String {
    let mut task = String::from(
        "- Update the `display` style property to accept `\"grid\"`.\n--version is not an option, and $HOME is text.\n",
    );
    task.push_str(&format!("https://prismjs.com/#{}", "a".repeat(82_353 - 21)));
    while task.len() < 135_338 {
        task.push_str("\nThe issue goes on, in words.");
    }
    task.truncate(135_338);
    task.push('\n');
    task
}

/// Every agent gets its whole task, however long, as its CLI's prompt: on
/// stdin, in a file the CLI reads, or (zerostack, which takes its prompt only
/// as arguments) in pieces cut at spaces. Never as one argument or environment string:
/// Linux refuses one over 128 KiB, and the agent exited 126 before its first
/// call. A task beginning with "-" stays the prompt, not options (#342).
#[test]
fn a_task_longer_than_one_argument_reaches_every_agent_whole() {
    enum Carrier {
        /// stdin, with what the script adds after the task
        Stdin(&'static str),
        /// the file named after this option, as the next argument or after `=`
        File(&'static str),
        /// pieces of it cut at spaces, after `--`
        Pieces,
        /// a config file the agent's own code wrote, after `-c`
        Config,
        /// read from the file by the agent's own code, so no exec carries it
        Read,
    }
    use Carrier::*;
    let task = long_task();
    // The stub prints, NUL-separated: the task file, its longest environment
    // string, its arguments' count and the arguments, then its stdin. mini's
    // first step, attach-images.py, writes the task into mini's config; as the
    // stub it does nothing.
    let stub = r#"[ "${1-}" != /opt/agent/attach-images.py ] || exit 0
LC_ALL=C; m=0
for v in $(compgen -e); do l=${!v}; n=$(( ${#v} + 1 + ${#l} )); [ "$n" -le "$m" ] || m=$n; done
printf '%s\0' "$EVAL_TASK_FILE" "$m" "$#" "$@"; cat"#;
    let cases = [
        ("aider", "aider", File("--message-file")),
        ("bob", "bob", Stdin("")),
        ("claude-code", "claude", Stdin("")),
        ("claude-code-rtk", "claude", Stdin("")),
        ("cline", "cline", Stdin("")),
        ("codex", "codex", Stdin("")),
        ("continue-cli", "cn", Stdin("")),
        ("copilot-cli", "copilot", Stdin("\n")),
        ("crush", "crush", Stdin("")),
        ("factory", "droid", File("-f")),
        ("gemini-cli", "gemini", Stdin("")),
        ("goose", "goose", File("--instructions")),
        ("mini-swe-agent", "python mini", Config),
        ("open-interpreter", "python", Read),
        ("opencode", "opencode", Stdin("")),
        ("openhands", "python", Read),
        ("pi", "pi", Stdin("")),
        ("qwen-code", "qwen", Stdin("")),
        ("swe-agent", "sweagent", File("--problem_statement.path")),
        ("terminus-2", "python", Read),
        ("zerostack", "zerostack", Pieces),
    ];
    // Not run here: openclaw and ra-aid run in-process and have tests of their
    // own; plandex needs its server; mock and native take no task.
    let elsewhere = ["mock", "native", "openclaw", "plandex", "ra-aid"];
    let unlisted: Vec<String> = agent_dirs()
        .into_iter()
        .filter(|a| !cases.iter().any(|c| c.0 == a) && !elsewhere.contains(&a.as_str()))
        .collect();
    assert!(
        unlisted.is_empty(),
        "run each agent here, or say why not: {unlisted:?}"
    );
    let mut wrong = Vec::new();
    for (agent, binary, carrier) in cases {
        let out = run_with_stub_task(agent, binary, stub, None, None, &task);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut fields = stdout.splitn(4, '\0');
        let (file, env_max, count) = (
            fields.next().unwrap_or_default(),
            fields
                .next()
                .unwrap_or_default()
                .parse()
                .unwrap_or(usize::MAX),
            fields.next().unwrap_or_default().parse().unwrap_or(0),
        );
        let rest: Vec<&str> = fields
            .next()
            .unwrap_or_default()
            .splitn(count + 1, '\0')
            .collect();
        let (args, input) = rest.split_at(count.min(rest.len()));
        let input = input.first().copied().unwrap_or_default();
        let carried = match carrier {
            Stdin(after) => input == format!("{task}{after}"),
            File(option) => {
                input.is_empty()
                    && (args.windows(2).any(|w| w == [option, file])
                        || args.contains(&format!("{option}={file}").as_str()))
            }
            Pieces => {
                let dashes = args.iter().position(|a| *a == "--");
                dashes.is_some_and(|i| args[i + 1..].join(" ") == task) && input.is_empty()
            }
            Config => {
                let config = args.iter().rposition(|a| *a == "-c");
                config.is_some_and(|i| args.get(i + 1).is_some_and(|c| c.ends_with("/task.yaml")))
                    && !file.is_empty()
                    && input.is_empty()
            }
            Read => !file.is_empty() && input.is_empty(),
        };
        let longest = args.iter().map(|a| a.len()).max().unwrap_or(0);
        if !out.status.success() || !carried || longest > LONGEST_ARG || env_max > LONGEST_ARG {
            wrong.push(format!(
                "{agent}: exit {:?}, carried {carried}, longest argument {longest}, longest \
                 environment string {env_max}, stderr {:?}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr)
                    .chars()
                    .take(300)
                    .collect::<String>()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a {}-byte task beginning with \"-\" must reach the agent whole, in no argument or \
         environment string over {LONGEST_ARG} bytes:\n{}",
        task.len(),
        wrong.join("\n")
    );
}

/// zerostack takes its prompt only as arguments, joined with spaces, so
/// `/run.sh` hands it the task as one argument, as long as that fits, and a
/// longer one in as few pieces cut at spaces as fit: never an argument per
/// word, which drops a trailing space and spends Linux's total argument space
/// on a pointer per word.
#[test]
fn zerostack_takes_its_task_in_as_few_arguments_as_fit() {
    let stub = r#"while [ "$1" != -- ]; do shift; done; shift; printf '%s\0' "$@""#;
    let pieces = |task: &str| {
        let out = run_with_stub_task("zerostack", "zerostack", stub, None, None, task);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        let pieces: Vec<String> = stdout
            .strip_suffix('\0')
            .unwrap_or_default()
            .split('\0')
            .map(String::from)
            .collect();
        pieces
    };
    let short = "- a  task, \"quoted\", ending in a space \n ";
    assert_eq!(
        pieces(short),
        [short],
        "a task that fits must be one argument"
    );
    let long = long_task();
    let got = pieces(&long);
    assert!(
        got.len() == 2 && got.iter().all(|p| p.len() <= LONGEST_ARG) && got.join(" ") == long,
        "a long task must be as few pieces as fit, joined back with spaces: {:?}",
        got.iter().map(|p| p.len()).collect::<Vec<_>>()
    );
}

/// ra-aid takes its task only as `-m`, so `/run.sh` runs ra-aid's own entry
/// point with `-m` added in-process: the exec carries no argument over 128 KiB,
/// and ra-aid still gets the whole task as `-m`.
#[test]
fn ra_aid_takes_a_long_task_in_process() {
    let task = long_task();
    // The python the script runs: it fails on an argument too long for Linux's
    // exec, then runs the script's code against a ra-aid whose main prints its
    // arguments. -P is python 3.11's, and the host's may be older.
    let stub = format!(
        r#"for a in "$@"; do [ ${{#a}} -le {LONGEST_ARG} ] || {{ echo "an argument of ${{#a}} bytes" >&2; exit 126; }}; done
[ "$1" != -P ] || shift
mkdir -p "$HOME/py/ra_aid"
printf '%s\n' 'import sys' 'def main():' '    sys.stdout.write("\0".join(sys.argv[1:]))' > "$HOME/py/ra_aid/__main__.py"
PYTHONPATH="$HOME/py" exec python3 "$@""#
    );
    let out = run_with_stub_task("ra-aid", "python", &stub, None, None, &task);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let args: Vec<&str> = stdout.split('\0').collect();
    assert!(
        args.starts_with(&["-m", &task, "--cowboy-mode"]),
        "ra-aid must get the whole task as -m, before its own options: {:?}",
        args.iter()
            .map(|a| a.chars().take(60).collect::<String>())
            .collect::<Vec<_>>()
    );
}

/// openclaw takes its task only as `--message`, so `/run.sh` has node put it
/// into openclaw's own arguments in-process: the exec carries no argument over
/// 128 KiB, and openclaw still gets the whole task, trailing newline and all.
/// openclaw would re-exec itself with those arguments, so `/run.sh` tells it not
/// to. It runs on the agent's own node and openclaw.mjs, never the PATH's: the
/// benchmark's node may be older than openclaw takes, and the PATH's openclaw
/// may be a wrapper script, not a link to openclaw.mjs.
#[test]
fn openclaw_takes_a_long_task_in_process() {
    use std::os::unix::fs::PermissionsExt;
    let task = long_task();
    let node = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|d| d.join("node"))
        .find(|n| n.is_file())
        .expect("node on PATH");
    // The node the script runs: it fails on an argument too long for Linux's
    // exec, then runs the script's code against an openclaw that prints its
    // arguments.
    let stub = format!(
        r#"for a in "$@"; do [ ${{#a}} -le {LONGEST_ARG} ] || {{ echo "an argument of ${{#a}} bytes" >&2; exit 126; }}; done
printf '%s\n' 'process.stdout.write([process.env.OPENCLAW_NO_RESPAWN, ...process.argv.slice(2)].join("\0"))' > "$(dirname "$0")/openclaw.mjs"
exec {} "$@""#,
        node.display()
    );
    // The PATH a benchmark with a node:18 base gives it.
    let bench = std::env::temp_dir().join(format!("ec-openclaw-bench-{}", std::process::id()));
    fs::create_dir_all(&bench).unwrap();
    for (name, body) in [
        (
            "node",
            "echo 'Node.js v22.12+ is required (current: v18.20.8)' >&2; exit 1",
        ),
        (
            "openclaw",
            "exec /opt/agent/node/bin/node /opt/agent/node/bin/openclaw \"$@\"",
        ),
    ] {
        fs::write(bench.join(name), format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(bench.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bench.display());
    let out = run_with_stub_task(
        "openclaw",
        "node openclaw",
        &stub,
        None,
        Some(("PATH", path.as_str())),
        &task,
    );
    let _ = fs::remove_dir_all(&bench);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let args: Vec<&str> = stdout.split('\0').collect();
    assert!(
        args.first() == Some(&"1") && args.ends_with(&["--message", &task]),
        "openclaw must get the whole task as --message, and not re-exec itself: {:?}",
        args.iter()
            .map(|a| a.chars().take(60).collect::<String>())
            .collect::<Vec<_>>()
    );
}

/// SWE-agent exports the whole task into its tool shell as PROBLEM_STATEMENT,
/// and after a task over 128 KiB every command that shell ran failed (126). The
/// image patches SWE-agent to keep the task in its registry, where the one
/// reader of the variable, the submit review, looks first. Runs the image's
/// patch on SWE-agent 1.1.0's line, twice, and on source without it.
#[test]
fn swe_agent_keeps_the_task_out_of_its_tool_shell() {
    let df =
        fs::read_to_string(repo_root().join("containers/agents/swe-agent/Dockerfile")).unwrap();
    let start = df
        .find(
            "/opt/swe-agent-venv/bin/python - /opt/swe-agent/sweagent/agent/agents.py <<'PATCH'\n",
        )
        .expect(
            "swe-agent's install must patch, with SWE-agent's own Python (a benchmark's \
             base may have none), how SWE-agent hands its tool shell the task",
        );
    let patch = &df[start..];
    let patch = &patch[patch.find('\n').unwrap() + 1..patch.find("\nPATCH\n").unwrap()];
    let upstream = r#"        self._env.set_env_variables({"PROBLEM_STATEMENT": self._problem_statement.get_problem_statement()})"#;
    let sb = std::env::temp_dir().join(format!("ec-swe-agent-{}", std::process::id()));
    fs::create_dir_all(&sb).unwrap();
    let source = sb.join("agents.py");
    let apply = |text: &str| {
        fs::write(&source, text).unwrap();
        let mut child = std::process::Command::new("python3")
            .arg("-")
            .arg(&source)
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("python3");
        use std::io::Write;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(patch.as_bytes())
            .unwrap();
        (
            child.wait().unwrap().success(),
            fs::read_to_string(&source).unwrap(),
        )
    };
    let (ok, patched) = apply(&format!("import json\n{upstream}\n"));
    let (again, twice) = apply(&patched);
    let (moved, _) = apply("import json\n");
    let _ = fs::remove_dir_all(&sb);
    assert!(
        ok && !patched.contains("set_env_variables")
            && patched.contains(r#""/root/.swe-agent-env""#)
            && patched.contains(
                r#""PROBLEM_STATEMENT": self._problem_statement.get_problem_statement()"#
            ),
        "the task must go to SWE-agent's registry, not its shell's environment:\n{patched}"
    );
    assert!(
        again && twice == patched,
        "the patch must apply once, however often it runs"
    );
    assert!(
        !moved,
        "the build must fail when SWE-agent no longer has that line"
    );
}

/// No agent reads its task from the environment: the runner hands it over only
/// as the file `$EVAL_TASK_FILE` (agents/RULES.md 2), since one environment
/// string over 128 KiB fails every exec that carries it. Every agent but the
/// two that take no task reads that file, and none makes it one argument again.
#[test]
fn every_agent_reads_its_task_from_the_file() {
    let mut wrong = Vec::new();
    for agent in agent_dirs() {
        let dir = repo_root().join("containers/agents").join(&agent);
        let mut sources = String::new();
        for file in fs::read_dir(&dir).unwrap() {
            let file = file.unwrap().path();
            if file.is_file() && file.file_name().is_some_and(|n| n != "README.md") {
                sources.push_str(&fs::read_to_string(&file).unwrap_or_default());
            }
        }
        // $TASK, ${TASK…}, environ["TASK"], getenv('TASK'), process.env.TASK:
        // not $TASK_ID.
        let reads_env = sources.match_indices("TASK").any(|(i, _)| {
            let before = &sources[..i];
            let after = sources[i + 4..].chars().next();
            ["$", "${", "\"", "'", "env."]
                .iter()
                .any(|b| before.ends_with(b))
                && !after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        let reads_file = sources.contains("EVAL_TASK_FILE");
        let as_argument = sources.contains("$(cat \"$EVAL_TASK_FILE\")")
            || sources.contains("$(<\"$EVAL_TASK_FILE\")");
        let takes_none = ["mock", "native"].contains(&agent.as_str());
        if reads_env || reads_file == takes_none || as_argument {
            wrong.push(format!(
                "{agent}: reads $TASK {reads_env}, reads $EVAL_TASK_FILE {reads_file}, \
                 makes it one argument {as_argument}"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "every agent must read its task from $EVAL_TASK_FILE, never $TASK, and not \
         make it one argument:\n{}",
        wrong.join("\n")
    );
}

/// The runner keeps the task in a file of its own, `$EVAL_TASK_FILE`, from
/// whichever the benchmark set: `$TASK`, or `$EVAL_TASK_FILE` for a task too
/// long to be one environment string. It unsets `TASK`, so no exec after it
/// carries one, and appends the no-internet note to the file (agents/RULES.md
/// 22). The file is root's and readable, outside the /tmp the agent owns, so a
/// grader can trust it. Runs `run`'s own lines for this.
#[test]
fn the_runner_keeps_the_task_in_a_file() {
    let run = fs::read_to_string(repo_root().join("containers/core/runner/run")).unwrap();
    let start = run.find("export AGENT=").expect("run exports AGENT");
    let start = start + run[start..].find('\n').unwrap();
    let end = run
        .find("id agent &>/dev/null")
        .expect("run checks for the agent user");
    let step = &run[start..end];
    assert!(
        step.contains("mktemp /var/tmp/eval-task."),
        "the task must be kept outside the /tmp the agent owns"
    );
    let sb = std::env::temp_dir().join(format!("ec-runner-task-{}", std::process::id()));
    fs::create_dir_all(&sb).unwrap();
    let step = step.replace("mktemp /var/tmp/", &format!("mktemp {}/", sb.display()));
    let task_step = |env: &[(&str, &str)]| {
        let mut cmd = std::process::Command::new("bash");
        cmd.arg("-c")
            .arg(format!(
                "set -euo pipefail\n{step}\nprintf '%s\\0' \"${{TASK-unset}}\" \"$EVAL_TASK_FILE\"; cat \"$EVAL_TASK_FILE\""
            ))
            .env_clear()
            .env("PATH", "/usr/bin:/bin");
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("run bash");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        let mut fields = stdout.splitn(3, '\0');
        let task = fields.next().unwrap().to_string();
        let file = fields.next().unwrap().to_string();
        let held = fields.next().unwrap().to_string();
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        let _ = fs::remove_file(&file);
        assert_eq!(mode, 0o644, "the task must be readable: {file}");
        (task, file, held)
    };

    let short = "- a task, \"quoted\", with $HOME and a\r\nCRLF";
    let (task, _, held) = task_step(&[("TASK", short)]);
    assert_eq!(task, "unset", "the runner must unset TASK");
    assert_eq!(held, short, "a task set as TASK must be held as it is");

    let long = long_task();
    let given = std::env::temp_dir().join(format!("ec-long-task-{}", std::process::id()));
    fs::write(&given, &long).unwrap();
    let (_, file, held) = task_step(&[("EVAL_TASK_FILE", given.to_str().unwrap())]);
    let _ = fs::remove_file(&given);
    assert_eq!(
        held, long,
        "a task handed over as a file must be held whole"
    );
    assert_ne!(
        file,
        given.to_str().unwrap(),
        "the runner holds its own copy"
    );

    let (_, _, held) = task_step(&[("TASK", short), ("EVAL_INTERNET", "false")]);
    let _ = fs::remove_dir_all(&sb);
    assert!(
        held.starts_with(short) && held.to_lowercase().contains("no internet"),
        "the no-internet note must follow the task: {held:?}"
    );
}

/// run-agent hands the agent the task file, and nothing longer than one
/// environment string may be: its `env -i` carried the task as `TASK=` and
/// failed (126) for every agent. Runs run-agent itself, its paths moved into a
/// sandbox and `timeout` and `gosu` stubbed to run what they are given. Nothing
/// hands run-agent a `TASK` of its own either (aider-polyglot's retry did).
#[test]
fn run_agent_hands_the_agent_the_task_file() {
    let sb = std::env::temp_dir().join(format!("ec-run-agent-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    fs::create_dir_all(sb.join("output/agent")).unwrap();
    fs::create_dir_all(sb.join("bin")).unwrap();
    let root = sb.to_str().unwrap();
    let script = fs::read_to_string(repo_root().join("containers/core/runner/run-agent"))
        .unwrap()
        .replace("/output/", &format!("{root}/output/"))
        .replace("/opt/agent/native", &format!("{root}/native"))
        .replace("/run.sh", &format!("{root}/run.sh"));
    fs::write(sb.join("run-agent"), script).unwrap();
    let task = long_task();
    fs::write(sb.join("task"), &task).unwrap();
    // The agent prints its longest environment string, then its task file.
    for (file, body) in [
        ("bin/timeout", "shift 3; exec \"$@\""),
        ("bin/gosu", "shift; exec \"$@\""),
        (
            "run.sh",
            r#"LC_ALL=C; m=0
for v in $(compgen -e); do l=${!v}; n=$(( ${#v} + 1 + ${#l} )); [ "$n" -le "$m" ] || m=$n; done
printf '%s\0' "$m"; cat "$EVAL_TASK_FILE""#,
        ),
    ] {
        fs::write(sb.join(file), format!("#!/bin/bash\n{body}\n")).unwrap();
        std::process::Command::new("chmod")
            .arg("+x")
            .arg(sb.join(file))
            .status()
            .unwrap();
    }
    let out = std::process::Command::new("bash")
        .arg(sb.join("run-agent"))
        .env_clear()
        .env("PATH", format!("{root}/bin:/usr/bin:/bin"))
        .env("EVAL_TASK_FILE", sb.join("task"))
        .output()
        .expect("run run-agent");
    let seen = fs::read_to_string(sb.join("output/agent/stdout.log")).unwrap_or_default();
    let _ = fs::remove_dir_all(&sb);
    let (longest, held) = seen.split_once('\0').unwrap_or(("0", ""));
    assert!(
        longest.parse::<usize>().unwrap() <= LONGEST_ARG,
        "an environment string of {longest} bytes fails exec on Linux"
    );
    assert!(
        out.status.success() && held == task,
        "the agent must run and read the whole task from its file (exit {:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );

    let calls = std::process::Command::new("git")
        .args(["grep", "-n", "-w", "run-agent", "--", "containers"])
        .current_dir(repo_root())
        .output()
        .expect("git grep");
    assert!(calls.status.success(), "git grep found no run-agent at all");
    let calls = String::from_utf8_lossy(&calls.stdout);
    // Each line is path:line:source; a TASK= at the source's start counts too.
    let sets = |l: &str| {
        l.splitn(3, ':')
            .nth(2)
            .is_some_and(|src| src.split_whitespace().any(|w| w.starts_with("TASK=")))
    };
    assert!(
        sets(
            r#"containers/benchmarks/aider-polyglot/Dockerfile:305:TASK="$NEXT" /usr/local/bin/run-agent || true"#
        ) && !sets(r#"containers/x/Dockerfile:9:EVAL_TASK_FILE="$next" /usr/local/bin/run-agent"#),
        "the check must catch aider-polyglot's old retry, and only a TASK="
    );
    let sets_task: Vec<&str> = calls.lines().filter(|l| sets(l)).collect();
    assert!(
        sets_task.is_empty(),
        "nothing may hand run-agent a TASK of its own:\n{}",
        sets_task.join("\n")
    );
}

/// Offline, run-agent starts the agent in a network of its own through agentns
/// in a Kubernetes pod, unless the chart turns it off (EVAL_AGENT_NETNS=false), and
/// when the benchmark has not kept it on the runner's (benchmarks/RULES.md 9, 24d):
/// every base URL's port and each of EVAL_AGENT_PORTS is bridged, and what a KILL left
/// of the agent is reaped. Online, with EVAL_AGENT_NETWORK=runner, outside a pod,
/// turned off, with a base URL off the runner's loopback, or where the platform
/// refuses the namespace, gosu launches it as before. Only the jailed launch leaves the mark write-result records.
#[test]
fn run_agent_gives_an_offline_agent_a_network_of_its_own() {
    let sb = std::env::temp_dir().join(format!("ec-run-agent-netns-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    fs::create_dir_all(sb.join("output/agent")).unwrap();
    fs::create_dir_all(sb.join("bin")).unwrap();
    let root = sb.to_str().unwrap();
    let script = fs::read_to_string(repo_root().join("containers/core/runner/run-agent"))
        .unwrap()
        .replace("/output/", &format!("{root}/output/"))
        .replace("/opt/agent/native", &format!("{root}/native"))
        .replace("/run/runner", &format!("{root}/runner"))
        .replace("/usr/local/sbin/agentns", &format!("{root}/bin/agentns"))
        .replace("/run.sh", &format!("{root}/run.sh"));
    fs::write(sb.join("run-agent"), script).unwrap();
    // Each launcher logs how it was called, then runs what it is given.
    let agentns = format!(
        r#"echo "agentns $*" >> {root}/calls
[ "$1" = reap ] && exit 0
[ -f {root}/probe ] && {{ echo "agentns: cannot create the agent's network namespace: operation not permitted" >&2; exit $(cat {root}/probe); }}
while [ "$1" != -- ]; do shift; done; shift; exec "$@""#
    );
    let gosu = format!(r#"echo gosu >> {root}/calls; shift; exec "$@""#);
    for (file, body) in [
        ("bin/timeout", "shift 3; exec \"$@\""),
        ("bin/gosu", gosu.as_str()),
        ("bin/agentns", agentns.as_str()),
        ("bin/id", "echo 1002"),
        ("run.sh", "exit 0"),
    ] {
        fs::write(sb.join(file), format!("#!/bin/bash\n{body}\n")).unwrap();
        std::process::Command::new("chmod")
            .arg("+x")
            .arg(sb.join(file))
            .status()
            .unwrap();
    }
    let offline = [
        ("EVAL_INTERNET", "false"),
        ("KUBERNETES_SERVICE_HOST", "172.21.0.1"),
        ("EVAL_AGENT_PORTS", "8000"),
        ("ANTHROPIC_BASE_URL", "http://localhost:4100/anthropic"),
        ("OPENAI_BASE_URL", "http://127.0.0.1:4101/openai/v1"),
        ("GOOGLE_GEMINI_BASE_URL", "http://localhost:4100/genai"),
    ];
    // The launchers' calls, run-agent's stderr, and whether it left the mark;
    // `probe` is the exit status the probe fails with.
    let run_as = |change: &[(&str, &str)], probe: Option<u8>| {
        let _ = fs::remove_file(sb.join("calls"));
        let _ = fs::remove_file(sb.join("probe"));
        let _ = fs::remove_file(sb.join("output/agent/.exit-code"));
        if let Some(code) = probe {
            fs::write(sb.join("probe"), code.to_string()).unwrap();
        }
        let mut env: BTreeMap<&str, &str> = offline.into_iter().collect();
        for &(k, v) in change {
            env.insert(k, v);
        }
        let out = std::process::Command::new("bash")
            .arg(sb.join("run-agent"))
            .env_clear()
            .env("PATH", format!("{root}/bin:/usr/bin:/bin"))
            .env("IDLE_TIMEOUT", "0")
            .envs(env.into_iter().filter(|(_, v)| !v.is_empty()))
            .output()
            .expect("run run-agent");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let calls = fs::read_to_string(sb.join("calls")).unwrap_or_default();
        (
            out.status.code(),
            calls,
            stderr,
            sb.join("runner/netns").exists(),
        )
    };
    let run = |change: &[(&str, &str)], probe: Option<u8>| {
        let (code, calls, stderr, mark) = run_as(change, probe);
        assert_eq!(code, Some(0), "run-agent failed: {stderr}");
        (calls, stderr, mark)
    };

    let (calls, _, mark) = run(&[], None);
    let jail = "agentns -p 8000 -p 4101 -p 4100 -p 4100 -u agent --";
    assert!(
        calls.starts_with(&format!("{jail} true\n{jail} env -i "))
            && calls.ends_with("\nagentns reap -u 1002\n")
            && !calls.contains("gosu")
            && mark,
        "offline, run-agent must probe agentns, launch the agent through it with the \
         edge's and EVAL_AGENT_PORTS' ports, reap by the uid it resolved before, and mark \
         it:\n{calls}"
    );
    for (change, why) in [
        (&[("EVAL_INTERNET", "true")][..], "online"),
        (&[("EVAL_INTERNET", "")][..], "without EVAL_INTERNET=false"),
        (
            &[("EVAL_AGENT_NETWORK", "runner")][..],
            "with EVAL_AGENT_NETWORK=runner",
        ),
        (&[("KUBERNETES_SERVICE_HOST", "")][..], "outside a pod"),
        (
            &[("EVAL_AGENT_NETNS", "false")][..],
            "when the chart turns it off",
        ),
    ] {
        let (calls, _, mark) = run(change, None);
        assert!(
            calls == "gosu\n" && !mark,
            "{why}, the agent keeps the runner's network (gosu, no mark):\n{calls}"
        );
    }
    let (calls, stderr, mark) = run(&[("OPENAI_BASE_URL", "http://gateway:4000/v1")], None);
    assert!(
        calls == "gosu\n" && !mark && stderr.contains("not a port on the runner's loopback"),
        "a base URL off the runner's loopback cannot be bridged: gosu, with a warning:\n{calls}{stderr}"
    );
    let (calls, stderr, mark) = run(&[], Some(77));
    assert!(
        calls.ends_with("-- true\ngosu\n")
            && !mark
            && stderr.contains("no network of its own for the agent (cannot create"),
        "where the platform refuses the namespace (77), the agent keeps the runner's network, \
         with a warning that says why:\n{calls}{stderr}"
    );
    let (code, calls, stderr, mark) = run_as(&[], Some(70));
    let recorded = fs::read_to_string(sb.join("output/agent/.exit-code")).unwrap_or_default();
    assert!(
        code == Some(70)
            && calls.ends_with("-- true\n")
            && !calls.contains("gosu")
            && !mark
            && recorded == "70"
            && stderr.contains("cannot start the agent in a network of its own"),
        "any other failure of the probe must error the attempt (70), not start an offline \
         agent on the runner's network:\n{calls}{stderr}"
    );
    let _ = fs::remove_dir_all(&sb);

    let read = |p: &str| fs::read_to_string(repo_root().join(p)).unwrap();
    let wr = read("containers/core/runner/write-result");
    assert!(
        wr.contains("[ -f /run/runner/netns ] && NETWORK=own")
            && wr.contains(r#","network":"%s"}"#),
        "write-result must record the agent's network in agent/result.json"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("\nagentNetns: true\n")
            && read("containers/benchmarks/_chart/templates/job.yaml")
                .contains("{{- if not $v.agentNetns }}\n            - { name: EVAL_AGENT_NETNS,            value: \"false\" }")
            && !read("containers/compose/runner.yaml").contains("EVAL_AGENT_NETNS:"),
        "the chart must add EVAL_AGENT_NETNS=false only to turn the agent's own network \
         off (agentNetns), and compose, whose agent network is internal already, must not \
         set it (rule 24b keeps both envs in step)"
    );
    assert!(
        read("containers/core/combination.Dockerfile")
            .contains("COPY --link --from=gosu /bundle/bin/agentns /usr/local/sbin/agentns"),
        "the lean base must ship agentns where run-agent calls it"
    );
}

/// BrowseComp's judge shows the model the question: from the runner's task
/// file, or from `$TASK` when the benchmark image grades on its own (its
/// default command), with no runner to write the file.
#[test]
fn browsecomp_judge_reads_the_question_with_or_without_the_runner() {
    let sb = std::env::temp_dir().join(format!("ec-browsecomp-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    fs::create_dir_all(sb.join("output/agent")).unwrap();
    fs::write(sb.join("output/agent/stdout.log"), "an answer").unwrap();
    fs::write(sb.join("task"), "the question\n").unwrap();
    let root = sb.to_str().unwrap();
    // The judge, its paths in the sandbox and its model call printing the question.
    let judge = fs::read_to_string(repo_root().join("containers/benchmarks/browsecomp/judge.py"))
        .unwrap()
        .replace("\"/output/", &format!("\"{root}/output/"))
        .replace("\"/logs/", &format!("\"{root}/logs/"))
        .replace(
            "judge_output = call_judge(",
            "judge_output = print(repr(question)) or (",
        );
    fs::write(sb.join("judge.py"), judge).unwrap();
    let question = |env: (&str, &str)| {
        let out = std::process::Command::new("python3")
            .arg(sb.join("judge.py"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("EXPECTED_ANSWER", "an answer")
            .env(env.0, env.1)
            .output()
            .expect("python3");
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let with_runner = question(("EVAL_TASK_FILE", sb.join("task").to_str().unwrap()));
    let alone = question(("TASK", "the question\n"));
    let _ = fs::remove_dir_all(&sb);
    for (how, printed) in [("from the task file", with_runner), ("from $TASK", alone)] {
        assert!(
            printed.contains("'the question'"),
            "the judge must read the question {how}:\n{printed}"
        );
    }
}

/// aider-polyglot's second attempt hands run-agent the retry prompt as a file.
/// When the file cannot be written, the grader skips the second attempt, as
/// when there is no retry prompt, rather than start the agent without it.
#[test]
fn aider_polyglot_retries_only_with_its_prompt() {
    let df =
        fs::read_to_string(repo_root().join("containers/benchmarks/aider-polyglot/Dockerfile"))
            .unwrap();
    let start = df
        .find("cat > /grade.sh <<'GRADE'\n")
        .expect("aider-polyglot's grader")
        + 26;
    let grade = &df[start..start + df[start..].find("\nGRADE\n").unwrap()];
    let sb = std::env::temp_dir().join(format!("ec-aider-retry-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    let root = sb.to_str().unwrap();
    let grade = grade
        .replace("/logs/", &format!("{root}/logs/"))
        .replace("/output/", &format!("{root}/output/"))
        .replace("/tests/run.sh", &format!("{root}/tests-run.sh"))
        .replace("/retry-prompt", &format!("{root}/retry-prompt"))
        .replace("/usr/local/bin/run-agent", &format!("{root}/run-agent"));
    fs::create_dir_all(sb.join("output/agent")).unwrap();
    fs::write(sb.join("grade.sh"), grade).unwrap();
    // The tests fail, so there is a retry; the agent keeps the prompt it got.
    for (file, body) in [
        ("tests-run.sh", "exit 1".to_string()),
        ("retry-prompt", "printf 'the tests failed'".to_string()),
        (
            "run-agent",
            format!("cat \"$EVAL_TASK_FILE\" > {root}/prompt"),
        ),
        ("failing/mktemp", "exit 1".to_string()),
    ] {
        let file = sb.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, format!("#!/bin/bash\n{body}\n")).unwrap();
        std::process::Command::new("chmod")
            .arg("+x")
            .arg(&file)
            .status()
            .unwrap();
    }
    let retry = |path: &str| {
        let _ = fs::remove_file(sb.join("prompt"));
        std::process::Command::new("bash")
            .arg(sb.join("grade.sh"))
            .env_clear()
            .env("PATH", path)
            .env("TMPDIR", &sb)
            .output()
            .expect("run the grader");
        fs::read_to_string(sb.join("prompt")).ok()
    };
    let written = retry("/usr/bin:/bin");
    let unwritten = retry(&format!("{root}/failing:/usr/bin:/bin"));
    let _ = fs::remove_dir_all(&sb);
    assert_eq!(
        written.as_deref(),
        Some("the tests failed"),
        "the second attempt must get the retry prompt"
    );
    assert_eq!(
        unwritten, None,
        "no second attempt may start without its prompt"
    );
}

/// SWE-bench Multimodal hands its task over as a file. prism-2680's issue is
/// 135,339 bytes, one line an 82,353-character URL; as `$TASK`, the entrypoint's
/// `exec` into the runner failed (126) on every run, for every agent.
#[test]
fn swe_bench_multimodal_hands_over_an_issue_too_long_for_the_environment() {
    let sb = std::env::temp_dir().join(format!("ec-swe-mm-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    fs::create_dir_all(sb.join("tasks/0")).unwrap();
    // chown stubbed, since the entrypoint hands /testbed to the agent; and a
    // mktemp that fails, for a task that cannot be written.
    for (stub, body) in [
        ("bin/chown", ""),
        ("failing/chown", ""),
        ("failing/mktemp", "exit 1"),
    ] {
        let stub = sb.join(stub);
        fs::create_dir_all(stub.parent().unwrap()).unwrap();
        fs::write(&stub, format!("#!/bin/bash\n{body}\n")).unwrap();
        std::process::Command::new("chmod")
            .arg("+x")
            .arg(&stub)
            .status()
            .unwrap();
    }
    let issue = long_task();
    fs::write(sb.join("tasks/0/problem.txt"), &issue).unwrap();
    let script = fs::read_to_string(
        repo_root().join("containers/benchmarks/swe-bench-multimodal/entrypoint.sh"),
    )
    .unwrap()
    .replace("/tasks/", &format!("{}/tasks/", sb.display()));
    fs::write(sb.join("entrypoint.sh"), script).unwrap();
    // What the entrypoint execs prints its longest environment string, then the
    // task file.
    let next = r#"LC_ALL=C; m=0
for v in $(compgen -e); do l=${!v}; n=$(( ${#v} + 1 + ${#l} )); [ "$n" -le "$m" ] || m=$n; done
printf '%s\0' "$m"; cat "$EVAL_TASK_FILE""#;
    let entrypoint = |bin: &str| {
        std::process::Command::new("bash")
            .arg(sb.join("entrypoint.sh"))
            .args(["bash", "-c", next])
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", sb.join(bin).display()))
            .env("EVAL_TASK_ID", "prismjs__prism-2680")
            .env("TMPDIR", &sb)
            .output()
            .expect("run the entrypoint")
    };
    let out = entrypoint("bin");
    let unwritable = entrypoint("failing");
    let _ = fs::remove_dir_all(&sb);
    assert!(
        !unwritable.status.success() && unwritable.stdout.is_empty(),
        "an entrypoint that cannot write the task must stop, not start the agent without it"
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let (longest, task) = stdout.split_once('\0').unwrap_or(("0", ""));
    assert!(
        longest.parse::<usize>().unwrap() <= LONGEST_ARG,
        "an environment string of {longest} bytes fails exec on Linux"
    );
    assert!(
        out.status.success(),
        "the entrypoint must reach the runner (exit {:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        task.starts_with("Fix this GitHub issue in the repository at /testbed.")
            && task.ends_with(&format!("\n\n{}", issue.trim_end_matches('\n'))),
        "the task must be the prompt, then the whole issue"
    );
}

/// pi fits the window it is told (agents/RULES.md 25–26), set where a pi user
/// sets it: the model's contextWindow and maxTokens in models.json. The reply cap
/// is min(PI_MAX_OUTPUT_TOKENS or 128000, window/4), and pi compacts past
/// window − 16384 (its default reserveTokens, which /run.sh leaves alone) keeping
/// the last 20000 tokens, so a window of 36384 or less is refused. pi itself
/// lowers each request's max_tokens to what the window has left
/// (tests/run/context runs that at 100000). Untold, pi assumes its own window and
/// only the cap is set.
#[test]
fn pi_fits_the_window_it_is_told() {
    let stub = r#"cat "$PI_CODING_AGENT_DIR/models.json"
cat "$PI_CODING_AGENT_DIR/settings.json" 2>/dev/null || echo '{}'"#;
    let parse = |out: &std::process::Output| {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let lines: Vec<&str> = text.lines().collect();
        let models: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        let settings: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(
            settings,
            serde_json::json!({}),
            "pi's compaction settings stay as shipped"
        );
        let provider = &models["providers"]["eval-containers"];
        assert_eq!(provider["api"], "openai-completions");
        assert!(provider["baseUrl"].is_string() && provider["apiKey"].is_string());
        let model = provider["models"][0].clone();
        assert!(
            model["id"].is_string() && model["id"] == model["name"],
            "{model}"
        );
        // Untold, pi takes a custom model as text-only and replaces every image
        // its read tool returns with "tool image omitted": blind on OSWorld.
        assert_eq!(model["input"], serde_json::json!(["text", "image"]));
        model
    };
    // Unset, or set empty as run-agent passes it when the launch has none.
    for model in [
        parse(&run_with_stub("pi", "pi", stub, None)),
        parse(&run_with_stub_env(
            "pi",
            "pi",
            stub,
            None,
            Some(("EVAL_MODEL_CONTEXT_WINDOW", "")),
        )),
    ] {
        assert!(
            model.get("contextWindow").is_none(),
            "unset must leave pi's window as shipped"
        );
        assert_eq!(model["maxTokens"], 128_000);
    }
    for window in [999_999_999u64, 1_048_576, 131_072, 64_000, 36_385] {
        let model = parse(&run_with_stub("pi", "pi", stub, Some(window)));
        assert_eq!(model["contextWindow"], window);
        let cap = model["maxTokens"].as_u64().unwrap();
        assert_eq!(cap, (window / 4).min(128_000), "window {window}: reply cap");
    }
    // A launch's own cap is kept when it fits, told or not, and lowered to
    // window/4 when it does not; one that is not 1-9 digits means 128000.
    for (window, set, cap) in [
        (Some(1_048_576), "32000", 32_000),
        (None, "32000", 32_000),
        (Some(131_072), "64000", 32_768),
        (Some(1_048_576), "lots", 128_000),
        (Some(1_048_576), "9223372036854775808", 128_000),
    ] {
        let out = run_with_stub_env(
            "pi",
            "pi",
            stub,
            window,
            Some(("PI_MAX_OUTPUT_TOKENS", set)),
        );
        assert_eq!(
            parse(&out)["maxTokens"],
            cap,
            "PI_MAX_OUTPUT_TOKENS={set}, window {window:?}"
        );
    }
    for window in [36_384, 16_384, 1_000_000_000] {
        assert_eq!(
            run_with_stub("pi", "pi", stub, Some(window)).status.code(),
            Some(2),
            "window {window} must be refused"
        );
    }
    for window in ["0", "lots", "-5"] {
        let out = run_with_stub_env(
            "pi",
            "pi",
            stub,
            None,
            Some(("EVAL_MODEL_CONTEXT_WINDOW", window)),
        );
        assert_eq!(
            out.status.code(),
            Some(2),
            "window {window:?} must be refused"
        );
    }
}

/// opencode fits the window it is told (agents/RULES.md 25–26): the model's
/// `limit.output` is min(OPENCODE_MAX_OUTPUT_TOKENS or 128000, window/4), a
/// non-numeric cap means 128000, and `limit.context` is the window, which opencode
/// compacts by. Untold, the cap is 128000 and the window 0, one opencode does not
/// know, so it never compacts ahead.
#[test]
fn opencode_fits_the_window_it_is_told() {
    let stub = r#"cat "$HOME/.config/opencode/opencode.json""#;
    let limit = |window: Option<u64>, set: Option<&str>| {
        let extra = set.map(|v| ("OPENCODE_MAX_OUTPUT_TOKENS", v));
        let out = run_with_stub_env("opencode", "opencode", stub, window, extra);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let config: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("opencode.json is JSON");
        let limit = &config["provider"]["eval-containers"]["models"]["m"]["limit"];
        (
            limit["context"].as_u64().expect("limit.context"),
            limit["output"].as_u64().expect("limit.output"),
        )
    };
    assert_eq!(
        limit(None, None),
        (0, 128_000),
        "untold: no window, cap 128000"
    );
    assert_eq!(limit(None, Some("32000")), (0, 32_000));
    assert_eq!(
        limit(None, Some("x")),
        (0, 128_000),
        "non-numeric cap, untold"
    );
    for window in [1_048_576u64, 262_144, 131_072, 32_000] {
        let want = (window, (window / 4).min(128_000));
        assert_eq!(limit(Some(window), None), want, "window {window}");
        assert_eq!(
            limit(Some(window), Some("x")),
            want,
            "window {window}, non-numeric cap"
        );
    }
    assert_eq!(
        limit(Some(131_072), Some("16000")),
        (131_072, 16_000),
        "a lower cap is kept"
    );
}

/// crush fits the window it is told with its own summarizing (agents/RULES.md
/// 26): it summarizes when 20% of the window is left (20k above 200k), so its
/// summarize point plus its 8192-token reply cap must fit. Unset, 128000.
#[test]
fn crush_fits_the_window_it_is_told() {
    let stub = r#"cat "$XDG_CONFIG_HOME/crush/crush.json""#;
    let model = |window: Option<u64>| {
        let out = run_with_stub("crush", "crush", stub, window);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let cfg: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        cfg["providers"]["eval-containers"]["models"][0].clone()
    };
    assert_eq!(
        model(None)["context_window"],
        128_000,
        "unset must leave crush's window as shipped"
    );
    for window in [1_048_576u64, 200_000, 131_072, 40_960] {
        let m = model(Some(window));
        assert_eq!(m["context_window"], window);
        let cap = m["default_max_tokens"].as_u64().unwrap();
        assert!(
            cap <= window / 4,
            "window {window}: reply cap above window/4"
        );
        let point = if window > 200_000 {
            window - 20_000
        } else {
            window * 8 / 10
        };
        assert!(
            point + cap <= window,
            "window {window}: summarize point + reply cap overflows"
        );
    }
    assert_eq!(
        run_with_stub("crush", "crush", stub, Some(40_959))
            .status
            .code(),
        Some(2)
    );
}

/// A codex stub: `codex debug models --bundled` lists two models with codex's own
/// windows for them, the largest 500000; any other call prints its arguments.
const CODEX_STUB: &str = r#"if [ "$1" = debug ]; then echo '{"models":[{"slug":"gpt-5.5","context_window":272000},{"slug":"gpt-6.2-sol","context_window":500000}]}'; else printf '%s\n' "$@"; fi"#;

/// The arguments codex's /run.sh passes codex, for a stub and a window. Runs the
/// script's node check, so node must be on PATH.
fn codex_args(stub: &str, window: Option<u64>) -> String {
    let out = run_with_stub("codex", "codex", stub, window);
    assert!(
        out.status.success(),
        "{window:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// codex is told the window as model_context_window and keeps its own compaction
/// (90% of it); it sends no reply cap, so nothing else is needed (agents/RULES.md
/// 25-26). It is told any window a model in its catalog doesn't fit, the largest
/// of their own windows included, and always 90% of it as its compaction point.
/// Unset, neither flag is passed; a window over 999999999 is refused.
#[test]
fn codex_is_told_the_window() {
    let untold = codex_args(CODEX_STUB, None);
    assert!(!untold.contains("model_context_window") && !untold.contains("auto_compact"));
    for (window, point) in [(131_072, 117_963), (499_999, 449_991)] {
        let args = codex_args(CODEX_STUB, Some(window));
        assert!(
            args.lines()
                .any(|l| l == format!("model_context_window={window}")),
            "told {window}"
        );
        assert!(
            args.lines()
                .any(|l| l == format!("model_auto_compact_token_limit={point}")),
            "told {window}: compaction point"
        );
    }
    let out = run_with_stub("codex", "codex", CODEX_STUB, Some(1_000_000_000));
    assert_eq!(
        out.status.code(),
        Some(2),
        "a window over 999999999 must be refused"
    );
}

/// Told a window every model in codex's catalog fits, codex runs as it ships: the
/// told window could only raise codex's toward a model's maximum, so none is
/// passed, only the compaction point, which a model's own window keeps lower. If
/// the catalog can't be read, the window is passed (#877).
#[test]
fn codex_runs_as_shipped_when_every_catalog_model_fits() {
    for (window, point) in [(500_000, 450_000), (1_000_000, 900_000)] {
        let args = codex_args(CODEX_STUB, Some(window));
        assert!(!args.contains("model_context_window"), "told {window}");
        assert!(
            args.lines()
                .any(|l| l == format!("model_auto_compact_token_limit={point}")),
            "told {window}: compaction point"
        );
    }
    let unreadable =
        r#"if [ "$1" = debug ]; then echo 'not json'; exit 1; else printf '%s\n' "$@"; fi"#;
    assert!(
        codex_args(unreadable, Some(600_000))
            .lines()
            .any(|l| l == "model_context_window=600000"),
        "an unreadable catalog must leave the window told"
    );
}

/// Told the model takes no images (`EVAL_MODEL_IMAGE_INPUT=false`), an agent with a
/// per-model setting for it declares the model text-only there: pi's `input` is
/// ["text"], opencode's `modalities.input` is ["text"] (its auto-mode monitor's
/// too), codex (whose one such setting would replace its whole model catalog)
/// turns its view_image tool off, and mini-swe-agent inlines no image.
/// Told true, or not told, each writes exactly what it ships with.
#[test]
fn agents_told_a_text_only_model_declare_it() {
    let told = |v: Option<&'static str>| v.map(|v| ("EVAL_MODEL_IMAGE_INPUT", v));
    let output = |agent: &str, binary: &str, stub: &str, v: Option<&'static str>| {
        let out = run_with_stub_env(agent, binary, stub, None, told(v));
        assert!(
            out.status.success(),
            "{agent}, EVAL_MODEL_IMAGE_INPUT={v:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let json = |s: &str| serde_json::from_str::<serde_json::Value>(s).expect("config is JSON");
    for (agent, binary, stub) in [
        ("pi", "pi", r#"cat "$PI_CODING_AGENT_DIR/models.json""#),
        (
            "opencode",
            "opencode",
            r#"cat "$HOME/.config/opencode/opencode.json""#,
        ),
        ("codex", "codex", CODEX_STUB),
    ] {
        let shipped = output(agent, binary, stub, None);
        for v in ["", "true"] {
            assert_eq!(
                output(agent, binary, stub, Some(v)),
                shipped,
                "{agent}: EVAL_MODEL_IMAGE_INPUT={v:?} must change nothing"
            );
        }
        let text_only = output(agent, binary, stub, Some("false"));
        match agent {
            "pi" => {
                let input =
                    |s: &str| json(s)["providers"]["eval-containers"]["models"][0]["input"].clone();
                assert_eq!(input(&shipped), serde_json::json!(["text", "image"]));
                assert_eq!(input(&text_only), serde_json::json!(["text"]));
            }
            "opencode" => {
                let model = |s: &str| json(s)["provider"]["eval-containers"]["models"]["m"].clone();
                assert!(model(&shipped).get("modalities").is_none(), "{shipped}");
                assert_eq!(
                    model(&text_only)["modalities"],
                    serde_json::json!({"input": ["text"]})
                );
            }
            _ => {
                assert!(!shipped.contains("view_image"), "{shipped}");
                assert!(
                    text_only.contains("\n-c\nfeatures.view_image=false\n"),
                    "{text_only}"
                );
            }
        }
    }

    // opencode's auto-mode monitor (EVAL_AGENT_PERMISSIONS=auto) runs on the same
    // model, so it is declared text-only beside it.
    let models = |v: &str| {
        let out = run_with_stub_env(
            "opencode",
            "opencode",
            r#"cat "$HOME/.config/opencode/opencode.json""#,
            None,
            [
                ("EVAL_AGENT_PERMISSIONS", "auto"),
                ("EVAL_MODEL_IMAGE_INPUT", v),
            ],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        json(&String::from_utf8(out.stdout).unwrap())["provider"]["eval-containers"]["models"]
            .clone()
    };
    let (shipped, text_only) = (models(""), models("false"));
    for id in ["m", "eval-monitor"] {
        assert!(shipped[id].get("modalities").is_none(), "{shipped}");
        assert_eq!(
            text_only[id]["modalities"],
            serde_json::json!({"input": ["text"]}),
            "{text_only}"
        );
    }

    // mini-swe-agent: attach-images.py, with a stand-in for PyYAML's safe_dump.
    let df = fs::read_to_string(repo_root().join("containers/agents/mini-swe-agent/Dockerfile"))
        .unwrap();
    let start = df
        .find("cat > /opt/agent/attach-images.py <<'P'\n")
        .unwrap();
    let script = &df[df[start..].find('\n').unwrap() + start + 1..];
    let script = &script[..script.find("\nP\n").unwrap()];
    let sb = std::env::temp_dir().join(format!("ec-mini-images-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    fs::create_dir_all(&sb).unwrap();
    fs::write(sb.join("attach.py"), script).unwrap();
    fs::write(sb.join("yaml.py"), "import json\nsafe_dump = json.dump\n").unwrap();
    fs::write(sb.join("shot.png"), b"\x89PNG").unwrap();
    let task = format!("Fix the layout in {}.", sb.join("shot.png").display());
    fs::write(sb.join("task"), &task).unwrap();
    let config = |v: Option<&str>| {
        let mut cmd = std::process::Command::new("python3");
        cmd.arg(sb.join("attach.py"))
            .arg(sb.join("task.yaml"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("PYTHONPATH", &sb)
            .env("EVAL_TASK_FILE", sb.join("task"));
        if let Some(v) = v {
            cmd.env("EVAL_MODEL_IMAGE_INPUT", v);
        }
        let out = cmd.output().expect("python3");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        json(&fs::read_to_string(sb.join("task.yaml")).unwrap())
    };
    let shipped = config(None);
    let text_only = config(Some("false"));
    let told_true = config(Some("true"));
    let _ = fs::remove_dir_all(&sb);
    assert!(
        shipped["run"]["task"].as_str().unwrap().contains(
            "<MSWEA_MULTIMODAL_CONTENT><CONTENT_TYPE>image_url</CONTENT_TYPE>data:image/png;base64,"
        ) && shipped["model"]["multimodal_regex"].is_string(),
        "{shipped}"
    );
    assert_eq!(told_true, shipped);
    assert_eq!(text_only, serde_json::json!({"run": {"task": task}}));
}

/// Told whether the model takes images (`EVAL_MODEL_IMAGE_INPUT`), an agent whose
/// own per-model setting has both answers declares the one it is told: cline's
/// `supportsImages` (in both modes' model info), crush's `supports_attachments`,
/// droid's `noImageSupport` (inverted), openclaw's `input` and qwen-code's
/// `modalities`, beside the window when it is told one too. Told nothing, or "",
/// each writes exactly what it ships with; told, nothing else changes.
#[test]
fn agents_told_whether_the_model_takes_images_declare_it() {
    use serde_json::json;
    // cline's `auth` writes its state, as `cline auth` does; any other call prints it.
    let cline = r#"if [ "$1" = auth ]; then
  mkdir -p "$HOME/.cline/data"
  echo '{"actModeApiProvider":"openai","actModeOpenAiModelId":"m"}' > "$HOME/.cline/data/globalState.json"
else cat "$HOME/.cline/data/globalState.json"; fi"#;
    let config = |agent: &str, binary: &str, stub: &str, window, told: Option<&'static str>| {
        let out = run_with_stub_env(
            agent,
            binary,
            stub,
            window,
            told.map(|v| ("EVAL_MODEL_IMAGE_INPUT", v)),
        );
        assert!(
            out.status.success(),
            "{agent}, EVAL_MODEL_IMAGE_INPUT={told:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("config is JSON")
    };
    let info = "/actModeOpenAiModelInfo/supportsImages";
    let plan = "/planModeOpenAiModelInfo/supportsImages";
    let qwen = "/modelProviders/openai/0/generationConfig/modalities";
    for (agent, binary, stub, settings, if_true, if_false) in [
        (
            "cline",
            "cline",
            cline,
            vec![info, plan],
            json!(true),
            json!(false),
        ),
        (
            "crush",
            "crush",
            r#"cat "$XDG_CONFIG_HOME/crush/crush.json""#,
            vec!["/providers/eval-containers/models/0/supports_attachments"],
            json!(true),
            json!(false),
        ),
        (
            "factory",
            "droid",
            r#"cat "$HOME/.factory/settings.json""#,
            vec!["/customModels/0/noImageSupport"],
            json!(false),
            json!(true),
        ),
        (
            "openclaw",
            "node openclaw",
            r#"cat "$HOME/.openclaw/openclaw.json""#,
            vec!["/models/providers/eval-containers/models/0/input"],
            json!(["text", "image"]),
            json!(["text"]),
        ),
        (
            "qwen-code",
            "qwen",
            r#"cat "$HOME/.qwen/settings.json""#,
            vec![qwen],
            json!({"image": true}),
            json!({"image": false}),
        ),
    ] {
        let shipped = config(agent, binary, stub, None, None);
        assert_eq!(
            config(agent, binary, stub, None, Some("")),
            shipped,
            "{agent}: EVAL_MODEL_IMAGE_INPUT=\"\" must change nothing"
        );
        for (told, want) in [("true", &if_true), ("false", &if_false)] {
            let mut declared = config(agent, binary, stub, None, Some(told));
            for setting in &settings {
                assert_eq!(
                    declared.pointer(setting),
                    Some(want),
                    "{agent}, told {told}: {declared}"
                );
                // Take out what the setting added (the setting, or the object
                // that holds it where the shipped config has none).
                let parts: Vec<&str> = setting.split('/').skip(1).collect();
                let added = (1..=parts.len())
                    .find(|&n| {
                        let at: String = parts[..n].iter().map(|p| format!("/{p}")).collect();
                        shipped.pointer(&at).is_none()
                    })
                    .unwrap_or_else(|| panic!("{agent} ships {setting} already: {shipped}"));
                let parent: String = parts[..added - 1].iter().map(|p| format!("/{p}")).collect();
                declared
                    .pointer_mut(&parent)
                    .and_then(|o| o.as_object_mut())
                    .and_then(|o| o.remove(parts[added - 1]));
            }
            assert_eq!(
                declared, shipped,
                "{agent}, told {told}: nothing else changes"
            );
        }
    }

    // cline, told only this, writes its own default info, with no window (which
    // it takes as 128000) and no temperature (an info's 0 would send none, where
    // shipped sends 0); told a window too, the info is the window's, temperature
    // 0 included, with the answer.
    let s = config("cline", "cline", cline, None, Some("false"));
    let default = |images: bool| {
        json!({"maxTokens": -1, "supportsImages": images, "supportsPromptCache": false,
            "isR1FormatRequired": false, "inputPrice": 0, "outputPrice": 0})
    };
    assert_eq!(s["actModeOpenAiModelInfo"], default(false), "{s}");
    assert_eq!(s["planModeOpenAiModelInfo"], default(false), "{s}");
    let s = config("cline", "cline", cline, Some(131_072), Some("false"));
    let mut both = default(false);
    both["contextWindow"] = json!(131_072);
    both["temperature"] = json!(0);
    assert_eq!(s["actModeOpenAiModelInfo"], both, "{s}");
    assert_eq!(s["planModeOpenAiModelInfo"], both, "{s}");
    // qwen keeps both in its one generationConfig.
    let s = config(
        "qwen-code",
        "qwen",
        r#"cat "$HOME/.qwen/settings.json""#,
        Some(131_072),
        Some("true"),
    );
    assert_eq!(
        s["modelProviders"]["openai"][0]["generationConfig"],
        json!({"contextWindowSize": 131_072, "modalities": {"image": true}}),
        "{s}"
    );
}

/// open-interpreter and openhands are told in Python, run here against stand-ins
/// for their packages. open-interpreter's `llm.supports_vision` is the answer told,
/// and stays None, litellm's guess, when not told. openhands' LLM gets
/// `disable_vision` told false, and its arguments are as shipped told true or
/// nothing: the SDK's one setting that turns images on, `model_canonical_name`,
/// would take the model for another one throughout.
#[test]
fn python_agents_told_whether_the_model_takes_images_declare_it() {
    let sb = std::env::temp_dir().join(format!("ec-python-images-{}", std::process::id()));
    let _ = fs::remove_dir_all(&sb);
    for (file, body) in [
        (
            "interpreter/__init__.py",
            "class _Llm:\n    completions = None\n    supports_vision = None\n\n\
             class _Interpreter:\n    llm = _Llm()\n\n    def chat(self, task, display, stream):\n        \
             return [{\"role\": \"assistant\", \"type\": \"message\", \"content\": repr(self.llm.supports_vision)}]\n\n\
             interpreter = _Interpreter()\n",
        ),
        ("openhands/__init__.py", ""),
        (
            "openhands/sdk/__init__.py",
            "import json, sys\n\nclass LLM:\n    def __init__(self, **kwargs):\n        \
             print(json.dumps(kwargs))\n        sys.exit(0)\n\n\
             Agent = Conversation = LLMSummarizingCondenser = Message = TextContent = None\n",
        ),
        ("openhands/sdk/llm/__init__.py", ""),
        ("openhands/sdk/llm/message.py", ""),
        ("openhands/sdk/utils/__init__.py", ""),
        ("openhands/sdk/utils/truncate.py", ""),
        ("openhands/tools/__init__.py", "get_default_agent = None\n"),
        ("task", "t"),
    ] {
        let path = sb.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    let run = |script: &str, told: Option<&str>| {
        let mut cmd = std::process::Command::new("python3");
        cmd.arg(repo_root().join("containers/agents").join(script))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("PYTHONPATH", &sb)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("EVAL_TASK_FILE", sb.join("task"));
        if let Some(v) = told {
            cmd.env("EVAL_MODEL_IMAGE_INPUT", v);
        }
        let out = cmd.output().expect("python3");
        assert!(
            out.status.success(),
            "{script}, EVAL_MODEL_IMAGE_INPUT={told:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let oi = "open-interpreter/run_oi.py";
    let oh = "openhands/run_openhands.py";
    let results = (
        [None, Some(""), Some("true"), Some("false")].map(|v| run(oi, v)),
        [None, Some(""), Some("true"), Some("false")].map(|v| {
            serde_json::from_str::<serde_json::Value>(&run(oh, v)).expect("LLM arguments")
        }),
    );
    let _ = fs::remove_dir_all(&sb);
    assert_eq!(results.0, ["None\n", "None\n", "True\n", "False\n"]);
    let [shipped, empty, told_true, told_false] = results.1;
    assert!(shipped.get("disable_vision").is_none(), "{shipped}");
    assert_eq!(empty, shipped);
    assert_eq!(told_true, shipped);
    let mut text_only = shipped.clone();
    text_only["disable_vision"] = serde_json::json!(true);
    assert_eq!(told_false, text_only);
}

/// gemini-cli fits the window it is told with its own compression (agents/RULES.md
/// 26): it takes every window as 1048576 and compresses past
/// `model.compressionThreshold` of it (0.5), so the threshold is scaled to put
/// that point at half the real window. It sends no reply cap. Unset, no
/// settings file is written; an existing one keeps its other keys and any
/// threshold already set. Runs the script's node patch, so node must be on PATH.
#[test]
fn gemini_cli_fits_the_window_it_is_told() {
    let stub = r#"cat "$HOME/.gemini/settings.json" 2>/dev/null || echo '{}'"#;
    let settings = |window: Option<u64>| {
        let out = run_with_stub("gemini-cli", "gemini", stub, window);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    assert_eq!(
        settings(None),
        serde_json::json!({}),
        "unset must leave gemini as shipped"
    );
    for window in [2_097_152u64, 1_048_576, 262_144, 131_072, 64_000, 32_000] {
        let t = settings(Some(window))["model"]["compressionThreshold"]
            .as_f64()
            .unwrap();
        let point = t * 1_048_576.0;
        assert!(
            point <= window as f64 / 2.0 && point > window as f64 / 2.0 - 2.0,
            "window {window}: compression point {point}, want half the window"
        );
    }
    let home = std::env::temp_dir().join(format!("ec-gemini-home-{}", std::process::id()));
    let seeded = |existing: &str| {
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join(".gemini")).unwrap();
        fs::write(home.join(".gemini/settings.json"), existing).unwrap();
        let home = home.to_str().unwrap();
        let out = run_with_stub_env(
            "gemini-cli",
            "gemini",
            stub,
            Some(131_072),
            Some(("HOME", home)),
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let s: serde_json::Value =
        serde_json::from_str(&seeded(r#"{"ui":{"theme":"x"},"model":{"name":"m"}}"#)).unwrap();
    assert_eq!(s["ui"]["theme"], "x", "other settings are kept");
    assert_eq!(s["model"]["name"], "m", "other model settings are kept");
    assert!(s["model"]["compressionThreshold"].is_f64());
    let s: serde_json::Value =
        serde_json::from_str(&seeded(r#"{"model":{"compressionThreshold":0.3}}"#)).unwrap();
    assert_eq!(
        s["model"]["compressionThreshold"], 0.3,
        "a set threshold is kept"
    );
    let jsonc = "// mine\n{\"model\":{}}\n";
    assert_eq!(
        seeded(jsonc),
        jsonc,
        "a file that isn't plain JSON is left alone"
    );
    let _ = fs::remove_dir_all(&home);
}

/// qwen-code fits the window it is told with its own compression (agents/RULES.md
/// 26): `contextWindowSize` is the window and qwen compresses past 70% of it, so
/// a reply must fit in 30%. Its reply starts at 8000 and is retried once at
/// 64000 unless QWEN_CODE_MAX_OUTPUT_TOKENS is set, so that is set (to 30%) only
/// when 64000 doesn't fit; a lower launch cap is kept. Unset, as shipped.
#[test]
fn qwen_code_fits_the_window_it_is_told() {
    let stub = r#"cat "$HOME/.qwen/settings.json"
echo "${QWEN_CODE_MAX_OUTPUT_TOKENS:-unset}""#;
    let run = |window: Option<u64>, set: Option<&str>| {
        let extra = set.map(|v| ("QWEN_CODE_MAX_OUTPUT_TOKENS", v));
        let out = run_with_stub_env("qwen-code", "qwen", stub, window, extra);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let lines: Vec<&str> = text.lines().collect();
        let cfg: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        (
            cfg["modelProviders"]["openai"][0]["generationConfig"].clone(),
            lines[1].to_string(),
        )
    };
    let (gc, cap) = run(None, None);
    assert!(gc.is_null(), "unset must leave qwen's window as shipped");
    assert_eq!(cap, "unset");
    for window in [1_048_576u64, 262_144, 213_334, 131_072, 64_000, 32_000] {
        let (gc, cap) = run(Some(window), None);
        assert_eq!(gc["contextWindowSize"], window);
        // Unset, qwen's largest reply is its 64000 retry.
        let cap: u64 = if cap == "unset" {
            64_000
        } else {
            cap.parse().unwrap()
        };
        assert!(
            window * 7 / 10 + cap <= window,
            "window {window}: compression point + reply cap overflows"
        );
    }
    assert_eq!(
        run(Some(131_072), Some("16000")).1,
        "16000",
        "a lower cap is kept"
    );
    assert_eq!(
        run(Some(131_072), Some("64000")).1,
        "39321",
        "a higher cap is lowered"
    );
    assert_eq!(
        run(Some(131_072), Some("x")).1,
        "39321",
        "a non-numeric cap is replaced"
    );
}

/// cline is told the window as its OpenAI model info's `contextWindow`, in both
/// modes (agents/RULES.md 25): an existing info is kept and only given a missing
/// `contextWindow`; with none, cline's own default info is written. No reply
/// cap, so its truncation point, below the window by its own rule, is all that
/// must fit. Unset, `cline auth`'s state is left alone. Runs the script's node
/// patch, so node must be on PATH.
#[test]
fn cline_is_told_the_window() {
    let stub = r#"if [ "$1" = auth ]; then
  mkdir -p "$HOME/.cline/data"
  echo '{"actModeApiProvider":"openai","actModeOpenAiModelId":"m"}' > "$HOME/.cline/data/globalState.json"
else cat "$HOME/.cline/data/globalState.json"; fi"#;
    let state = |window: Option<u64>| {
        let out = run_with_stub("cline", "cline", stub, window);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    assert_eq!(
        state(None),
        serde_json::json!({"actModeApiProvider": "openai", "actModeOpenAiModelId": "m"})
    );
    let s = state(Some(131_072));
    assert_eq!(s["actModeOpenAiModelId"], "m", "auth's state is kept");
    for mode in ["actModeOpenAiModelInfo", "planModeOpenAiModelInfo"] {
        assert_eq!(
            s[mode],
            serde_json::json!({"maxTokens": -1, "contextWindow": 131_072, "supportsImages": true,
                "supportsPromptCache": false, "isR1FormatRequired": false,
                "inputPrice": 0, "outputPrice": 0, "temperature": 0}),
            "{mode}: cline's default info with the real window"
        );
    }
    let stub = r#"if [ "$1" = auth ]; then
  mkdir -p "$HOME/.cline/data"
  echo '{"actModeOpenAiModelInfo":{"maxTokens":4096},"planModeOpenAiModelInfo":{"contextWindow":32000}}' > "$HOME/.cline/data/globalState.json"
else cat "$HOME/.cline/data/globalState.json"; fi"#;
    let out = run_with_stub("cline", "cline", stub, Some(131_072));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        s["actModeOpenAiModelInfo"],
        serde_json::json!({"maxTokens": 4096, "contextWindow": 131_072}),
        "an existing info is kept and given the window"
    );
    assert_eq!(
        s["planModeOpenAiModelInfo"],
        serde_json::json!({"contextWindow": 32000}),
        "a window already set is kept"
    );
}

/// aider is told the window as `max_input_tokens` in a model metadata file
/// (agents/RULES.md 25); it sends no reply cap and summarizes history past
/// window/16, capped at 8192, so nothing else is needed. Unset, no file.
#[test]
fn aider_is_told_the_window() {
    let stub =
        r#"while [ $# -gt 0 ]; do [ "$1" = --model-metadata-file ] && cat "$2"; shift; done"#;
    let out = |window: Option<u64>| {
        let out = run_with_stub("aider", "aider", stub, window);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    assert_eq!(out(None), "", "unset must pass no metadata file");
    let meta: serde_json::Value = serde_json::from_str(&out(Some(131_072))).unwrap();
    assert_eq!(
        meta,
        serde_json::json!({"openai/m": {"max_input_tokens": 131_072}})
    );
}

/// terminus-2 and openhands read `EVAL_MODEL_CONTEXT_WINDOW` in Python, which this
/// stage can't run without their SDKs (agents/RULES.md 25): terminus-2 passes it
/// as `model_info.max_input_tokens` and keeps its own summarizing (8000 free
/// tokens); openhands gives it to the LLM and as the condenser's token budget,
/// on both of its paths. Neither sends a reply cap. Their `/run.sh` names the
/// variable, so run-agent does not warn (rule 28).
#[test]
fn python_agents_read_the_window() {
    let read = |p: &str| fs::read_to_string(repo_root().join(p)).unwrap();
    let t2 = read("containers/agents/terminus-2/run.py");
    assert!(
        t2.contains(r#"{"max_input_tokens": int(window)} if window else None"#)
            && t2.contains("model_info=model_info,"),
        "terminus-2 must pass the window as model_info"
    );
    let oh = read("containers/agents/openhands/run_openhands.py");
    assert!(
        oh.contains(r#"llm_kwargs["max_input_tokens"] = window"#)
            && oh.contains("LLMSummarizingCondenser(llm=llm, max_tokens=window)")
            && oh.contains(r#"update={"max_tokens": window}"#),
        "openhands must give the window to the LLM and to both condensers"
    );
    for a in ["terminus-2", "openhands"] {
        assert!(
            read(&format!("containers/agents/{a}/Dockerfile"))
                .contains("EVAL_MODEL_CONTEXT_WINDOW"),
            "{a}'s /run.sh must name EVAL_MODEL_CONTEXT_WINDOW, or run-agent warns it is unread"
        );
    }
}

/// `EVAL_INTERNET` (agents/RULES.md 19-20): image-baked, not operator-settable —
/// unlike EVAL_AGENT_REASONING_EFFORT it has no compose/chart runtime plumbing.
/// run-agent forwards it and WARNS (does not fail) for an agent whose /run.sh
/// doesn't use it — network isolation (rule 21) holds regardless of agent
/// support, so an unsupported agent is still a valid, correctly-isolated
/// pairing; failing the run would break every existing fixture pairing an
/// internet=false benchmark with one of the many agents that don't support it.
#[test]
fn internet_policy_wired_through_to_agents() {
    let root = repo_root();
    let read =
        |p: &str| fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("read {p}: {e}"));
    let run_agent = read("containers/core/runner/run-agent");

    assert!(
        run_agent.contains("EVAL_INTERNET="),
        "run-agent's `env -i` allow-list must pass EVAL_INTERNET or the agent can't read it"
    );
    assert!(
        run_agent.contains("grep -q EVAL_INTERNET /run.sh"),
        "run-agent must check whether the agent's /run.sh references EVAL_INTERNET"
    );
    // The check must warn, not fail: find its `if` block and confirm it echoes
    // to stderr but never exits. (EVAL_AGENT_REASONING_EFFORT's block, just
    // above, DOES exit 2 — scope the search to the EVAL_INTERNET block only.)
    let internet_block_start = run_agent
        .find("grep -q EVAL_INTERNET /run.sh")
        .expect("checked above");
    let internet_block_end = run_agent[internet_block_start..]
        .find("\nfi")
        .map(|i| internet_block_start + i)
        .expect("run-agent's EVAL_INTERNET guard must close with `fi`");
    let internet_block = &run_agent[internet_block_start..internet_block_end];
    assert!(
        !internet_block.contains("exit"),
        "run-agent's EVAL_INTERNET guard must WARN, not exit/fail the run — network isolation \
         (rule 21) holds regardless of agent support, so an unsupported agent is still a valid \
         pairing"
    );
    assert!(
        internet_block.contains(">&2"),
        "run-agent's EVAL_INTERNET guard must still print a warning to stderr"
    );
    for a in ["claude-code", "claude-code-rtk"] {
        assert!(
            read(&format!("containers/agents/{a}/Dockerfile")).contains("EVAL_INTERNET"),
            "{a} /run.sh must reference EVAL_INTERNET to deny its web tools when set to false"
        );
    }

    eprintln!("✓ EVAL_INTERNET: agent-side deny-on-false + run-agent grep-based warn-not-fail");
}

/// claude-code keeps Claude Code's own per-model max_tokens (#726): the image
/// forces no reply cap outside its window block. There, a window the launch states
/// (`EVAL_MODEL_CONTEXT_WINDOW`, agents/RULES.md 26) sets one to fit it, and with
/// none a model Claude Code can't size runs at 2.1.104's 32000.
#[test]
fn claude_code_keeps_its_own_reply_cap() {
    for a in ["claude-code", "claude-code-rtk"] {
        let df = fs::read_to_string(repo_root().join(format!("containers/agents/{a}/Dockerfile")))
            .unwrap();
        let start = df
            .find("if [ -n \"${EVAL_MODEL_CONTEXT_WINDOW:-}\" ]; then\n")
            .unwrap_or(df.len());
        let end = df[start..]
            .find("\nfi\n")
            .map_or(df.len(), |i| start + i + 4);
        let outside = format!("{}{}", &df[..start], &df[end..]);
        assert!(
            !outside.contains("export CLAUDE_CODE_MAX_OUTPUT_TOKENS="),
            "{a} must not set CLAUDE_CODE_MAX_OUTPUT_TOKENS outside its EVAL_MODEL_CONTEXT_WINDOW block — untold, Claude Code keeps its own"
        );
    }
}

/// claude-code runs as the run's model (#765): a Claude model (an alias, or an ID
/// holding a Claude family's name, as Claude Code recognises it) by its Anthropic
/// ID, so Claude Code applies that model's own window, cap and effort; any other
/// by its name, as a model Claude Code doesn't know. compose's neutral
/// `eval-model`, or no MODEL, keeps Claude Code's default, and a launch's
/// ANTHROPIC_MODEL wins.
#[test]
fn claude_code_runs_as_the_runs_model() {
    let cc = claude_code_window_script("claude-code");
    let pick = |extra: &[(&str, &str)]| {
        let out = claude_bash(
            &format!("{cc}echo \"${{ANTHROPIC_MODEL:-<default>}}\" $CC_KNOWS $REAL_KNOWN"),
            extra,
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let m = |model: &str| pick(&[("MODEL", model)]);
    assert_eq!(m("claude-sonnet-4-6"), "claude-sonnet-4-6 1 1");
    assert_eq!(
        m("aws/claude-sonnet-4-6"),
        "claude-sonnet-4-6 1 1",
        "a provider prefix is dropped"
    );
    assert_eq!(
        m("us.anthropic.claude-opus-4-8-v1:0"),
        "claude-opus-4-8-v1:0 1 1",
        "a Bedrock ID"
    );
    assert_eq!(m("sonnet"), "sonnet 1 1", "an alias");
    assert_eq!(
        m("glm-5-3"),
        "glm-5-3 0 0",
        "any other model goes by its name"
    );
    assert_eq!(
        m("claude-distill-qwen"),
        "claude-distill-qwen 0 0",
        "a name holding claude- that is no Claude model is one Claude Code doesn't know"
    );
    assert_eq!(
        m("eval-model"),
        "<default> 1 0",
        "compose's neutral handle names no model"
    );
    assert_eq!(pick(&[]), "<default> 1 0");
    assert_eq!(
        pick(&[
            ("MODEL", "glm-5-3"),
            ("ANTHROPIC_MODEL", "claude-sonnet-4-6[1m]")
        ]),
        "claude-sonnet-4-6[1m] 1 1",
        "a launch's ANTHROPIC_MODEL wins"
    );
    assert_eq!(
        pick(&[("ANTHROPIC_MODEL", "us.anthropic.claude-opus-4-8-v1:0")]),
        "us.anthropic.claude-opus-4-8-v1:0 1 1",
        "a launch's Bedrock ID is one Claude Code knows"
    );
}

/// Claude Code sends EVAL_AGENT_REASONING_EFFORT as is for a model it doesn't
/// know, but silently lowers it to what a Claude model supports (Sonnet 4.6's
/// xhigh goes out as high), so `/run.sh` says so for a Claude model (#765).
#[test]
fn claude_code_warns_a_claude_model_may_lower_the_effort() {
    let cc = claude_code_window_script("claude-code");
    let warned = |extra: &[(&str, &str)]| {
        let out = claude_bash(&cc, extra);
        String::from_utf8_lossy(&out.stderr).contains("Claude Code lowers a level")
    };
    assert!(warned(&[
        ("MODEL", "claude-sonnet-4-6"),
        ("EVAL_AGENT_REASONING_EFFORT", "xhigh")
    ]));
    assert!(
        !warned(&[
            ("MODEL", "glm-5-3"),
            ("EVAL_AGENT_REASONING_EFFORT", "xhigh")
        ]),
        "an unknown model gets the level as is"
    );
    assert!(
        !warned(&[("MODEL", "claude-sonnet-4-6")]),
        "no effort asked, nothing to warn about"
    );
}

/// A node agent's install.sh runs inside the benchmark image
/// (core/combination.Dockerfile), and the grader runs the repo's tests after the
/// agent, in that same container. So the benchmark's own node, npm and npx must
/// come through install.sh untouched (agents rule 15). pi and claude-code linked
/// their Node 22 over deepswe's Node 24, and three of its tasks then failed in
/// every one of their runs (#915). The agent's own code must still run on the
/// agent's node, whatever node the benchmark has: pi needs 22.19 or later. Each
/// node agent's shipped install.sh runs here in a sandbox, its fixed prefixes
/// re-rooted, and its /run.sh never calls node by name.
#[test]
#[cfg(unix)]
fn node_agents_keep_the_benchmarks_node() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let heredoc = |df: &str, open: &str, end: &str| -> Option<String> {
        let body = df.find(open)? + open.len();
        let body = body + df[body..].find('\n')? + 1;
        Some(df[body..body + df[body..].find(end)?].to_string())
    };
    let exe = |path: &Path, text: &[u8]| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    let script = |path: &Path, body: &str| exe(path, format!("#!/bin/sh\n{body}\n").as_bytes());
    // Cargo's own scratch dir, which can run programs as its target dir does; the
    // re-rooted scripts take the path unquoted.
    let t = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ec-node-{}", std::process::id()));
    assert!(
        !t.to_string_lossy().contains(char::is_whitespace),
        "{}: this test needs a checkout path with no spaces",
        t.display()
    );
    let _ = fs::remove_dir_all(&t);
    let root = t.to_str().unwrap();
    // The helper looks for the benchmark's node on the PATH the agent runs with.
    let run_agent =
        fs::read_to_string(repo_root().join("containers/core/runner/run-agent")).unwrap();
    let path = run_agent
        .lines()
        .find_map(|l| l.trim().strip_prefix("PATH="))
        .and_then(|l| l.split_whitespace().next())
        .expect("run-agent sets PATH");
    let base =
        fs::read_to_string(repo_root().join("containers/core/agent-base-node/Dockerfile")).unwrap();
    let helper = heredoc(&base, "cat > /opt/agent/link-node.sh <<'L'", "\nL\n")
        .expect("agent-base-node: no link-node.sh heredoc");
    assert!(
        helper.contains(&format!("PATH={path} command -v node")),
        "link-node.sh must look for node on run-agent's PATH, {path}"
    );
    let reroot = |s: &str| {
        s.replace("/usr/local/bin", &format!("{root}/usr/local/bin"))
            .replace("/opt/agent", &format!("{root}/opt/agent"))
            // Less the host's own dirs and their node.
            .replace(
                &format!("{root}{path}"),
                &format!("{root}/usr/local/bin:{root}/usr/bin"),
            )
    };
    // Written once: macOS takes ~0.2 s to start a program it has not seen.
    exe(
        &t.join("opt/agent/link-node.sh"),
        reroot(&helper).as_bytes(),
    );
    let agent_bin = t.join("opt/agent/node/bin");
    for b in ["node", "npm", "npx"] {
        script(&agent_bin.join(b), &format!("echo agent-{b} \"$@\""));
    }
    // opencode installs ripgrep where the base has none; a stand-in keeps that
    // step from reaching for apt-get here.
    script(&t.join("tools/rg"), "true");
    let bin = t.join("usr/local/bin");
    let install = |script: &Path, args: &[&str]| {
        std::process::Command::new("bash")
            .arg(script)
            .args(args)
            .env_clear()
            .env("PATH", format!("{root}/tools:/usr/bin:/bin"))
            .output()
            .unwrap()
    };
    // Through sh, so macOS does not vet each new wrapper.
    let runs = |cli: &str| {
        let wrapper = bin.join(cli);
        let mode = fs::metadata(&wrapper).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "{cli} is not executable");
        let text = fs::read_to_string(&wrapper).unwrap();
        assert!(text.starts_with("#!/bin/sh\n"), "{cli}: {text}");
        let out = std::process::Command::new("sh")
            .arg(&wrapper)
            .arg("--version")
            .env_clear()
            .env(
                "PATH",
                format!("{root}/usr/local/bin:{root}/usr/bin:/usr/bin:/bin"),
            )
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{cli}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let at = |cli: &str| agent_bin.join(cli).display().to_string();

    // The helper starts a node script with the agent's node and the script's
    // own node flags, links anything else (claude, droid and opencode are native
    // binaries, and scripts that are not node's), and fails on a CLI that is not
    // there or a node shebang it cannot pass on as it stands.
    fs::create_dir_all(&bin).unwrap();
    exe(&agent_bin.join("plain"), b"#!/usr/bin/env node\n");
    exe(
        &agent_bin.join("flagged"),
        b"#!/usr/bin/env -S node --no-warnings=DEP0040\n",
    );
    exe(&agent_bin.join("native"), b"\x7fELF\x02\x01\x01\0\0\0\n");
    exe(&agent_bin.join("shell"), b"#!/bin/sh\n");
    let out = install(
        &t.join("opt/agent/link-node.sh"),
        &["plain", "flagged", "native", "shell"],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        runs("plain"),
        format!("agent-node {} --version", at("plain"))
    );
    assert_eq!(
        runs("flagged"),
        format!(
            "agent-node --no-warnings=DEP0040 {} --version",
            at("flagged")
        )
    );
    for cli in ["native", "shell"] {
        assert_eq!(fs::read_link(bin.join(cli)).ok(), Some(agent_bin.join(cli)));
    }
    exe(&agent_bin.join("spaced"), b"#! /usr/bin/env  node\n");
    exe(
        &agent_bin.join("commented"),
        b"#!/usr/bin/env -S node --no-warnings # why\n",
    );
    for cli in ["missing", "spaced", "commented"] {
        let out = install(&t.join("opt/agent/link-node.sh"), &[cli]);
        assert!(!out.status.success(), "link-node.sh took {cli}");
    }

    let mut agents: Vec<(String, String)> = sibling_dirs("agents")
        .into_iter()
        .filter_map(|(name, dir)| Some((name, fs::read_to_string(dir.join("Dockerfile")).ok()?)))
        .filter(|(_, df)| df.contains("LABEL eval.agent.runtime=\"node\""))
        .collect();
    assert!(agents.len() >= 13, "found {} node agents", agents.len());
    for (agent, df) in &agents {
        let run = heredoc(df, "cat > /run.sh <<'E'", "\nE\n")
            .unwrap_or_else(|| panic!("{agent}: no /run.sh heredoc"));
        assert_eq!(
            run.matches("node -e").count(),
            run.matches("/opt/agent/node/bin/node -e").count(),
            "{agent}: /run.sh calls the PATH's node, which is the benchmark's where it has one"
        );
    }
    agents.push(("agent-base-node".into(), base.clone()));
    for (agent, df) in &agents {
        let install_sh = heredoc(df, "cat > /opt/agent/install.sh <<'I'", "\nI\n")
            .unwrap_or_else(|| panic!("{agent}: no install.sh heredoc"));
        let clis: Vec<&str> = install_sh
            .lines()
            .find_map(|l| {
                l.trim_start_matches("exec ")
                    .strip_prefix("/opt/agent/link-node.sh")
            })
            .unwrap_or_else(|| panic!("{agent}: install.sh does not run link-node.sh"))
            .split_whitespace()
            .collect();
        assert!(
            !clis.is_empty() || agent == "agent-base-node",
            "{agent}: install.sh gives link-node.sh no CLI"
        );
        for cli in &clis {
            exe(&agent_bin.join(cli), b"#!/usr/bin/env node\n");
        }
        fs::write(t.join("opt/agent/install.sh"), reroot(&install_sh)).unwrap();
        // Where the benchmark's node is: /usr/local/bin (node:24), /usr/bin (apt),
        // nowhere, a /usr/local/bin/node link that leads nowhere, or nowhere
        // while an npm of its own is there.
        for case in ["usr-local", "usr-bin", "none", "dangling", "npm-only"] {
            let _ = fs::remove_dir_all(t.join("usr"));
            fs::create_dir_all(&bin).unwrap();
            fs::create_dir_all(t.join("usr/bin")).unwrap();
            let ours = |b: &str| format!("#!/bin/sh\necho benchmark-{b}\n");
            match case {
                "usr-local" => {
                    for b in ["node", "npm", "npx"] {
                        script(&bin.join(b), &format!("echo benchmark-{b}"));
                    }
                }
                "usr-bin" => script(&t.join("usr/bin/node"), "echo benchmark-node"),
                "dangling" => symlink(t.join("gone"), bin.join("node")).unwrap(),
                "npm-only" => script(&bin.join("npm"), "echo benchmark-npm"),
                _ => {}
            }
            let out = install(&t.join("opt/agent/install.sh"), &[]);
            assert!(
                out.status.success(),
                "{agent} ({case}): install.sh failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let link = |b: &str| fs::read_link(bin.join(b)).ok();
            for b in ["node", "npm", "npx"] {
                let after = match link(b) {
                    Some(target) => Some(format!("-> {}", target.display())),
                    None => fs::read_to_string(bin.join(b)).ok(),
                };
                let want = match (case, b) {
                    ("usr-local", _) | ("npm-only", "npm") => Some(ours(b)),
                    ("dangling", "node") => Some(format!("-> {}", t.join("gone").display())),
                    ("none" | "npm-only", _) => Some(format!("-> {}", at(b))),
                    _ => None,
                };
                assert_eq!(after, want, "{agent} ({case}): /usr/local/bin/{b}");
            }
            for cli in &clis {
                assert!(
                    link(cli).is_none(),
                    "{agent}: {cli} is linked, so it runs on the PATH's node"
                );
                assert_eq!(
                    runs(cli),
                    format!("agent-node {} --version", at(cli)),
                    "{agent} ({case}): {cli} must run on the agent's node"
                );
            }
            // Nothing else may lead to the agent's npm bin around the helper.
            for e in fs::read_dir(&bin).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if ["node", "npm", "npx"].contains(&name.as_str()) || clis.contains(&name.as_str())
                {
                    continue;
                }
                assert!(
                    !link(&name).is_some_and(|l| l.to_string_lossy().contains("opt/agent/node/")),
                    "{agent}: /usr/local/bin/{name} links the agent's npm bin around link-node.sh"
                );
            }
        }
    }
    // cline updates itself with the PATH's npm, which is the benchmark's where
    // it has one; the pinned version (agents rule 12) needs no update.
    let cline = fs::read_to_string(repo_root().join("containers/agents/cline/Dockerfile")).unwrap();
    assert!(
        cline.contains("export CLINE_NO_AUTO_UPDATE=1"),
        "cline must not update itself"
    );
    let _ = fs::remove_dir_all(&t);
}

/// `build eval --no-pull` binds every base to its in-graph target. BuildKit
/// looks a FROM up by its ref minus a leading "docker.io/" and a trailing
/// ":latest", so a full `repo:latest` key never matched and the combo carried
/// the published agent, not the one just built (#765).
#[test]
fn eval_local_binds_its_bases_in_graph() {
    let hcl = fs::read_to_string(repo_root().join("containers/core/combination.docker-bake.hcl"))
        .unwrap();
    let block = hcl
        .split("target \"eval-local\" {")
        .nth(1)
        .and_then(|b| b.split("\n}").next())
        .expect("eval-local target");
    for (var, target) in [
        (
            "BENCHMARK_IMAGE",
            "target:benchmark-${replace(EVAL_BENCHMARK, \".\", \"_\")}",
        ),
        ("AGENT_IMAGE", "target:agent-${EVAL_AGENT}"),
        ("GOSU_IMAGE", "target:gosu"),
        ("EDGE_IMAGE", "target:edge"),
    ] {
        let key = format!("\"${{trimprefix(trimsuffix({var}, \":latest\"), \"docker.io/\")}}\"");
        assert!(
            block.lines().any(|l| l.trim_start().starts_with(&key)
                && l.trim_end().ends_with(&format!("\"{target}\""))),
            "eval-local must key {target} as {key} — BuildKit strips a leading docker.io/ and a trailing :latest"
        );
    }
}

/// claude-code leaves Claude Code's experimental betas to Claude Code: `/run.sh` sets
/// nothing, so Claude Code's own default applies (betas, and with them tool search, on),
/// and a launch's own value reaches the agent unchanged.
#[test]
fn claude_code_betas_follow_the_launch() {
    for a in ["claude-code", "claude-code-rtk"] {
        let betas = |set: Option<&str>| {
            let out = run_with_stub_env(
                a,
                "claude",
                "echo \"${CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS-unset}\"",
                None,
                set.map(|v| ("CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS", v)),
            );
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .last()
                .unwrap_or("")
                .to_string()
        };
        assert_eq!(
            betas(None),
            "unset",
            "{a}: Claude Code's own default applies"
        );
        for v in ["0", "1"] {
            assert_eq!(betas(Some(v)), v, "{a}: a launch's {v} reaches Claude Code");
        }
    }
}

// The eval.benchmark.internet label <-> ENV EVAL_INTERNET agreement contract
// (benchmarks/RULES.md 21c) is artifact-shaped Dockerfile structure, so per
// this file's own module doc it lives in conftest, not here — see
// tests/static/policy/dockerfile/labels.rego (env_value/env_keys + the two
// `deny` rules right after required_benchmark_keys) and its unit tests in
// labels_test.rego (test_internet_label_without_env_denies,
// test_internet_label_env_disagreement_denies,
// test_internet_label_env_argdriven_passes).

/// agents/RULES.md 22: when EVAL_INTERNET=false, the runner MUST tell the agent
/// in the task text itself that no internet is needed, so it doesn't burn turns
/// diagnosing/working around a perceived connectivity failure.
#[test]
fn run_injects_no_internet_note_into_task() {
    let run = fs::read_to_string(repo_root().join("containers/core/runner/run")).expect("read run");
    assert!(
        run.contains(r#"[ "${EVAL_INTERNET:-}" = "false" ]"#),
        "core/runner/run must branch on EVAL_INTERNET=false to modify the task (agents/RULES.md 22)"
    );
    assert!(
        run.to_lowercase().contains("no internet"),
        "core/runner/run must append a plain-language no-internet-needed note to the task when \
         EVAL_INTERNET=false (agents/RULES.md 22)"
    );
    eprintln!(
        "✓ core/runner/run appends a no-internet-needed note to the task when EVAL_INTERNET=false (agents/RULES.md 22)"
    );
}

/// The lean/standalone split (benchmarks/RULES.md 24a/24f). The lean base
/// (combination.Dockerfile → evals/<b>--<a>) is glue-free: no in-process gateway,
/// otelcol, or process-compose — that is what compose/job/k8s run, with those as
/// sidecars. The single-container standalone bundle (standalone.Dockerfile →
/// evals/<b>--<a>-standalone) is `FROM` the lean base and layers exactly that glue.
#[test]
fn lean_base_is_glue_free_and_standalone_adds_the_glue() {
    // Scan the lean base's INSTRUCTION lines only — comments narrate the split and
    // legitimately name the glue. The lean base also COPYs runner/ scripts, so
    // match precise glue paths (bin/process-compose, process-compose.yaml), not
    // the bare substring.
    let lean = fs::read_to_string(repo_root().join("containers/core/combination.Dockerfile"))
        .expect("read combination.Dockerfile");
    let lean_instr: String = lean
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    for glue in [
        "/opt/gateway",
        "otelcol",
        "bin/process-compose",
        "process-compose.yaml",
    ] {
        assert!(
            !lean_instr.contains(glue),
            "lean base combination.Dockerfile must NOT ship `{glue}` — that is the \
             standalone bundle (benchmarks/RULES.md 24f)"
        );
    }

    // The standalone bundle is FROM the lean base and adds exactly that glue.
    let bundle = fs::read_to_string(repo_root().join("containers/core/standalone.Dockerfile"))
        .expect("missing containers/core/standalone.Dockerfile (the standalone bundle, rule 24a)");
    assert!(
        bundle.contains("FROM eval-base"),
        "standalone.Dockerfile must be `FROM eval-base` (the lean base, supplied as a named \
         build context — bake `target:eval` / --build-context — which binds where `FROM ${{ARG}}` does not)"
    );
    for glue in [
        "/opt/gateway",
        "otelcol",
        "bin/process-compose",
        "/etc/process-compose.yaml",
    ] {
        assert!(
            bundle.contains(glue),
            "standalone.Dockerfile must add `{glue}` (the single-container serving glue)"
        );
    }
    eprintln!("✓ lean base is glue-free; the standalone bundle adds gateway+otel+process-compose");
}

/// Fleet versioning (RULES.md principle 9): the image tag is the Eval Containers
/// release version, so the CLI crate and the Helm chart MUST carry that same
/// version. Guards `Cargo.toml` vs `benchmarks/_chart/Chart.yaml`; CI also
/// asserts the git tag matches at release.
#[test]
fn repo_version_aligns_across_cargo_and_chart() {
    let cargo =
        fs::read_to_string(repo_root().join("cli/Cargo.toml")).expect("read cli/Cargo.toml");
    let cargo_ver = cargo
        .lines()
        .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
        .expect("Cargo.toml [package] version");
    let chart = fs::read_to_string(repo_root().join("containers/benchmarks/_chart/Chart.yaml"))
        .expect("read Chart.yaml");
    let chart_ver = chart
        .lines()
        .find_map(|l| l.strip_prefix("version: "))
        .map(str::trim)
        .expect("Chart.yaml version");
    assert_eq!(
        cargo_ver, chart_ver,
        "fleet version drift: Cargo.toml ({cargo_ver}) != Chart.yaml ({chart_ver}) — \
         both MUST equal the release version (RULES.md principle 9)"
    );
    eprintln!("✓ fleet version aligned: Cargo.toml == Chart.yaml == {cargo_ver}");
}

/// core/otel is a *pinned, slim* OpenTelemetry Collector built by OCB
/// (containers/core/otel/Dockerfile + builder-config.yaml), not the upstream
/// otelcol-contrib binary. Guards the two assumptions the slim build rests on:
/// the component set stays exactly {otlp receiver, file exporter, health_check
/// extension} so nothing re-bloats it, and every version pin agrees — a drifted
/// pin could change the file exporter and break the traces.jsonl the replay /
/// task_inspection gates read.
#[test]
fn otel_is_a_pinned_slim_ocb_build() {
    let dockerfile = fs::read_to_string(repo_root().join("containers/core/otel/Dockerfile"))
        .expect("read core/otel/Dockerfile");
    let manifest = fs::read_to_string(repo_root().join("containers/core/otel/builder-config.yaml"))
        .expect("read core/otel/builder-config.yaml");

    // Built via OCB, not by copying a prebuilt collector image.
    assert!(
        dockerfile.contains("cmd/builder")
            && !dockerfile.contains("opentelemetry-collector-contrib:"),
        "core/otel MUST build the collector with OCB (go install …/cmd/builder), not COPY the \
         upstream otelcol-contrib image"
    );

    // Every `- gomod:` component, as (module path, version).
    let components: Vec<(&str, &str)> = manifest
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- gomod:"))
        .map(|spec| {
            let mut it = spec.split_whitespace();
            (it.next().unwrap_or(""), it.next().unwrap_or(""))
        })
        .collect();
    let modules: Vec<&str> = components.iter().map(|(m, _)| *m).collect();
    let expected = [
        "go.opentelemetry.io/collector/receiver/otlpreceiver",
        "github.com/open-telemetry/opentelemetry-collector-contrib/exporter/fileexporter",
        "github.com/open-telemetry/opentelemetry-collector-contrib/extension/healthcheckextension",
    ];
    assert_eq!(
        modules.len(),
        expected.len(),
        "core/otel builder-config.yaml must stay slim — exactly {} components, found {modules:?}",
        expected.len()
    );
    for m in expected {
        assert!(
            modules.contains(&m),
            "core/otel builder-config.yaml must include {m}"
        );
    }

    // All pins agree: Dockerfile OCB_VERSION == manifest otelcol_version == each gomod vX.
    let ocb_arg = dockerfile
        .lines()
        .find_map(|l| l.trim().strip_prefix("ARG OCB_VERSION="))
        .map(str::trim)
        .expect("Dockerfile ARG OCB_VERSION=");
    let otelcol_version = manifest
        .lines()
        .find_map(|l| l.trim().strip_prefix("otelcol_version:"))
        .map(|v| v.trim().trim_matches('"'))
        .expect("builder-config.yaml otelcol_version");
    assert_eq!(
        ocb_arg, otelcol_version,
        "core/otel pin drift: Dockerfile OCB_VERSION ({ocb_arg}) != manifest otelcol_version ({otelcol_version})"
    );
    for (module, version) in &components {
        assert_eq!(
            version.trim_start_matches('v'),
            otelcol_version,
            "core/otel pin drift: {module} is {version} but otelcol_version is {otelcol_version} — \
             all components MUST track one collector version so the file exporter output stays identical"
        );
    }
    eprintln!(
        "✓ core/otel is a pinned slim OCB build (otlp+file+healthcheck @ v{otelcol_version})"
    );
}

// ─── build engine: docker only, never podman (RULES.md verification 6c) ───

/// Every `*.sh` under containers/ MUST build with `docker`, never `podman`. A
/// `podman build` lands the image in podman's store, which the oracle/runner's
/// `docker run` can't see — it then pulls the ref from the registry and fails
/// (`manifest unknown`) for unpublished per-task images (swe-lancer,
/// swe-bench-pro). Comments may explain podman behaviour; commands may not.
#[test]
fn build_scripts_use_docker_not_podman() {
    fn collect_sh(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_sh(&p, out);
            } else if p.extension().is_some_and(|x| x == "sh") {
                out.push(p);
            }
        }
    }
    let root = repo_root();
    let mut scripts = Vec::new();
    collect_sh(&root.join("containers"), &mut scripts);
    assert!(
        !scripts.is_empty(),
        "no shell scripts found under containers/"
    );

    let mut offenders: Vec<String> = Vec::new();
    for path in &scripts {
        let text = fs::read_to_string(path).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            if line.contains("podman ") {
                let rel = path.strip_prefix(&root).unwrap_or(path);
                offenders.push(format!("{}:{}: {}", rel.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "build scripts must use docker, not podman (RULES.md verification 6c — a podman \
         build lands in podman's store, unreachable by the oracle/runner's `docker run`):\n{}",
        offenders.join("\n")
    );
    eprintln!(
        "✓ no podman invocations in {} container shell scripts",
        scripts.len()
    );
}

/// The per-task release job must inspect and push with the engine `build.sh`
/// builds with (#522). `build.sh` uses `docker build` (rule 6c; guarded above),
/// so the image lands in docker's store; a `podman image inspect` there returns
/// nothing, the arch-pinned skip fires for every ref, and no per-task image is
/// ever pushed — the catch-up on `main` never converges.
#[test]
fn the_per_task_job_pushes_with_the_engine_build_sh_builds_with() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let job = wf
        .split("\n  per-task:\n")
        .nth(1)
        .and_then(|s| s.split("\n  merge:").next())
        .expect("no `per-task` job in release-images.yml");
    let commands: Vec<&str> = job
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .collect();
    assert!(
        !commands.iter().any(|l| l.contains("podman")),
        "the per-task job must not touch podman: build.sh builds with `docker build`, \
         and an image in docker's store is invisible to podman"
    );
    assert!(
        job.contains("docker image inspect \"$ref\" --format '{{.Architecture}}'")
            && job.contains("retry docker push \"$ref\""),
        "the per-task job must read the built arch and push with docker — the \
         engine build.sh builds with"
    );
}

/// Every per-task `build.sh` MUST stamp `EVAL_INPUT_HASH` as the
/// `eval.input-hash` label (delivery/RULES.md rule 12). This path has no bake
/// invocation to `--set` the label on, so the script is the only place it can be
/// applied — and without it `fleet-tag.sh` cannot read the hash it needs to name
/// the hash tag rule 18 requires, so `merge` fails the image after a build that
/// otherwise succeeded (hwe-bench shipped without it and could not be released).
#[test]
fn every_per_task_build_script_stamps_the_input_hash() {
    // The benchmarks the release enumerates as kind=script — the ones that are
    // handed EVAL_INPUT_HASH today. A per-task benchmark the workflow does not
    // enumerate yet (swe-lancer) is never passed one, so it is
    // held to this only once it joins the loop in release-images.yml.
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let mut missing = Vec::new();
    for (name, dir) in sibling_dirs("benchmarks") {
        let script = dir.join("build.sh");
        if !script.is_file() {
            continue;
        }
        let enumerated = wf.contains(&format!("for B in {name} "))
            || wf.contains(&format!(" {name} "))
            || wf.contains(&format!("{name}:script"));
        if !enumerated {
            continue;
        }
        let text = fs::read_to_string(&script).expect("read build.sh");
        if !text.contains("EVAL_INPUT_HASH") {
            missing.push(name);
        }
    }
    assert!(
        missing.is_empty(),
        "per-task build.sh must stamp --label=eval.input-hash from EVAL_INPUT_HASH \
         (delivery/RULES.md rule 12), else merge cannot name its hash tag: {missing:?}"
    );
}

/// A job that builds one arch at a time MUST skip an arch the image's
/// `eval.platforms` excludes, the way the leaf matrix does. The post-build arch
/// comparison only catches a base that builds the *wrong* arch; a base with no
/// such arch at all fails its first `RUN` with "exec format error", which counts
/// as a build failure and fails the job, so the skip has to happen before the
/// build starts (rule 14).
#[test]
fn per_arch_jobs_honour_declared_platforms() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    for (job, next) in [("bases", "enumerate"), ("per-task", "merge")] {
        let body = wf
            .split(&format!("\n  {job}:\n"))
            .nth(1)
            .and_then(|s| s.split(&format!("\n  {next}:")).next())
            .unwrap_or_else(|| panic!("no `{job}` job in release-images.yml"));
        assert!(
            body.contains(r#"eval\.platforms"#) && body.contains(r#",linux/$ARCH,"#),
            "the {job} job must skip an arch outside the image's declared \
             eval.platforms before building (delivery/RULES.md rule 14)"
        );
    }
}

/// A private repository builds its own benchmarks by calling `release-images.yml`
/// (benchmarks/RULES.md rule 30a), so the workflow must be callable with the
/// inputs that run needs: the commit of this repository to build, and how finely
/// to shard its combos.
#[test]
fn release_images_is_callable() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let block: String = wf
        .split("\n  workflow_call:\n")
        .nth(1)
        .expect("release-images.yml has no `workflow_call` trigger")
        .lines()
        .take_while(|l| l.is_empty() || l.starts_with(' '))
        .collect::<Vec<_>>()
        .join("\n");
    for input in ["code_ref", "combo_shard_size"] {
        assert!(
            block.contains(&format!("\n      {input}:")),
            "release-images.yml's `workflow_call` must take `{input}`"
        );
    }
}

/// Every job here runs with a token the registry lets push any package this
/// repository publishes, so what it runs and what it pushes are this
/// repository's to decide, never a caller's: no input names the code's
/// repository or switches the shared images, the chart or evals/catalog on
/// (benchmarks/RULES.md rule 30a).
#[test]
fn a_caller_chooses_neither_the_code_nor_what_is_shared() {
    let wf = release_images();
    for input in ["code_repo", "publish_shared", "publish_chart"] {
        assert!(
            !wf.contains(&format!("\n      {input}:")) && !wf.contains(&format!("inputs.{input}")),
            "release-images.yml must neither take nor read `{input}`"
        );
    }
}

/// Every checkout builds this repository's code: its own commit on its own runs,
/// and the caller's `code_ref` (checked by the `code` job) on a called one.
#[test]
fn every_checkout_builds_this_repository() {
    let wf = release_images();
    let lines: Vec<&str> = wf.lines().collect();
    let mut wrong = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("- uses: actions/checkout@") {
            continue;
        }
        let with: Vec<&str> = lines[i + 1..(i + 4).min(lines.len())]
            .iter()
            .map(|l| l.trim())
            .collect();
        if with
            != [
                "with:",
                "repository: Exgentic/eval-containers",
                "ref: ${{ github.repository == 'Exgentic/eval-containers' && github.sha || inputs.code_ref }}",
            ]
        {
            wrong.push(i + 1);
        }
    }
    assert!(
        wrong.is_empty(),
        "every checkout in release-images.yml must build Exgentic/eval-containers at this \
         run's commit or, for a caller, at code_ref (lines {wrong:?})"
    );
}

/// A caller builds a commit on this repository's main and nothing else: a
/// branch, a pull request's head or a fork's commit would run with this run's
/// token. The `code` job checks it from the workflow file, never from the
/// checkout it is about, and every job that checks code out waits for it.
#[test]
fn a_caller_builds_only_a_commit_on_main() {
    let wf = release_images();
    let code = release_job(&wf, "code");
    assert!(
        !code.contains("actions/checkout@"),
        "the `code` job must not check out the code it vets"
    );
    for needle in [
        "if: github.repository != 'Exgentic/eval-containers'",
        "REF: ${{ inputs.code_ref }}",
        "[[ \"$REF\" =~ ^[0-9a-f]{40}$ ]]",
        "gh api \"repos/Exgentic/eval-containers/compare/main...${REF}?per_page=1\" --jq .status",
        "behind|identical)",
    ] {
        assert!(
            code.contains(needle),
            "the `code` job must contain `{needle}`:\n{code}"
        );
    }
    let jobs: Vec<String> = wf
        .split("\njobs:\n")
        .nth(1)
        .expect("release-images.yml has no jobs")
        .lines()
        .filter_map(|l| l.strip_prefix("  ")?.strip_suffix(':'))
        .filter(|n| !n.is_empty() && !n.starts_with([' ', '#']))
        .map(str::to_string)
        .collect();
    let needs = |job: &str| -> Vec<String> {
        release_job(&wf, job)
            .lines()
            .find_map(|l| l.strip_prefix("    needs: "))
            .map(|n| {
                n.trim_matches(['[', ']'])
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    fn reaches(job: &str, needs: &dyn Fn(&str) -> Vec<String>) -> bool {
        needs(job).iter().any(|n| n == "code" || reaches(n, needs))
    }
    let unvetted: Vec<&String> = jobs
        .iter()
        .filter(|j| release_job(&wf, j).contains("actions/checkout@") && !reaches(j, &needs))
        .collect();
    assert!(
        unvetted.is_empty(),
        "every job that checks out code must need `code`, directly or through another job: {unvetted:?}"
    );
}

/// Rule 30a: a caller publishes its own benchmarks and only those. They are
/// what its overlay added, so it names none: an input would let it name a
/// public one, and leaving it blank used to mean containers/PUBLIC_BENCHMARKS.
#[test]
fn a_caller_builds_only_what_its_overlay_added() {
    let wf = release_images();
    let call = wf
        .split("\n  workflow_call:\n")
        .nth(1)
        .expect("release-images.yml has no `workflow_call` trigger");
    let call = &call[..call.find("\nconcurrency:").unwrap_or(call.len())];
    assert!(
        !call.contains("\n      benchmarks:"),
        "workflow_call must not take `benchmarks`"
    );
    let enumerate = release_job(&wf, "enumerate");
    assert!(
        enumerate.contains("git log -1 --format=%s | sed -n 's/^overlay: //p'"),
        "enumerate must list a caller's benchmarks from its overlay commit"
    );
}

/// A combo shard builds its combos one after another on one runner, and the
/// build cache keeps every layer it pulled. A runner with a fraction of this
/// repository's free disk (a private caller's) runs out after two or three heavy
/// combos and loses the rest of its shard, so a shard clears the cache once a
/// pushed combo leaves less than 30 GB.
#[test]
fn combos_clear_the_build_cache_when_disk_runs_low() {
    let combos = release_job(&release_images(), "combos");
    assert!(
        combos.contains(
            "df -BG --output=avail / | tail -1 | tr -dc 0-9)\" -ge 30 ] || docker buildx prune -af"
        ),
        "combos must prune the build cache when the disk runs low:\n{combos}"
    );
}

/// `build` needs enumerate's plan: started after enumerate failed, it can only
/// fail at the plan's download.
#[test]
fn build_waits_for_enumerate() {
    assert!(
        job_condition(&release_images(), "build").contains("needs.enumerate.result == 'success'"),
        "build's `if:` must require enumerate's success"
    );
}

/// A run's artifacts are shared by every job in it, a caller's own included,
/// and a caller's job can replace one of the same name. So `cli` (which compose
/// runs) and `shards` (which picks what each job builds) are downloaded by the
/// id their upload reported, which a replaced artifact no longer has.
#[test]
fn artifacts_are_downloaded_by_the_id_their_upload_reported() {
    let wf = release_images();
    assert!(
        !wf.contains("name: cli, path:") && !wf.contains("name: shards, path:"),
        "no job may download `cli` or `shards` by name"
    );
    assert!(
        wf.contains("artifact: ${{ steps.up.outputs.artifact-id }}")
            && wf.contains("shards_artifact: ${{ steps.shards.outputs.artifact-id }}"),
        "cli and enumerate must report the ids of what they upload"
    );
    let by_id = |out: &str| {
        wf.matches(&format!("artifact-ids: ${{{{ {out} }}}}"))
            .count()
    };
    assert_eq!(
        by_id("needs.cli.outputs.artifact"),
        1,
        "compose downloads cli by id"
    );
    assert_eq!(
        by_id("needs.enumerate.outputs.shards_artifact"),
        7,
        "every job that reads shards downloads it by id"
    );
}

/// A caller's run reads the Actions cache of the caller, which the caller's own
/// jobs can write under the key rust-cache looks up: the cli that compose runs
/// with the token would come from it.
#[test]
fn a_caller_builds_the_cli_without_a_cache() {
    let cli = release_job(&release_images(), "cli");
    assert!(
        cli.contains("- if: github.repository == 'Exgentic/eval-containers'\n        uses: Swatinem/rust-cache@v2"),
        "rust-cache must run only in this repository:\n{cli}"
    );
}

/// The per-task builders run a benchmark's build.sh on the runner, and a caller
/// pinning an older `code_ref` could add a benchmark under a per-task name that
/// commit lacks. Per-task images are not offered to callers, so a caller gets none.
#[test]
fn a_caller_gets_no_per_task_images() {
    assert!(
        release_job(&release_images(), "enumerate").contains(
            "if [ \"$INCLUDE_PER_TASK\" = \"true\" ] && [ \"$GITHUB_REPOSITORY\" = Exgentic/eval-containers ]; then"
        ),
        "enumerate must list per-task images only in this repository"
    );
}

/// `vars` in a called run are the caller's, so a runner label from them would
/// let a caller run these jobs, with the token, on a machine it controls.
#[test]
fn a_caller_runs_on_github_hosted_runners() {
    let wf = release_images();
    let from_vars: Vec<&str> = wf
        .lines()
        .filter(|l| l.contains("vars.FLEET_RUNNER"))
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter(|l| {
            !l.contains("github.repository == 'Exgentic/eval-containers' && vars.FLEET_RUNNER")
        })
        .collect();
    assert!(
        from_vars.is_empty(),
        "a runner label may come from vars only in this repository: {from_vars:?}"
    );
}

/// A caller's tag (its own git tag, or `tag`) names its images: it must be a
/// plain image tag.
#[test]
fn a_caller_tag_is_an_image_tag() {
    assert!(
        release_job(&release_images(), "code")
            .contains("[[ \"$TAG\" =~ ^[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$ ]]"),
        "the code job must check that TAG is an image tag"
    );
}

/// Rule 30a: a caller publishes none of the shared images, the chart or
/// evals/catalog, whatever it passes: the bases and the chart run only in this
/// repository.
#[test]
fn only_this_repository_builds_bases_and_the_chart() {
    let wf = release_images();
    for job in ["bases", "chart"] {
        assert!(
            job_condition(&wf, job).contains("github.repository == 'Exgentic/eval-containers'"),
            "`{job}` must run only in Exgentic/eval-containers"
        );
    }
    assert!(
        release_job(&wf, "enumerate")
            .contains("SHARED: ${{ github.repository == 'Exgentic/eval-containers' }}"),
        "enumerate must publish shared leaves only in Exgentic/eval-containers"
    );
}

/// release-gate promotes a benchmark only when containers/PUBLIC_BENCHMARKS
/// lists it on a line of its own: a name in a comment there is not listed.
#[test]
fn release_gate_promotes_only_a_listed_benchmark() {
    let gate = release_job(&release_images(), "release-gate");
    assert!(
        gate.contains("grep -qxF \"$name\" containers/PUBLIC_BENCHMARKS || continue"),
        "release-gate must match whole lines of containers/PUBLIC_BENCHMARKS:\n{gate}"
    );
}

/// A caller on smaller runners (a private repository's have far less free disk
/// than this one's) shards its combos finer with `combo_shard_size`; left blank,
/// as on every push, schedule and tag here, a shard holds 25 combos as before.
#[test]
fn combo_shards_hold_25_unless_the_caller_says() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    assert!(
        wf.contains("COMBO_SHARD_SIZE: ${{ inputs.combo_shard_size }}"),
        "enumerate must read `inputs.combo_shard_size` as COMBO_SHARD_SIZE"
    );
    assert!(
        wf.contains(r#"combo_shards=$(shard "$combos" "${COMBO_SHARD_SIZE:-25}")"#),
        "combos must shard by COMBO_SHARD_SIZE, 25 when it is blank"
    );
}

/// A run called from another repository builds that repository's benchmarks, so
/// every job that checks out the code MUST add them right after the checkout
/// (`./.github/actions/overlay`, a no-op in this repository). A job that skipped
/// it would hash, plan or build a tree without them.
#[test]
fn release_images_overlays_after_every_checkout() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let lines: Vec<&str> = wf.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut bare = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("- uses: actions/checkout@") {
            continue;
        }
        let next_step = lines[i + 1..].iter().find(|l| {
            let t = l.trim_start();
            !t.is_empty() && !t.starts_with('#') && indent(l) <= indent(line)
        });
        if !next_step.is_some_and(|l| l.trim() == "- uses: ./.github/actions/overlay") {
            bare.push(i + 1);
        }
    }
    assert!(
        bare.is_empty(),
        "every checkout in release-images.yml must be followed by \
         `- uses: ./.github/actions/overlay` (lines {bare:?})"
    );
}

fn release_images() -> String {
    fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml")
}

/// The text of one job of release-images.yml, up to the next job.
fn release_job(wf: &str, job: &str) -> String {
    let body = wf
        .split(&format!("\n  {job}:\n"))
        .nth(1)
        .unwrap_or_else(|| panic!("no `{job}` job in release-images.yml"));
    body.lines()
        .take_while(|l| l.is_empty() || l.starts_with("    ") || l.starts_with("  #"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A job's `if:` condition, comments left out, so a condition that only a
/// comment mentions does not count.
fn job_condition(wf: &str, job: &str) -> String {
    release_job(wf, job)
        .lines()
        .skip_while(|l| !l.starts_with("    if:"))
        .enumerate()
        .take_while(|(i, l)| *i == 0 || l.starts_with("      "))
        .map(|(_, l)| l.split(" #").next().unwrap_or(l).trim().to_string())
        .filter(|l| !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `catalog` pushes `evals/catalog`, built from the whole tree, so a run called
/// from another repository MUST NOT run it: the push would carry that
/// repository's private benchmark names into a public artifact
/// (benchmarks/RULES.md rule 30a).
#[test]
fn catalog_skips_a_private_publisher() {
    assert!(
        job_condition(&release_images(), "catalog")
            .contains("github.repository == 'Exgentic/eval-containers'"),
        "the catalog job must not run for a caller"
    );
}

/// `release-gate` promotes every shared component to a version tag, so a caller
/// passing `tag` MUST NOT run it (benchmarks/RULES.md rule 30a).
#[test]
fn release_gate_skips_a_private_publisher() {
    assert!(
        job_condition(&release_images(), "release-gate")
            .contains("github.repository == 'Exgentic/eval-containers'"),
        "release-gate must not run for a caller"
    );
}

/// `merge` re-points `:TAG` of every base and gateway; a run called
/// from another repository MUST merge only its own images (rule 30a): otherwise
/// it re-points the public `core/*` and `gateways/*` tags.
#[test]
fn a_private_publisher_merges_no_shared_image() {
    let job = release_job(&release_images(), "merge");
    assert!(
        job.contains("SHARED: ${{ github.repository == 'Exgentic/eval-containers' }}"),
        "merge must merge shared images only in Exgentic/eval-containers"
    );
    assert!(
        job.contains(
            "if [ \"${SHARED:-}\" != false ]; then\n            for kind in core gateways; do"
        ),
        "merge must list core/ and gateways/ only when the run publishes shared images"
    );
}

/// The inputs that let a caller publish its own benchmarks are `workflow_call`
/// only: on a manual dispatch here, `benchmarks` would replace
/// containers/PUBLIC_BENCHMARKS and publish a benchmark rule 30a keeps off the
/// public registry.
#[test]
fn a_dispatch_cannot_replace_the_benchmark_allowlist() {
    let wf = release_images();
    let dispatch = wf
        .split("\n  workflow_dispatch:\n")
        .nth(1)
        .and_then(|s| s.split("\n  workflow_call:\n").next())
        .expect("release-images.yml has a workflow_dispatch trigger");
    for input in ["benchmarks", "code_ref"] {
        assert!(
            !dispatch.contains(&format!("\n      {input}:")),
            "`{input}` must be a workflow_call input only"
        );
    }
}

/// A caller's nightly is a `schedule` run too, and it passes the agents it wants;
/// the published lineup replaces only an empty list (the tag and schedule runs
/// here, whose dispatch inputs are not populated).
#[test]
fn a_caller_keeps_its_own_agents() {
    assert!(
        release_job(&release_images(), "enumerate")
            .contains("if [ -z \"${COMBO_AGENTS:-}\" ]; then\n              COMBO_AGENTS=\""),
        "enumerate must keep a caller's combo_agents on a non-dispatch run"
    );
}

/// A caller MUST NOT push over a package another repository publishes: enumerate
/// reads the source of each of its benchmark's images before anything builds
/// (rule 30a).
#[test]
fn a_caller_refuses_a_package_another_repository_publishes() {
    let job = release_job(&release_images(), "enumerate");
    assert!(
        job.contains("fleet-status.sh source \"${REGISTRY}/benchmarks/${b}:latest\""),
        "enumerate must read the source of a caller's benchmark images"
    );
}

/// A scratch eval-containers holding one benchmark, `pub`, and a caller holding
/// `benchmarks/<name>` with this bake file; overlay.sh run between them.
/// Returns (exit ok, output, HEAD subject).
fn overlay(name: &str, bake: &str) -> (bool, String, String) {
    overlay_with(name, bake, |_| {})
}

/// `overlay`, with `add` given the caller's benchmark folder to add files to.
fn overlay_with(name: &str, bake: &str, add: impl Fn(&Path)) -> (bool, String, String) {
    // Tests run in parallel and a clock can repeat itself: one directory per call.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("overlay-{}-{call}", std::process::id()));
    let (repo, src) = (tmp.join("repo"), tmp.join("src"));
    let _ = fs::remove_dir_all(&tmp); // a reused pid's leftovers
    fs::create_dir_all(repo.join("containers/benchmarks/pub")).unwrap();
    fs::write(
        repo.join("containers/benchmarks/pub/Dockerfile"),
        "FROM scratch\n",
    )
    .unwrap();
    fs::create_dir_all(src.join("benchmarks").join(name)).unwrap();
    fs::write(
        src.join("benchmarks").join(name).join("Dockerfile"),
        "FROM scratch\n",
    )
    .unwrap();
    fs::write(
        src.join("benchmarks").join(name).join("docker-bake.hcl"),
        bake,
    )
    .unwrap();
    add(&src.join("benchmarks").join(name));
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&repo)
            .output()
            .expect("run git")
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "base"]);
    let out = std::process::Command::new("bash")
        .arg(repo_root().join("containers/scripts/overlay.sh"))
        .arg(&src)
        .current_dir(&repo)
        .output()
        .expect("run overlay.sh");
    let head = String::from_utf8_lossy(&git(&["log", "-1", "--format=%s"]).stdout)
        .trim()
        .to_string();
    let _ = fs::remove_dir_all(&tmp);
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        head,
    )
}

fn bake_for(name: &str) -> String {
    format!(
        "target \"benchmark-{name}\" {{\n  context = \"containers/benchmarks/{name}\"\n  tags = [\"${{REGISTRY}}/benchmarks/{name}:${{TAG}}\"]\n}}\n"
    )
}

#[test]
fn overlay_commits_a_new_benchmark() {
    let (ok, out, head) = overlay("acme", &bake_for("acme"));
    assert!(ok, "{out}");
    assert_eq!(head, "overlay: acme");
}

#[test]
fn overlay_refuses_a_name_this_repository_has() {
    let (ok, out, head) = overlay("pub", &bake_for("pub"));
    assert!(!ok && out.contains("already exists"), "{out}");
    assert_eq!(head, "base", "nothing may be committed");
}

/// `<benchmark>-<task>` is how this repository names a benchmark's per-task
/// images and their combos, so a private `pub-10013` would push over `pub`'s.
#[test]
fn overlay_refuses_a_name_that_extends_one_this_repository_has() {
    let (ok, out, head) = overlay("pub-10013", &bake_for("pub-10013"));
    assert!(!ok && out.contains("pub-"), "{out}");
    assert_eq!(head, "base");
}

/// The bake file's tags decide where the image is pushed: a folder copied from a
/// public benchmark that still tags it would push private content over it.
#[test]
fn overlay_refuses_a_bake_file_that_tags_another_image() {
    let bake = bake_for("acme").replace("benchmarks/acme:", "benchmarks/gsm8k:");
    let (ok, out, head) = overlay("acme", &bake);
    assert!(!ok && out.contains("docker-bake.hcl"), "{out}");
    assert_eq!(head, "base");
    let pushed = format!(
        "{}  output = [\"type=registry,name=ghcr.io/exgentic/benchmarks/gsm8k\"]\n}}\n",
        bake_for("acme").trim_end_matches("}\n")
    );
    let (ok, out, _) = overlay("acme", &pushed);
    assert!(!ok && out.contains("docker-bake.hcl"), "{out}");
}

/// A benchmark name becomes part of a Job name and of `eval-<name>`, which
/// `eval-containers build compose` takes only as [a-z0-9-]: a dot or an
/// underscore fails the run after its images are pushed.
#[test]
fn overlay_refuses_a_name_a_job_cannot_carry() {
    for name in ["acme.v1", "my_acme"] {
        let (ok, out, head) = overlay(name, &bake_for(name));
        assert!(
            !ok && out.contains("not a valid benchmark name"),
            "{name}: {out}"
        );
        assert_eq!(head, "base", "nothing may be committed");
    }
}

/// The bake file's context is what the build hashes and what merge re-tags as
/// `benchmarks/<that folder>`: a private benchmark copied from a public one
/// whose context still names it would push over the public package.
#[test]
fn overlay_refuses_a_bake_file_that_builds_another_benchmark() {
    let bake = bake_for("acme").replace(
        "containers/benchmarks/acme\"",
        "containers/benchmarks/pub\"",
    );
    let (ok, out, head) = overlay("acme", &bake);
    assert!(!ok && out.contains("context"), "{out}");
    assert_eq!(head, "base", "nothing may be committed");
}

/// The bake files this repository's benchmarks use pass: core images as
/// `target:` contexts, the HF_TOKEN secret, any spacing and comments.
#[test]
fn overlay_accepts_the_bake_files_benchmarks_use() {
    let full = "# acme\ntarget \"benchmark-acme\" {\n  context = \"containers/benchmarks/acme\"\n  contexts = {\n    \"${REGISTRY}/core/benchmark-base-duckdb\" = \"target:benchmark-base-duckdb\"\n    \"${REGISTRY}/core/benchmark-base-slim\" = \"target:benchmark-base-slim\"\n  }\n\n  secret = [\"id=HF_TOKEN,env=HF_TOKEN\"]\n  tags    = [\"${REGISTRY}/benchmarks/acme:${TAG}\"]\n}\n";
    let tight = "target \"benchmark-acme\"{\n\tcontext=\"containers/benchmarks/acme\"\n  tags = [ \"${REGISTRY}/benchmarks/acme:${TAG}\" ]\n}\n";
    for bake in [bake_for("acme"), full.to_string(), tight.to_string()] {
        let (ok, out, head) = overlay("acme", &bake);
        assert!(ok, "{bake}\n{out}");
        assert_eq!(head, "overlay: acme");
    }
}

/// Every run that loads a caller's bake file holds a token that can push this
/// repository's packages, so the file may hold only the lines above: a group,
/// `inherits`, another Dockerfile, a context that is not a core target, a cache
/// pushed elsewhere or another secret would build, push or leak what the caller
/// chose.
#[test]
fn overlay_refuses_any_other_line_in_a_bake_file() {
    let base = bake_for("acme");
    let inside = |line: &str| base.replacen("  tags", &format!("{line}\n  tags"), 1);
    for bake in [
        format!("group \"benchmark-acme\" {{\n  targets = [\"core-gosu\"]\n}}\n{base}"),
        inside("  inherits = [\"core-gosu\"]"),
        inside("  dockerfile = \"../../core/gosu/Dockerfile\""),
        inside("  cache-to = [\"type=registry,ref=ghcr.io/exgentic/core/gosu:latest\"]"),
        inside("  secret = [\"id=GH,env=GH_TOKEN\"]"),
        inside("  contexts = {\n    \"src\" = \"/home/runner\"\n  }"),
        inside("  contexts = {\n    \"${REGISTRY}/core/a\" = \"target:core-gosu\"\n  }"),
        format!("variable \"TAG\" {{\n  default = \"latest\"\n}}\n{base}"),
        "target \"benchmark-acme\" { tags = [\"${REGISTRY}/benchmarks/acme:${TAG}\"] }\n"
            .to_string(),
        base.replacen("  context = \"containers/benchmarks/acme\"\n", "", 1),
        format!("{base}{base}"),
    ] {
        let (ok, out, head) = overlay("acme", &bake);
        assert!(
            !ok && out.contains("docker-bake.hcl"),
            "accepted:\n{bake}\n{out}"
        );
        assert_eq!(head, "base", "nothing may be committed");
    }
}

/// The leaves load every docker-bake.hcl under containers/, so a second one in
/// the benchmark's folder would add targets of its own; a link would let the
/// file checked and the file built differ.
#[test]
fn overlay_refuses_another_bake_file_or_a_link() {
    let nested = |d: &Path| {
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("sub/docker-bake.hcl"), "target \"core-gosu\" {}\n").unwrap();
    };
    let linked = |d: &Path| std::os::unix::fs::symlink("../pub", d.join("data")).unwrap();
    for (what, add) in [("bake file", &nested as &dyn Fn(&Path)), ("link", &linked)] {
        let (ok, out, head) = overlay_with("acme", &bake_for("acme"), add);
        assert!(!ok && out.contains("acme holds"), "{what}: {out}");
        assert_eq!(head, "base", "nothing may be committed");
    }
}

/// A gateway's shim MUST live under /opt/gateway (rule 6): the `-standalone` bundle
/// carries the gateway with one `COPY /opt/gateway`, so a shim outside it fails
/// `not found` at boot (regression: #269's nginx at /usr/sbin broke every bundle).
#[test]
fn gateway_shim_lives_under_opt_gateway() {
    // Non-comment lines of a shell/Dockerfile.
    let code = |t: &str| -> Vec<String> {
        t.lines()
            .map(|l| l.trim_start().to_string())
            .filter(|l| !l.starts_with('#'))
            .collect()
    };
    for (gw, dir) in sibling_dirs("gateways") {
        let start = code(&fs::read_to_string(dir.join("start")).unwrap_or_default()).join("\n");
        let df = code(&fs::read_to_string(dir.join("Dockerfile")).unwrap_or_default()).join("\n");
        if start.contains("caddy") {
            assert!(
                start.contains("/opt/gateway/caddy"),
                "gateways/{gw}/start must launch caddy as /opt/gateway/caddy, not a bare PATH binary"
            );
        }
        // nginx is musl + /usr/sbin — it survives neither the COPY nor the glibc base.
        assert!(
            !start.contains("nginx") && !df.contains("nginx"),
            "gateways/{gw} must not use nginx (musl); use the static caddy under /opt/gateway"
        );
    }
    eprintln!("✓ gateway shims live under /opt/gateway (survive the standalone COPY)");
}

/// On the Job, activeDeadlineSeconds bounds every index of an Indexed Job at
/// once, killing a dataset sweep partway. A single-task render looks identical
/// either way, so only the indentation catches a move back.
#[test]
fn the_task_deadline_bounds_a_task_not_a_whole_sweep() {
    let job = std::fs::read_to_string(
        test_support::repo_root().join("containers/benchmarks/_chart/templates/job.yaml"),
    )
    .unwrap();
    let line = job
        .lines()
        .find(|l| l.contains("activeDeadlineSeconds:"))
        .expect("chart no longer sets activeDeadlineSeconds");
    assert!(
        line.len() - line.trim_start().len() >= 6,
        "must sit under template.spec, not on the Job: {line}"
    );
}

/// A benchmark that retries drives it from /grade.sh — the one hook the framework
/// calls on every deployment surface. From the shared runner instead, the bundle
/// and the compose/k8s paths would grade a different number of times for the same
/// inputs (rule 24), and one benchmark's protocol would sit in every other's path.
#[test]
fn the_retry_round_is_driven_from_grade_sh() {
    let root = test_support::repo_root();
    let df = std::fs::read_to_string(root.join("containers/benchmarks/aider-polyglot/Dockerfile"))
        .unwrap();
    let grade = df
        .split("cat > /grade.sh")
        .nth(1)
        .and_then(|s| s.split("\nGRADE\n").next())
        .expect("no /grade.sh heredoc");
    assert!(
        grade.contains("/retry-prompt") && grade.contains("run-agent"),
        "the second attempt must be launched from /grade.sh, so every surface gets it"
    );
    assert!(
        !std::fs::read_to_string(root.join("containers/core/runner/run"))
            .unwrap()
            .contains("retry"),
        "the shared runner stays retry-agnostic — one benchmark does not change the fleet"
    );
}

/// A published `eval-<benchmark>` artifact republishes when *its* inputs move,
/// not when its benchmark image happens to be stale (#451): the flattened
/// compose bytes include the shared `containers/compose/` half, which sits in no
/// image's build context, so a channel run judges freshness with the compose
/// sweep and publishes even when nothing needed rebuilding.
#[test]
fn a_channel_run_publishes_the_compose_artifacts_that_moved() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let enumerate = wf
        .split("\n  enumerate:\n")
        .nth(1)
        .and_then(|s| s.split("\n  build:").next())
        .expect("no `enumerate` job in release-images.yml");
    assert!(
        enumerate.contains("fleet-status.sh compose"),
        "the channel-run compose list must come from the compose freshness sweep — \
         deriving it from the stale *leaf* list misses every change to \
         containers/compose/, which is inside no image's build context"
    );
    let compose = wf
        .split("\n  compose:\n")
        .nth(1)
        .and_then(|s| s.split("\n  combos:").next())
        .expect("no `compose` job in release-images.yml");
    assert!(
        compose.contains("needs.merge.result == 'skipped'"),
        "the compose job must still run when `merge` is skipped — a compose-only \
         change leaves no image stale, and the stack references images by tag"
    );
}

/// Per-task images and their combos ride the nightly channel like every other
/// image (#452). A channel run enumerates them and prunes to the set whose input
/// hashes moved, rather than excluding the class outright; and because a
/// per-task benchmark publishes no `benchmarks/<b>:latest` of its own, the
/// combo filter judges a per-task pair by its own task base, never by the
/// benchmark target's (permanently absent) staleness.
#[test]
fn a_channel_run_publishes_the_per_task_images_that_moved() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let enumerate = wf
        .split("\n  enumerate:\n")
        .nth(1)
        .and_then(|s| s.split("\n  build:").next())
        .expect("no `enumerate` job in release-images.yml");

    assert!(
        !enumerate.contains("INCLUDE_PER_TASK=false"),
        "a channel run must not switch the per-task class off wholesale — rule 16 \
         selects by changed build inputs, not by image class"
    );
    assert!(
        enumerate.contains("fleet-hash.sh per-task") && enumerate.contains("fleet-status.sh check"),
        "the channel-run per-task list must be pruned by comparing each image's \
         input hash against the registry, or every push rebuilds ~660 images"
    );
    assert!(
        enumerate.contains("pertask_all"),
        "combos must expand over the FULL per-task list — a stale agent dirties \
         every task's combo, not only the tasks whose base moved"
    );
    assert!(
        enumerate.contains(r#"[ "$pertask" = "[]" ]"#),
        "`dirty` must count per-task images: merge stitches their per-arch tags, \
         so a push that moved only per-task images is not clean"
    );

    // Run the `dirty` verdict itself: a channel run is clean only when every
    // list is empty and the bases are clean. Per-task combos are split out of
    // $combos, so a night whose only stale images are per-task combos must stay
    // dirty (#897). `set -u` fails the test if the verdict grows an input this
    // table does not set.
    let start = enumerate
        .find("dirty=true\n")
        .expect("enumerate sets dirty=true");
    let end = start
        + enumerate[start..]
            .find("then dirty=false; fi\n")
            .expect("enumerate's dirty=false test")
        + "then dirty=false; fi\n".len();
    let block = &enumerate[start..end];
    let clean = [
        ("IS_CHANNEL", "true"),
        ("n", "0"),
        ("combos", "[]"),
        ("pertask_combo_items", "[]"),
        ("pertask", "[]"),
        ("BASES_DIRTY", "false"),
    ];
    let dirty = |set: Option<(&str, &str)>| {
        let out = std::process::Command::new("bash")
            .args(["-c", &format!("set -euo pipefail\n{block}echo \"$dirty\"")])
            .envs(clean.iter().map(|&(k, v)| match set {
                Some((sk, sv)) if sk == k => (k, sv),
                _ => (k, v),
            }))
            .output()
            .expect("run bash");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    assert_eq!(
        dirty(None),
        "false",
        "a channel run with nothing stale is clean"
    );
    for set in [
        ("IS_CHANNEL", "false"),
        ("n", "1"),
        ("combos", r#"[{"b":"x","a":"y","task":""}]"#),
        ("pertask_combo_items", r#"[{"b":"x","a":"y","task":"t"}]"#),
        ("pertask", r#"[{"b":"x","task":"t"}]"#),
        ("BASES_DIRTY", "true"),
    ] {
        assert_eq!(
            dirty(Some(set)),
            "true",
            "{}={} must leave the run dirty",
            set.0,
            set.1
        );
    }
}

/// `merge` must take the per-task refs it stitches from the shards artifact —
/// the `pertask_shards` job output carries only `[{idx}]` since #478, so reading
/// items from it yields nothing, no per-task `:TAG` is ever stitched, and the
/// main-push prune (which reads the merged `:latest`) judges every per-task image
/// stale forever (#525).
#[test]
fn merge_stitches_per_task_refs_from_the_shards_artifact() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let job = wf
        .split("\n  merge:\n")
        .nth(1)
        .and_then(|s| s.split("\n  combos:").next())
        .expect("no `merge` job in release-images.yml");
    assert!(
        !job.contains("PERTASK_SHARDS") && !job.contains("outputs.pertask_shards"),
        "the merge job must not read per-task items from the pertask_shards output — \
         it carries only shard indices"
    );
    assert!(
        job.contains("artifact-ids: ${{ needs.enumerate.outputs.shards_artifact }}")
            && job.contains(".pertask[]?|.items[]?")
            && job.contains("shards.json"),
        "the merge job must download the shards artifact and read `.pertask[].items` \
         from shards.json, as the per-task shards themselves do"
    );
}

/// A combo's build-input hash is a pure function of the commit, so the release
/// computes every combo's hash ONCE in enumerate and ships the table with the
/// shards; the combo jobs look their rows up. Per-combo `fleet-hash.sh combo`
/// calls cost ~3 s each — a process, a tree materialisation and a graph parse
/// per combo, times ~12k combos a night — for identical answers.
#[test]
fn combo_hashes_are_computed_once_and_shipped_with_the_shards() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let enumerate = wf
        .split("\n  enumerate:\n")
        .nth(1)
        .and_then(|s| s.split("\n  bases:").next())
        .expect("no `enumerate` job");
    assert!(
        enumerate.contains("fleet-hash.sh combo > hashes.tsv")
            && enumerate.contains("hashes.tsv\n"),
        "enumerate must hash every combo in ONE `fleet-hash.sh combo` call and upload hashes.tsv with the shards"
    );
    for job in ["combos", "combos-pertask"] {
        let body = wf
            .split(&format!("\n  {job}:\n"))
            .nth(1)
            .and_then(|s| s.split("\n  merge").next())
            .unwrap_or_else(|| panic!("no `{job}` job"));
        assert!(
            body.contains("< hashes.tsv"),
            "{job} must read its combo hashes from enumerate's hashes.tsv"
        );
        assert!(
            !body.contains("fleet-hash.sh combo \"$B\""),
            "{job} must not run fleet-hash.sh per combo — the table is computed once per release"
        );
    }
}

/// The same rule for the per-task COMBO merge, which #525 fixed for `merge` but
/// not for its sibling: `merge-pertask-combos` read `.items[]` off the
/// `pertask_combo_shards` output, which carries only `[{idx}]`, so the loop ran
/// ZERO times, stitched no manifest list, and still exited 0 — every per-task
/// combo stayed amd64-only under a `:TAG` that still pointed at a months-old
/// digest, while the job reported success. A `fails == 0` check cannot catch
/// that (nothing failed; nothing ran), so the job must also assert it attempted
/// the whole work list and read the registry back (delivery/RULES.md:14, :17).
#[test]
fn merge_pertask_combos_stitches_from_the_shards_artifact() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let job = wf
        .split("\n  merge-pertask-combos:\n")
        .nth(1)
        .and_then(|s| s.split("\n  release-gate:").next())
        .expect("no `merge-pertask-combos` job in release-images.yml");
    assert!(
        !job.contains("SHARDS: ${{ needs.enumerate.outputs.pertask_combo_shards }}"),
        "merge-pertask-combos must not read combo items from the pertask_combo_shards \
         output — it carries only shard indices, so the merge loop runs zero times"
    );
    assert!(
        job.contains("artifact-ids: ${{ needs.enumerate.outputs.shards_artifact }}")
            && job.contains(".pertask_combo[] | select(.idx==$i).items")
            && job.contains("shards.json"),
        "merge-pertask-combos must download the shards artifact and read \
         `.pertask_combo[].items` from shards.json"
    );
    // One job per shard, like combos-pertask: a single job stitching every
    // per-task combo (thousands, x 2 variants, 3-10 s each) cannot finish
    // inside any job timeout, and a re-run starts over from the top.
    assert!(
        job.contains("shard: ${{ fromJson(needs.enumerate.outputs.pertask_combo_shards) }}")
            && job.contains("select(.idx==$i)"),
        "merge-pertask-combos must fan out one job per pertask_combo shard, each \
         stitching only its own shard's items"
    );
    // One failed shard out of ~200 must not leave every other combo unstitched: the
    // job ran on `success` only, was skipped six nights running, and left per-task
    // combo tags pointing at digests built before the edge existed. `merge` has run
    // on a partial build since it was written; this is the same rule. A shard that
    // hits its timeout reads `cancelled`, not `failure`: gated on success|failure,
    // 23 timed-out shards skipped the stitch for ~10,000 built combos (run
    // 45142936186), so `cancelled` must pass the gate too.
    let gate = job
        .lines()
        .find(|l| l.trim_start().starts_with("if: "))
        .expect("merge-pertask-combos has no `if:` gate");
    assert!(
        gate.contains("needs.combos-pertask.result == 'failure'")
            && gate.contains("needs.combos-pertask.result == 'cancelled'"),
        "merge-pertask-combos must stitch a PARTIAL build the way `merge` does — gating it on \
         the whole matrix going green (or on success|failure, which a timed-out shard's \
         `cancelled` misses) skips the merge for every combo that did build"
    );
    // Accepting `cancelled` under `always()` would also stitch after a person
    // cancels the run; `!cancelled()` is false only for a cancelled run, so the
    // timeout case still merges and a cancelled run stops.
    assert!(
        gate.contains("!cancelled()") && !gate.contains("always()"),
        "merge-pertask-combos must gate on `!cancelled()`, not `always()` — accepting a \
         `cancelled` matrix under `always()` keeps stitching :TAG after the run is cancelled"
    );
    assert!(
        job.contains("actions/checkout@"),
        "merge-pertask-combos runs containers/scripts/fleet-tag.sh, so it must check out \
         the repository"
    );
    assert!(
        job.contains("merged + skipped"),
        "merge-pertask-combos must assert it attempted every combo in the work list — a \
         zero-iteration run passes a `fails == 0` check vacuously (delivery/RULES.md:17)"
    );
    // Stitching both variants unconditionally re-pushed old swe-bench -standalone
    // bundles from their leftover per-arch tags every night.
    assert!(
        job.contains("STANDALONE: ${{ inputs.include_standalone || 'false' }}")
            && !job.contains(r#"for suffix in "" "-standalone""#),
        "merge-pertask-combos must stitch -standalone only when include_standalone built it"
    );
    // The read-back judges each :TAG against the arches it joined, never a
    // fixed pair: combos-pertask skips an arch its base lacks and expects the
    // merge to keep such a combo single-arch (deepswe and hwe-bench declare
    // `eval.platforms="linux/amd64"`), so requiring both arches failed every
    // shard that held one of them.
    assert!(
        job.contains("lacks [${missing}] after merge") && !job.contains("expected amd64,arm64"),
        "merge-pertask-combos must read each merged :TAG back and require the arches it \
         joined — a zero exit is not evidence (delivery/RULES.md:17) — and must not \
         demand both arches of a combo whose base has one"
    );
}

/// The Helm chart rides the same channel as every image (RULES.md principle 9):
/// a push to `main` publishes `charts/eval`, not only a version tag — publishing
/// it tag-only is what left the registry with no chart at all (#449, #440). A
/// chart's OCI tag IS its SemVer, so the rolling channel is `Chart.yaml`'s
/// version; the publish must therefore also refuse a version that is already
/// released, and confirm the artifact landed (delivery/RULES.md:16, :17).
#[test]
fn the_chart_publishes_on_the_continuous_channel() {
    // The channel moved out of release-images.yml, where it waited behind a full
    // fleet build for work that is `helm package` + `helm push`. What the channel
    // must still guarantee is unchanged, so assert it wherever it now lives.
    let wf = fs::read_to_string(repo_root().join(".github/workflows/publish-chart.yml"))
        .expect("read .github/workflows/publish-chart.yml");
    // Both channels run the same composite action, so what the publish *does* is
    // asserted there and what each workflow does is asserted on the workflow.
    let act = fs::read_to_string(repo_root().join(".github/actions/publish-chart/action.yml"))
        .expect("read .github/actions/publish-chart/action.yml");

    assert!(
        wf.contains("branches: [main]"),
        "the chart must publish on a default-branch push, or the channel is not \
         continuous"
    );
    // The key at job indentation, not the word: the header explains the coupling
    // this replaced, and a substring check matched its own prose.
    assert!(
        !wf.contains("\n    needs:"),
        "the publish must not wait on another job — it is package + push"
    );
    assert!(
        act.contains("containers/benchmarks/_chart/Chart.yaml"),
        "the publish must read its version from Chart.yaml — a chart's OCI tag is \
         its SemVer, so there is no literal `latest` to package"
    );
    assert!(
        act.contains("gh release view") && act.contains("::error::"),
        "the publish must refuse a version whose release is already out, or every \
         main push overwrites a released chart"
    );
    assert!(
        act.contains("helm show chart"),
        "the publish must read the chart back from the registry (delivery/RULES.md:17)"
    );

    assert!(
        wf.contains("./.github/actions/publish-chart"),
        "the continuous channel must run the shared action, not its own copy of \
         the publish"
    );

    // …and the versioned channel stays where its CVE gate is.
    let rel = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let job = rel
        .split("\n  chart:\n")
        .nth(1)
        .and_then(|s| s.split("\n  report:").next())
        .expect("no `chart` job in release-images.yml");
    assert!(
        job.contains("release-gate.result == 'success'"),
        "a released chart must not publish before the CVE gate has passed"
    );
    assert!(
        job.contains("./.github/actions/publish-chart"),
        "the versioned channel must run the same action as the continuous one, or \
         the two publishes drift"
    );
}

/// Every image is published under its hash tag, and the alias only after it
/// (delivery/RULES.md:18–19): the three places a manifest list is stitched or
/// pushed — merge, merge-pertask-combos, combos — go through fleet-tag.sh, and
/// no dispatch knob rebuilds under an unchanged hash any more (rules 13, 19):
/// an upstream refresh is a lockfile commit, so it is a changed input.
#[test]
fn every_publish_goes_through_the_hash_tag() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    for (job, next) in [
        ("merge", "compose"),
        ("merge-pertask-combos", "release-gate"),
        ("combos", "combos-pertask"),
    ] {
        let body = wf
            .split(&format!("\n  {job}:\n"))
            .nth(1)
            .and_then(|s| s.split(&format!("\n  {next}:")).next())
            .unwrap_or_else(|| panic!("no `{job}` job in release-images.yml"));
        assert!(
            body.contains("fleet-tag.sh"),
            "`{job}` must publish through fleet-tag.sh so the hash tag exists before the alias \
             (delivery/RULES.md:18, :19)"
        );
    }
    assert!(
        !wf.contains("force_rebuild") && !wf.contains("rebuild_bases"),
        "no knob may rebuild under an unchanged hash — refresh containers/externals.tsv instead \
         (delivery/RULES.md:13, :19)"
    );
}

/// The `latest` channel is nightly (delivery/RULES.md:16): a schedule, not a
/// push, publishes from `main`, so a busy day of merges is one incremental run
/// instead of a queue of superseded ones, and the channel predicate keys on
/// that schedule. A dispatch can name exact task ids (`tasks=`) and fails loud
/// when none match — a machine selection never passes vacuously
/// (verification/RULES.md:15).
#[test]
fn the_channel_publishes_nightly() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let on = wf
        .split("\non:\n")
        .nth(1)
        .and_then(|s| s.split("\nconcurrency:").next())
        .expect("no `on:` block in release-images.yml");
    assert!(
        on.contains("schedule:") && on.contains("- cron: '17 1 * * *'"),
        "the channel must publish on a nightly schedule (delivery/RULES.md:16)"
    );
    assert!(
        !on.contains("branches:"),
        "a branch push must not publish the channel — the nightly does; per-push \
         runs superseded each other faster than the fleet could publish"
    );
    assert!(
        wf.contains("IS_CHANNEL: ${{ github.event_name == 'schedule' }}")
            && !wf.contains("IS_MAIN_PUSH"),
        "the incremental (stale-set) path must key on the schedule, not on a push"
    );
    let enumerate = wf
        .split("\n  enumerate:\n")
        .nth(1)
        .and_then(|s| s.split("\n  build:").next())
        .expect("no `enumerate` job in release-images.yml");
    assert!(
        enumerate.contains("TASKS: ${{ inputs.tasks }}")
            && enumerate.contains("tasks= matched no task id"),
        "a dispatch must be able to name exact task ids, and fail loud when none match"
    );
}

/// A dispatch is a developer's own lane: it must start immediately and never
/// queue behind the nightly or another dispatch — one shared concurrency group
/// serialized every run on `main`, and since only one run may wait per group,
/// a second dispatch silently evicted the first. Tag and nightly runs keep
/// serializing per ref.
#[test]
fn a_dispatch_runs_in_its_own_lane() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    assert!(
        wf.contains(
            "group: fleet-release-${{ github.event_name == 'workflow_dispatch' && github.run_id || github.ref }}"
        ),
        "a workflow_dispatch must get a per-run concurrency group, or it waits for the nightly \
         and evicts other pending dispatches"
    );
}

/// A combo job that rebinds `TAG` (the per-task one does, to `$TAG-$ARCH`, so
/// the combo it PUSHES carries a per-arch tag) MUST pin every base image ref
/// back to the unrebound tag. `combination.docker-bake.hcl` derives each base
/// default from `${TAG}` too, so left alone they resolve to per-arch tags
/// (`core/edge:latest-amd64`) rather than the merged multi-arch manifest — which
/// bakes a wrong-arch or stale base into the combo. #559 shipped per-task evals
/// whose `/opt/edge` came from whichever matrix leg pushed last, and those
/// benchmarks recorded no LLM calls at all; `BENCHMARK_IMAGE`/`AGENT_IMAGE` were
/// already pinned, every other `*_IMAGE` was not.
///
/// Both halves are derived: the required refs from the HCL's `${TAG}`-shaped
/// defaults, and the jobs to check from which ones bake the combination file and
/// rebind `TAG`. So a base added to the HCL, or a combo job that starts
/// rebinding `TAG` (the shared `combos` job does not today), is held to this
/// without editing the test.
#[test]
fn a_tag_rebinding_combo_job_pins_every_base_to_the_multi_arch_tag() {
    let hcl = fs::read_to_string(repo_root().join("containers/core/combination.docker-bake.hcl"))
        .expect("read containers/core/combination.docker-bake.hcl");
    // variable "X_IMAGE" { default = "${REGISTRY}/<dir>:${TAG}" } — a ${TAG}-derived
    // default is exactly what a TAG rebinding corrupts.
    let derived: Vec<(String, String)> = hcl
        .lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("variable \"")?;
            let (var, rest) = rest.split_once('"')?;
            let (_, rest) = rest.split_once("\"${REGISTRY}/")?;
            let (dir, _) = rest.split_once(":${TAG}\"")?;
            Some((var.to_string(), dir.to_string()))
        })
        .collect();
    assert!(
        derived.iter().any(|(v, _)| v == "EDGE_IMAGE"),
        "combination.docker-bake.hcl must default EDGE_IMAGE from ${{TAG}} — the pins \
         this test demands are derived from those defaults"
    );

    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    // Split into jobs: a job header is a `  <name>:` line at two-space indent.
    let is_header = |l: &str| {
        l.strip_prefix("  ")
            .and_then(|r| r.strip_suffix(':'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || c == '-'))
    };
    let mut jobs: Vec<(String, String)> = Vec::new();
    for line in wf.lines().skip_while(|l| !l.starts_with("jobs:")) {
        if is_header(line) {
            jobs.push((line.trim().trim_end_matches(':').to_string(), String::new()));
        } else if let Some(last) = jobs.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }
    let combo_jobs: Vec<&(String, String)> = jobs
        .iter()
        .filter(|(_, body)| {
            body.contains("core/combination.docker-bake.hcl") && body.contains("export TAG=")
        })
        .collect();
    assert!(
        combo_jobs.iter().any(|(n, _)| n == "combos-pertask"),
        "expected `combos-pertask` to bake the combination file with a rebound TAG; \
         if that job stopped rebinding TAG the pins are moot and this check should be \
         retired with it (jobs seen: {:?})",
        jobs.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );

    for (name, body) in &combo_jobs {
        // The unrebound tag is saved before the rebinding; require the name the
        // per-task job already uses, so the pin below is unambiguous.
        assert!(
            body.contains("ORIG_TAG=\"$TAG\""),
            "{name} rebinds TAG; it must first save the original as ORIG_TAG so the \
             base refs below can be pinned to it"
        );
        let missing: Vec<&String> = derived
            .iter()
            .filter(|(var, dir)| {
                // The edge and the standalone gateway are pinned to their hash
                // tags, not $ORIG_TAG: :TAG can be re-aliased under a running
                // release, or left on an old image by a failed build (#837); a
                // hash tag cannot.
                let pin = if var == "EDGE_IMAGE" {
                    format!(r#"export {var}="${{REGISTRY}}/{dir}:${{EDGE_HASH}}""#)
                } else if var == "MODEL_IMAGE" {
                    format!(r#"export {var}="${{REGISTRY}}/{dir}:${{HASH[{dir}]}}""#)
                } else {
                    format!(r#"export {var}="${{REGISTRY}}/{dir}:${{ORIG_TAG}}""#)
                };
                !body.contains(&pin)
            })
            .map(|(var, _)| var)
            .collect();
        assert!(
            missing.is_empty(),
            "{name} rebinds TAG, so these combination.docker-bake.hcl defaults resolve \
             to per-arch tags instead of the merged manifest and bake a stale/wrong-arch \
             base into the combo (#559) — pin each back to $ORIG_TAG explicitly \
             (BENCHMARK_IMAGE/AGENT_IMAGE go further, to their hash tags; #837): {missing:?}"
        );
    }
    // The shared combos job never rebinds TAG, so it is not in `combo_jobs` — but it
    // bakes the same file and must pull the same hash-pinned edge.
    let shared = jobs
        .iter()
        .find(|(n, _)| n == "combos")
        .expect("release-images.yml has a `combos` job");
    assert!(
        shared
            .1
            .contains(r#"export EDGE_IMAGE="${REGISTRY}/core/edge:${EDGE_HASH}""#)
            && shared
                .1
                .contains("EDGE_HASH: ${{ needs.enumerate.outputs.edge_hash }}"),
        "the `combos` job must pin EDGE_IMAGE to core/edge:${{EDGE_HASH}} from enumerate's \
         edge_hash output — pulled at :TAG, a concurrent run's re-alias swaps the edge \
         under the build (2026-09-23)"
    );
    eprintln!(
        "✓ {} TAG-rebinding combo job(s) pin all {} combo base refs to the multi-arch tag",
        combo_jobs.len(),
        derived.len()
    );
}

/// A combo is built FROM the parents its own input hash was computed from, and a
/// hash tag holds only images built from that hash's inputs (#837). Run
/// 46286851303 broke both: about 30 deepswe bases failed to build, `merge`
/// re-stitched their previous per-arch tags, and `combos-pertask` built their
/// combos on those old bases under the new hash, which every later run then kept
/// as fresh. So both combo jobs take `BENCHMARK_IMAGE`/`AGENT_IMAGE` from the
/// parents' hash tags (a parent that did not build has none, and the combo fails),
/// and both merges stitch only per-arch tags that record the expected hash.
#[test]
fn combos_build_from_their_parents_hash_tags() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let job = |name: &str, next: &str| -> String {
        wf.split(&format!("\n  {name}:\n"))
            .nth(1)
            .and_then(|s| s.split(&format!("\n  {next}:")).next())
            .unwrap_or_else(|| panic!("no `{name}` job in release-images.yml"))
            .to_string()
    };
    for (name, next) in [
        ("combos", "combos-pertask"),
        ("combos-pertask", "merge-pertask-combos"),
    ] {
        let body = job(name, next);
        assert!(
            body.contains(
                r#"bench_img="${REGISTRY}/$1:${HASH[$1]}"; agent_img="${REGISTRY}/$2:${HASH[$2]}""#
            ) && body.contains(r#"parents "benchmarks/"#)
                && body.contains(r#" "agents/${A}" || { fails=$((fails+1)); continue; }"#)
                && body.contains(r#"BENCHMARK_IMAGE="$bench_img" AGENT_IMAGE="$agent_img""#),
            "the `{name}` job must build each combo FROM its parents' hash tags (via \
             parents()), failing the combo when a parent is absent at its hash — never \
             from their :TAG, which a failed parent build leaves on the previous image (#837)"
        );
        assert!(
            !body.contains(r#"agent_img="${REGISTRY}/agents/${A}:"#)
                && !body.contains(r#"bench_img="${REGISTRY}/benchmarks/${B}:${TAG}""#)
                && !body.contains(r#"bench_img="${REGISTRY}/benchmarks/${eb}:${ORIG_TAG}""#),
            "the `{name}` job still takes a parent from its :TAG (#837)"
        );
    }
    let merge = job("merge", "compose");
    assert!(
        merge.contains(r#"EXPECT_HASH="$want" bash containers/scripts/fleet-tag.sh"#)
            && merge.contains(
                r#"echo "::error::no input-hash for ${ref#"${REGISTRY}"/} in hashes.tsv""#
            ),
        "`merge` must pass each image's expected hash to fleet-tag.sh, and fail an image \
         with none, so a per-arch tag a failed build left from an earlier run cannot join \
         the new hash tag (#837)"
    );
    // Both combo jobs take the standalone gateway from its hash tag too.
    for (name, next) in [
        ("combos", "combos-pertask"),
        ("combos-pertask", "merge-pertask-combos"),
    ] {
        assert!(
            job(name, next).contains(
                r#"export MODEL_IMAGE="${REGISTRY}/models/bifrost:${HASH[models/bifrost]}""#
            ),
            "the `{name}` job must pin MODEL_IMAGE to models/bifrost's hash tag: a failed \
             bifrost build leaves its :TAG on the old gateway (#837)"
        );
    }
    let stitch = job("merge-pertask-combos", "release-gate");
    assert!(
        stitch.contains("hashes.tsv") && stitch.contains(r#"[ "$got" = "$want" ]"#),
        "`merge-pertask-combos` must stitch only per-arch tags whose recorded hash is the \
         combo's expected one from hashes.tsv (#837)"
    );
    // fleet-tag.sh's own behaviour (EXPECT_HASH, exit 3, never shrinking a hash
    // tag) is exercised for real in tests/static/fleet_tag.rs.
}

/// GHCR refuses a repository path over 160 characters (a bare "bad request" on
/// the manifest push), so `enumerate` drops every combo whose
/// `<org>/evals/<benchmark>[-<task>]--<agent>` path is longer. A new task or
/// lineup agent that pushes another combo over the limit must be seen at review,
/// not discovered as a silent skip: the in-repo per-task lists (tasks.txt /
/// publish.txt; the upstream-listed benchmarks are read online) are checked
/// against the lineup, and the combos over the limit must be exactly these.
#[test]
fn combos_over_ghcrs_name_limit_are_dropped_and_known() {
    const LIMIT: usize = 160;
    let path = |org: &str, b: &str, task: &str, a: &str| {
        if task.is_empty() {
            format!("{org}/evals/{b}--{a}")
        } else {
            format!("{org}/evals/{b}-{}--{a}", task.to_lowercase())
        }
    };
    // The measure itself: 160 fits, 161 does not.
    assert_eq!(path("o", &"b".repeat(149), "", "a").len(), LIMIT);
    assert!(path("o", &"b".repeat(150), "", "a").len() > LIMIT);

    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let enumerate = wf
        .split("\n  enumerate:\n")
        .nth(1)
        .and_then(|s| s.split("\n  combos:").next())
        .expect("no `enumerate` job in release-images.yml");
    assert!(
        enumerate.contains("select(length > 160)") && enumerate.contains("| length) <= 160)]"),
        "`enumerate` must drop (and warn on) every combo whose name is over GHCR's 160 characters"
    );

    let org = wf
        .lines()
        .find_map(|l| l.trim().strip_prefix("REGISTRY: ghcr.io/"))
        .expect("no REGISTRY in release-images.yml");
    let lineup: Vec<&str> = wf
        .lines()
        .find_map(|l| l.trim().strip_prefix("COMBO_AGENTS=\""))
        .and_then(|r| r.strip_suffix('"'))
        .expect("no COMBO_AGENTS lineup in release-images.yml")
        .split_whitespace()
        .collect();
    let public = fs::read_to_string(repo_root().join("containers/PUBLIC_BENCHMARKS"))
        .expect("read containers/PUBLIC_BENCHMARKS");
    let public: Vec<&str> = public
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();

    // The `for B in <b>:<kind> ...; do` loops, each reading the next tasks.txt or publish.txt.
    let lines: Vec<&str> = enumerate.lines().collect();
    let mut over = std::collections::BTreeSet::new();
    let mut loops = 0;
    for (i, l) in lines.iter().enumerate() {
        let Some(list) = l
            .trim()
            .strip_prefix("for B in ")
            .and_then(|r| r.strip_suffix("; do"))
        else {
            continue;
        };
        let Some(file) = lines[i + 1..(i + 4).min(lines.len())].iter().find_map(|n| {
            ["tasks.txt", "publish.txt"]
                .into_iter()
                .find(|f| n.contains(f))
        }) else {
            continue;
        };
        loops += 1;
        for b in list
            .split_whitespace()
            .filter_map(|bk| bk.split(':').next())
        {
            if !public.contains(&b) {
                continue;
            }
            let ids =
                fs::read_to_string(repo_root().join(format!("containers/benchmarks/{b}/{file}")))
                    .unwrap_or_default();
            for t in ids.lines().filter(|t| !t.is_empty() && !t.starts_with('#')) {
                for a in &lineup {
                    let p = path(org, b, t, a);
                    if p.len() > LIMIT {
                        over.insert(p);
                    }
                }
            }
        }
    }
    assert!(
        loops >= 2,
        "found no per-task task-list loops in `enumerate`"
    );
    let known: std::collections::BTreeSet<String> = [
        "instance_qutebrowser__qutebrowser-01d1d1494411380d97cac14614a829d3a69cecaf-v2ef375ac784985212b1805e1d0431dc8f1b3c171",
        "instance_qutebrowser__qutebrowser-e57b6e0eeeb656eb2c84d6547d5a0a7333ecee85-v2ef375ac784985212b1805e1d0431dc8f1b3c171",
    ]
    .iter()
    .map(|t| path(org, "swe-bench-pro", t, "mini-swe-agent"))
    .collect();
    assert_eq!(
        over, known,
        "the combos over GHCR's {LIMIT}-character limit changed. A new one is never \
         built: shorten its task or agent name, or add it here to accept the skip"
    );
}

/// Every label probe in `release-images.yml` MUST key off a LABEL line, never a
/// bare substring. Classification decides what gets built: the combo enumerator
/// pairs a native-harness benchmark with `native` *instead of* the agent lineup
/// (benchmarks/RULES.md 12b), and the per-task probes route a benchmark down a
/// different build path entirely. A substring search also matches prose, so a
/// Dockerfile that merely *mentions* a label in a comment is misclassified — and
/// the run still reports success, having quietly built the wrong image.
///
/// Regression: `zerobench-agentic` documents in a comment that it is NOT the
/// native variant; that mention classified it as native, so it was published as
/// `evals/zerobench-agentic--native` and its real `--claude-code` combo was
/// never built. `cli/src/benchmark.rs::is_native` and `fleet-index.py::native`
/// already anchor on `LABEL `; this keeps the workflow's shell agreeing with them.
#[test]
fn workflow_label_probes_anchor_on_the_label_line() {
    let wf = fs::read_to_string(repo_root().join(".github/workflows/release-images.yml"))
        .expect("read .github/workflows/release-images.yml");
    let mut unanchored = Vec::new();
    for (n, line) in wf.lines().enumerate() {
        let t = line.trim_start();
        // Only the probes: a `grep` for an eval.benchmark.* label value.
        if !t.starts_with("grep") && !t.contains("=$(grep") {
            continue;
        }
        if !t.contains("eval.benchmark.") && !t.contains(r"eval\.benchmark\.") {
            continue;
        }
        if !t.contains(r#"="#) {
            continue;
        }
        // Anchored means: the pattern requires a LABEL line.
        if !t.contains("LABEL") {
            unanchored.push(format!("  line {}: {}", n + 1, t));
        }
    }
    assert!(
        unanchored.is_empty(),
        "release-images.yml classifies benchmarks with an unanchored label grep — \
         a comment mentioning the label is enough to misclassify, silently building \
         the wrong image. Require a LABEL line, as cli/src/benchmark.rs does:\n{}",
        unanchored.join("\n")
    );
}

/// The idle bound (benchmarks/RULES.md 14a, 14b) reaches run-agent from every launch
/// surface, with one default: a surface that drops it, or sets its own default,
/// runs with a different bound than the rules say, and nothing else notices.
#[test]
fn the_idle_bound_reaches_every_surface_with_one_default() {
    let read =
        |p: &str| fs::read_to_string(repo_root().join(p)).unwrap_or_else(|_| panic!("missing {p}"));
    assert!(
        read("containers/core/runner/run")
            .contains(r#"IDLE_TIMEOUT="${IDLE_TIMEOUT:-${EVAL_IDLE_TIMEOUT:-1800}}""#),
        "run must map EVAL_IDLE_TIMEOUT onto IDLE_TIMEOUT, 1800 when unset"
    );
    assert!(
        read("containers/core/runner/run-agent").contains("idle=$(( 10#${IDLE_TIMEOUT:-1800} ))"),
        "run-agent's own default must be run's, 1800"
    );
    let job = read("containers/benchmarks/_chart/templates/job.yaml");
    assert!(
        job.contains("EVAL_IDLE_TIMEOUT") && job.contains(r#"(ne (toString $v.idleTimeout) "")"#),
        "the chart must set EVAL_IDLE_TIMEOUT only when idleTimeout is set, and keep \"0\" \
         (off), which `with` would drop"
    );
    assert!(
        read("containers/benchmarks/_chart/values.yaml").contains("idleTimeout: \"\""),
        "values.yaml must leave idleTimeout empty, so the Job adds nothing and run's default \
         applies"
    );
    let cli = read("cli/src/run.rs");
    assert!(
        cli.contains("EVAL_IDLE_TIMEOUT") && cli.contains("idleTimeout={i}"),
        "--idle-timeout must reach both the container (EVAL_IDLE_TIMEOUT) and the chart \
         (idleTimeout)"
    );
    assert!(
        read("containers/compose/runner.yaml").contains("EVAL_IDLE_TIMEOUT:"),
        "compose must pass EVAL_IDLE_TIMEOUT through when the shell sets it"
    );
    assert!(
        read("docs/reference/env-vars.md").contains("| `EVAL_IDLE_TIMEOUT` |")
            && read("docs/reference/cli.md").contains("--idle-timeout"),
        "EVAL_IDLE_TIMEOUT and --idle-timeout must be documented"
    );
}

/// Grading is bounded the same way on both paths (benchmarks/RULES.md 14h):
/// `run` and process-compose.yaml both run /grade.sh through run-verifier, and
/// the combined image ships it.
#[test]
fn grading_goes_through_run_verifier_on_both_paths() {
    let read =
        |p: &str| fs::read_to_string(repo_root().join(p)).unwrap_or_else(|_| panic!("missing {p}"));
    let run = read("containers/core/runner/run");
    assert!(
        run.contains("/usr/local/bin/run-verifier") && !run.contains("bash /grade.sh"),
        "run must grade through run-verifier, not bash /grade.sh"
    );
    let pc = read("containers/core/runner/process-compose.yaml");
    assert!(
        pc.contains("command: /usr/local/bin/run-verifier")
            && !pc.contains("command: bash /grade.sh"),
        "process-compose.yaml's verifier must run run-verifier"
    );
    let image = read("containers/core/combination.Dockerfile");
    for script in ["run-verifier", "proc-record"] {
        assert!(
            image.contains(&format!("runner/{script}"))
                && image.contains(&format!("/usr/local/bin/{script} \\")),
            "combination.Dockerfile must install and chmod {script}"
        );
    }
}

/// A benchmark that bounds its grading leaves room to write the result before
/// the pod deadline (benchmarks/RULES.md 14n): its chart run's pod deadline is
/// at least 300 s past its EVAL_TIMEOUT plus its VERIFIER_TIMEOUT. The limit is
/// in the benchmark's Dockerfile and the deadline in its preset (or the chart's
/// default), so nothing else ties the two together.
#[test]
fn a_grading_limit_leaves_room_before_the_pod_deadline() {
    let root = repo_root().join("containers/benchmarks");
    let read = |p: PathBuf| fs::read_to_string(p).unwrap_or_default();
    // A top-level `key: value` of a chart values file, quotes and all.
    let top = |yaml: &str, key: &str| -> Option<u64> {
        let v = yaml
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{key}:")))?;
        v.trim().trim_matches(['\'', '"']).parse().ok()
    };
    let defaults = read(root.join("_chart/values.yaml"));
    let mut checked = 0;
    for dir in fs::read_dir(&root).unwrap().flatten().map(|e| e.path()) {
        let Some(limit) = read(dir.join("Dockerfile"))
            .lines()
            .find_map(|l| {
                l.trim()
                    .strip_prefix("ENV VERIFIER_TIMEOUT=")?
                    .parse::<u64>()
                    .ok()
            })
            .filter(|&l| l > 0)
        else {
            continue;
        };
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let preset = read(root.join(format!("_chart/presets/{name}.yaml")));
        let get = |k: &str| top(&preset, k).or_else(|| top(&defaults, k)).unwrap_or(0);
        let deadline =
            top(&preset, "activeDeadlineSeconds").unwrap_or(get("timeout") + get("deadlineGrace"));
        assert!(
            deadline >= get("timeout") + limit + 300,
            "{name}: pod deadline {deadline} s leaves under 300 s past its timeout plus \
             VERIFIER_TIMEOUT {limit} s — raise deadlineGrace in _chart/presets/{name}.yaml"
        );
        checked += 1;
    }
    assert!(
        checked > 0,
        "no benchmark sets VERIFIER_TIMEOUT — deepswe did"
    );
}
