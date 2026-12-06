//! `scripts/hunt-evidence-scan.sh` (#2580): the host-path scan of the Linux hunt gate's evidence
//! (`scripts/hunt-linux.sh`, `docs/release-gates.md` "The Linux sandbox"). A run of the gate can
//! make a FIFO in its own directory, which reaches the evidence; the scan refuses any FIFO,
//! socket or device there, naming it, before it reads anything, so a hostile program can neither
//! hang the gate nor pass it. Every run of the script has a time limit, so a regression that reads
//! the FIFO shows as a failure, not a hang.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]
#![cfg(unix)]

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The longest a scan of these small fixtures may take; a scan that blocks on a FIFO never ends.
const LIMIT: Duration = Duration::from_secs(30);

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A fresh, empty fixture directory of this test.
fn fixture(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("hunt-evidence-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("run")).unwrap();
    fs::write(dir.join("run/stdout.txt"), "a run's output\n").unwrap();
    dir
}

/// The script's exit code and the reason it prints, within `LIMIT`.
fn scan(out: &Path, paths: &[&str]) -> (Option<i32>, String) {
    let mut child = Command::new("sh")
        .arg(repository().join("scripts/hunt-evidence-scan.sh"))
        .arg(out)
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A group of its own, so that a scan over the limit is ended with every child it started.
        .process_group(0)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() && start.elapsed() <= LIMIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    let ended = child.try_wait().unwrap().is_some();
    if !ended {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .status();
        let _ = child.kill();
    }
    assert!(
        ended,
        "the scan of {} did not end within {LIMIT:?}",
        out.display()
    );
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    (output.status.code(), stdout.trim_end().to_owned())
}

fn mkfifo(path: &Path) {
    let status = Command::new("mkfifo").arg(path).status().unwrap();
    assert!(status.success(), "mkfifo {}", path.display());
}

#[test]
fn clean_evidence_passes() {
    let out = fixture("clean");
    assert_eq!(
        scan(&out, &["/no/such/host/path"]),
        (Some(0), String::new())
    );
}

#[test]
fn a_host_path_in_the_evidence_fails() {
    let out = fixture("host");
    fs::write(out.join("run/log"), "opened /Users/someone/una/x.una\n").unwrap();
    let (code, why) = scan(&out, &["/no/such/host/path", "/Users/someone"]);
    assert_eq!(code, Some(1));
    assert!(why.contains("holds the host path /Users/someone"), "{why}");
}

#[test]
fn a_fifo_in_the_evidence_fails_the_gate_naming_it_and_never_hangs() {
    let out = fixture("fifo");
    // A FIFO a run made in its own directory, with no writer: reading it blocks forever.
    mkfifo(&out.join("run/pipe"));
    let (code, why) = scan(&out, &["/no/such/host/path"]);
    assert_eq!(code, Some(1), "{why}");
    assert!(why.contains("holds a special file"), "{why}");
    assert!(why.ends_with("run/pipe"), "{why}");
    // The same evidence that also holds a host path still fails, never passes.
    fs::write(out.join("run/log"), "/Users/someone\n").unwrap();
    assert_eq!(scan(&out, &["/Users/someone"]).0, Some(1));
}

#[test]
fn a_socket_in_the_evidence_fails_the_gate() {
    // A Unix socket's path is limited to 104 bytes on macOS (108 on Linux), and the target
    // directory of a worktree or of the nightly's clone can be longer than that (#2763): this
    // fixture lives under a short system path of its own, removed when the test ends.
    struct Removed(PathBuf);
    impl Drop for Removed {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let out = Removed(PathBuf::from(format!(
        "/tmp/una-hunt-socket-{}",
        std::process::id()
    )));
    let _ = fs::remove_dir_all(&out.0);
    fs::create_dir_all(out.0.join("run")).unwrap();
    fs::write(out.0.join("run/stdout.txt"), "a run's output\n").unwrap();
    let out = &out.0;
    let _listener = std::os::unix::net::UnixListener::bind(out.join("run/sock")).unwrap();
    let (code, why) = scan(out, &["/no/such/host/path"]);
    assert_eq!(code, Some(1), "{why}");
    assert!(why.contains("holds a special file"), "{why}");
    assert!(why.ends_with("run/sock"), "{why}");
}

#[test]
fn evidence_that_is_missing_or_not_a_directory_fails_and_usage_errors_exit_with_2() {
    let out = fixture("missing");
    assert_eq!(scan(&out.join("absent"), &["/x"]).0, Some(1));
    assert_eq!(scan(&out.join("run/stdout.txt"), &["/x"]).0, Some(1));
    assert_eq!(scan(&out, &[""]).0, Some(1));
    assert_eq!(scan(&out, &[]).0, Some(2));
}

#[test]
fn the_linux_hunt_gate_scans_its_evidence_with_this_script_only() {
    let text = fs::read_to_string(repository().join("scripts/hunt-linux.sh")).unwrap();
    assert!(
        text.contains("scripts/hunt-evidence-scan.sh \"$out\" \"$root\" \"$HOME\""),
        "hunt-linux.sh must scan its evidence through scripts/hunt-evidence-scan.sh"
    );
    // No other recursive grep over the evidence, which could read a FIFO and hang (#2580).
    assert!(
        !text.lines().any(|line| {
            let line = line.trim_start();
            !line.starts_with('#') && line.contains("grep -r")
        }),
        "hunt-linux.sh runs a recursive grep of its own"
    );
    let scan = fs::read_to_string(repository().join("scripts/hunt-evidence-scan.sh")).unwrap();
    assert!(
        scan.contains("grep -r -q -F -D skip"),
        "the scan must skip special files"
    );
}
