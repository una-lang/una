//! `una mcp` (ADR 0150): the Model Context Protocol over the commands of the CLI. Each tool runs
//! the command it names in this process, as `una --json` runs it in the root of the session, and
//! its document is the tool's result.
//!
//! What a call adds to the command only removes authority: a load reads no file outside the root
//! (rules 2.3 and 2.4), a write needs `write: true` and reaches modules only (rule 2.7), and a
//! cancelled call writes no further file.

use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use una_mcp::{Call, Commands, Ended, LogForm, Outcome, Root, Settings, Status};
use una_project::{Confinement, LoadError};

use crate::args::{Cli, ColorChoice, Command, TierArg};
use crate::{ExitStatus, Guard, Host};

/// The wall-clock limit of one call (ADR 0150 rule 5.2).
const CALL_LIMIT: Duration = Duration::from_secs(600);

/// The kinds of the refusals of the confinement, in `una.mcp-refusal/1` (`spec/13 §5`).
const OUTSIDE_ROOT: &str = "outside-root";
const MANIFEST_ABOVE_ROOT: &str = "manifest-above-root";
const NOT_A_MODULE: &str = "not-a-module";

/// The files of a package that no call writes (ADR 0150 rule 2.7): its manifests and locks.
const PROJECT_FILES: [&str; 5] = [
    "ita.una",
    "itaty.una",
    "una.toml",
    "ita.lock",
    "verification.lock",
];

/// One call of a tool, as the command it runs sees it.
#[derive(Debug)]
pub(crate) struct Served {
    confinement: Confinement,
    cancel: Arc<AtomicBool>,
    /// The kind of the refusal that ended the command, when the confinement caused it.
    refusal: Mutex<Option<&'static str>>,
    wrote: AtomicBool,
}

impl Served {
    /// The directory that the call's loads are confined to.
    pub(crate) fn confinement(&self) -> &Confinement {
        &self.confinement
    }

    /// The flag that is set when the call is cancelled, for its solvers.
    pub(crate) fn cancel(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    /// Notes the kind of `error` when the confinement refused the load.
    pub(crate) fn note(&self, error: &LoadError) {
        match error {
            LoadError::Outside(_) => self.refuse(OUTSIDE_ROOT),
            LoadError::ManifestAbove(_) => self.refuse(MANIFEST_ABOVE_ROOT),
            _ => {}
        }
    }

    fn refuse(&self, kind: &'static str) {
        *self.refusal.lock().unwrap_or_else(PoisonError::into_inner) = Some(kind);
    }

    /// Checks every file that a command is about to write, before it writes the first
    /// (ADR 0150 rule 2.7): one that is, or that a link leads to, a manifest or a lock refuses
    /// them all. The error is the usage error's message. One canonicalization for each file.
    pub(crate) fn admits_writes<'a>(
        &self,
        targets: impl IntoIterator<Item = &'a Path>,
    ) -> Result<(), String> {
        for target in targets {
            let shown = una_diag::text::escaped(&target.display().to_string()).into_owned();
            let resolved = std::fs::canonicalize(target)
                .map_err(|error| format!("cannot write `{shown}`: {error}"))?;
            let project = |path: &Path| {
                path.file_name()
                    .is_some_and(|name| PROJECT_FILES.iter().any(|file| name == *file))
            };
            if project(target) || project(&resolved) {
                self.refuse(NOT_A_MODULE);
                return Err(format!(
                    "`{shown}` is a manifest or a lock, and a tool writes modules only"
                ));
            }
        }
        Ok(())
    }

    /// Writes `text` to the module `target` of the package at `root`, as the CLI does, unless
    /// the call was cancelled.
    pub(crate) fn write(&self, root: &Path, target: &Path, text: &str) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("the call was cancelled"));
        }
        crate::write_through_rename(root, target, text)?;
        self.wrote.store(true, Ordering::Relaxed);
        Ok(())
    }
}

/// The commands of the CLI, as the server runs them.
struct CliCommands<'a> {
    host: Host<'a>,
    confinement: Confinement,
    solver_wallclock: u64,
    solver_memory: u64,
}

