//! A program that installs the stop handlers runs under a low soft limit of open files, in
//! both engines (#1757): the wake pipe moves as high as the limit allows, and a limit too
//! small for the runtime is a usage error, exit code 2, never the internal error U8001. Each
//! run is a child of `sh`, whose `ulimit -n` sets the soft limit for it alone.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::Path;
use std::process::{Command, Output};

use native_build::{root, within_package};

/// The lines that `for_ever_on_stop` prints.
const PRINTED: &str = "alive 0\nalive 1\nalive 2\nstopped at 3\nafter 3\n";

/// Runs `program` with `args` in `dir` under `ulimit -n limit`.
fn limited(dir: &Path, limit: u64, program: &Path, args: &[&str]) -> Output {
    Command::new("sh")
        .arg("-c")
        .arg(format!("ulimit -n {limit} && exec \"$0\" \"$@\""))
        .arg(program)
        .args(args)
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .output()
        .unwrap()
}

#[test]
fn a_stop_handling_program_runs_under_low_limits_in_both_engines() {
    let source = root().join("tests/conformance/runtime/for_ever_on_stop/src/alive.una");
    let program = std::fs::read_to_string(source).unwrap();
    let dir = within_package("fdlimit", "alive", &program);
    let pinned = pinned_una::una_with_runtime();
    let una = pinned.as_path();
    let native = dir.join("target/una/fdlimit");
    for limit in [64, 256, 512] {
        let interpreted = limited(&dir, limit, una, &["run", "."]);
        assert_eq!(
            interpreted.status.code(),
            Some(0),
            "una run at {limit}: {interpreted:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&interpreted.stdout),
            PRINTED,
            "una run at {limit}"
        );
        let built = limited(&dir, limit, &native, &[]);
        assert_eq!(built.status.code(), Some(0), "native at {limit}: {built:?}");
        assert_eq!(
            String::from_utf8_lossy(&built.stdout),
            PRINTED,
            "native at {limit}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_limit_too_small_for_the_runtime_is_a_usage_error_in_both_engines() {
    let source = root().join("tests/conformance/runtime/for_ever_on_stop/src/alive.una");
    let program = std::fs::read_to_string(source).unwrap();
    let dir = within_package("fdtiny", "alive", &program);
    let pinned = pinned_una::una_with_runtime();
    let una = pinned.as_path();
    let native = dir.join("target/una/fdtiny");
    for (engine, program, args) in [
        ("una run", una, &["run", "."][..]),
        ("native", &*native, &[][..]),
    ] {
        let refused = limited(&dir, 12, program, args);
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(2), "{engine}: {refused:?}");
        assert!(
            stderr.contains("`ulimit -n`) is 12") && !stderr.contains("U8001"),
            "{engine}: {stderr}"
        );
        assert!(refused.stdout.is_empty(), "{engine}: {refused:?}");
        // The minimum itself is enough.
        let ran = limited(&dir, una_sys::signals::MIN_DESCRIPTORS, program, args);
        assert_eq!(
            ran.status.code(),
            Some(0),
            "{engine} at the minimum: {ran:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            PRINTED,
            "{engine} at the minimum"
        );
    }
    // Review L3: the cases above meet a warm proof cache, which `una build` left. Under a
    // fresh home the cache is cold, and `una run` checks first: for a package whose check runs
    // the solver, here a function with a contract, the solver's confinement cannot set its own
    // limit of 16 under a hard limit of 12, which is U5003, a diagnosed error, never U8001
    // (`spec/26 §6` rule 3).
    let checked = format!(
        "{program}\nnext_of(n: Int) -> Int\n  requires n >= 0\n  ensures result > n\n=\n  n + 1\n"
    );
    let cold_dir = within_package("fdcold", "alive", &checked);
    let home = cold_dir.join("cold-home");
    std::fs::create_dir_all(&home).unwrap();
    let cold = Command::new("sh")
        .arg("-c")
        .arg("ulimit -n 12 && exec \"$0\" run .")
        .arg(una)
        .env("HOME", &home)
        .env("NO_COLOR", "1")
        .current_dir(&cold_dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&cold.stderr);
    assert_eq!(cold.status.code(), Some(1), "{cold:?}");
    assert!(
        stderr.contains("U5003") && !stderr.contains("U8001"),
        "{stderr}"
    );
    assert!(cold.stdout.is_empty(), "{cold:?}");
    let _ = std::fs::remove_dir_all(&cold_dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs `program` with `args` in `dir` under `ulimit -n limit`, with every descriptor from 3
/// up to `limit - free` open, so that exactly `free` of the limit's descriptors are free when
/// it starts (#1765). `bash`, since a POSIX `sh` such as `dash` redirects only descriptors 0
/// to 9; a missing `bash` fails the test.
fn crowded(dir: &Path, limit: u64, free: u64, program: &Path, args: &[&str]) -> Output {
    let script = format!(
        "ulimit -n {limit} || exit 99; i=3; while [ $i -lt {top} ]; do eval \"exec $i</dev/null\" || exit 98; i=$((i+1)); done; exec \"$0\" \"$@\"",
        top = limit - free
    );
    Command::new("bash")
        .arg("-c")
        .arg(script)
        .arg(program)
        .args(args)
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .output()
        .unwrap()
}

/// The usage error of a run whose stop handlers find too few free descriptors under a limit
/// of 64 (#1757).
const BUSY_64: &str = "too few of the 64 descriptors that the limit of open files (`ulimit -n`) allows are free: the runtime's stop handling needs 4";

#[test]
fn a_run_with_one_free_descriptor_starts_or_is_a_usage_error() {
    let source = root().join("tests/conformance/runtime/for_ever_on_stop/src/alive.una");
    let program = std::fs::read_to_string(source).unwrap();
    let stopping = within_package("fdone", "alive", &program);
    let plain = within_package(
        "fdoneplain",
        "alive",
        "module alive\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"hello\")\n",
    );
    let pinned = pinned_una::una_with_runtime();
    let una = pinned.as_path();
    // `una --version` needs no descriptor of its own.
    let version = crowded(&plain, 64, 1, una, &["--version"]);
    assert_eq!(version.status.code(), Some(0), "{version:?}");
    assert!(
        String::from_utf8_lossy(&version.stdout).starts_with("una "),
        "{version:?}"
    );
    // A program that handles stops: the usage error of `spec/26 §6` rule 3, in both engines.
    let native = stopping.join("target/una/fdone");
    for (engine, program, args) in [
        ("una run", una, &["run", "."][..]),
        ("native", &*native, &[][..]),
    ] {
        let refused = crowded(&stopping, 64, 1, program, args);
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(2), "{engine}: {refused:?}");
        assert!(
            stderr.contains(BUSY_64) && !stderr.contains("U8001"),
            "{engine}: {stderr}"
        );
        assert!(refused.stdout.is_empty(), "{engine}: {refused:?}");
    }
    // A program that does not handle stops runs, in both engines.
    let native = plain.join("target/una/fdoneplain");
    for (engine, program, args) in [
        ("una run", una, &["run", "."][..]),
        ("native", &*native, &[][..]),
    ] {
        let ran = crowded(&plain, 64, 1, program, args);
        assert_eq!(ran.status.code(), Some(0), "{engine}: {ran:?}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "hello\n", "{engine}");
    }
    let _ = std::fs::remove_dir_all(&stopping);
    let _ = std::fs::remove_dir_all(&plain);
}

/// With no descriptor free, the process ends in the system's dynamic loader, before any code
/// of `una` or of the runtime runs, so neither can report it (`spec/13 §5`, #1765): on macOS
/// `dyld` aborts while it opens the shared cache, on Linux the loader cannot open a shared
/// library. The test pins that boundary: should a platform start running the program there,
/// it fails, and the runtime's own report of the case is then due.
#[test]
fn a_run_with_no_free_descriptor_ends_in_the_system_loader() {
    use std::os::unix::process::ExitStatusExt;
    let plain = within_package(
        "fdnone",
        "alive",
        "module alive\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"hello\")\n",
    );
    let pinned = pinned_una::una_with_runtime();
    let una = pinned.as_path();
    let native = plain.join("target/una/fdnone");
    for (what, program, args) in [
        ("una --version", una, &["--version"][..]),
        ("native", &*native, &[][..]),
    ] {
        let ended = crowded(&plain, 64, 0, program, args);
        assert!(ended.stdout.is_empty(), "{what}: {ended:?}");
        if cfg!(target_os = "macos") {
            assert_eq!(ended.status.signal(), Some(6), "{what}: {ended:?}");
            assert!(ended.stderr.is_empty(), "{what}: {ended:?}");
        } else {
            let stderr = String::from_utf8_lossy(&ended.stderr);
            assert_eq!(ended.status.code(), Some(127), "{what}: {ended:?}");
            assert!(
                stderr.contains("error while loading shared libraries")
                    && stderr.contains("Error 24"),
                "{what}: {stderr}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&plain);
}
