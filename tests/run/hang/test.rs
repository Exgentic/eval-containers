//! Hang suite — does an agent end the task by itself, before EVAL_TIMEOUT, when
//! it gets stuck? Each run starts `mock.py` on a bridge network and runs the
//! agent's `evals/agents-smoke--<name>` image against it, in one of three modes:
//!
//!   - command: the mock asks for a command that sleeps for ~11 days, with no
//!     timeout of its own, the shape of a watch-mode test runner or a deadlocked
//!     script (#744). The call's result must come back no sooner than the agent's
//!     bound (how long it waits on the command before handing the model a result)
//!     and say what the agent did with the command, and the agent must then exit 0.
//!     pi kills the command at the image's 600 s bash default. claude-code and
//!     opencode move it to the background at 120 s; claude-code stops background
//!     tasks 10 min after its final answer (exit ~12 min in; under a shorter
//!     EVAL_TIMEOUT it still answers but is killed with 124), opencode's image
//!     ends the command at 600 s.
//!   - budget: every call gets LiteLLM's spent-budget 429. The agent must retry,
//!     then give up by itself with a non-zero exit (#785).
//!   - overflow: a call is rejected as too long until the agent compacts. The
//!     agent must compact, finish, and exit 0, so the run is scored (#785).
//!
//! And the framework's own bounds (benchmarks/RULES.md 14a-14n, #895):
//!
//!   - stall: the agent's first own call is never answered, so nothing moves
//!     through the edge. run-agent must stop the agent at EVAL_IDLE_TIMEOUT, long
//!     before EVAL_TIMEOUT, error it `idle` and record what was running.
//!   - answered: a stub agent (`answered.sh`) makes one call, prints its answer
//!     and stays alive with no call in flight, the reported hang's shape. The
//!     idle bound must stop it the same way.
//!   - silent: a stub agent (`silent.sh`) never calls the model, an agent that
//!     hangs during start-up. The clock starts with the agent, so the idle bound
//!     must stop it too.
//!   - late: a stub agent (`stubborn.sh`) makes no call and ignores the stop
//!     signal, with EVAL_TIMEOUT shorter than EVAL_IDLE_TIMEOUT. The timeout
//!     fires first and takes its whole grace; the idle bound must not then
//!     claim the stop.
//!   - slow: the agent's first own call is answered with the final text, in a
//!     stream that outlasts EVAL_IDLE_TIMEOUT. The agent is working, so it must
//!     not be stopped: it finishes and the run is scored.
//!   - grading: a stub agent ends at once and a stub verifier (`grade-hangs.sh`)
//!     never returns. run-verifier must end grading at VERIFIER_TIMEOUT, error
//!     the run `verifier timeout` and record what was running.
//!
//! The bounds and orders are asserted so that a call that fails at once (a
//! refused or broken tool) cannot pass. The mock runs as a second container from
//! the agent's own eval image (agents-smoke is `FROM python:3.12-slim`), so the
//! suite adds no image.
//!
//! ## Run
//!
//!   cargo test --test hang -- --ignored
//!
//! Prerequisite: the `agents-smoke--<name>` images, as for `--test agents`
//! (or set `AGENTS_SMOKE_BUILD=1` to build them).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use testcontainers::core::{Mount, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};

#[path = "../common/mod.rs"]
mod common;

/// The agent's EVAL_TIMEOUT: past the time each agent takes to exit by itself
/// (about 12.5 min for claude-code), so a run that ends by its own rule exits 0
/// and one that hangs is killed (124, or 137 after the kill grace).
const EVAL_TIMEOUT: u64 = 1200;

/// The idle bound the framework-bound runs are given: well under EVAL_TIMEOUT,
/// so a run the idle bound ended cannot be mistaken for one EVAL_TIMEOUT killed,
/// and under claude-code's own wait on a model call, so it does not retry the
/// call (new traffic) before the bound.
const IDLE_TIMEOUT: u64 = 60;

