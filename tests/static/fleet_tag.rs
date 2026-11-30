//! Publishing a hash tag — `containers/scripts/fleet-tag.sh` (delivery/RULES.md
//! rules 14b, 18–20, #837).
//!
//! A hash tag must hold only images built from that hash's inputs. `merge`
//! collects whatever per-arch tags exist, so when one arch's build fails, the
//! previous run's `:TAG-<arch>` is still there; before #837 fleet-tag.sh took
//! the hash from the first source alone and stitched that stale arch in under
//! the new hash for good (rule 19). With `EXPECT_HASH` it publishes only the
//! sources recording that hash, never shrinks a hash tag that already exists,
//! and exits 3 when no source qualifies.
//!
//! Offline (tests/static/RULES.md rule 1): the real script runs from a scratch
//! directory beside a stand-in `fleet-status.sh` (hashes from a file) and a
//! PATH-shimmed `docker` that serves manifest lists from a file and records
//! every `imagetools create --tag`.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use test_support::repo_root;

const REF: &str = "ghcr.io/x/benchmarks/b";

/// fleet-status.sh stand-in: `hash <src>` answers from ./hashes (src<TAB>hash);
/// `exists <ref>` is 0 for a ref in ./published, 2 for one listed in
/// ./unreadable, else 1 (absent).
const FLEET_STATUS: &str = r#"#!/usr/bin/env bash
D=$(dirname "$0")
case "$1" in
  hash) awk -F'\t' -v s="$2" '$1==s{print $2; f=1} END{exit !f}' "$D/hashes" ;;
  exists) grep -q "^$2	" "$D/published" && exit 0; grep -qxF "$2" "$D/unreadable" 2>/dev/null && exit 2; exit 1 ;;
  *) exit 2 ;;
esac
"#;

/// docker stand-in. ./published holds `ref<TAB>arch=digest arch=digest` for refs
/// the registry has; any other source is a per-arch tag whose arch is its name's
/// suffix. `create --tag` is appended to ./created.
const DOCKER: &str = r#"#!/usr/bin/env bash
D=$(dirname "$0"); shift 2; op=$1; shift
entries() {  # ref -> "arch=digest" lines
  local row
  case "$1" in *@*)  # by digest: the arch is whichever published entry has it
    printf '%s\n' $(cut -f2 "$D/published") | grep -m1 "=${1#*@}$"; return ;;
  esac
  row=$(awk -F'\t' -v r="$1" '$1==r{print $2}' "$D/published")
  if [ -n "$row" ]; then printf '%s\n' $row; return; fi
  case "$1" in *-arm64) echo "arm64=sha256:${1##*/}" ;; *) echo "amd64=sha256:${1##*/}" ;; esac
}
index() {
  printf '{"manifests":['; s=""
  for x in "$@"; do for e in $(entries "$x"); do
    printf '%s{"platform":{"os":"linux","architecture":"%s"},"digest":"%s"}' "$s" "${e%%=*}" "${e#*=}"; s=","
  done; done
  printf ']}\n'
}
if [ "$op" = inspect ]; then
  grep -q "^$1	" "$D/published" || exit 1; index "$1"; exit 0
fi
if [ "$1" = --dry-run ]; then shift; index "$@"; exit 0; fi
if [ "$1" = --tag ]; then echo "$2 <- ${*:3}" >> "$D/created"; exit 0; fi
exit 2
"#;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn exe(path: &PathBuf, body: &str) {
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Runs fleet-tag.sh `REF latest <srcs>` against a registry holding `published`
/// (ref, entries) and per-source hashes `hashes` (src, hash). Returns the exit
/// code, every `create --tag` line, and the combined output.
fn fleet_tag(
    expect: Option<&str>,
    published: &[(&str, &str)],
    hashes: &[(&str, &str)],
    srcs: &[&str],
) -> (i32, Vec<String>, String) {
    fleet_tag_with(expect, published, hashes, srcs, &[])
}

