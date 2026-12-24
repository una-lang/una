//! `una mcp` (ADR 0150): the Model Context Protocol over the commands of the CLI. Each tool runs
//! the command it names in this process, as `una --json` runs it in the root of the session, and
//! its document is the tool's result.
//!
//! What a call adds to the command only removes authority: a load reads no file outside the root
//! (rules 2.3 and 2.4), a write needs `write: true`, reaches modules only (rule 2.7) and is checked
//! against the root and the package as they were before the load, and a cancelled call writes no
//! further file and ends at its next check of the flag (rule 5.2).
//!
//! The flag is read before each module and each package of the lock is read, before each file is
//! lexed, parsed, formatted or compared, before each pass of the type checker over a module, before
//! each declaration whose obligations are generated, before each query, before each round of
//! `una fix` and before each write. Between two checks lies at most the work on one module or on
//! one package of the lock, or one pass over the whole package, such as the resolution of its
//! names.

use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use una_mcp::{Call, Commands, Ended, LogForm, Outcome, Root, Settings, Status};
use una_project::{Confinement, LoadError};

use crate::args::{Cli, ColorChoice, Command, TierArg};
use crate::{ExitStatus, Guard, Host};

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

/// The limits of a session, set by whoever starts it and by no message (ADR 0150 rule 5.2).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// The wall-clock limit of a solver query, in seconds.
    pub(crate) solver_wallclock: u64,
    /// The memory limit of a solver query, in MiB.
    pub(crate) solver_memory: u64,
    /// The wall-clock limit of a call.
    pub(crate) call: Duration,
}

/// Ends the work of a command with [`LoadError::Stopped`] once the call it serves is cancelled. A
/// command of the command line serves none and always goes on.
pub(crate) fn going(served: Option<&Served>) -> Result<(), LoadError> {
    served.map_or(Ok(()), |served| served.confinement.going())
}

/// One call of a tool, as the command it runs sees it.
#[derive(Debug)]
pub(crate) struct Served {
    /// The root of the session, for this call: its loads end once the call is cancelled.
    confinement: Confinement,
    cancel: Arc<AtomicBool>,
    /// The package directory in its canonical form, as it was before the first load.
    package: OnceLock<PathBuf>,
    /// The kind of the refusal that ended the command, when the confinement caused it.
    refusal: Mutex<Option<&'static str>>,
    wrote: AtomicBool,
}

impl Served {
    /// The call that `cancel` stops, confined as `confinement` is.
    pub(crate) fn new(confinement: &Confinement, cancel: &Arc<AtomicBool>) -> Served {
        Served {
            confinement: confinement.stopped_by(Arc::clone(cancel)),
            cancel: Arc::clone(cancel),
            package: OnceLock::new(),
            refusal: Mutex::new(None),
            wrote: AtomicBool::new(false),
        }
    }

    /// Fixes the package directory of `path`, before its first load: every write of the call is
    /// checked against it, whatever the path leads to by then. One that does not resolve is left
    /// to the load, which says so, and nothing is written.
    pub(crate) fn pin(&self, path: &Path) {
        if self.package.get().is_none()
            && let Ok(package) = std::fs::canonicalize(crate::write_root(path))
        {
            let _ = self.package.set(package);
        }
    }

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

    /// The kind of the refusal that ended the command, when the confinement caused it.
    pub(crate) fn refusal(&self) -> Option<&'static str> {
        *self.refusal.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn refuse(&self, kind: &'static str) {
        *self.refusal.lock().unwrap_or_else(PoisonError::into_inner) = Some(kind);
    }

