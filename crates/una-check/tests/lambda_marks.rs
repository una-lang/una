//! What the checker marks in the body of a lambda given for an `of` parameter does not depend on
//! the order of the call's arguments: the body runs under what all of them decide (`spec/07 §7`
//! rule 9). Each program calls one construct in such a body, with the argument that decides the
//! call written after the lambda and before it, over `internal` and over `public` data.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeSet;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.4\"\n";

const DECLARED: &str = "module app

import std.time (millisecond)

step(n: Int) -> Int = n + 1

waits(n: Int) -> Int
=
  let r = step(n) within 5 * millisecond
    if error use 0
  r

pick[T: Ord](a: T, f: fn(Bool) -> Int, g: fn() -> T) -> Int
  uses of f
=
  let b = g()
  f(a > b)

idle(n: Int) -> Unit = unit

pub main() -> Unit
=
  tasks
    start idle(1)

";

/// What the check of a program marks in the body of its lambda.
#[derive(Debug, PartialEq, Eq)]
struct Marks {
    /// How many constructs of `run` are `quiet` in Core.
    quiet: usize,
    /// Whether the construct is a call that enters a raised frame (`Program::raised_calls`).
    raised: bool,
    /// Whether the construct is a check point that data above `public` decide.
    switch: bool,
}

/// The marks of the program whose function `run` gives `pick` a lambda with the body `body`,
/// and the argument that decides the call after it (`late`) or before it, labeled `label`.
fn marks(body: &str, late: bool, label: &str) -> Marks {
    let (lambda, given) = (format!("f: fn(x) -> {body}"), "g: fn() -> s");
    let arguments = if late {
        format!("{lambda}, {given}")
    } else {
        format!("{given}, {lambda}")
    };
    let text = format!(
        "{DECLARED}pub run(s: {label}Int, h: fn(Int) -> Int) -> {label}Int = pick(0, {arguments})\n"
    );
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", MANIFEST.as_bytes());
    let settings = parse_manifest(MANIFEST).0;
    let id = db.add("src/app.una", text.as_bytes());
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_4);
    let parsed = parse(&lexed, id, &interner);
    assert!(parsed.errors.is_empty(), "{:?} in\n{text}", parsed.errors);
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
    assert!(check_names(&input).is_empty(), "{text}");
    let check = check_types(&input);
    assert!(
        check.diagnostics.is_empty(),
        "{:?} in\n{text}",
        check.diagnostics
    );
    let core: String = check
        .program
        .modules
        .iter()
        .map(una_core::print_module)
        .collect();
    let run = core.split("fun ").find(|f| f.starts_with("run(")).unwrap();
    let place = text.rfind(body).unwrap();
    let raised: BTreeSet<&str> = check
        .program
        .raised_calls
        .iter()
        .filter(|span| span.file == id && span.start == place)
        .map(|span| &text[span.start..span.end])
        .collect();
    let line = text[..place].matches('\n').count() + 1;
    let column = place - text[..place].rfind('\n').unwrap();
    Marks {
        quiet: run.lines().filter(|line| line.trim() == "quiet").count(),
        raised: raised.contains(body),
        switch: check.timing.iter().any(|site| {
            let start = &site.location.start;
            site.construct == "task switch"
                && start.line as usize == line
                && start.col as usize == column
        }),
    }
}

#[test]
fn a_mark_in_a_lambda_is_the_same_in_every_argument_order() {
    for (body, quiet) in [
        // A function value, whose code is not known.
        ("h(1)", 1),
        // A function that reaches a `within`.
        ("waits(1)", 1),
        // A function that appends no event.
        ("step(1)", 0),
    ] {
        for late in [true, false] {
            assert_eq!(
                marks(body, late, "internal "),
                Marks {
                    quiet,
                    raised: true,
                    switch: true
                },
                "`{body}`, late: {late}"
            );
            assert_eq!(
                marks(body, late, ""),
                Marks {
                    quiet: 0,
                    raised: false,
                    switch: false
                },
                "`{body}` over public data, late: {late}"
            );
        }
    }
}
