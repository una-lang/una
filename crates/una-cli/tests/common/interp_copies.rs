//! A run of a package by the interpreter inside the test's process, with the copies its debug
//! counter saw (`una_interp::copies`, ADR 0132 rule 17): the counterpart, for the interpreter,
//! of the note a native debug executable writes. `una run` prints no count.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use una_cli::Tier;
use una_interp::{FileFault, Grant, Host, Limits, NotText, World};

/// The maximum call depth of a run.
const DEPTH: usize = 10_000;

/// A world that keeps what the program prints.
#[derive(Default)]
struct Printed(Vec<String>);

impl World for Printed {
    fn print(&mut self, line: &str) {
        self.0.push(line.to_owned());
    }
    fn now(&mut self) -> i64 {
        0
    }
    fn env_var(&mut self, _name: &str) -> Result<Option<String>, NotText> {
        Ok(None)
    }
    fn read_file(&mut self, _path: &Path) -> Result<String, FileFault> {
        Err(FileFault::NotFound)
    }
    fn write_file(&mut self, _path: &Path, _content: &str) -> Result<(), FileFault> {
        Err(FileFault::NotFound)
    }
    fn canonical(&mut self, _path: &Path) -> Option<PathBuf> {
        None
    }
    fn is_link(&mut self, _path: &Path) -> bool {
        false
    }
}

/// The copies between two readings of the counter. An interpreter without a counter, a release
/// build, gives no reading, which fails here: it is never read as no copy.
pub fn between(before: Option<usize>, after: Option<usize>) -> usize {
    let (before, after) = before.zip(after).expect(
        "this build of the interpreter has no copy counter (a release build?), so its copies are unknown, not zero",
    );
    after - before
}

/// Checks the package in `dir`, runs its `main` module's `main` granted the console, and
/// returns the copies the interpreter made and what the program printed, one line each.
pub fn run(dir: &Path) -> (usize, String) {
    let checked = una_cli::check(dir, Tier::Zero).unwrap();
    assert!(
        checked.diagnostics.is_empty(),
        "{}: {:?}",
        dir.display(),
        checked.diagnostics
    );
    let program = checked.program;
    let host = Host {
        grants: vec![Grant::Console],
        keys: BTreeMap::new(),
        virtual_time: false,
        cost_clock: false,
    };
    let stack = una_interp::stack_bytes(DEPTH).unwrap();
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(scope, || {
                let mut world = Printed::default();
                // The counter is the thread's, so it is read on the thread that runs.
                let before = una_interp::copies();
                let run =
                    una_interp::run_main(&program, "main", &mut world, &host, Limits::depth(DEPTH))
                        .unwrap();
                let copies = between(before, una_interp::copies());
                assert!(
                    matches!(run.completion, una_interp::Completion::Ok(_)),
                    "{}: {:?}",
                    dir.display(),
                    run.completion
                );
                let printed = world.0.iter().map(|line| format!("{line}\n")).collect();
                (copies, printed)
            })
            .unwrap()
            .join()
            .unwrap()
    })
}
