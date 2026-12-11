//! The guard of #2661, end to end (#2669): a canonical form that does not parse is a bug of the
//! formatter, so `una fmt`, `una fix` and `una fmt ita.una` (or `itaty.una`) refuse it with the
//! internal error U8001, exit with 3 (`spec/13 §5`), and write nothing. The formatter is meant
//! never to print such a form, so the test hook `UNA_TEST_UNPARSABLE_CANONICAL` of the
//! toolchain's test builds (`unparsable_hook` in `src/lib.rs`) appends a line `)` to every
//! canonical form, which no grammar reads. Without the hook, the same commands write the
//! canonical form.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use pretty_assertions::assert_eq;

/// The test hook that makes every canonical form unparsable.
const HOOK: &str = "UNA_TEST_UNPARSABLE_CANONICAL";

/// A manifest of edition 0.5 that is not in its canonical form, and that form.
const MANIFEST: &str = "ita  guard\n  edition 0.5\n  version   0.1.0\n";
const MANIFEST_CANONICAL: &str = "ita guard\n  version 0.1.0\n  edition 0.5\n";

/// A module that is not in its canonical form, and that form.
const MODULE: &str = "module m\n\npub one()  ->  Int = 1\n";
const MODULE_CANONICAL: &str = "module m\n\npub one() -> Int = 1\n";

/// A workspace file that is not in its canonical form (blank lines at its end), and that form.
const WORKSPACE: &str = "itaty\n  members\n    \"app\"\n\n\n";
const WORKSPACE_CANONICAL: &str = "itaty\n  members\n    \"app\"\n";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A fresh package `name`: `ita.una`, a lock, and the module `src/m.una`, none of them in its
/// canonical form but the lock.
fn package(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("format-guard")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("ita.una"), MANIFEST).unwrap();
    std::fs::copy(
        root().join("tests/conformance/types/module_constant_too_large/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/m.una"), MODULE).unwrap();
    dir
}

/// A fresh workspace directory `name` with an `itaty.una` not in its canonical form.
fn workspace(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("format-guard")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("itaty.una"), WORKSPACE).unwrap();
    dir
}

/// Runs `una` in `dir` with `args`, with the test hook when `hooked`.
fn una(dir: &Path, hooked: bool, args: &[&str]) -> Output {
    let mut command = Command::new(pinned_una::una());
    command
        .args(args)
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .env_remove("UNA_PROOF_KEY")
        .env_remove(HOOK)
        .current_dir(dir);
    if hooked {
        command.env(HOOK, "1");
    }
    command.output().unwrap()
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// The exit code is 3 and stderr reports U8001.
fn assert_refused(output: &Output, what: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{what}: {output:?}");
    assert!(stderr.contains("U8001"), "{what}: {stderr}");
    assert!(
        stderr.contains("the canonical form of this file does not parse"),
        "{what}: {stderr}"
    );
}

#[test]
fn fmt_and_fix_refuse_an_unparsable_canonical_form_and_write_nothing() {
    let dir = package("modules-hooked");
    assert_refused(&una(&dir, true, &["fmt", "."]), "una fmt");
    assert_eq!(read(dir.join("src/m.una")), MODULE);
    // `--check` neither compares the form nor reports U7001 against it.
    let check = una(&dir, true, &["fmt", "--check", "."]);
    assert_refused(&check, "una fmt --check");
    assert!(
        !String::from_utf8_lossy(&check.stderr).contains("U7001"),
        "{check:?}"
    );
    assert_refused(&una(&dir, true, &["fix", "--tier", "0", "."]), "una fix");
    assert_eq!(read(dir.join("src/m.una")), MODULE);
    // `una fmt` of the package leaves `ita.una` alone, hooked or not.
    assert_eq!(read(dir.join("ita.una")), MANIFEST);
}

#[test]
fn fmt_and_fix_write_the_canonical_form_without_the_hook() {
    let dir = package("modules-fmt");
    let fmt = una(&dir, false, &["fmt", "."]);
    assert_eq!(fmt.status.code(), Some(0), "{fmt:?}");
    assert_eq!(read(dir.join("src/m.una")), MODULE_CANONICAL);
    let dir = package("modules-fix");
    let fix = una(&dir, false, &["fix", "--tier", "0", "."]);
    assert_eq!(fix.status.code(), Some(0), "{fix:?}");
    assert_eq!(read(dir.join("src/m.una")), MODULE_CANONICAL);
}

#[test]
fn fmt_of_a_project_file_refuses_an_unparsable_canonical_form_and_writes_nothing() {
    let dir = package("ita-hooked");
    assert_refused(&una(&dir, true, &["fmt", "ita.una"]), "una fmt ita.una");
    assert_eq!(read(dir.join("ita.una")), MANIFEST);
    let check = una(&dir, true, &["fmt", "--check", "ita.una"]);
    assert_refused(&check, "una fmt --check ita.una");
    assert!(
        !String::from_utf8_lossy(&check.stderr).contains("U7001"),
        "{check:?}"
    );
    assert_eq!(read(dir.join("ita.una")), MANIFEST);
    let dir = workspace("itaty-hooked");
    assert_refused(&una(&dir, true, &["fmt", "itaty.una"]), "una fmt itaty.una");
    assert_eq!(read(dir.join("itaty.una")), WORKSPACE);
}

#[test]
fn fmt_of_a_project_file_writes_the_canonical_form_without_the_hook() {
    let dir = package("ita-fmt");
    let fmt = una(&dir, false, &["fmt", "ita.una"]);
    assert_eq!(fmt.status.code(), Some(0), "{fmt:?}");
    assert_eq!(read(dir.join("ita.una")), MANIFEST_CANONICAL);
    let dir = workspace("itaty-fmt");
    let fmt = una(&dir, false, &["fmt", "itaty.una"]);
    assert_eq!(fmt.status.code(), Some(0), "{fmt:?}");
    assert_eq!(read(dir.join("itaty.una")), WORKSPACE_CANONICAL);
}
