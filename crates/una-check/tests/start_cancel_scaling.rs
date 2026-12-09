//! Scaling of what can cancel a started task that holds a reply right (ADR 0123 IF6, issue
//! #2809): the label of every node is closed once per package over the reversed call graph, in
//! O(V + E), and each `start` that moves reply rights then costs O(1) joins. A package of `n`
//! functions that each start a task holding the exchange, reached by a chain of `n` calls and by
//! `n` `within`s on `secret` timing, would take quadratic time with a walk of the callers per
//! `start`, or a walk of the callees per `within`. Timed over a span of 8 times the size, by the
//! shared helper of `una-cli/tests/common/timing.rs` (#1197), which separates linear (about 8 to
//! 12 times) from quadratic (about 64 times) on a shared machine.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::Instant;

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.4\"\n";

/// A module of `n` functions `g<i>`, each starting a task that holds the exchange; a chain of
/// `n` functions `c<i>`, each calling `g<i>` and `c<i+1>`; and one function with a `within` on
/// `secret` timing around each `c<i>`.
fn app(n: usize) -> String {
    let mut text = String::from(
        "module app\n\nimport std.host (Exchange)\nimport std.time (millisecond)\n\nhold(exchange: internal Exchange) -> Unit = unit\n",
    );
    for i in 0..n {
        text.push_str(&format!(
            "\ng{i}(exchange: internal Exchange) -> Int\n=\n  tasks\n    start hold(exchange)\n  1\n"
        ));
        let next = if i + 1 < n {
            format!("c{}(exchange)", i + 1)
        } else {
            "0".to_owned()
        };
        text.push_str(&format!(
            "\nc{i}(exchange: internal Exchange) -> Int\n=\n  let a = g{i}(exchange)\n  {next}\n"
        ));
    }
    text.push_str("\npub respond(exchange: internal Exchange, key: secret Int) -> Int\n=\n");
    for i in 0..n {
        text.push_str(&format!(
            "  let r{i} = c{i}(exchange) + key within 50 * millisecond\n    if error use 0\n"
        ));
    }
    text.push_str("  1\n");
    text
}

/// The codes of the package of size `n`, and the seconds its type check took.
fn checked(n: usize) -> (Vec<String>, f64) {
    let text = app(n);
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", MANIFEST.as_bytes());
    let settings = parse_manifest(MANIFEST).0;
    let id = db.add("src/app.una", text.as_bytes());
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_4);
    let parsed = parse(&lexed, id, &interner);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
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
    assert!(check_names(&input).is_empty());
    let started = Instant::now();
    let check = check_types(&input);
    let took = started.elapsed().as_secs_f64();
    (
        check
            .diagnostics
            .iter()
            .map(|d| format!("{} {}", d.code.as_str(), d.message))
            .collect(),
        took,
    )
}

/// 8 times the `start`s, calls and `within`s take less than 24 times as long, and every
/// `start` is refused once, with U4003.
#[test]
fn what_can_cancel_many_starts_scales_linearly() {
    let span = [250, 2_000];
    timing::assert_growth(
        "what can cancel a `start`",
        &span,
        0.0,
        timing::FLOOR,
        24.0,
        |n| {
            let (codes, took) = checked(n);
            let refused = codes.iter().filter(|c| c.starts_with("U4003 ")).count();
            assert_eq!(refused, n, "{n} starts: {codes:?}");
            assert_eq!(codes.len(), n, "{n} starts: {codes:?}");
            took
        },
    );
}
