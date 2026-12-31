//! The fleet index's label reading (containers/scripts/fleet-index.py): the
//! labels a benchmark declares are what the index offers its consumers, among
//! them the k8s defaults of a benchmark built outside this repository
//! (benchmarks/RULES.md 24n). Covered by `fleet_index_units.py`, run here with
//! `python3 -I`.

use std::process::Command;
use test_support::repo_root;

#[test]
fn the_index_reads_every_label_a_benchmark_declares() {
    let out = Command::new("python3")
        .arg("-I")
        .arg(repo_root().join("tests/static/fleet_index_units.py"))
        .output()
        .expect("python3 must be available to run fleet_index_units.py");
    assert!(
        out.status.success(),
        "fleet_index_units.py failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
