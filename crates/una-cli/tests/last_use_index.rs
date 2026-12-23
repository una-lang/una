//! The interpreter's index of last uses (#3507), in place of a set of names kept for each
//! question it asked (#201, #3065), which made the memory of a run quadratic in the length of a
//! function, against the program's own budget.
//!
//! - The answers are the same: over every body of the conformance suite and of the standard
//!   modules it uses, each expression is asked about each name of its body, and the answer held
//!   against the sets (`una-core`'s `tests/common/last_use_reference.rs`). Core IR in which names
//!   repeat, which elaboration never writes, is `una-core`'s `tests/last_use.rs`, and so is the
//!   growth of the index at two sizes ten times apart.
//! - The memory is the program's again: a function of many records runs in the budget it ran in
//!   before #3065.
//! - A budget that the index does not fit ends the run with U6003, as any other does, and never
//!   by the allocator (`spec/11 §7`, ADR 0061).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "../../una-core/tests/common/last_use_reference.rs"]
mod last_use_reference;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use una_core::{Decl, Expectation, Expr, LastUse, Module};

/// The bodies of `module` that the interpreter runs.
fn bodies(module: &Module) -> Vec<&Expr> {
    let mut bodies = Vec::new();
    for decl in &module.decls {
        match decl {
            Decl::Fun(fun) => bodies.push(&fun.body),
            Decl::Pred { body, .. } => bodies.push(body),
            Decl::Handler { ops, .. } => bodies.extend(ops.iter().map(|op| &op.body)),
            _ => {}
        }
    }
    for example in &module.examples {
        bodies.push(&example.body);
        for expectation in &example.expectations {
            if let Expectation::Holds { check, .. } = expectation {
                bodies.push(check);
            }
        }
    }
    bodies
}

/// Every case of the conformance suite: each `.una` file and each package directory of an
/// area.
fn cases() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let mut cases = Vec::new();
    for area in std::fs::read_dir(&root).unwrap() {
        let area = area.unwrap().path();
        if !area.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&area).unwrap() {
            let path = entry.unwrap().path();
            let package = path.join("una.toml").exists() || path.join("ita.una").exists();
            if package || path.extension().is_some_and(|e| e == "una") {
                cases.push(path);
            }
        }
    }
    cases.sort();
    cases
}

/// What the walk of the suite has met.
#[derive(Default)]
struct Met {
    /// The text of each version of a standard module, by its path: each is compared once.
    standard: BTreeMap<String, BTreeSet<String>>,
    cases: usize,
    bodies: usize,
    questions: usize,
    unloaded: Vec<String>,
}

#[test]
fn the_index_answers_as_the_sets_of_names_over_the_conformance_suite() {
    let cases = cases();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(4));
    let next = AtomicUsize::new(0);
    let met = Mutex::new(Met::default());
    let walk = || {
        while let Some(path) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
            let checked = match una_cli::check(path, una_cli::Tier::Zero) {
                Ok(checked) => checked,
                Err(error) => {
                    let mut met = met.lock().unwrap();
                    met.unloaded.push(format!("{}: {error:?}", path.display()));
                    continue;
                }
            };
            // One index for the program, as a run has.
            let mut index = LastUse::default();
            let (mut compared, mut questions) = (0, 0);
            for module in &checked.program.modules {
                if module.path == "prelude" || module.path.starts_with("std.") {
                    let text = una_core::print_module(module);
                    let mut met = met.lock().unwrap();
                    let versions = met.standard.entry(module.path.clone()).or_default();
                    if !versions.insert(text) {
                        continue;
                    }
                }
                for body in bodies(module) {
                    index.add(body, &|_| true).unwrap();
                    questions += last_use_reference::compare(body, &index);
                    compared += 1;
                }
            }
            let mut met = met.lock().unwrap();
            met.cases += 1;
            met.bodies += compared;
            met.questions += questions;
        }
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..workers)
            .map(|_| {
                // The reference recurses once per nested expression.
                std::thread::Builder::new()
                    .stack_size(256 * 1024 * 1024)
                    .spawn_scoped(scope, walk)
                    .unwrap()
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    });
    let met = met.into_inner().unwrap();
    println!(
        "{} questions about {} bodies of {} cases, with the standard modules {:?}",
        met.questions,
        met.bodies,
        met.cases,
        met.standard.keys()
    );
    // Every case loads, or the walk would skip it unseen.
    assert!(met.unloaded.is_empty(), "{}", met.unloaded.join("\n"));
    assert!(met.cases > 1_000, "only {} cases", met.cases);
    assert!(met.bodies > 1_000, "only {} bodies", met.bodies);
    assert!(met.questions > 100_000, "only {} questions", met.questions);
    for module in ["prelude", "std.collections", "std.limit", "std.time"] {
        assert!(met.standard.contains_key(module), "no case has `{module}`");
    }
}

/// A `main` that makes `n` records in a row, each from a field of the one before (#3507).
fn records(n: usize) -> String {
    let mut source = "module main\n\npub kind Rec\n  xs: List[Int]\n  n: Int\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const xs = [1]\n  const r0 = Rec(xs: xs, n: 0)\n".to_owned();
    for i in 1..n {
        writeln!(source, "  const n{i} = r{}.n + 1", i - 1).unwrap();
        writeln!(source, "  const r{i} = Rec(xs: xs, n: n{i})").unwrap();
    }
    writeln!(source, "  @console.print(\"{{r{}.n}}\")", n - 1).unwrap();
    source
}

/// `una run` of [`records`] within `mib` MiB.
fn run(n: usize, mib: usize) -> Output {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("last-use-{n}-{mib}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita records\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/conformance/runtime/map_update_initial_empty/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), records(n)).unwrap();
    let output = Command::new(pinned_una::una())
        .args(["run", ".", "--max-memory", &mib.to_string()])
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .current_dir(&dir)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    output
}

#[test]
fn a_function_of_many_records_runs_in_the_memory_it_ran_in_before() {
    // `v0.5.7` ran both. With a set of names for each question, 500 records needed more than
    // 8 MiB, and 2,000 more than 256.
    for (n, mib) in [(500, 8), (2_000, 48)] {
        let output = run(n, mib);
        assert_eq!(output.status.code(), Some(0), "{n}, {mib} MiB: {output:?}");
        assert_eq!(output.stdout, format!("{}\n", n - 1).as_bytes(), "{n}");
    }
}

#[test]
fn an_index_that_does_not_fit_the_budget_is_u6003() {
    // The index of 5,000 records takes more than 1 MiB. The run ended by the allocator, with
    // status 134, when what it kept for itself passed twice the budget.
    let output = run(5_000, 1);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("U6003"), "{stderr}");
    assert!(
        stderr.contains("this call exceeds the memory limit of 1 MiB"),
        "{stderr}"
    );
}