impl CliCommands<'_> {
    /// The command line that `call` stands for (ADR 0150 rule 1.3). It is built as a value, so
    /// no text of the client is ever read as an option.
    fn command_line(&self, call: &Call) -> Cli {
        let tier = |tier: &una_mcp::Tier| match tier {
            una_mcp::Tier::Zero => TierArg::Zero,
            una_mcp::Tier::One => TierArg::One,
        };
        let command = match call {
            Call::Check { path, tier: at } => Some(Command::Check {
                path: PathBuf::from(path),
                tier: tier(at),
                dump_core: None,
                timings: None,
                solver_wallclock: self.solver_wallclock,
                solver_memory: self.solver_memory,
            }),
            Call::Fix {
                path,
                tier: at,
                write,
            } => Some(Command::Fix {
                path: PathBuf::from(path),
                tier: tier(at),
                dry_run: !write,
                solver_wallclock: self.solver_wallclock,
                solver_memory: self.solver_memory,
            }),
            Call::Fmt { path, write } => Some(Command::Fmt {
                path: PathBuf::from(path),
                check: !write,
            }),
            Call::Explain { code } => Some(Command::Explain { code: code.clone() }),
            Call::Version => None,
        };
        Cli {
            json: true,
            color: ColorChoice::Never,
            version: command.is_none(),
            command,
        }
    }
}

impl Commands for CliCommands<'_> {
    fn run(&self, call: &Call, cancel: &Arc<AtomicBool>) -> Outcome {
        let served = Arc::new(Served {
            confinement: self.confinement.clone(),
            cancel: Arc::clone(cancel),
            refusal: Mutex::new(None),
            wrote: AtomicBool::new(false),
        });
        let line = self.command_line(call);
        // A panic is U8001 with its document, as for every command (`spec/13 §5`).
        let guard = Guard {
            json: true,
            held: true,
            location: crate::panic_location(line.command.as_ref()),
        };
        let host = Host {
            served: Some(&served),
            ..self.host
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let status = guard.run(&mut stdout, &mut stderr, |stdout, stderr| {
            crate::run_command(Vec::new(), Some(line), stdout, stderr, host)
        });
        let refusal = *served
            .refusal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Outcome {
            status: match status {
                ExitStatus::Success => Status::Success,
                ExitStatus::Errors => Status::Errors,
                ExitStatus::Usage => Status::Usage,
                ExitStatus::Internal => Status::Internal,
            },
            stdout,
            stderr,
            refusal,
            wrote: served.wrote.load(Ordering::Relaxed),
        }
    }

    fn stack_bytes(&self) -> Option<usize> {
        // The stack that `una` gives a command's thread (#2264), unless the system refuses it.
        crate::large_stack_allowed()
            .is_ok()
            .then_some(una_core::depth::STACK_BYTES)
    }
}

/// `una mcp [root]`: serves the session on the process's stdin and on `stdout` until the client
/// closes the input. The root is checked first, then becomes the current directory, once, since
/// the paths of a call are relative to it. A root that is refused is a usage error, exit code 2.
/// A session that refused a message exits with code 1, and one whose command ended with an
/// internal compiler error with code 3 (ADR 0150 rules 1.4, 2.1 and 3.4).
pub(crate) fn serve(
    root: &Path,
    (solver_wallclock, solver_memory): (u64, u64),
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    host: Host<'_>,
) -> io::Result<ExitStatus> {
    let opened = home(host).and_then(|home| {
        let root = Root::open(root, home.as_deref())?;
        let confinement = Confinement::new(root.path())
            .map_err(|error| format!("the root cannot be resolved: {error}"))?;
        std::env::set_current_dir(root.path())
            .map_err(|error| format!("the root cannot be entered: {error}"))?;
        Ok((root, confinement))
    });
    let (root, confinement) = match opened {
        Ok(opened) => opened,
        Err(refused) => {
            writeln!(stderr, "error: {refused}")?;
            return Ok(ExitStatus::Usage);
        }
    };
    let commands = CliCommands {
        host,
        confinement,
        solver_wallclock,
        solver_memory,
    };
    let settings = Settings {
        root,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        form: if json { LogForm::Json } else { LogForm::Text },
        call_limit: CALL_LIMIT,
    };
    let input = Box::new(BufReader::new(io::stdin()));
    let ended = una_mcp::serve(input, stdout, stderr, &commands, &settings)?;
    Ok(match ended {
        Ended::Internal => ExitStatus::Internal,
        ended if ended.reported() => ExitStatus::Errors,
        _ => ExitStatus::Success,
    })
}

/// The home directory, which is no root (ADR 0150 rule 2.1): `HOME`, `None` when it is unset or
/// empty. One that is not text cannot be compared, so the server does not start.
fn home(host: Host<'_>) -> Result<Option<PathBuf>, String> {
    match (host.environment)("HOME") {
        Ok(home) => Ok(home.filter(|home| !home.is_empty()).map(PathBuf::from)),
        Err(_) => Err("`HOME` is not valid UTF-8, so the root cannot be checked".to_owned()),
    }
}
