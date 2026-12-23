//! The `una` binary under test, at a path that no build replaces while the test runs (#2266).
//!
//! `CARGO_BIN_EXE_una` is `target/<profile>/una`, the file that Cargo uplifts from `deps/`
//! after each link of `una-cli`: it removes the path, then links or copies the new build to
//! it. Another Cargo command in the same target directory (a build with another feature set,
//! a doctest run) does this while the tests run. On macOS, `syspolicyd` scans a newly launched
//! executable through its path; when the path is missing at that moment, it kills the process
//! with SIGKILL ("Terminating process due to Malware rejection"). The killed run prints
//! nothing, and a test that compares runs, such as the determinism test, fails although `una`
//! is deterministic. A relink between two runs of one test also compares two different builds.
//!
//! [`una`] is a hard link to the build that the test process first finds at
//! `CARGO_BIN_EXE_una`, under `CARGO_TARGET_TMPDIR/pinned-una/<inode>/una`: a path that only
//! this module writes and that never goes missing while a test can use it. Every run of a test
//! process executes that one build. The processes of a test binary share the link of one build
//! (named by its inode, which the link keeps in use), so the first-launch scan happens once per
//! build. A link is removed once its build was replaced a day ago.
//!
//! `una build` links the native runtime library that it finds beside the binary it runs as
//! (`libuna_rt.a`, ADR 0059 rule 2), which is not beside that link. [`una_with_runtime`] is the
//! same build in a directory of its own that also holds a symbolic link to the runtime library
//! beside `CARGO_BIN_EXE_una`, so the tests that build natively run a pinned `una` too (#2451).
//! Every test of `una-cli` that starts `una` starts one of the two, or the held test build of
//! `native_build::hooked_una`, which is pinned in the same way (#2201).

// Each test file uses its own subset of these helpers.
#![allow(dead_code)]

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// The pinned `una` binary of this test process, made on the first call.
pub fn una() -> &'static Path {
    static PINNED: OnceLock<PathBuf> = OnceLock::new();
    PINNED.get_or_init(pin)
}

/// The name of the runtime library that `una build` looks for beside `una`.
const RUNTIME: &str = "libuna_rt.a";

/// The pinned `una` of this test process ([`una`]) in a directory where `una build` finds the
/// runtime library beside `CARGO_BIN_EXE_una`: `<pinned-una>/<inode of the build>-rt/`, which
/// holds a hard link to the build and a symbolic link to that library. The library is read,
/// not launched, so no first-launch scan meets its path missing, and a symbolic link costs no
/// copy of it (more than 100 MB in a debug build), which Cargo rewrites at each build of
/// `una-rt`. The library is deliberately not pinned (review 1 of #2553, L3): a concurrent build
/// of `una-rt` in the same target directory can leave it missing for a moment, or newer than
/// the pinned `una`, while a test builds natively. Pinning it would take a hard link in a
/// directory named by both inodes and a cleanup of its own, for an exposure that only a second
/// Cargo command building `una-rt` during the tests opens. When no runtime library is built there (a test that builds natively calls
/// `native_build::runtime` first), it is [`una`] itself, which finds none, as
/// `CARGO_BIN_EXE_una` would not either. The build of `una` is the one pinned first in every
/// case, so the runs of a test execute one build.
pub fn una_with_runtime() -> PathBuf {
    static BESIDE: OnceLock<PathBuf> = OnceLock::new();
    let pinned = una();
    let source = Path::new(env!("CARGO_BIN_EXE_una"))
        .parent()
        .unwrap()
        .join(RUNTIME);
    if let Some(beside) = BESIDE.get() {
        return beside.clone();
    }
    if !source.exists() {
        return pinned.to_path_buf();
    }
    BESIDE
        .get_or_init(|| {
            let inode = std::fs::metadata(pinned).unwrap().ino();
            let dir = pinned
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join(format!("{inode}-rt"));
            std::fs::create_dir_all(&dir).unwrap();
            let una = dir.join(format!("una{}", std::env::consts::EXE_SUFFIX));
            // Each link is made in place by one call, which makes the whole name or finds it
            // made, as in `try_pin`.
            if let Err(error) = std::fs::hard_link(pinned, &una) {
                assert!(
                    error.kind() == std::io::ErrorKind::AlreadyExists,
                    "cannot link {} as {}: {error}",
                    pinned.display(),
                    una.display()
                );
            }
            if let Err(error) = std::os::unix::fs::symlink(&source, dir.join(RUNTIME)) {
                assert!(
                    error.kind() == std::io::ErrorKind::AlreadyExists,
                    "cannot link {} into {}: {error}",
                    source.display(),
                    dir.display()
                );
            }
            assert_eq!(std::fs::metadata(&una).unwrap().ino(), inode);
            assert_eq!(
                std::fs::read_link(dir.join(RUNTIME)).unwrap(),
                source,
                "{}",
                dir.display()
            );
            una
        })
        .clone()
}

