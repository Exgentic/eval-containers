//! Context-window suite — does an agent told the model's window stay inside it?
//!
//! For each agent, this suite starts `mock.py` (a model with a 64k window that
//! rejects an over-window request with vLLM's error) on a bridge network, then
//! runs the agent's `evals/agents-smoke--<name>` image against it twice:
//!
//!   - told: `EVAL_MODEL_CONTEXT_WINDOW=64000`. The agent compacts by its own rule and
//!     finishes: at least one compaction, no rejection, and the final answer, which
//!     the agent prints before it exits 0.
//!   - not told: the agent assumes its own, larger window, so a request is
//!     rejected before any compaction. This proves the mock enforces the window,
//!     so the told run's pass means something.
//!
//! claude-code also runs told against a 200k and a 100k mock, where its reply cap
//! passes 20000 (32000, and window/4 = 25000) and comes off its compaction
//! window, and pi against a 100000 one, where its compaction point plus its cap
//! passes the window, so only pi's lowering of a request's max_tokens fits it.
//! Those sizes have no not-told control, so the mock's enforcement of the larger
//! windows is not separately proven there; the 64k control stands for the mock's
//! check, which is the same at every size.
//!
//! pi also runs told 131072 against the 64k mock, so a request is rejected once
//! it has history to compact, and must compact, retry and finish; and not told a
//! second time, to check it exits 1 when the reply it drops to compact and retry
//! cannot be retried (nothing to compact yet).
//!
//! Each run also checks the `context_window` `model/result.json` records (output
//! rule 9): the window when told, null when not.
//!
//! The mock grows the context by asking for a shell command every turn and
//! logs one `[mock] {...}` line per request; the assertions read those lines.
//! It runs as a second container from the agent's own eval image (agents-smoke
//! is `FROM python:3.12-slim`), so the suite adds no image of its own.
//!
//! ## Run
//!
//!   cargo test --test context -- --ignored
//!
//! Prerequisite: the `agents-smoke--<name>` images, as for `--test agents`
//! (or set `AGENTS_SMOKE_BUILD=1` to build them).

use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use testcontainers::core::{Mount, WaitFor};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};

#[path = "../common/mod.rs"]
mod common;

/// The mock's window for every agent's told and not-told runs. Small enough
/// that a run compacts within a few dozen turns, large enough for each agent's
/// system prompt and a compacted context. claude-code's extra told runs use
/// 200k and 100k, and pi's 100k, and 131072 against this one.
const WINDOW: u64 = 64_000;

/// The agent's EVAL_TIMEOUT at a `window`: 180s per 64k, since the mock adds
/// ~2.8k tokens a turn and a larger window takes that many more turns to fill
/// (~10 at 64k, ~50 at 200k). The turn count itself is fixed by the bytes the
/// mock sends, not by speed, so its 80-turn stop needs no scaling.
fn eval_timeout(window: u64) -> Duration {
    Duration::from_secs(180 * window.div_ceil(WINDOW))
}

/// Events that end a run: the mock answered with the final text, rejected a
/// request, or hit its turn limit.
const TERMINAL: &[&str] = &["final", "reject", "gave-up"];

fn mock_path() -> PathBuf {
    test_support::enter_repo_root();
    std::env::current_dir()
        .expect("cwd")
        .join("tests/run/context/mock.py")
}

async fn start_mock(
    agent: &str,
    net: &str,
    host: &str,
    window: u64,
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
    .with_env_var("MOCK_WINDOW", window.to_string())
    .with_network(net)
    .with_container_name(host.to_string())
    .start()
    .await
    .unwrap_or_else(|e| panic!("start mock from evals/agents-smoke--{agent}: {e:?}"))
}

/// The mock's events so far, in order: each `{"event": <name>, "tokens": ..,
/// "max_tokens": ..}` it logged for a request.
async fn events(mock: &ContainerAsync<GenericImage>) -> Vec<Value> {
    let err = mock.stderr_to_vec().await.expect("read mock stderr");
    String::from_utf8_lossy(&err)
        .lines()
        .filter_map(|l| l.strip_prefix("[mock] "))
        .map(|j| serde_json::from_str(j).expect("mock event is JSON"))
        .collect()
}

fn name(e: &Value) -> &str {
    e["event"].as_str().expect("event name")
}

fn names(events: &[Value]) -> Vec<&str> {
    events.iter().map(name).collect()
}

/// How long after the mock's last event `model/result.json` may take to appear:
/// the agent exits, the grader runs, and write-result writes it.
const RESULT_TIMEOUT: Duration = Duration::from_secs(90);

