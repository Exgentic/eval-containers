//! cvdp-agentic-heavy hands an `_ext_` task its checkout's `.git`. A git bundle holds
//! every task of one repository, and fetching from it keeps all of their objects, so
//! the workspace held the sibling tasks' snapshots — an agent found one with
//! `git fsck --unreachable` and diffed its way to the fix. Runs the real entrypoint
//! with its hardcoded roots moved into a sandbox, as `grader.rs` does.

use std::path::Path;
use std::process::Command;
use test_support::repo_root;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn ext_workspace_holds_only_its_own_task() {
    let sb = std::env::temp_dir().join(format!("cvdp-heavy-ws-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&sb);
    let src = sb.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::create_dir_all(sb.join("var/tmp")).unwrap();
    std::fs::create_dir_all(sb.join("tasks/0")).unwrap();
    std::fs::create_dir_all(sb.join("tasks/bundles")).unwrap();

    // Upstream's shape: one parentless sanitized commit per task, all in one bundle.
    git(&src, &["init", "-q"]);
    let mut commits = vec![];
    for (branch, body) in [("task", "buggy"), ("sibling", "fixed")] {
        git(&src, &["checkout", "-q", "--orphan", branch]);
        std::fs::write(src.join("dec.sv"), body).unwrap();
        git(&src, &["add", "dec.sv"]);
        git(&src, &["commit", "-qm", branch]);
        commits.push(git(&src, &["rev-parse", "HEAD"]).trim().to_string());
    }
    let bundle = sb.join("tasks/bundles/cvdp_agentic_heavy_ext_x.bundle");
    git(
        &src,
        &[
            "bundle",
            "create",
            "-q",
            bundle.to_str().unwrap(),
            "task",
            "sibling",
        ],
    );
    for (file, value) in [
        ("repo.txt", "cvdp_agentic_heavy_ext_x"),
        ("commit.txt", &commits[0]),
        ("root.txt", "."),
    ] {
        std::fs::write(sb.join("tasks/0").join(file), value).unwrap();
    }

    let root = sb.to_str().unwrap();
    let script = std::fs::read_to_string(
        repo_root().join("containers/benchmarks/cvdp-agentic-heavy/entrypoint.sh"),
    )
    .unwrap();
    let script = ["/tasks", "/var/tmp", "/code", "/rundir"]
        .iter()
        .fold(script, |s, p| s.replace(p, &format!("{root}{p}")));
    std::fs::write(sb.join("entrypoint.sh"), script).unwrap();

    // `exec "$@"` runs in the workspace, as the agent would.
    let out = Command::new("bash")
        .arg(sb.join("entrypoint.sh"))
        .args([
            "git",
            "cat-file",
            "--batch-all-objects",
            "--batch-check=%(objectname) %(objecttype)",
        ])
        .env("EVAL_TASK_ID", "0")
        .env("TASK", "x")
        .output()
        .expect("run entrypoint");
    assert!(
        out.status.success(),
        "entrypoint: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let objects = String::from_utf8(out.stdout).unwrap();
    let _ = std::fs::remove_dir_all(&sb);

    assert!(
        objects.contains(&format!("{} commit", commits[0])),
        "the task's own commit is gone"
    );
    assert!(
        !objects.contains(&commits[1]),
        "the sibling task's snapshot reached the workspace"
    );
}
