//! Scaling of nested calls into boundaries (ADR 0093 rules 3, 5 and 8): each call reads every
//! grant written among its arguments, so G grants under D nested calls take at most G x D steps.
//! D is bounded by the parser's `MAX_NESTING`, which the first test holds, so the check is linear
//! in the program. Counted by the process-wide counter `pass_steps`; both tests take `COUNTER`,
//! so neither moves it while the other reads it.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::sync::Mutex;

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, MAX_NESTING, SourceDb, lex, parse};

static COUNTER: Mutex<()> = Mutex::new(());

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n[boundaries]\n\"vendor\" = []\n";

const VENDOR: &str =
    "module vendor\n\npub run(a: Int, b: Int, c: Int, f: fn(Int) -> Int) -> Int = f(a + b + c)\n";

/// The grants of each level: the calls of `same` in the lambda that holds it.
const PER_LEVEL: usize = 3;

/// A call into the boundary whose lambda holds the next, `depth` in all, each with
/// [`PER_LEVEL`] calls of a local function among its arguments.
fn nested(depth: usize) -> String {
    let mut text = String::new();
    for level in 0..depth {
        let of = if level == 0 {
            "n".to_owned()
        } else {
            format!("k{}", level - 1)
        };
        text.push_str(&format!(
            "run(same({of}), b: same({of}), c: same({of}), f: fn(k{level}) -> "
        ));
    }
    text.push_str(&format!("same(k{})", depth - 1));
    text.push_str(&")".repeat(depth));
    text
}

/// A module of `width` functions, each a chain of `depth` nested calls.
fn app(width: usize, depth: usize) -> String {
    let chain = nested(depth);
    let mut text = String::from("module app\n\nimport vendor (run)\n\nsame(n: Int) -> Int = n\n");
    for i in 0..width {
        text.push_str(&format!("\npub g{i}(n: Int) -> Int = {chain}\n"));
    }
    text
}

fn parses(depth: usize) -> bool {
    let text = app(1, depth);
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let id = db.add("src/app.una", text.as_bytes());
    let lexed = lex(db.file(id), id, &mut interner);
    parse(&lexed, id, &interner).errors.is_empty()
}

/// The deepest chain of nested calls into a boundary that the parser accepts.
fn deepest() -> usize {
    (1..=MAX_NESTING + 1)
        .find(|&depth| !parses(depth))
        .expect("the parser bounds the nesting")
        - 1
}

/// The pass steps of checking `width` chains of `depth` nested calls, which report nothing.
fn steps(width: usize, depth: usize) -> usize {
    let texts = [
        ("src/vendor.una", VENDOR.to_owned()),
        ("src/app.una", app(width, depth)),
    ];
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", MANIFEST.as_bytes());
    let (settings, errors) = parse_manifest(MANIFEST);
    assert!(errors.is_empty(), "{errors:?}");
    let ids: Vec<_> = texts
        .iter()
        .map(|(path, text)| db.add(*path, text.as_bytes()))
        .collect();
    let parsed: Vec<_> = ids
        .iter()
        .map(|&id| {
            let lexed = lex(db.file(id), id, &mut interner);
            let parsed = parse(&lexed, id, &interner);
            assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
            parsed
        })
        .collect();
    let input = PackageInput {
        sources: &db,
        interner: &interner,
        single: false,
        modules: ids
            .iter()
            .zip(&parsed)
            .map(|(&id, parsed)| ModuleInput {
                id,
                tree: &parsed.file,
                broken: false,
            })
            .collect(),
        manifest: Some(manifest),
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    assert!(check_names(&input).is_empty());
    let before = una_core::label_counters::pass_steps();
    let diagnostics = check_types(&input).diagnostics;
    let after = una_core::label_counters::pass_steps();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    after - before
}

/// Runs `test` on a thread whose stack holds the deepest nesting in an unoptimized build.
fn on_a_large_stack(test: fn()) {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

/// At the deepest nesting that parses, twice the chains take at most twice the steps.
#[test]
fn chains_at_the_nesting_bound_scale_linearly() {
    on_a_large_stack(|| {
        let _counter = COUNTER.lock().unwrap();
        let depth = deepest();
        // Every level costs the parser at least one level of nesting, and few.
        assert!((MAX_NESTING / 8..=MAX_NESTING).contains(&depth), "{depth}");
        let widths = [10, 20, 40, 80];
        let counts: Vec<usize> = widths.iter().map(|&width| steps(width, depth)).collect();
        timing::assert_count_growth("nested calls at the bound", &widths, &counts, 1.1);
    });
}

/// One chain of D nested calls holds O(D) grants, and each call reads those inside it: at most a
/// constant times D x D steps, and never past the parser's bound.
#[test]
fn one_chain_reads_each_grant_once_per_enclosing_call() {
    on_a_large_stack(|| {
        let _counter = COUNTER.lock().unwrap();
        let deepest = deepest();
        for depth in [deepest / 4, deepest / 2, deepest] {
            let taken = steps(1, depth);
            // A level records its own call and those of `same`; the last lambda one more.
            let grants = (PER_LEVEL + 1) * depth + 1;
            // Each grant once per enclosing call, then each crossing's lookups of the same nodes.
            let bound = 3 * grants * depth;
            assert!(taken <= bound, "{depth}: {taken} steps, past {bound}");
            assert!(taken >= depth * depth, "{depth}: only {taken} steps");
        }
    });
}
