//! Scaling of the label of the code between a request left running and a later timing site (ADR
//! 0116 P9, `types/age.rs`): one walk over the steps of each body, two closures and one search
//! over the call graph, O(V + E + N) in all. Four shapes, each at four sizes: a chain of `n`
//! functions that each make a request in a race, call the next and set a deadline; one function
//! with `n` races and `n` deadlines in turn; one statement of `n` calls between a race and a
//! deadline; and `n` policies whose `via` holds a deadline (`types/via_site.rs`), over a chain of
//! `n` functions that they share. Counted (ADR 0077): the package steps of the timing label and
//! of the package passes must at most double with each doubling, with a margin of 10 %. This file
//! holds one test, so no other test of its binary moves the counters.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.4\"\n\n[trusted]\nmodules = [\"app\"]\n";

const COMMON: &str = "trusted module app\n\nimport std.time (millisecond)\n\nstep(n: Int) -> Int = n + 1\n\nfetch(n: Int) -> internal Int\n  uses @http: Http[get]\n=\n  let r = attempt @http.get(\"https://api.example.com/{n}\", headers: [], key_name: None)\n  if r.is_ok() then 1 else 0\n\nraced() -> Int\n  uses @http: Http[get]\n=\n  let x = first of\n    step(1)\n    fetch(1)\n  0\n\ntimed(n: Int) -> internal Int\n=\n  let w = step(n) within 10 * millisecond\n    if error use 0\n  w\n";

/// `n` functions, each with a race, a call of the next and a deadline.
fn chain(n: usize) -> String {
    let mut text = COMMON.to_owned();
    for i in 0..n {
        let next = if i + 1 == n {
            "step(1)".to_owned()
        } else {
            format!("f{}()", i + 1)
        };
        text.push_str(&format!(
            "\npub f{i}() -> Int\n  uses @http: Http[get]\n=\n  let a = raced()\n  let b = {next}\n  let c = timed(1)\n  0\n"
        ));
    }
    text
}

/// One function with `n` races, `n` calls and `n` deadlines in turn.
fn many(n: usize) -> String {
    let mut text = COMMON.to_owned();
    text.push_str("\npub run() -> Int\n  uses @http: Http[get]\n=\n");
    for i in 0..n {
        text.push_str(&format!(
            "  let a{i} = raced()\n  let b{i} = step({i})\n  let c{i} = timed(1)\n"
        ));
    }
    text.push_str("  0\n");
    text
}

/// A race, then one statement that calls `n` functions, then a deadline.
fn wide(n: usize) -> String {
    let mut text = COMMON.to_owned();
    for i in 0..n {
        text.push_str(&format!("\ng{i}(n: Int) -> Int = n + {i}\n"));
    }
    text.push_str(
        "\npub run() -> Int\n  uses @http: Http[get]\n=\n  let a = raced()\n  let xs = [",
    );
    let calls: Vec<String> = (0..n).map(|i| format!("g{i}(1)")).collect();
    text.push_str(&calls.join(", "));
    text.push_str("]\n  let c = timed(1)\n  0\n");
    text
}

/// `n` policies whose `via` holds a deadline, each called after the last, in a trusted module.
fn policies(n: usize) -> String {
    let mut text =
        "trusted module app\n\nimport std.time (millisecond)\n\nstep(n: Int) -> Int = n + 1\n"
            .to_owned();
    for i in 0..n {
        let inner = if i == 0 {
            "step(k)".to_owned()
        } else {
            format!("shared{}(k)", i - 1)
        };
        text.push_str(&format!(
            "\nshared{i}(k: Int) -> Int = {inner}\n\npub policy p{i}\n  from Int\n  to Int\n  via v{i}\n  purpose \"a test\"\n  owner tests\n\nv{i}(k: Int) -> Int\n=\n  let w: Int = shared{i}(k) within 10 * millisecond\n    if error use 0\n  w\n"
        ));
    }
    text
}

/// The codes of the package `text`, the timing and pass steps its type check took, and the number of
/// constructs it recorded.
fn checked(text: &str) -> (Vec<String>, usize, usize) {
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", MANIFEST.as_bytes());
    // Edition 0.4 is described by `ita.una`; the settings `una.toml` gives are the same, and
    // the project error that names `ita.una` does not matter here, as in `tests/dense.rs`.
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
    let count =
        || una_core::label_counters::timing_steps() + una_core::label_counters::pass_steps();
    let steps = count();
    let check = check_types(&input);
    let steps = count() - steps;
    (
        check
            .diagnostics
            .iter()
            .map(|d| format!("{} {}", d.code.as_str(), d.message))
            .collect(),
        steps,
        check.timing_graph.constructs.len(),
    )
}

#[test]
fn the_age_of_a_request_scales_linearly() {
    let sizes = [250, 500, 1_000, 2_000];
    for (shape, make) in [
        (
            "a chain of races and deadlines",
            chain as fn(usize) -> String,
        ),
        ("races and deadlines in turn", many),
        ("calls in one statement", wide),
        ("deadlines in policies", policies),
    ] {
        let counts: Vec<usize> = sizes
            .iter()
            .map(|&n| {
                let (codes, steps, _) = checked(&make(n));
                assert_eq!(codes, Vec::<String>::new(), "{shape} of {n}");
                steps
            })
            .collect();
        timing::assert_count_growth(shape, &sizes, &counts, 1.1);
    }
}
