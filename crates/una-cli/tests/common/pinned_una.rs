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
//! build. A link is removed once its build was replaced a day ago. The binary finds no native
//! runtime library beside the link, so a test that builds natively does not use it.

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

/// Links the build at `CARGO_BIN_EXE_una` as `CARGO_TARGET_TMPDIR/pinned-una/<inode>/una` and
/// returns that path. Safe for test processes running at once: the link is made in place by
/// one `link`, which either makes the whole name or finds it made, and a name is never
/// renamed over or removed while its build is current. A staged name renamed into place does
/// not do: when the pinned name exists the rename does nothing, and removing the staged name,
/// a second name of a file that other processes are launching, got them killed in the same way
/// (observed under nextest with the first version of this module).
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

/// Removes the links under `parent` other than `current` whose build was replaced a day ago or
/// more: the link is the build's only name left, and its last change of names (the removal of
/// `CARGO_BIN_EXE_una` by an uplift) is a day old. No run of a test binary lasts a day, so no
/// test is using it.
fn remove_stale(parent: &Path, current: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let day = 24 * 60 * 60;
    for entry in entries.flatten() {
        let path = entry.path();
        if path == current {
            continue;
        }
        let replaced = std::fs::metadata(path.join(format!("una{}", std::env::consts::EXE_SUFFIX)))
            .is_ok_and(|metadata| {
                metadata.nlink() == 1
                    && u64::try_from(metadata.ctime()).is_ok_and(|ctime| now >= ctime + day)
            });
        if replaced {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}