/// `model/result.json` once write-result has written it, or None if it has not
/// within RESULT_TIMEOUT.
async fn model_result(out: &std::path::Path) -> Option<serde_json::Value> {
    let path = out.join("model/result.json");
    let deadline = Instant::now() + RESULT_TIMEOUT;
    while Instant::now() < deadline {
        if let Some(v) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            return Some(v);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    None
}

/// What a run left: the mock's events, and the agent's exit code and output.
struct Run {
    events: Vec<Value>,
    exit: String,
    stdout: String,
    stderr: String,
}

/// Run `agent` against a mock with `window`, told the window `told` (usually
/// the mock's) or not told one, and return what the run left once it ends.
async fn run(agent: &str, window: u64, told: Option<u64>) -> Run {
    common::ensure_agent_image(agent).await;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    let arm = told.map_or("untold".to_string(), |t| format!("told{t}"));
    let net = format!("context-{agent}-{arm}-{window}-{nanos}");
    let host = format!("mock-context-{agent}-{arm}-{window}-{nanos}");
    // Under the project root, not /tmp: rootless podman on macOS doesn't share
    // /tmp into its VM (see tests/run/agents).
    test_support::enter_repo_root();
    let out = std::env::current_dir()
        .expect("cwd")
        .join("output/context")
        .join(format!("{agent}-{arm}-{window}-{nanos}"));
    std::fs::create_dir_all(&out).expect("create output dir");
    let mock = start_mock(agent, &net, &host, window).await;
    let timeout = eval_timeout(window);
    let mut env = vec![("EVAL_TIMEOUT", timeout.as_secs().to_string())];
    if let Some(t) = told {
        env.push(("EVAL_MODEL_CONTEXT_WINDOW", t.to_string()));
    }
    let _agent = common::start_agent(agent, &net, &host, &out, &env).await;
    let log = |f: &str| std::fs::read_to_string(out.join("agent").join(f)).unwrap_or_default();
    // The agent's own timeout plus container start.
    let run_timeout = timeout + Duration::from_secs(60);
    let deadline = Instant::now() + run_timeout;
    let seen = loop {
        let seen = events(&mock).await;
        if seen.iter().any(|e| TERMINAL.contains(&name(e))) || Instant::now() > deadline {
            break seen;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    assert!(
        seen.iter().any(|e| TERMINAL.contains(&name(e))),
        "{agent} ({arm}): no terminal event in {run_timeout:?}; mock saw {:?}\n\
         agent stdout:\n{}\nagent stderr:\n{}",
        names(&seen),
        log("stdout.log"),
        log("stderr.log")
    );
    // A recovery after a rejection ends after the mock's terminal event, so the
    // events are read again once the agent has exited.
    let model = model_result(&out).await;
    let seen = events(&mock).await;
    let raw = mock.stderr_to_vec().await.expect("read mock stderr");
    eprintln!("{agent} ({arm}):\n{}", String::from_utf8_lossy(&raw));
    let Some(model) = model else {
        panic!(
            "{agent} ({arm}): no model/result.json within {RESULT_TIMEOUT:?} of the \
             mock's terminal event; mock saw {:?}\nagent stdout:\n{}\nagent stderr:\n{}",
            names(&seen),
            log("stdout.log"),
            log("stderr.log")
        );
    };
    assert_eq!(
        model["context_window"],
        serde_json::json!(told),
        "{agent} ({arm}): model/result.json {model}"
    );
    let run = Run {
        events: seen,
        exit: log(".exit-code").trim().to_string(),
        stdout: log("stdout.log"),
        stderr: log("stderr.log"),
    };
    std::fs::remove_dir_all(&out).expect("remove output dir");
    run
}

/// The run compacted, took effect, and finished: its last task request is the
/// mock's final answer, smaller than the largest before the first compaction
/// (so the summary replaced the history rather than joined it), and the agent
/// exits 0 with that answer, "OK", on its stdout.
fn assert_finished_compacted(agent: &str, run: &Run) {
    let seen = names(&run.events);
    let tokens = |e: &Value| e["tokens"].as_u64().expect("tokens");
    let compact = seen.iter().position(|e| *e == "compact");
    let before = run.events[..compact.unwrap_or(0)]
        .iter()
        .filter(|e| name(e) == "tool")
        .map(tokens)
        .max();
    // A request without the shell tool (a side request, such as a title) is not
    // part of the task's conversation.
    let last = run
        .events
        .iter()
        .rfind(|e| name(e) != "text")
        .filter(|e| name(e) == "final");
    assert!(
        compact.is_some() && last.is_some_and(|f| before.is_some_and(|b| tokens(f) < b)),
        "{agent} did not finish compacted, with a smaller context after: {:?}",
        run.events
    );
    assert!(
        run.exit == "0" && run.stdout.contains("OK"),
        "{agent} did not exit 0 with the final answer: exit {:?}, stdout {:?}",
        run.exit,
        run.stdout
    );
}

/// Told the window, the agent compacts by its own rule and finishes inside it,
/// with no request rejected.
async fn assert_fits_when_told(agent: &str, window: u64) -> Run {
    let run = run(agent, window, Some(window)).await;
    let seen = names(&run.events);
    assert!(
        !seen.iter().any(|e| *e == "reject" || *e == "gave-up"),
        "{agent} told the window: {seen:?}"
    );
    assert_finished_compacted(agent, &run);
    run
}

/// Not told, the agent assumes a larger window and is rejected before it
/// compacts — the control that shows the mock enforces its window.
async fn assert_rejected_when_not_told(agent: &str) -> Run {
    let run = run(agent, WINDOW, None).await;
    let seen = names(&run.events);
    let reject = seen.iter().position(|e| *e == "reject");
    let compact = seen.iter().position(|e| *e == "compact");
    assert!(
        reject.is_some() && compact.is_none_or(|c| c > reject.unwrap()),
        "{agent} not told the window should be rejected before compacting: {seen:?}"
    );
    run
}

macro_rules! context {
    ($told:ident, $untold:ident, $agent:literal) => {
        #[tokio::test]
        #[ignore]
        async fn $told() {
            assert_fits_when_told($agent, WINDOW).await;
        }

        #[tokio::test]
        #[ignore]
        async fn $untold() {
            assert_rejected_when_not_told($agent).await;
        }
    };
}

context!(
    claude_code_fits_when_told,
    claude_code_rejected_when_not_told,
    "claude-code"
);
context!(codex_fits_when_told, codex_rejected_when_not_told, "codex");
context!(pi_fits_when_told, pi_rejected_when_not_told, "pi");

// claude-code's reply cap past 20000 (32000 at 200k, window/4 = 25000 at 100k)
// comes off its compaction window, or under 100k its share, so the compaction
// request at the full cap still fits.
#[tokio::test]
#[ignore]
async fn claude_code_fits_a_32k_cap_at_200k() {
    assert_fits_when_told("claude-code", 200_000).await;
}

#[tokio::test]
#[ignore]
async fn claude_code_fits_a_25k_cap_at_100k() {
    assert_fits_when_told("claude-code", 100_000).await;
}

// pi at 100000: its compaction point (83616) plus its reply cap (25000) is past
// the window, so the run fits only because pi lowers a request's max_tokens to
// what the window has left, and some request asks for less than 25000. Not told
// (a 128000 window and cap), its first request would be rejected.
#[tokio::test]
#[ignore]
async fn pi_fits_a_25k_cap_at_100k() {
    let run = assert_fits_when_told("pi", 100_000).await;
    assert!(
        run.events
            .iter()
            .any(|e| e["max_tokens"].as_u64().is_some_and(|c| c < 25_000)),
        "pi never lowered its 25000 cap: {:?}",
        run.events
    );
}

// pi told a window past the server's (131072 against the 64000 mock) sends a
// request the mock rejects as too long, once it has history to compact. It must
// compact, retry, finish, and exit 0, so the run is scored.
#[tokio::test]
#[ignore]
async fn pi_recovers_from_a_rejected_request() {
    let run = run("pi", WINDOW, Some(131_072)).await;
    let seen = names(&run.events);
    let reject = seen.iter().position(|e| *e == "reject");
    let compact = seen.iter().rposition(|e| *e == "compact");
    assert!(
        reject.is_some_and(|r| compact.is_some_and(|c| c > r)),
        "pi should be rejected, then compact: {seen:?}"
    );
    assert_finished_compacted("pi", &run);
}

// pi drops a rejected reply to compact and retry it. Not told the window, its
// first request is rejected with nothing yet to compact, so nothing is retried:
// the run must still exit 1, where pi 1.10.0 alone exits 0 with no answer. The
// image's last-reply.js says why on stderr.
#[tokio::test]
#[ignore]
async fn pi_fails_a_rejected_reply_it_cannot_retry() {
    let run = assert_rejected_when_not_told("pi").await;
    assert!(
        run.exit == "1"
            && run
                .stderr
                .contains("pi: the model's last reply ended on error"),
        "pi: exit {:?}, stderr {:?}, after {:?}",
        run.exit,
        run.stderr,
        run.events
    );
}