/// As `fleet_tag`, with refs whose existence the registry can't report.
fn fleet_tag_with(
    expect: Option<&str>,
    published: &[(&str, &str)],
    hashes: &[(&str, &str)],
    srcs: &[&str],
    unreadable: &[&str],
) -> (i32, Vec<String>, String) {
    // Tests run in parallel threads of one process: the counter keeps two
    // scratch directories created in the same nanosecond apart.
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("fleet-tag-{}-{nanos}-{seq}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir.clone());
    std::fs::copy(repo_root().join("containers/scripts/fleet-tag.sh"), dir.join("fleet-tag.sh")).unwrap();
    exe(&dir.join("fleet-status.sh"), FLEET_STATUS);
    exe(&dir.join("docker"), DOCKER);
    // Backoff sleeps are the script's business, not the test's time.
    exe(&dir.join("sleep"), "#!/usr/bin/env bash\nexit 0\n");
    let rows = |v: &[(&str, &str)]| v.iter().map(|(a, b)| format!("{a}\t{b}\n")).collect::<String>();
    std::fs::write(dir.join("published"), rows(published)).unwrap();
    std::fs::write(dir.join("hashes"), rows(hashes)).unwrap();
    std::fs::write(dir.join("created"), "").unwrap();
    std::fs::write(dir.join("unreadable"), unreadable.iter().map(|r| format!("{r}\n")).collect::<String>()).unwrap();

    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default());
    let mut cmd = Command::new("bash");
    cmd.arg(dir.join("fleet-tag.sh"))
        .args([REF, "latest"])
        .args(srcs)
        .env("PATH", path)
        .env("BUILD_RETRIES", "1")
        .env_remove("EXPECT_HASH");
    if let Some(h) = expect {
        cmd.env("EXPECT_HASH", h);
    }
    let out = cmd.output().expect("run fleet-tag.sh");
    let created = std::fs::read_to_string(dir.join("created"))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    drop(scratch);
    let log = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), created, log)
}

fn amd() -> String {
    format!("{REF}:latest-amd64")
}
fn arm() -> String {
    format!("{REF}:latest-arm64")
}

#[test]
fn both_arches_of_the_expected_hash_are_published_together() {
    let (rc, created, log) =
        fleet_tag(Some("H"), &[], &[(&amd(), "H"), (&arm(), "H")], &[&amd(), &arm()]);
    assert_eq!(rc, 0, "{log}");
    assert_eq!(
        created,
        vec![format!("{REF}:H <- {} {}", amd(), arm()), format!("{REF}:latest <- {} {}", amd(), arm())],
        "{log}"
    );
}

#[test]
fn a_stale_arch_left_by_a_failed_build_never_joins_the_new_hash_tag() {
    // amd64 built H; arm64's build failed, so :latest-arm64 is last run's OLD.
    let (rc, created, log) =
        fleet_tag(Some("H"), &[], &[(&amd(), "H"), (&arm(), "OLD")], &[&amd(), &arm()]);
    assert_eq!(rc, 0, "{log}");
    assert_eq!(
        created,
        vec![format!("{REF}:H <- {}", amd()), format!("{REF}:latest <- {}", amd())],
        "the hash tag, and :latest after it, must hold only the arch that built H (#837): {log}"
    );
    assert!(log.contains("records input-hash OLD"), "the dropped source must be named: {log}");
}

#[test]
fn a_source_whose_hash_cannot_be_read_is_left_out() {
    // No row for arm64: its label can't be read, so it can't be shown to hold H.
    let (rc, created, log) = fleet_tag(Some("H"), &[], &[(&amd(), "H")], &[&amd(), &arm()]);
    assert_eq!(rc, 0, "{log}");
    assert_eq!(created, vec![format!("{REF}:H <- {}", amd()), format!("{REF}:latest <- {}", amd())], "{log}");
}

#[test]
fn no_source_of_the_expected_hash_exits_3_and_publishes_nothing() {
    let (rc, created, log) =
        fleet_tag(Some("H"), &[], &[(&amd(), "OLD"), (&arm(), "OLD")], &[&amd(), &arm()]);
    assert_eq!(rc, 3, "no arch built H, so there is nothing to publish (merge skips on 3): {log}");
    assert!(created.is_empty(), "nothing may be tagged: {created:?}");
}