/// Links the build at `CARGO_BIN_EXE_una` as `CARGO_TARGET_TMPDIR/pinned-una/<inode>/una` and
/// returns that path. Safe for test processes running at once: the link is made in place by
/// one `link`, which either makes the whole name or finds it made, and a name is never
/// renamed over or removed while its build is current. A staged name renamed into place does
/// not do: when the pinned name exists the rename does nothing, and removing the staged name,
/// a second name of a file that other processes are launching, got them killed in the same way
/// (observed under nextest with the first version of this module).
///
/// The same holds for any other name of this file, wherever it is: `native_build::hold_test_build`
/// links in place too, and a test that needs `una` at a place of its own copies it (#3498).
fn pin() -> PathBuf {
    let source = Path::new(env!("CARGO_BIN_EXE_una"));
    let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pinned-una");
    std::fs::create_dir_all(&parent).unwrap();
    // Cargo's uplift leaves the path missing for a few milliseconds, and may replace the build
    // between the two steps of `try_pin`: try again, for up to a minute, which no uplift takes.
    let mut waited = Duration::ZERO;
    loop {
        let problem = match try_pin(source, &parent) {
            Ok(Some(pinned)) => {
                remove_stale(&parent, pinned.parent().unwrap());
                return pinned;
            }
            Ok(None) => format!("{} changed while it was pinned", source.display()),
            Err(error) => {
                assert!(
                    error.kind() == std::io::ErrorKind::NotFound,
                    "cannot pin {}: {error}",
                    source.display()
                );
                format!("{} is missing: {error}", source.display())
            }
        };
        assert!(waited < Duration::from_secs(60), "{problem}");
        std::thread::sleep(Duration::from_millis(10));
        waited += Duration::from_millis(10);
    }
}

/// The link of `source` under `parent`, named by the inode that `source` has now, if the name
/// is a link to that inode; `None` when `source` was replaced between the two steps.
fn try_pin(source: &Path, parent: &Path) -> std::io::Result<Option<PathBuf>> {
    let inode = std::fs::metadata(source)?.ino();
    let dir = parent.join(inode.to_string());
    std::fs::create_dir_all(&dir)?;
    let pinned = dir.join(format!("una{}", std::env::consts::EXE_SUFFIX));
    match std::fs::hard_link(source, &pinned) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    Ok((std::fs::metadata(&pinned)?.ino() == inode).then_some(pinned))
}

/// Removes the directories under `parent` other than `current` whose build was replaced a day
/// ago or more: the links under `parent` are the build's only names left (its link count is the
/// number of them, the directories of [`una_with_runtime`] included), and its last change of
/// names (the removal of `CARGO_BIN_EXE_una` by an uplift) is a day old. No run of a test
/// binary lasts a day, so no test is using it.
fn remove_stale(parent: &Path, current: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let day = 24 * 60 * 60;
    let name = format!("una{}", std::env::consts::EXE_SUFFIX);
    let builds: Vec<(PathBuf, std::fs::Metadata)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let metadata = std::fs::metadata(path.join(&name)).ok()?;
            Some((path, metadata))
        })
        .collect();
    // The links to each build under `parent`.
    let mut ours = std::collections::BTreeMap::<u64, u64>::new();
    for (_, metadata) in &builds {
        *ours.entry(metadata.ino()).or_default() += 1;
    }
    // The links this call removed, of each build: removing one changes the build's link count
    // and change time, which the check below expects.
    let mut removed = std::collections::BTreeMap::<u64, u64>::new();
    for (path, metadata) in &builds {
        if path == current {
            continue;
        }
        let replaced = ours.get(&metadata.ino()) == Some(&metadata.nlink())
            && u64::try_from(metadata.ctime()).is_ok_and(|ctime| now >= ctime + day);
        if replaced
            && unchanged(&path.join(&name), metadata, &removed)
            && std::fs::remove_dir_all(path).is_ok()
        {
            *removed.entry(metadata.ino()).or_default() += 1;
        }
    }
}

/// Whether the build at `at` is still the one `seen` described, checked just before its
/// directory is removed (review 1 of #2553, L2): the same inode, with the links this call
/// removed (`removed`) as the only change of its link count, and, when this call removed none,
/// the same change time. Another cleaner, or a new build that reuses the inode number and is
/// pinned under the same name, changes one of them, and the directory is kept.
fn unchanged(
    at: &Path,
    seen: &std::fs::Metadata,
    removed: &std::collections::BTreeMap<u64, u64>,
) -> bool {
    let Ok(now) = std::fs::metadata(at) else {
        return false;
    };
    let ours = removed.get(&seen.ino()).copied().unwrap_or(0);
    now.ino() == seen.ino()
        && Some(now.nlink()) == seen.nlink().checked_sub(ours)
        && (ours > 0 || (now.ctime(), now.ctime_nsec()) == (seen.ctime(), seen.ctime_nsec()))
}
