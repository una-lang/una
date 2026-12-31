//! Scaling of the chain of calls counted from the start of the run (`una_core::Program::run_chain`):
//! one pass over the call graph, in the order of its components, O(V + E). A package holds a chain
//! of `n` functions above a `start`, each of which also calls a shared function and starts a task
//! of its own, so that every task is reached from every length of the chain: a walk per `start`
//! would take quadratic time. Timed over a span of 8 times the size, by the shared helper of
//! `una-cli/tests/common/timing.rs` (#1197), which separates linear (about 8 to 12 times) from
//! quadratic (about 64 times) on a shared machine. The largest package stays below the default
//! `--max-depth`, past which the calls would count as unbounded instead.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::Instant;

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.5\"\n";

/// A module of a chain of `n` functions, each of which calls `bump` and starts `work`.
fn app(n: usize) -> String {
    let mut text = String::from(
        "module app\n\nbump(k: Int) -> Int = k + 1\n\nwork(k: Int) -> Unit\n=\n  const r = bump(k)\n  unit\n",
    );
    for i in 0..n {
        text.push_str(&format!(
            "\ng{i}(k: Int) -> Int\n=\n  const a = bump(k)\n  tasks\n    start work(a)\n"
        ));
        if i + 1 < n {
            text.push_str(&format!("  g{}(a)\n", i + 1));
        } else {
            text.push_str("  a\n");
        }
    }
    text.push_str("\npub main() -> Unit\n=\n  const r = g0(1)\n  unit\n");
    text
}

/// The seconds the type check of `text`, a module of a package with no error, took.
fn checked(text: &str) -> f64 {
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", MANIFEST.as_bytes());
    let settings = parse_manifest(MANIFEST).0;
    let id = db.add("src/app.una", text.as_bytes());
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_5);
    let parsed = parse(&lexed, id, &interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "{:?}",
        parsed.errors
    );
    let input = PackageInput {
        sources: &db,
        interner: &interner,
        single: false,
        modules: vec![ModuleInput {
            id,
            tree: &parsed.file,
            broken: false,
        }],
        manifest: Some(manifest),
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    let mut found = check_names(&input);
    let start = Instant::now();
    found.extend(check_types(&input).diagnostics);
    let took = start.elapsed().as_secs_f64();
    let first = found.first().map(|d| d.message.as_str());
    assert!(first.is_none(), "{first:?}");
    took
}

#[test]
fn the_chain_from_the_start_of_the_run_scales_linearly() {
    timing::assert_growth(
        "the chain of calls from the start of the run",
        &[250, 2000],
        0.0,
        timing::FLOOR,
        24.0,
        |n| checked(&app(n)),
    );
}
