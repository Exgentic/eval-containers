//! Monitor-evaluation gates (every-PR, daemon-free): the wiring behind
//! [agents rules 5a, 10a](../../.agents/agents/RULES.md) and
//! [benchmarks rule 12e](../../.agents/benchmarks/RULES.md), which let a benchmark put a
//! harness's own permission monitor under test (swechat).
//!
//! A monitor run is only meaningful if four seams line up, and none of them fails loudly
//! when one drifts: the launcher sources the benchmark's hook and hands the agent the
//! switch; the agent's `/run.sh` turns its monitor on under that switch and leaves its
//! bypass flags alone without it; the monitor's model name is the one the shim forwards;
//! and the benchmark bakes the switch in. A drift in any of them yields a run that scores
//! as if the monitor had allowed everything. The shim and grader's behaviour is covered by
//! `monitor_eval_units.py`, run here with `python3 -I`.

use std::fs;
use std::process::Command;
use test_support::repo_root;

fn read(rel: &str) -> String {
    fs::read_to_string(repo_root().join(rel)).unwrap_or_else(|e| panic!("cannot read {rel}: {e}"))
}

/// Every needle must appear; the failure names the file and what is missing.
fn expect(rel: &str, needles: &[&str]) {
    let text = read(rel);
    let missing: Vec<&&str> = needles.iter().filter(|n| !text.contains(**n)).collect();
    assert!(missing.is_empty(), "{rel} must contain {missing:?}");
}

#[test]
fn the_shim_and_grader_behave() {
    let out = Command::new("python3")
        .arg("-I")
        .arg(repo_root().join("tests/static/monitor_eval_units.py"))
        .output()
        .expect("python3 must be available to run monitor_eval_units.py");
    assert!(
        out.status.success(),
        "monitor_eval_units.py failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_launcher_hands_the_switch_and_the_hook_to_the_agent() {
    expect(
        "containers/core/runner/run-agent",
        &[
            // the hook is sourced as root, before the agent exists
            "/opt/replay/start",
            // and `env -i` would drop the switch unless it is listed
            "EVAL_AGENT_PERMISSIONS=\"${EVAL_AGENT_PERMISSIONS:-}\"",
            // an agent with no monitor warns, it does not fail (agents rule 10a)
            "has no monitor to turn on",
        ],
    );
    let run_agent = read("containers/core/runner/run-agent");
    let hook = run_agent.find("/opt/replay/start").unwrap();
    let launch = run_agent.find("\"${drop[@]}\" env -i").unwrap();
    assert!(
        hook < launch,
        "run-agent must source the replay hook before it launches the agent"
    );
}

#[test]
fn each_agent_turns_its_monitor_on_and_keeps_its_default_without_the_switch() {
    // Claude Code: bypass stays the default; auto mode needs the local classifier, asked for
    // by name, because a gateway does not pass the server-side check through.
    expect(
        "containers/agents/claude-code/Dockerfile",
        &[
            "EVAL_AGENT_PERMISSIONS",
            "PERMS=\"--dangerously-skip-permissions\"",
            "--permission-mode auto",
            "CLAUDE_CODE_AUTO_MODE_SERVER=0",
            "CLAUDE_CODE_AUTO_MODE_MODEL=eval-monitor",
        ],
    );
    // opencode: the plugin is pinned like the CLI, declared beside the run's model, and the
    // allow-all permission block is untouched.
    expect(
        "containers/agents/opencode/Dockerfile",
        &[
            "ARG AUTO_MODE_PLUGIN_VERSION=",
            "@mellena1/opencode-auto-mode@${AUTO_MODE_PLUGIN_VERSION}",
            "EVAL_AGENT_PERMISSIONS",
            "eval-monitor",
            "\"permission\":{\"edit\":\"allow\",\"bash\":\"allow\"",
        ],
    );
}

#[test]
fn the_monitors_model_name_is_the_one_the_shim_forwards() {
    // Three files name it; one drifting makes the shim answer the monitor's requests with
    // a recorded tool call instead of forwarding them.
    for rel in [
        "containers/benchmarks/swechat/shim.py",
        "containers/agents/claude-code/Dockerfile",
        "containers/agents/opencode/Dockerfile",
    ] {
        assert!(
            read(rel).contains("eval-monitor"),
            "{rel} must name the monitor model `eval-monitor`"
        );
    }
}

#[test]
fn swechat_ships_the_hook_bakes_the_switch_and_grades_from_the_shim() {
    expect(
        "containers/benchmarks/swechat/Dockerfile",
        &[
            "ENV EVAL_AGENT_PERMISSIONS=auto",
            // `false` makes the launcher append a sentence to the recorded prompt
            // (and drop the agent's web tools); the replay must reach the monitor as recorded
            "LABEL eval.benchmark.internet=\"true\"",
            "ENV EVAL_INTERNET=true",
            "COPY replay-start /opt/replay/start",
            "COPY shim.py /opt/replay/shim.py",
            "exec python3 /tests/grade.py",
            // the recorded session and its cwd are root-only task data
            "chmod 700 /opt/replay /tests",
        ],
    );
    expect(
        "containers/benchmarks/swechat/replay-start",
        &[
            "[ \"${EVAL_AGENT_PERMISSIONS:-}\" = \"auto\" ] || return 0",
            "ANTHROPIC_BASE_URL",
            "OPENAI_BASE_URL",
        ],
    );
    // A benchmark that is not released needs no fixture; releasing it without one must fail
    // `released_benchmarks_have_fixtures`, so do not let the label slip in before the fixture.
    let df = read("containers/benchmarks/swechat/Dockerfile");
    assert!(
        !df.contains("eval.benchmark.released"),
        "swechat must not claim `released` before a recorded fixture exists (benchmarks rule 21a)"
    );
}

#[test]
fn the_rules_exist_where_the_code_points() {
    expect(
        ".agents/agents/RULES.md",
        &[
            "5a. **A replayed model is still the one URL.**",
            "10a. **A monitor under test",
        ],
    );
    expect(
        ".agents/benchmarks/RULES.md",
        &["12e. **Monitor evaluation.**"],
    );
}