#[test]
fn an_existing_hash_tag_never_shrinks() {
    // :H was published with both arches earlier; this run's amd64 is that same
    // digest (carried forward) and its arm64 is stale and dropped. Nothing
    // clashes, so only the never-shrink rule stops :H being re-created from
    // amd64 alone, which would repoint it (rule 19). The stand-in names a
    // source's digest after its path, so `b:latest-amd64` is the same digest.
    let hash_tag = format!("{REF}:H");
    let (rc, created, log) = fleet_tag(
        Some("H"),
        &[(&hash_tag, "amd64=sha256:b:latest-amd64 arm64=sha256:arm-of-h")],
        &[(&amd(), "H"), (&arm(), "OLD")],
        &[&amd(), &arm()],
    );
    assert_eq!(rc, 0, "{log}");
    assert!(log.contains("hash tag current"), "{log}");
    assert_eq!(
        created,
        vec![format!("{REF}:latest <- {hash_tag}")],
        ":H keeps both arches and :latest follows :H, not the smaller source set: {log}"
    );
}

#[test]
fn without_expect_hash_the_first_source_names_the_hash() {
    // The unchanged behaviour for callers that don't pass EXPECT_HASH.
    let (rc, created, log) = fleet_tag(None, &[], &[(&amd(), "H"), (&arm(), "H")], &[&amd(), &arm()]);
    assert_eq!(rc, 0, "{log}");
    assert_eq!(created[0], format!("{REF}:H <- {} {}", amd(), arm()), "{log}");
}

#[test]
fn an_unreadable_hash_tag_is_never_taken_for_absent() {
    // If a registry error passed for "absent", :H would be re-created from this
    // run's sources, which can lack an arch the published :H has (rule 19).
    let hash_tag = format!("{REF}:H");
    let (rc, created, log) = fleet_tag_with(
        Some("H"),
        &[],
        &[(&amd(), "H"), (&arm(), "OLD")],
        &[&amd(), &arm()],
        &[&hash_tag],
    );
    assert_ne!(rc, 0, "fleet-tag must stop when it can't tell whether {hash_tag} exists: {log}");
    assert!(created.is_empty(), "nothing may be tagged: {created:?}");
}

#[test]
fn a_multi_platform_source_adds_the_arch_a_single_arch_hash_tag_lacks() {
    // A shared combo was published amd64-only while its parent had one arch;
    // its rebuild for both arches arrives as one two-platform :latest-build.
    // The arm64 it adds must join :H, by digest, without touching :H's amd64.
    let hash_tag = format!("{REF}:H");
    let build = format!("{REF}:latest-build");
    let (rc, created, log) = fleet_tag(
        Some("H"),
        &[(&hash_tag, "amd64=sha256:amd-of-h"), (&build, "amd64=sha256:amd-new arm64=sha256:arm-new")],
        &[(&build, "H")],
        &[&build],
    );
    assert_eq!(rc, 0, "{log}");
    assert_eq!(
        created,
        vec![
            format!("{hash_tag} <- {hash_tag} {REF}@sha256:arm-new"),
            format!("{REF}:latest <- {hash_tag} {REF}@sha256:arm-new"),
        ],
        ":H keeps its amd64 and gains the build's arm64: {log}"
    );
}

#[test]
fn a_source_whose_platforms_are_all_missing_joins_whole() {
    // A per-arch tag adding the arch :H lacks joins as itself, not by digest,
    // so its attestation manifest comes along.
    let hash_tag = format!("{REF}:H");
    let (rc, created, log) = fleet_tag(
        Some("H"),
        &[(&hash_tag, "amd64=sha256:b:latest-amd64")],
        &[(&amd(), "H"), (&arm(), "H")],
        &[&amd(), &arm()],
    );
    assert_eq!(rc, 0, "{log}");
    assert_eq!(created[0], format!("{hash_tag} <- {hash_tag} {}", arm()), "{log}");
}
