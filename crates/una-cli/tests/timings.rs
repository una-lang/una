//! `--timings <FILE>` of `una check` and `una build` (#3144, `docs/compiler/timings.md`): the
//! phases of each command, the proof cache's hits and misses, and that the flag changes no
//! output, exit code or artifact. Tier 1 needs the Z3 built into `una`.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// The phases of `una.timings/1`, in the order of the document.
const PHASES: [&str; 9] = [
    "load",
    "parse",
    "names",
    "types",
    "lock",
    "obligations",
    "smt",
    "codegen",
    "link",
];

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A fresh scratch directory of this test.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("timings-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Copies the package at `from` to `to`, without its proof cache (`.una/`) or `target/`.
fn copy_package(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".una" || name == "target" {
            continue;
        }
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            copy_package(&entry.path(), &to.join(&name));
        } else if kind.is_file() {
            std::fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

/// Runs `una` in `dir`, with the proof cache key under the test's own home.
fn una_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .env("NO_COLOR", "1")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Reads the `una.timings/1` document at `path`.
fn document(path: &Path) -> Value {
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.ends_with('\n'), "{text}");
    assert_eq!(text.matches('\n').count(), 1, "one line: {text}");
    assert!(
        text.starts_with("{\"schema\":\"una.timings/1\","),
        "the schema comes first: {text}"
    );
    // Every phase is a key of `phases`, in the order of the pipeline (ADR 0076 rule 1: the
    // printed order is the documented one).
    let at: Vec<usize> = PHASES
        .iter()
        .map(|phase| {
            let at = text.find(&format!("\"{phase}\":"));
            assert!(at.is_some(), "no phase {phase}: {text}");
            at.unwrap()
        })
        .collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    serde_json::from_str(&text).unwrap()
}

/// The phases that ran, in order, and checks that each has a whole number of microseconds
/// and that they add up to at most the total.
fn ran(document: &Value) -> Vec<&'static str> {
    let phases = document["phases"].as_object().unwrap();
    assert_eq!(phases.len(), PHASES.len(), "{document}");
    let mut sum = 0;
    let mut ran = Vec::new();
    for phase in PHASES {
        let value = &phases[phase];
        if value.is_null() {
            continue;
        }
        sum += value["wall_us"].as_u64().unwrap();
        ran.push(phase);
    }
    let total = document["total_us"].as_u64().unwrap();
    assert!(sum <= total, "{sum} > {total}: {document}");
    ran
}