    /// Checks every file that a command is about to write, before it writes the first
    /// (ADR 0150 rule 2.7): one that leads outside the root of the session, or that is, or that a
    /// link leads to, a manifest or a lock refuses them all. The error is the usage error's
    /// message. One canonicalization for each file. [`Served::write`] checks each again.
    pub(crate) fn admits_writes<'a>(
        &self,
        targets: impl IntoIterator<Item = &'a Path>,
    ) -> Result<(), String> {
        for target in targets {
            let shown = una_diag::text::escaped(&target.display().to_string()).into_owned();
            let resolved = std::fs::canonicalize(target)
                .map_err(|error| crate::cannot_write(target, &error))?;
            if !self.confinement.holds(&resolved) {
                self.refuse(OUTSIDE_ROOT);
                return Err(format!(
                    "`{shown}` leads outside the server's root, and nothing outside it is written"
                ));
            }
            // Without case, since a file system may find a manifest by another spelling of its
            // name.
            let project = |path: &Path| {
                path.file_name().is_some_and(|name| {
                    PROJECT_FILES
                        .iter()
                        .any(|file| name.eq_ignore_ascii_case(file))
                })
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

    /// Writes `text` to the module `target`, as the CLI does, unless the call was cancelled. The
    /// file written must lie in the root of the session and in the package, both as they were
    /// resolved before the load, and it is checked as it is written
    /// ([`una_diag::safe_write::write_inside`]).
    pub(crate) fn write(&self, target: &Path, text: &str) -> io::Result<()> {
        if let Err(stopped) = self.confinement.going() {
            return Err(io::Error::other(stopped.to_string()));
        }
        // Without a package that resolved before the load, nothing is written.
        let Some(package) = self.package.get() else {
            return Err(io::Error::other("its package was not found"));
        };
        let root = self.confinement.root();
        una_diag::safe_write::write_inside(root, package, target, text.as_bytes(), true)
            .inspect_err(|error| {
                // The writer's own refusal, and not one of the operating system.
                if error.kind() == io::ErrorKind::PermissionDenied && error.raw_os_error().is_none()
                {
                    self.refuse(OUTSIDE_ROOT);
                }
            })?;
        self.wrote.store(true, Ordering::Relaxed);
        Ok(())
    }
}

/// The commands of the CLI, as the server runs them.
struct CliCommands<'a> {
    host: Host<'a>,
    confinement: Confinement,
    limits: Limits,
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
                solver_wallclock: self.limits.solver_wallclock,
                solver_memory: self.limits.solver_memory,
            }),
            Call::Fix {
                path,
                tier: at,
                write,
            } => Some(Command::Fix {
                path: PathBuf::from(path),
                tier: tier(at),
                dry_run: !write,
                solver_wallclock: self.limits.solver_wallclock,
                solver_memory: self.limits.solver_memory,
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
        let served = Arc::new(Served::new(&self.confinement, cancel));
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
        Outcome {
            status: match status {
                ExitStatus::Success => Status::Success,
                ExitStatus::Errors => Status::Errors,
                ExitStatus::Usage => Status::Usage,
                ExitStatus::Internal => Status::Internal,
            },
            stdout,
            stderr,
            refusal: served.refusal(),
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
    limits: Limits,
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    host: Host<'_>,
) -> io::Result<ExitStatus> {
    let opened = home(host).and_then(|home| {
        let root = Root::open(root, Some(home.as_path()))?;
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
        limits,
    };
    let settings = Settings {
        root,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        form: if json { LogForm::Json } else { LogForm::Text },
        call_limit: limits.call,
    };
    let input = Box::new(BufReader::new(io::stdin()));
    let ended = una_mcp::serve(input, stdout, stderr, &commands, &settings)?;
    Ok(match ended {
        Ended::Internal => ExitStatus::Internal,
        ended if ended.reported() => ExitStatus::Errors,
        _ => ExitStatus::Success,
    })
}

/// The home directory, which is no root (ADR 0150 rule 2.1): `HOME`. Without it, or when it is
/// not text, the root cannot be compared with it, so the server does not start.
fn home(host: Host<'_>) -> Result<PathBuf, String> {
    match (host.environment)("HOME") {
        Ok(Some(home)) if !home.is_empty() => Ok(PathBuf::from(home)),
        Ok(_) => Err("`HOME` is not set, so the root cannot be checked".to_owned()),
        Err(_) => Err("`HOME` is not valid UTF-8, so the root cannot be checked".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A fresh directory with the package `root/pkg` of `modules` modules, its canonical form.
    fn scratch(name: &str, modules: usize) -> PathBuf {
        let base = std::env::temp_dir().join(format!("una-3422-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let package = base.join("root/pkg");
        std::fs::create_dir_all(package.join("src")).unwrap();
        std::fs::write(
            package.join("una.toml"),
            "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"0.1\"\n",
        )
        .unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../verification.lock"),
            package.join("verification.lock"),
        )
        .unwrap();
        for at in 0..modules {
            let text = format!(
                "module m{at}\n\npub kind Pos{at} = Int where it > 0\n\npub next{at}(n: Pos{at}) -> Pos{at} = n + 1\n"
            );
            std::fs::write(package.join(format!("src/m{at}.una")), text).unwrap();
        }
        std::fs::canonicalize(&base).unwrap()
    }

    fn served(base: &Path) -> Served {
        let confinement = Confinement::new(&base.join("root")).unwrap();
        Served::new(&confinement, &Arc::new(AtomicBool::new(false)))
    }

    /// The package directory replaced, after the load, by a link out of the root: the check of
    /// every file refuses, and so does each write alone, with the kind of the confinement.
    #[cfg(unix)]
    #[test]
    fn a_package_replaced_after_its_load_is_not_written() {
        let base = scratch("replaced", 1);
        let package = base.join("root/pkg");
        let outside = base.join("outside/src");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("m0.una"), "kept").unwrap();
        for whole in [true, false] {
            let served = served(&base);
            crate::package::load_served(&package, &BTreeMap::new(), None, Some(&served)).unwrap();
            std::fs::rename(&package, base.join("root/moved")).unwrap();
            std::os::unix::fs::symlink("../outside", &package).unwrap();
            let target = package.join("src/m0.una");
            if whole {
                let refused = served.admits_writes([target.as_path()]).unwrap_err();
                assert!(refused.contains("outside the server's root"), "{refused}");
            } else {
                served.write(&target, "new").unwrap_err();
            }
            assert_eq!(served.refusal(), Some(OUTSIDE_ROOT));
            assert!(!served.wrote.load(Ordering::Relaxed));
            let kept = std::fs::read_to_string(outside.join("m0.una")).unwrap();
            assert_eq!(kept, "kept");
            std::fs::remove_file(&package).unwrap();
            std::fs::rename(base.join("root/moved"), &package).unwrap();
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_manifest_is_known_by_any_spelling_of_its_case() {
        let base = scratch("case", 1);
        let served = served(&base);
        for name in ["Ita.una", "VERIFICATION.LOCK"] {
            let target = base.join("root").join(name);
            std::fs::write(&target, "module x\n").unwrap();
            served.admits_writes([target.as_path()]).unwrap_err();
            assert_eq!(served.refusal(), Some(NOT_A_MODULE), "{name}");
        }
        let module = base.join("root/pkg/src/m0.una");
        assert_eq!(served.admits_writes([module.as_path()]), Ok(()));
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// The analysis and the generation of the obligations ask whether to go on at least once for
    /// each module, and stop at whatever call says no.
    #[test]
    fn the_work_on_each_module_asks_first() {
        let calls = |modules: usize| {
            crate::on_large_stack(|| {
                let base = scratch(&format!("asks-{modules}"), modules);
                let package = crate::package::load(&base.join("root/pkg")).unwrap();
                let analysis = crate::analyze(&package, None);
                assert!(
                    analysis.diagnostics.is_empty(),
                    "{:?}",
                    analysis.diagnostics
                );
                // The number of calls of each, which stop at the call `at`.
                let run = |at: usize| {
                    let (mut analyzed, mut generated) = (0, 0);
                    let stopped = crate::analyze_while(&package, None, &mut || {
                        analyzed += 1;
                        if analyzed == at { Err(()) } else { Ok(()) }
                    });
                    assert_eq!(stopped.is_err(), analyzed == at);
                    let layout = crate::verification::source_layout(&package);
                    let stopped = una_verify::obligations_while(
                        &analysis.program,
                        &package.sources,
                        layout,
                        &mut || {
                            generated += 1;
                            if generated == at { Err(()) } else { Ok(()) }
                        },
                    );
                    assert_eq!(stopped.is_err(), generated == at);
                    (analyzed, generated)
                };
                let whole = run(usize::MAX);
                for at in 1..=whole.0 {
                    assert_eq!(run(at), (at, at.min(whole.1)));
                }
                std::fs::remove_dir_all(&base).unwrap();
                whole
            })
        };
        let (four, eight) = (calls(4), calls(8));
        // A module is lexed, parsed, formatted and checked, each after a question of its own.
        assert!(eight.0 >= four.0 + 4 * 4, "{four:?} {eight:?}");
        assert!(eight.1 >= four.1 + 4, "{four:?} {eight:?}");
    }
}