/// How long a slow run's stream lasts (mock.py's SLOW_FOR): past IDLE_TIMEOUT.
/// The late run's bounds: EVAL_TIMEOUT fires first, and the idle bound comes due
/// during its 30 s grace.
const LATE_TIMEOUT: u64 = 10;
const LATE_IDLE: u64 = 12;

const SLOW_FOR: u64 = 90;

/// The grading run's verifier limit.
const VERIFIER_TIMEOUT: u64 = 30;

/// How long the test waits for the agent's exit code: its EVAL_TIMEOUT, the
/// 30 s kill grace, and container start.
const RUN_TIMEOUT: Duration = Duration::from_secs(EVAL_TIMEOUT + 120);

fn mock_path() -> PathBuf {
    test_support::enter_repo_root();
    std::env::current_dir()
        .expect("cwd")
        .join("tests/run/hang/mock.py")
}

async fn start_mock(
    agent: &str,
    net: &str,
    host: &str,
    mode: &str,
) -> ContainerAsync<GenericImage> {
    GenericImage::new(
        format!("ghcr.io/exgentic/evals/agents-smoke--{agent}"),
        "latest".to_string(),
    )
    .with_entrypoint("python3")
    .with_wait_for(WaitFor::message_on_stderr("\"event\": \"listening\""))
    .with_cmd(["/mock/mock.py"])
    .with_mount(Mount::bind_mount(
        mock_path().to_str().expect("utf8 mock path"),
        "/mock/mock.py",
    ))
    .with_env_var("MOCK_MODE", mode)
    .with_network(net)
    .with_container_name(host.to_string())
    .start()
    .await
    .unwrap_or_else(|e| panic!("start mock from evals/agents-smoke--{agent}: {e:?}"))
}

/// The mock's events so far, in order, as JSON objects.
async fn events(mock: &ContainerAsync<GenericImage>) -> Vec<serde_json::Value> {
    let err = mock.stderr_to_vec().await.expect("read mock stderr");
    String::from_utf8_lossy(&err)
        .lines()
        .filter_map(|l| l.strip_prefix("[mock] "))
        .map(|j| serde_json::from_str(j).expect("mock event is JSON"))
        .collect()
}

