//! The root of a session and the check of a path argument (ADR 0150 rules 2.1 and 2.2).

use std::path::{Path, PathBuf};

use una_diag::text::quoted;

/// The most characters of a client's text that a message quotes.
pub(crate) const MAX_QUOTED: usize = 256;

/// The directory a session is confined to, in its canonical form, fixed when the server starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    path: PathBuf,
}

impl Root {
    /// The root at `path`, made canonical once. Refused: a path that does not resolve or is not
    /// a directory, the root of the file system, and `home`, the user's home directory itself,
    /// since a session confined to either is confined to nothing (rule 2.1).
    pub fn open(path: &Path, home: Option<&Path>) -> Result<Root, String> {
        let shown = quoted(&path.display().to_string(), usize::MAX);
        let canonical = std::fs::canonicalize(path)
            .map_err(|error| format!("the root `{shown}` cannot be resolved: {error}"))?;
        if !canonical.is_dir() {
            return Err(format!("the root `{shown}` is not a directory"));
        }
        if canonical.parent().is_none() {
            return Err(format!(
                "the root `{shown}` is the root of the file system, which confines nothing; name the project's directory"
            ));
        }
        if home.is_some_and(|home| same_directory(&canonical, home)) {
            return Err(format!(
                "the root `{shown}` is the home directory, which confines nothing; name the project's directory"
            ));
        }
        Ok(Root { path: canonical })
    }

    /// The canonical path of the root.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Checks the argument `path` before any file is read (rule 2.2): its text
    /// ([`check_text`]), then the root joined with it, made canonical, which must be the root or
    /// below it. A path that does not resolve is refused. O(components) time, and one
    /// canonicalization. The error names the rule and quotes the path escaped.
    pub(crate) fn admits(&self, path: &str) -> Result<(), String> {
        check_text(path)?;
        let shown = quoted(path, MAX_QUOTED);
        let canonical = std::fs::canonicalize(self.path.join(path)).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                format!("the path `{shown}` does not exist below the root")
            } else {
                format!("the path `{shown}` cannot be resolved: {error}")
            }
        })?;
        if canonical.starts_with(&self.path) {
            Ok(())
        } else {
            Err(format!("the path `{shown}` leads outside the root"))
        }
    }
}

/// Whether the canonical directory `root` is the directory that `other` names: by path, and on
/// Unix by identity too, so that no other spelling of the path hides it.
fn same_directory(root: &Path, other: &Path) -> bool {
    let Ok(other) = std::fs::canonicalize(other) else {
        return false;
    };
    if root == other {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(root), Ok(other)) = (std::fs::metadata(root), std::fs::metadata(&other)) {
            return (root.dev(), root.ino()) == (other.dev(), other.ino());
        }
    }
    false
}

/// Checks the text of a path argument, without asking the file system: it is relative, with no
/// Windows drive or UNC prefix, no empty component and no `..` component. A drive prefix is
/// refused on every system, so a call means the same everywhere; `\` separates components on
/// Windows only. O(length).
pub(crate) fn check_text(path: &str) -> Result<(), String> {
    let shown = quoted(path, MAX_QUOTED);
    let bytes = path.as_bytes();
    let drive = bytes.first().is_some_and(u8::is_ascii_alphabetic) && bytes.get(1) == Some(&b':');
    if drive || path.starts_with("\\\\") {
        return Err(format!(
            "the path `{shown}` has a drive or UNC prefix; a path is relative to the root"
        ));
    }
    if path.starts_with('/') || Path::new(path).has_root() || Path::new(path).is_absolute() {
        return Err(format!(
            "the path `{shown}` is absolute; a path is relative to the root"
        ));
    }
    let separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    for component in path.split(separator) {
        if component.is_empty() {
            return Err(format!("the path `{shown}` has an empty component"));
        }
        if component == ".." {
            return Err(format!("the path `{shown}` has a `..` component"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory of this process named `name`.
    fn fresh(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("una-mcp-root-{name}-{}", std::process::id()));
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_text_of_a_path_is_checked_first() {
        for admitted in [".", "a", "a/b.una", "./a", ".hidden", "a..b", "...", "é/x"] {
            assert_eq!(check_text(admitted), Ok(()), "{admitted}");
        }
        for (refused, rule) in [
            ("", "empty component"),
            ("a//b", "empty component"),
            ("a/", "empty component"),
            ("/", "is absolute"),
            ("/etc/passwd", "is absolute"),
            ("//host/share", "is absolute"),
            ("C:\\x", "drive or UNC prefix"),
            ("c:x", "drive or UNC prefix"),
            ("\\\\host\\share", "drive or UNC prefix"),
            ("\\\\?\\C:\\x", "drive or UNC prefix"),
            ("..", "`..` component"),
            ("../x", "`..` component"),
            ("a/../../x", "`..` component"),
            ("a/..", "`..` component"),
        ] {
            let error = check_text(refused).unwrap_err();
            assert!(error.contains(rule), "{refused}: {error}");
        }
    }

    #[test]
    fn a_refused_path_is_quoted_escaped_and_cut() {
        let error = check_text("/\u{1b}[2J\u{202e}x").unwrap_err();
        assert!(!error.chars().any(una_diag::text::hidden), "{error:?}");
        assert!(error.contains("\\u{1b}"), "{error}");
        let error = check_text(&format!("/{}", "a".repeat(100_000))).unwrap_err();
        assert!(error.len() < 1_000, "{}", error.len());
    }

    #[test]
    fn a_path_resolves_inside_the_root() {
        let dir = fresh("inside");
        std::fs::create_dir_all(dir.join("root/pkg")).unwrap();
        std::fs::create_dir_all(dir.join("root-other")).unwrap();
        let root = Root::open(&dir.join("root"), None).unwrap();
        assert_eq!(root.admits("."), Ok(()));
        assert_eq!(root.admits("pkg"), Ok(()));
        assert!(root.admits("missing").unwrap_err().contains("not exist"));
        assert!(root.admits("a\0b").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink("pkg", dir.join("root/within")).unwrap();
            assert_eq!(root.admits("within"), Ok(()));
            // A sibling whose name starts with the root's is outside too.
            for (name, target) in [("up", ".."), ("sibling", "../root-other"), ("abs", "/")] {
                symlink(target, dir.join("root").join(name)).unwrap();
                let error = root.admits(name).unwrap_err();
                assert!(error.contains("outside the root"), "{name}: {error}");
            }
            // Through a link on the way, not only at the end.
            assert!(root.admits("up/root-other").is_err());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_root_that_confines_nothing_is_refused() {
        let dir = fresh("refused");
        std::fs::create_dir_all(dir.join("home/project")).unwrap();
        std::fs::write(dir.join("file"), "x").unwrap();
        let home = dir.join("home");
        assert!(Root::open(&home.join("project"), Some(&home)).is_ok());
        for (path, reason) in [
            (home.clone(), "home directory"),
            (home.join("project/.."), "home directory"),
            (PathBuf::from("/"), "root of the file system"),
            (dir.join("file"), "not a directory"),
            (dir.join("missing"), "cannot be resolved"),
        ] {
            let error = Root::open(&path, Some(&home)).unwrap_err();
            assert!(error.contains(reason), "{}: {error}", path.display());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
