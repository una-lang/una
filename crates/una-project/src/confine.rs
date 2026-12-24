//! The directory that a load is confined to (ADR 0150 rules 2.3 and 2.4).
//!
//! `una mcp` reads for a client that it does not trust, so its loads read no file outside the
//! root of the session, where the same command of the CLI follows a link out of it or finds a
//! manifest above it. A confined load that would is refused: what it returns is what the CLI
//! loads, or an error. It can be stopped too: it reads a flag before each file.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::package::LoadError;

/// A directory, in its canonical form, outside which a load reads nothing.
#[derive(Clone, Debug)]
pub struct Confinement {
    root: PathBuf,
    /// Set to stop the loads.
    stop: Option<Arc<AtomicBool>>,
}

impl Confinement {
    /// The confinement to the directory `root`, made canonical once.
    pub fn new(root: &Path) -> std::io::Result<Confinement> {
        Ok(Confinement {
            root: std::fs::canonicalize(root)?,
            stop: None,
        })
    }

    /// The same directory, whose loads end with [`LoadError::Stopped`] once `stop` is set.
    #[must_use]
    pub fn stopped_by(&self, stop: Arc<AtomicBool>) -> Confinement {
        Confinement {
            root: self.root.clone(),
            stop: Some(stop),
        }
    }

    /// The directory, in its canonical form.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Refuses to go on once the flag of [`Confinement::stopped_by`] is set.
    pub fn going(&self) -> Result<(), LoadError> {
        if self
            .stop
            .as_ref()
            .is_some_and(|stop| stop.load(Ordering::Relaxed))
        {
            return Err(LoadError::Stopped);
        }
        Ok(())
    }

    /// Whether the canonical path `path` is the root or below it. O(components).
    pub fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }

    /// Refuses `path` when it resolves outside the root, through a link at its end or on the
    /// way. A path that names nothing is admitted: there is nothing to read, and the load that
    /// comes next says so as the CLI does. Any other failure to resolve it is a refusal too. One
    /// canonicalization.
    pub fn admits(&self, path: &Path) -> Result<(), LoadError> {
        match std::fs::canonicalize(path) {
            Ok(canonical) if self.holds(&canonical) => Ok(()),
            Ok(_) => Err(LoadError::Outside(path.to_path_buf())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(LoadError::Unreadable {
                path: path.to_path_buf(),
                reason: error.to_string(),
            }),
        }
    }
}
