//! `una mcp`, a server of the Model Context Protocol over stdin and stdout (ADR 0150), written on
//! `serde_json` alone. The crate reads and writes the protocol, holds the tool table
//! [`TOOLS_VERSION`], checks the arguments of a call and orders the calls. It loads and checks
//! nothing itself: the CLI gives it the function that runs a command ([`Commands`]), so every
//! result is the document that the same command prints with `--json`.
//!
//! The peer is not trusted. What it can ask is the table's five tools, on paths below one
//! [`Root`] that whoever starts the server chooses. Its messages are bounded before they are
//! parsed, one call runs at a time, [`MAX_WAITING`] more may wait, and each has a time limit. No
//! message of the client sets a limit, a grant or the root.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use una_diag::Diagnostic;

mod protocol;
mod root;
mod session;
mod tools;
mod transport;

pub use protocol::{LEGACY_PROTOCOL, PROTOCOL};
pub use root::Root;
pub use session::{MAX_WAITING, serve};
pub use tools::{Call, REFUSAL_SCHEMA, TOOLS_VERSION, Tier};
pub use transport::{MAX_DEPTH, MAX_MESSAGE, MAX_VALUES};

/// How a command ended, by its exit code (`spec/13 §5`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Exit code 0.
    Success,
    /// Exit code 1: errors in the program.
    Errors,
    /// Exit code 2: a usage error.
    Usage,
    /// Exit code 3: an internal compiler error.
    Internal,
}

/// What a command left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// How it ended.
    pub status: Status,
    /// What it wrote to stdout: its document, one line.
    pub stdout: Vec<u8>,
    /// What it wrote to stderr: for a usage error, its message.
    pub stderr: Vec<u8>,
    /// For a usage error that the confinement of the session caused (ADR 0150 rule 2.3), its
    /// kind.
    pub refusal: Option<&'static str>,
    /// Whether it wrote a file.
    pub wrote: bool,
}

/// The commands that the tools run, given by the CLI.
pub trait Commands: Sync {
    /// Runs the command of `call` in the root of the session, whose path the server has checked,
    /// and captures what it prints. When `cancel` is set, its solver children are killed, no
    /// further file is written, it returns at its next check of the flag, and what it returns is
    /// dropped: the next call starts only then. It never writes to the process's own stdout.
    fn run(&self, call: &Call, cancel: &Arc<AtomicBool>) -> Outcome;

    /// The stack, in bytes, of the thread that [`Commands::run`] is called on; `None` for the
    /// system's default.
    fn stack_bytes(&self) -> Option<usize>;
}

/// How the diagnostics of refused messages are written to the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogForm {
    /// One line per diagnostic, `error[U7018]: <message>`.
    Text,
    /// One `una.diagnostic/1` document per line (`spec/13 §1`), as with `--json`.
    Json,
}

/// What a session is given when it starts, and no message changes.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The directory the session is confined to.
    pub root: Root,
    /// The version of `una`, which the server gives as its own.
    pub version: String,
    /// The form of the log.
    pub form: LogForm,
    /// The wall-clock limit of one call, past which it is cancelled.
    pub call_limit: std::time::Duration,
}

/// How a session ended without an error of its input or its output.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The client closed its input between two messages, after `dropped` messages were dropped.
    Normally {
        /// How many messages were dropped, each reported as U7018.
        dropped: usize,
    },
    /// The server refused a line after which it reads no further.
    Refused {
        /// How many messages were dropped before, each reported as U7018.
        dropped: usize,
        /// The U7018 diagnostic of the line that ended the session.
        diagnostic: Box<Diagnostic>,
    },
    /// A command ended with an internal compiler error (U8001). Its response was written, and
    /// the state of the process is not trusted for another call (ADR 0150 rule 1.4).
    Internal,
}

impl Ended {
    /// Whether the session reported a diagnostic of its input, so that the command exits with
    /// code 1.
    pub fn reported(&self) -> bool {
        matches!(
            self,
            Ended::Normally { dropped: 1.. } | Ended::Refused { .. }
        )
    }
}
