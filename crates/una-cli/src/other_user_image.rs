//! A fixture of another user for the tests of `package.rs` on macOS (#2703): a disk image whose
//! every entry uid 65534 owns, made and mounted with no privilege. Test-only; kept out of
//! `package.rs`, which starts no program (`tests/ita.rs`, rule 31).

use std::path::{Path, PathBuf};

/// Detaches the disk image mounted at its path when dropped, also when a test fails, before
/// the test removes the fixture it is mounted in.
pub(crate) struct Detached(PathBuf);

impl Drop for Detached {
    fn drop(&mut self) {
        let _ = std::process::Command::new("hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&self.0)
            .status();
    }
}

/// Mounts, read-only at `dir/mnt`, a disk image of the tree `dir/stage` whose every entry
/// uid 65534 (`nobody`) owns: a fixture of another user that needs no privilege and no file
/// of the system (#2703; the hosted macOS runners of #2690 cannot read the system file the
/// test used before). An ordinary user cannot give a file away, but can make an HFS+ image
/// of a tree it owns, and macOS honors the owners of an image attached with `-owners on`.
/// Each catalog record of the image holds its owner in its BSD information, big-endian:
/// ownerID, groupID, two flag bytes, then the mode (Apple TN1150, `HFSPlusBSDInfo`). The
/// owner of each record of a directory or a regular file that this user owns is rewritten;
/// the caller checks the owner of every entry it uses on the mounted volume.
pub(crate) fn mount(dir: &Path) -> (PathBuf, Detached) {
    use std::os::unix::fs::MetadataExt;
    use std::process::Command;
    let stage = dir.join("stage");
    let meta = std::fs::metadata(&stage).unwrap();
    let mut owned = meta.uid().to_be_bytes().to_vec();
    owned.extend_from_slice(&meta.gid().to_be_bytes());
    let image = dir.join("theirs.dmg");
    let made = Command::new("hdiutil")
        .args(["create", "-quiet", "-fs", "HFS+", "-volname", "theirs"])
        .args(["-format", "UDRW", "-srcfolder"])
        .arg(&stage)
        .arg(&image)
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "hdiutil create: {}",
        String::from_utf8_lossy(&made.stderr)
    );
    let mut bytes = std::fs::read(&image).unwrap();
    let mut rewritten = 0;
    let mut at = 0;
    while at + 12 <= bytes.len() {
        let kind = u16::from_be_bytes([bytes[at + 10], bytes[at + 11]]) & 0o170000;
        if bytes[at..at + 8] == owned[..] && (kind == 0o040000 || kind == 0o100000) {
            bytes[at..at + 4].copy_from_slice(&65534u32.to_be_bytes());
            rewritten += 1;
            at += 12;
        } else {
            at += 1;
        }
    }
    assert!(
        rewritten > 0,
        "no owner record of this user in {}",
        image.display()
    );
    std::fs::write(&image, &bytes).unwrap();
    let mnt = dir.join("mnt");
    std::fs::create_dir(&mnt).unwrap();
    let attached = Command::new("hdiutil")
        .args(["attach", "-quiet", "-readonly", "-nobrowse", "-noautoopen"])
        .args(["-owners", "on", "-mountpoint"])
        .arg(&mnt)
        .arg(&image)
        .output()
        .unwrap();
    let detached = Detached(mnt.clone());
    assert!(
        attached.status.success(),
        "hdiutil attach: {}",
        String::from_utf8_lossy(&attached.stderr)
    );
    (mnt, detached)
}
