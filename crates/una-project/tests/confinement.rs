//! A load confined to a directory (ADR 0150 rules 2.3 and 2.4): what it loads is what
//! `discover` loads, or it is refused.
#![cfg(unix)]
// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use pretty_assertions::assert_eq;
use una_project::{Confinement, LoadError, discover, discover_within};

/// A fresh directory holding `root/pkg`, a package of one module, and `outside`, beside the
/// root, with a module, a manifest and a directory of modules.
fn scratch(name: &str) -> PathBuf {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("confinement-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    for dir in ["root/pkg/src", "outside/src"] {
        std::fs::create_dir_all(base.join(dir)).unwrap();
    }
    for file in ["root/pkg/una.toml", "outside/una.toml"] {
        std::fs::write(base.join(file), "[package]\n").unwrap();
    }
    std::fs::write(base.join("root/pkg/src/a.una"), "module a\n").unwrap();
    std::fs::write(base.join("outside/src/b.una"), "module b\n").unwrap();
    base
}

fn confined(base: &Path, path: &str) -> Result<una_project::Loaded, LoadError> {
    let confinement = Confinement::new(&base.join("root")).unwrap();
    discover_within(&base.join("root").join(path), Some(&confinement))
}

#[test]
fn a_package_inside_loads_as_without_a_confinement() {
    let base = scratch("inside");
    let package = base.join("root/pkg");
    symlink("a.una", package.join("src/link.una")).unwrap();
    std::fs::create_dir_all(base.join("root/shared")).unwrap();
    std::fs::write(base.join("root/shared/c.una"), "module c\n").unwrap();
    symlink("../../shared", package.join("src/shared")).unwrap();
    let free = discover(&package).unwrap();
    assert_eq!(free.files.len(), 4);
    assert_eq!(confined(&base, "pkg").unwrap(), free);
    let file = package.join("src/a.una");
    assert_eq!(confined(&base, "pkg/src/a.una"), discover(&file));
    assert_eq!(confined(&base, "gone"), discover(&base.join("root/gone")));
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_link_out_of_the_directory_refuses_the_package() {
    for (link, target) in [
        ("src/b.una", "../../../outside/src/b.una"),
        ("src/dir", "../../../outside/src"),
        // A link that the walk would not load is refused too.
        ("src/notes.txt", "../../../outside/una.toml"),
        // Through a link inside that leads out.
        ("src/twice.una", "../way/src/b.una"),
        ("ita.una", "../../outside/una.toml"),
        ("verification.lock", "../../outside/una.toml"),
    ] {
        let base = scratch("link");
        let package = base.join("root/pkg");
        symlink("../../outside", package.join("way")).unwrap();
        symlink(target, package.join(link)).unwrap();
        assert!(discover(&package).is_ok(), "{link}");
        assert_eq!(
            confined(&base, "pkg"),
            Err(LoadError::Outside(package.join(link))),
            "{link}"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }
    let base = scratch("whole");
    symlink("../outside", base.join("root/out")).unwrap();
    assert!(matches!(confined(&base, "out"), Err(LoadError::Outside(_))));
    let file = confined(&base, "out/src/b.una");
    assert!(matches!(file, Err(LoadError::Outside(_))));
    // `src` itself, which the walk enters without listing it.
    std::fs::remove_dir_all(base.join("root/pkg/src")).unwrap();
    symlink("../../outside/src", base.join("root/pkg/src")).unwrap();
    assert!(discover(&base.join("root/pkg")).is_ok());
    assert!(matches!(confined(&base, "pkg"), Err(LoadError::Outside(_))));
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_directory_whose_name_starts_with_the_roots_is_outside() {
    let base = scratch("prefix");
    std::fs::rename(base.join("outside"), base.join("root-other")).unwrap();
    symlink(
        "../../../root-other/src/b.una",
        base.join("root/pkg/src/b.una"),
    )
    .unwrap();
    assert!(matches!(confined(&base, "pkg"), Err(LoadError::Outside(_))));
    std::fs::remove_dir_all(&base).unwrap();
}

/// A load that is told to stop loads nothing, whatever it had read, and one that is not goes on.
#[test]
fn a_stopped_load_ends_without_a_package() {
    let base = scratch("stopped");
    let package = base.join("root/pkg");
    let confinement = Confinement::new(&base.join("root")).unwrap();
    for stop in [false, true] {
        let stopped = confinement.stopped_by(Arc::new(AtomicBool::new(stop)));
        let loaded = discover_within(&package, Some(&stopped));
        if stop {
            assert_eq!(loaded, Err(LoadError::Stopped));
        } else {
            assert_eq!(loaded, discover(&package));
        }
        let dependency = package.join("dep");
        std::fs::create_dir_all(dependency.join("src")).unwrap();
        std::fs::write(dependency.join("ita.una"), "ita dep\n").unwrap();
        std::fs::write(dependency.join("src/d.una"), "module d\n").unwrap();
        let mut left = 1_000;
        let loaded = una_project::discover_dependency_confined(
            &dependency,
            "dep",
            &mut left,
            Some(&stopped),
        );
        assert_eq!(loaded.is_err(), stop, "{loaded:?}");
        // A refused dependency takes nothing of the bound.
        assert_eq!(left == 1_000, stop);
    }
    std::fs::remove_dir_all(&base).unwrap();
}