#[test]
fn check_at_tier_1_times_every_phase_of_checking_and_proving() {
    let dir = scratch("check-tier-1");
    let package = dir.join("events");
    copy_package(&repository().join("examples/events"), &package);
    let out = dir.join("timings.json");
    let output = una_in(
        &package,
        &["--json", "check", ".", "--timings", out.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let document = document(&out);
    assert_eq!(document["command"], "check");
    assert_eq!(document["tier"], 1);
    assert_eq!(document["exit_code"], 0);
    assert_eq!(
        ran(&document),
        [
            "load",
            "parse",
            "names",
            "types",
            "lock",
            "obligations",
            "smt"
        ]
    );
    assert!(document["obligations"].as_u64().is_some_and(|n| n > 0));
}

#[test]
fn check_at_tier_0_runs_no_phase_of_tier_1() {
    let dir = scratch("check-tier-0");
    let out = dir.join("timings.json");
    let output = una_in(
        &repository(),
        &[
            "--json",
            "check",
            "examples/events",
            "--tier",
            "0",
            "--timings",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let document = document(&out);
    assert_eq!(document["tier"], 0);
    assert_eq!(ran(&document), ["load", "parse", "names", "types", "lock"]);
    assert_eq!(document["obligations"], Value::Null);
    assert_eq!(document["proof_cache"], Value::Null);
}

#[test]
fn the_proof_cache_counts_misses_then_hits() {
    let dir = scratch("cache");
    let package = dir.join("events");
    copy_package(&repository().join("examples/events"), &package);
    let out = dir.join("timings.json");
    let check = || {
        let output = una_in(
            &package,
            &["--json", "check", ".", "--timings", out.to_str().unwrap()],
        );
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        document(&out)
    };
    // The number of obligations is the one `una obligations` lists.
    let listed = una_in(&package, &["--json", "obligations", "."]);
    assert_eq!(listed.status.code(), Some(0), "{listed:?}");
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    let count = listed["obligations"].as_array().unwrap().len();
    assert!(count > 0);
    // `una obligations` filled the cache: remove it, so the first check starts cold.
    std::fs::remove_dir_all(package.join(".una")).unwrap();
    let cold = check();
    assert_eq!(cold["obligations"], json!(count));
    assert_eq!(
        cold["proof_cache"],
        json!({ "enabled": true, "hits": 0, "misses": count })
    );
    let warm = check();
    assert_eq!(warm["obligations"], json!(count));
    assert_eq!(
        warm["proof_cache"],
        json!({ "enabled": true, "hits": count, "misses": 0 })
    );
}

#[cfg(unix)]
#[test]
fn with_the_proof_cache_off_every_obligation_is_a_miss() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("cache-off");
    let package = dir.join("events");
    copy_package(&repository().join("examples/events"), &package);
    // A key file that others can read turns the cache off (#1164).
    let key = dir.join("shared.key");
    std::fs::write(&key, [7u8; 32]).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
    let out = dir.join("timings.json");
    let output = Command::new(pinned_una::una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("UNA_PROOF_KEY", &key)
        .args(["--json", "check", ".", "--timings", out.to_str().unwrap()])
        .current_dir(&package)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let document = document(&out);
    let count = document["obligations"].as_u64().unwrap();
    assert!(count > 0);
    assert_eq!(
        document["proof_cache"],
        json!({ "enabled": false, "hits": 0, "misses": count })
    );
}

#[test]
fn without_json_the_file_holds_a_table() {
    let dir = scratch("table");
    let out = dir.join("timings.txt");
    let output = una_in(
        &repository(),
        &[
            "check",
            "examples/events",
            "--tier",
            "0",
            "--timings",
            out.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let table = std::fs::read_to_string(&out).unwrap();
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(
        lines[0], "una check timings (una.timings/1), tier 0, exit code 0",
        "{table}"
    );
    assert!(lines[1].starts_with("phase "), "{table}");
    let rows: Vec<&str> = lines[2..lines.len() - 1]
        .iter()
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    let mut expected = PHASES.to_vec();
    expected.extend(["other", "total"]);
    assert_eq!(rows, expected, "{table}");
    for line in &lines[2..7] {
        assert!(line.ends_with('%'), "a phase that ran has a share: {table}");
    }
    for line in &lines[7..11] {
        assert!(line.ends_with(" -"), "a phase that did not run: {table}");
    }
    assert!(lines[12].ends_with("100.0%"), "{table}");
    assert_eq!(
        lines[13], "obligations: none generated (tier 1 did not run)",
        "{table}"
    );
}

/// The flag changes no byte of stdout or stderr and no exit code, for a package that checks
/// and one that does not, in both output modes and at both tiers.
#[test]
fn timings_change_no_output_of_check() {
    let dir = scratch("same-output");
    let package = dir.join("events");
    copy_package(&repository().join("examples/events"), &package);
    let broken = dir.join("broken.una");
    std::fs::write(&broken, "module broken\n\npub f() -> Int =\n  missing\n").unwrap();
    let out = dir.join("timings");
    let out = out.to_str().unwrap();
    let targets = [package.to_str().unwrap(), broken.to_str().unwrap()];
    for target in targets {
        for mode in [&[][..], &["--json"][..]] {
            for tier in ["0", "1"] {
                let mut args: Vec<&str> = mode.to_vec();
                args.extend(["check", target, "--tier", tier]);
                // A first run fills the proof cache, so the compared runs read the same one.
                let _ = una_in(&dir, &args);
                let without = una_in(&dir, &args);
                let mut timed = args.clone();
                timed.extend(["--timings", out]);
                let with = una_in(&dir, &timed);
                assert_eq!(without.status.code(), with.status.code(), "{args:?}");
                assert_eq!(
                    String::from_utf8_lossy(&without.stdout),
                    String::from_utf8_lossy(&with.stdout),
                    "{args:?}"
                );
                assert_eq!(
                    String::from_utf8_lossy(&without.stderr),
                    String::from_utf8_lossy(&with.stderr),
                    "{args:?}"
                );
                assert!(std::fs::metadata(out).unwrap().len() > 0, "{args:?}");
            }
        }
    }
    // The broken file is rejected, and its timings say so.
    let output = una_in(
        &dir,
        &[
            "--json",
            "check",
            targets[1],
            "--timings",
            dir.join("broken.json").to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let document = document(&dir.join("broken.json"));
    assert_eq!(document["exit_code"], 1);
    assert_eq!(document["obligations"], Value::Null);
}

#[test]
fn a_timings_file_that_cannot_be_made_is_a_usage_error_before_anything_runs() {
    let dir = scratch("unwritable");
    let out = dir.join("no/such/directory/timings.json");
    for mode in [&[][..], &["--json"][..]] {
        let mut args: Vec<&str> = mode.to_vec();
        args.extend([
            "check",
            "examples/events",
            "--timings",
            out.to_str().unwrap(),
        ]);
        let output = una_in(&repository(), &args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with("error: cannot write the timings to `"),
            "{stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

/// The file is written through `una_diag::safe_write` (#1160): a symbolic link at its name,
/// or a directory that is one, which leads out of the directory the user typed, or out of the
/// current directory for a plain relative path, is refused as a usage error before anything
/// runs, and nothing is written where it leads.
#[cfg(unix)]
#[test]
fn a_timings_file_is_never_written_through_a_link_that_leads_elsewhere() {
    let dir = scratch("links");
    let outside = dir.join("outside");
    let inside = dir.join("inside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&inside).unwrap();
    let victim = outside.join("victim.txt");
    std::fs::write(&victim, "kept\n").unwrap();
    std::os::unix::fs::symlink(&victim, inside.join("t.json")).unwrap();
    std::os::unix::fs::symlink(&outside, inside.join("away")).unwrap();
    let events = repository().join("examples/events");
    let events = events.to_str().unwrap();
    let typed = inside.join("t.json");
    for (cwd, out) in [
        (&dir, typed.to_str().unwrap()),
        (&inside, "away/t.json"),
        (&inside, "t.json"),
    ] {
        let output = una_in(
            cwd,
            &["--json", "check", events, "--tier", "0", "--timings", out],
        );
        assert_eq!(output.status.code(), Some(2), "{out}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{out}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with("error: cannot write the timings to `"),
            "{out}: {stderr}"
        );
    }
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "kept\n");
    assert!(!outside.join("t.json").exists());
    // A plain relative path in the current directory is written.
    let output = una_in(
        &dir,
        &[
            "--json",
            "check",
            events,
            "--tier",
            "0",
            "--timings",
            "plain.json",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(document(&dir.join("plain.json"))["tier"], 0);
}

/// `una build` times the phases of checking, then `codegen` and `link`; the executable and the
/// output are the same with and without the flag.
#[test]
fn build_times_codegen_and_link_and_changes_no_artifact() {
    let dir = scratch("build");
    let package = dir.join("hello");
    copy_package(&repository().join("examples/hello"), &package);
    let out = dir.join("timings.json");
    let executable = package.join("target/una/hello");
    let mut built = Vec::new();
    for args in [
        vec!["--json", "build", "."],
        vec!["--json", "build", ".", "--timings", out.to_str().unwrap()],
    ] {
        let output = native_build::una(&package, &args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{args:?}");
        built.push((output.stdout, std::fs::read(&executable).unwrap()));
        std::fs::remove_file(&executable).unwrap();
    }
    assert_eq!(
        String::from_utf8_lossy(&built[0].0),
        String::from_utf8_lossy(&built[1].0)
    );
    // The internal linker writes the same bytes for the same program (ADR 0124 rule 29); a
    // system `cc` is not held to that here.
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert!(built[0].1 == built[1].1, "the executables differ");
    }
    let document = document(&out);
    assert_eq!(document["command"], "build");
    assert_eq!(document["tier"], 1);
    assert_eq!(document["exit_code"], 0);
    // `hello` has no obligation, so tier 1 sends nothing to the solver: `smt` does not run.
    assert_eq!(document["obligations"], 0);
    assert_eq!(
        ran(&document),
        [
            "load",
            "parse",
            "names",
            "types",
            "lock",
            "obligations",
            "codegen",
            "link"
        ]
    );
    assert_eq!(
        document["proof_cache"],
        json!({ "enabled": true, "hits": 0, "misses": 0 })
    );
}
