//! A check that its caller stops (ADR 0150 rule 5.2): the hook is called before the work on each
//! module, whatever the size of the package, and a stopped check gives no result.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use una_check::{ModuleInput, PackageInput, check_types, check_types_while};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

/// How often the check of a package of `modules` modules calls its hook, after checking that a
/// hook that stops at any of the calls stops the check there.
fn calls(modules: usize) -> usize {
    let manifest_text = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.2\"\n";
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", manifest_text.as_bytes());
    let settings = parse_manifest(manifest_text).0;
    let files: Vec<_> = (0..modules)
        .map(|at| {
            // A generic function, for the fixpoint of the summaries.
            let text = format!(
                "module m{at}\n\npub same{at}[T](a: T) -> T = a\n\npub one{at}() -> Int = same{at}(1)\n"
            );
            db.add(format!("src/m{at}.una"), text.as_bytes())
        })
        .collect();
    let trees: Vec<_> = files
        .iter()
        .map(|&id| {
            let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_2);
            let parsed = parse(&lexed, id, &interner);
            assert!(lexed.errors.is_empty() && parsed.errors.is_empty());
            (id, parsed.file)
        })
        .collect();
    let input = PackageInput {
        sources: &db,
        interner: &interner,
        single: false,
        modules: trees
            .iter()
            .map(|(id, tree)| ModuleInput {
                id: *id,
                tree,
                broken: false,
            })
            .collect(),
        manifest: Some(manifest),
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    // The error is the number of the call that stopped the check.
    let stopped_at = |at: usize| {
        let mut calls = 0;
        let checked = check_types_while(&input, &mut || {
            calls += 1;
            if calls == at { Err(calls) } else { Ok(()) }
        });
        (checked, calls)
    };
    let (whole, calls) = stopped_at(usize::MAX);
    assert_eq!(whole.unwrap().diagnostics, check_types(&input).diagnostics);
    for at in 1..=calls {
        let (checked, reached) = stopped_at(at);
        assert_eq!(checked.err(), Some(at));
        assert_eq!(reached, at);
    }
    calls
}

#[test]
fn a_check_asks_before_each_module_and_stops_where_it_is_told_to() {
    let (four, eight) = (calls(4), calls(8));
    // At least the two passes over each module that is there.
    assert!(four >= 8, "{four}");
    assert!(eight >= four + 8, "{four} {eight}");
}