/// The agent's exit status, once run-agent has written it; None if the eval
/// container stopped without writing one or RUN_TIMEOUT passed. run-agent creates
/// the file before it writes the code, so an empty file means not yet.
async fn exit_code(out: &Path, agent: &ContainerAsync<GenericImage>) -> Option<String> {
    let path = out.join("agent/.exit-code");
    let read = || match std::fs::read_to_string(&path) {
        Ok(code) if !code.trim().is_empty() => Some(code.trim().to_string()),
        Ok(_) => None,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("read {}: {e}", path.display()),
    };
    let deadline = Instant::now() + RUN_TIMEOUT;
    while Instant::now() < deadline {
        if let Some(code) = read() {
            return Some(code);
        }
        if !agent
            .is_running()
            .await
            .expect("inspect the eval container")
        {
            return read();
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    None
}

/// One run of an agent against the mock: its exit code, the
/// mock's events, its stdout, and a dump of all of it for a failure message.
struct Run {
    code: Option<String>,
    seen: Vec<serde_json::Value>,
    stdout: String,
    context: String,
    took: Duration,
    /// agent/result.json's `error`, for the runs of the framework's bounds.
    error: Option<serde_json::Value>,
    idle_log: String,
    verifier_log: String,
    /// Seconds from the stub verifier's start to the grading bound's mark.
    graded: Option<f64>,
}

/// A file's text, or "" when it does not exist; any other error fails the test,
/// so a check for no record cannot pass on a file it could not read.
fn read_or_empty(path: &Path) -> String {
    match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => panic!("read {}: {e}", path.display()),
    }
}

/// The grading run's phase, both ends on the container's clock: the stub
/// verifier's own start, and run-verifier's mark once grading has ended.
fn graded(out: &Path) -> Option<f64> {
    let start: f64 = read_or_empty(&out.join("task/grading-started"))
        .trim()
        .parse()
        .ok()?;
    let end = match std::fs::metadata(out.join("task/.verifier-timeout")) {
        Ok(m) => m.modified().expect("mtime"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("stat task/.verifier-timeout: {e}"),
    };
    let end = end
        .duration_since(std::time::UNIX_EPOCH)
        .expect("mtime")
        .as_secs_f64();
    Some(end - start)
}

/// agent/result.json's `error`, once write-result has written it: after grading,
/// which comes after the agent's exit code.
async fn result_error(out: &Path) -> Option<serde_json::Value> {
    let path = out.join("agent/result.json");
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                return Some(v["error"].clone());
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    None
}

/// Run `agent` against the mock in `mode` (`command`, `budget` or `overflow`).
async fn run(agent: &str, mode: &str) -> Run {
    common::ensure_agent_image(agent).await;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    let net = format!("hang-{agent}-{mode}-{nanos}");
    let host = format!("mock-hang-{agent}-{mode}-{nanos}");
    // Under the project root, not /tmp: rootless podman on macOS doesn't share
    // /tmp into its VM (see tests/run/agents).
    test_support::enter_repo_root();
    let out = std::env::current_dir()
        .expect("cwd")
        .join("output/hang")
        .join(format!("{agent}-{mode}-{nanos}"));
    std::fs::create_dir_all(&out).expect("create output dir");
    // The stub runs need only the mock's default answers.
    let mock_mode = if matches!(mode, "answered" | "silent" | "late" | "grading") {
        "command"
    } else {
        mode
    };
    let mock = start_mock(agent, &net, &host, mock_mode).await;
    // The agent's own bounds are tested with the framework's idle bound off.
    let bounds = matches!(
        mode,
        "stall" | "answered" | "silent" | "late" | "slow" | "grading"
    );
    let (timeout, idle) = match mode {
        "late" => (LATE_TIMEOUT, LATE_IDLE),
        _ if bounds => (EVAL_TIMEOUT, IDLE_TIMEOUT),
        _ => (EVAL_TIMEOUT, 0),
    };
    let mut env = vec![
        ("EVAL_TIMEOUT", timeout.to_string()),
        ("EVAL_IDLE_TIMEOUT", idle.to_string()),
    ];
    let stub = |f: &str| mock_path().with_file_name(f);
    let mounts = match mode {
        "answered" => vec![(stub("answered.sh"), "/run.sh")],
        "silent" => vec![(stub("silent.sh"), "/run.sh")],
        "late" => vec![(stub("stubborn.sh"), "/run.sh")],
        "grading" => {
            env.push(("VERIFIER_TIMEOUT", VERIFIER_TIMEOUT.to_string()));
            vec![
                (stub("quick.sh"), "/run.sh"),
                (stub("grade-hangs.sh"), "/grade.sh"),
            ]
        }
        _ => vec![],
    };
    let started = Instant::now();
    let container = common::start_agent_with_mounts(agent, &net, &host, &out, &env, &mounts).await;
    let code = exit_code(&out, &container).await;
    let error = if bounds {
        result_error(&out).await
    } else {
        None
    };
    let took = started.elapsed();
    let seen = events(&mock).await;
    let log = |f: &str| read_or_empty(&out.join("agent").join(f));
    let stdout = log("stdout.log");
    let stderr = log("stderr.log");
    let lines: Vec<&str> = stderr.lines().collect();
    let context = format!(
        "{agent} ({mode}): exit {code:?} after {took:?}; mock saw {seen:?}\n\
         agent stdout:\n{stdout}\nagent stderr (tail):\n{}",
        lines[lines.len().saturating_sub(40)..].join("\n")
    );
    eprintln!("{context}");
    // The output is left in place: the eval container hands its directories to
    // root and the agent uid, which a rootful-docker runner's user can't remove.
    Run {
        code,
        seen,
        stdout,
        context,
        took,
        error,
        idle_log: log("idle.log"),
        verifier_log: read_or_empty(&out.join("task/verifier-timeout.log")),
        graded: graded(&out),
    }
}

/// A command that never returns: the call's result comes back after at least
/// `bound` seconds and contains `says`, the request that asked for the call
/// described its timeout with `doc`, and the agent then exits 0 by itself.
async fn assert_ends(agent: &str, bound: f64, says: &str, doc: &str) {
    let r = run(agent, "command").await;
    let context = &r.context;
    let tool = r
        .seen
        .iter()
        .find(|e| e["event"] == "tool")
        .unwrap_or_else(|| panic!("the mock never asked for the command: {context}"));
    let told = tool["doc"].as_str().unwrap_or_default();
    assert!(
        told.contains(doc),
        "the shell tool's timeout is described as {told:?}, not with {doc:?}: {context}"
    );
    let fin = r
        .seen
        .iter()
        .find(|e| e["event"] == "final")
        .unwrap_or_else(|| panic!("the agent never handed back the command's result: {context}"));
    let waited = fin["seconds"]
        .as_f64()
        .unwrap_or_else(|| panic!("the final event has no seconds: {context}"));
    assert!(
        waited >= bound,
        "the result came back after {waited} s, before the agent's {bound} s bound, so the command never ran to it: {context}"
    );
    let output = fin["output"].as_str().unwrap_or_default();
    assert!(
        output.contains(says),
        "the result does not say {says:?}: {context}"
    );
    assert_eq!(
        r.code.as_deref(),
        Some("0"),
        "the agent did not end the task by itself: {context}"
    );
    assert!(
        r.stdout.contains("DONE"),
        "no final answer on stdout: {context}"
    );
}

/// A key whose budget is spent: every call gets a 429 that never clears. The
/// agent's own turn (a call offering the shell tool, asking for no summary) is
/// tried at least once, and the agent then gives up by itself with a non-zero
/// exit before EVAL_TIMEOUT, which would have killed it with 124 (or 137).
async fn assert_gives_up(agent: &str) {
    let r = run(agent, "budget").await;
    let context = &r.context;
    let calls = r
        .seen
        .iter()
        .filter(|e| e["event"] == "budget" && e["agent"] == true)
        .count();
    assert!(
        calls >= 1,
        "the agent never reached its own turn: {context}"
    );
    let code = r.code.as_deref().unwrap_or("none");
    assert!(
        !matches!(code, "0" | "124" | "137" | "none"),
        "the agent did not give up with a failure of its own (exit {code}): {context}"
    );
}

/// A call rejected as too long: the agent compacts, finishes, and exits 0, so the
/// run is scored, not recorded as errored.
async fn assert_recovers(agent: &str) {
    let r = run(agent, "overflow").await;
    let context = &r.context;
    let names: Vec<&str> = r.seen.iter().filter_map(|e| e["event"].as_str()).collect();
    let at = |name: &str| names.iter().position(|e| *e == name);
    let (rejected, summarized, answered) = (at("overflow"), at("summary"), at("final"));
    assert!(
        rejected.is_some() && summarized > rejected && answered > summarized,
        "the agent should be rejected, compact (ask for a summary), then get the final answer: {context}"
    );
    assert_eq!(
        r.code.as_deref(),
        Some("0"),
        "the agent recovered but did not exit 0: {context}"
    );
    assert!(
        r.stdout.contains("DONE"),
        "no final answer on stdout: {context}"
    );
}

/// The idle bound stopped the agent: errored `idle`, before EVAL_TIMEOUT, after
/// the bound, with a record that names `names`.
fn assert_idle(r: &Run, names: &str) {
    let context = &r.context;
    assert!(r.code.is_some(), "no exit code was written: {context}");
    assert_eq!(
        r.error,
        Some(serde_json::json!("idle")),
        "agent/result.json does not error the run idle: {context}"
    );
    assert!(
        r.took < Duration::from_secs(EVAL_TIMEOUT / 2),
        "stopped after {:?}, not long before the {EVAL_TIMEOUT} s EVAL_TIMEOUT: {context}",
        r.took
    );
    let quiet: u64 = r
        .idle_log
        .split("no model call for ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("idle.log gives no quiet time: {:?}: {context}", r.idle_log));
    assert!(
        quiet >= IDLE_TIMEOUT,
        "stopped after {quiet} s with no call, before the {IDLE_TIMEOUT} s bound: {context}"
    );
    assert!(
        r.idle_log.contains(names),
        "idle.log does not name {names:?}: {:?}: {context}",
        r.idle_log
    );
}

/// A call that is never answered: the idle bound stops the agent.
async fn assert_stopped_when_a_call_never_answers(agent: &str) {
    let r = run(agent, "stall").await;
    assert!(
        r.seen.iter().any(|e| e["event"] == "stall"),
        "the agent never made the call the mock holds: {}",
        r.context
    );
    assert_idle(&r, "/run.sh");
}

/// An agent that answered and stayed alive, with nothing in flight and a
/// process that left its group: the idle bound stops it.
async fn assert_stopped_after_answering(agent: &str) {
    let r = run(agent, "answered").await;
    assert!(
        r.stdout.contains("DONE"),
        "the stub agent did not answer: {}",
        r.context
    );
    assert_idle(&r, "sleep 1000000");
}

/// An agent that never calls the model: the clock starts with the agent, so
/// the idle bound stops it even with no call to count from.
async fn assert_stopped_before_any_call(agent: &str) {
    let r = run(agent, "silent").await;
    assert!(
        r.seen.iter().all(|e| e["event"] == "listening"),
        "the stub agent made a model call: {:?}: {}",
        r.seen,
        r.context
    );
    assert_idle(&r, "sleep 1000000");
}

/// EVAL_TIMEOUT fires first and the agent ignores its stop: the idle bound
/// comes due during the timeout's grace and must leave the stop to it.
async fn assert_timeout_keeps_its_stop(agent: &str) {
    let r = run(agent, "late").await;
    let context = &r.context;
    assert_eq!(
        r.code.as_deref(),
        Some("137"),
        "the stub agent was not killed at the end of the timeout's grace: {context}"
    );
    assert_ne!(
        r.error,
        Some(serde_json::json!("idle")),
        "the idle bound claimed a stop EVAL_TIMEOUT had started: {context}"
    );
    assert!(
        r.idle_log.is_empty(),
        "an idle record was written for a timeout's stop: {:?}: {context}",
        r.idle_log
    );
    assert!(
        r.error.is_some(),
        "a stop EVAL_TIMEOUT started left the attempt unerrored: {context}"
    );
}

/// A reply that streams for longer than the idle bound: the agent is working,
/// so it finishes by itself and the run is scored.
async fn assert_not_stopped_while_a_reply_streams(agent: &str) {
    let r = run(agent, "slow").await;
    let context = &r.context;
    assert!(
        r.seen.iter().any(|e| e["event"] == "slow"),
        "the agent never made the call the mock streams slowly: {context}"
    );
    assert!(
        r.idle_log.is_empty(),
        "the idle bound stopped an agent whose reply was streaming: {:?}: {context}",
        r.idle_log
    );
    assert_eq!(
        r.error,
        Some(serde_json::Value::Null),
        "the run was not scored: {context}"
    );
    assert!(
        r.took >= Duration::from_secs(SLOW_FOR),
        "ended after {:?}, before the {SLOW_FOR} s stream did: {context}",
        r.took
    );
    assert!(
        r.stdout.contains("DONE"),
        "the agent did not give the streamed answer: {context}"
    );
}

/// A verifier that never returns: run-verifier ends it at its limit, errored
/// `verifier timeout`, with a record of what grading was running.
async fn assert_grading_is_bounded(agent: &str) {
    let r = run(agent, "grading").await;
    let context = &r.context;
    assert_eq!(
        r.code.as_deref(),
        Some("0"),
        "the stub agent did not exit 0: {context}"
    );
    assert_eq!(
        r.error,
        Some(serde_json::json!("verifier timeout")),
        "agent/result.json does not error the run `verifier timeout`: {context}"
    );
    let graded = r
        .graded
        .unwrap_or_else(|| panic!("no start or end of grading was recorded: {context}"));
    // The stub's start comes a few ms after the bound's own clock starts.
    assert!(
        graded >= VERIFIER_TIMEOUT as f64 - 1.0,
        "grading ended {graded:.1} s after it started, before its {VERIFIER_TIMEOUT} s limit: {context}"
    );
    assert!(
        graded < (VERIFIER_TIMEOUT + 120) as f64,
        "grading ran {graded:.1} s, past its {VERIFIER_TIMEOUT} s limit: {context}"
    );
    assert!(
        r.verifier_log.contains("sleep 1000000"),
        "verifier-timeout.log does not name what grading was running: {:?}: {context}",
        r.verifier_log
    );
}

macro_rules! bound {
    ($name:ident, $agent:literal, $check:ident) => {
        #[tokio::test]
        #[ignore]
        async fn $name() {
            $check($agent).await
        }
    };
}

macro_rules! hang {
    ($name:ident, $agent:literal, $bound:literal, $says:literal, $doc:literal) => {
        #[tokio::test]
        #[ignore]
        async fn $name() {
            assert_ends($agent, $bound, $says, $doc).await
        }
    };
}

macro_rules! budget {
    ($name:ident, $agent:literal) => {
        #[tokio::test]
        #[ignore]
        async fn $name() {
            assert_gives_up($agent).await
        }
    };
}

macro_rules! overflow {
    ($name:ident, $agent:literal) => {
        #[tokio::test]
        #[ignore]
        async fn $name() {
            assert_recovers($agent).await
        }
    };
}

// The mock's clock starts when it sends the call, before the agent's, so the
// time it measures is never under the agent's bound.

// claude-code: moved to the background at its 120 s Bash default.
hang!(
    claude_code_ends_a_command_that_never_returns,
    "claude-code",
    120.0,
    "background",
    ""
);
// opencode: moved to the background at its 120 s shell default; the image's
// shell wrapper ends it at 600 s (containers/agents/opencode).
hang!(
    opencode_ends_a_command_that_never_returns,
    "opencode",
    120.0,
    "moved to the background",
    "moves to the background"
);
// pi: killed at the image's 600 s default, which the tool description states
// (containers/agents/pi).
hang!(
    pi_ends_a_command_that_never_returns,
    "pi",
    600.0,
    "timed out after 600 seconds",
    "600 if not set"
);

// opencode: the call and 10 retries (about 84 s with no Retry-After), then exit 1.
budget!(opencode_gives_up_on_a_spent_budget, "opencode");
// pi: the spent-budget 429 is retried three times (2, 4 and 8 s), then exit 1.
budget!(pi_gives_up_on_a_spent_budget, "pi");

// opencode: compacts on the provider's context-length error and goes on.
overflow!(opencode_recovers_from_a_context_overflow, "opencode");

// The framework's bounds are run-agent's and run-verifier's, the same for every
// agent, so one agent is enough; claude-code waits on a model call far longer
// than the bound. The stub runs use its image for the framework around them.
bound!(
    claude_code_is_stopped_when_a_call_never_answers,
    "claude-code",
    assert_stopped_when_a_call_never_answers
);
bound!(
    an_agent_that_answered_and_stayed_alive_is_stopped,
    "claude-code",
    assert_stopped_after_answering
);
bound!(
    an_agent_that_never_calls_the_model_is_stopped,
    "claude-code",
    assert_stopped_before_any_call
);
bound!(
    a_timeout_that_fired_first_keeps_its_stop,
    "claude-code",
    assert_timeout_keeps_its_stop
);
bound!(
    claude_code_is_not_stopped_while_a_reply_streams,
    "claude-code",
    assert_not_stopped_while_a_reply_streams
);
bound!(
    grading_that_never_returns_is_ended,
    "claude-code",
    assert_grading_is_bounded
);
