//! Scaling of the depth floor's checks of calls and lambdas (ADR 0117 amendments of 2026-12-11,
//! B, and of 2026-12-24). An effect is looked at once at the call that performs it. A lambda
//! hands on one effect for each distinct bound to the call that takes it, so a nest of lambdas
//! adds only the factor of those bounds, and each call of a lambda's body is looked at once for the floor from its
//! entry. A package of `n` started functions, each with a nest of lambdas with effects and then
//! one whose recursion `internal` data decide, is timed over a span of 8 times the size, by the
//! shared helper of `una-cli/tests/common/timing.rs` (#1197), which separates linear (about 8 to
//! 12 times) from quadratic (about 64 times) on a shared machine. Then the effects handed on are
//! counted in a nest that grows, whose effects accept one label and then four: at most one for
//! each label at each lambda.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::Instant;

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.5\"\n";

/// A module of `n` started functions, each with four statements with effects in three nested
/// lambdas, and then a lambda whose calls recurse on its `internal` parameter.
fn app(n: usize) -> String {
    let mut text = String::from(
        "module app\n\ndeep(n: internal Int) -> internal Int\n=\n  if n <= 0\n    0\n  else\n    1 + deep(n - 1)\n\nsay(k: Int) -> Int\n  uses @console: Console[print]\n=\n  @console.print(\"{k}\")\n  k\n",
    );
    for i in 0..n {
        text.push_str(&format!(
            "\nf{i}(key: internal Int) -> Unit\n  uses @console: Console[print]\n=\n"
        ));
        for j in 0..4 {
            text.push_str(&format!(
                "  const a{j} = [1].map(each: fn(x) -> [x].map(each: fn(y) -> [y].map(each: fn(z) -> say(z))))\n"
            ));
        }
        text.push_str("  const last = [1].map(each: fn(x) -> deep(key))\n  unit\n");
    }
    text.push_str("\npub main() -> Unit\n  uses @console: Console[print]\n=\n  tasks\n");
    for i in 0..n {
        text.push_str(&format!("    start f{i}(1)\n"));
    }
    text
}

/// A module of one started function that holds `depth` calls, each in the second of the two
/// lambdas of the one before, whose first lambda has an effect that accepts one of `labels`
/// labels, in turn.
fn nest(depth: usize, labels: usize) -> String {
    let accepts = ["public", "internal", "secret", "restricted"];
    let mut text = String::from("module app\n\ncapability Sink\n");
    for (i, label) in accepts.iter().enumerate() {
        text.push_str(&format!("  op e{i}(n: Int) -> Int\n    accepts {label}\n"));
    }
    text.push_str("\nhandler still() for Sink\n");
    for i in 0..accepts.len() {
        text.push_str(&format!("  op e{i}(n) = 0\n"));
    }
    for i in 0..accepts.len() {
        text.push_str(&format!(
            "\ns{i}(k: Int) -> Int\n  uses @s: Sink[e{i}]\n=\n  @s.e{i}(k)\n"
        ));
    }
    let all = "uses @s: Sink[e0, e1, e2, e3]";
    text.push_str(&format!(
        "\ntwo(f: fn(Int) -> Int {all}, g: fn(Int) -> Int {all}) -> Int\n  {all}\n=\n  const a = f(1)\n  g(a)\n\ndeep(n: internal Int) -> internal Int\n=\n  if n <= 0\n    0\n  else\n    1 + deep(n - 1)\n\nf(key: internal Int) -> Unit\n  {all}\n=\n  const a = "
    ));
    for i in 0..depth {
        text.push_str(&format!(
            "two(fn(a{i}) -> s{}(a{i}), g: fn(b{i}) -> ",
            i % labels
        ));
    }
    text.push_str("s0(1)");
    text.push_str(&")".repeat(depth));
    text.push_str("\n  const last = deep(key)\n  unit\n\nrun(key: internal Int) -> Unit\n=\n  f(key) with @s = still()\n\npub main() -> Unit\n=\n  tasks\n    start run(1)\n");
    text
}

/// The diagnostics of `text`, a module of a package, and the seconds its type check took.
fn checked(text: &str) -> (Vec<String>, f64) {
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
    let found = found
        .iter()
        .map(|d| format!("{}: {}", d.code.as_str(), d.message))
        .collect();
    (found, took)
}

#[test]
fn the_depth_floor_of_calls_and_lambdas_scales_linearly() {
    timing::assert_growth(
        "the depth floor of calls and nested lambdas",
        &[100, 800],
        0.0,
        timing::FLOOR,
        24.0,
        |n| {
            let (found, took) = checked(&app(n));
            assert!(found.is_empty(), "{n} functions: {:?}", found.first());
            took
        },
    );
    // In the same test: the count is of the whole process. Four times the nest takes about four
    // times the steps, where handing on every effect would take about sixteen.
    // Deep nesting recurses deeply in the parser and the checker: a large stack, as `una` itself
    // runs them on.
    let count = || {
        for labels in [1, 4] {
            let [small, large] = [16, 64].map(|depth| {
                let before = una_core::label_counters::pass_steps();
                let (found, _) = checked(&nest(depth, labels));
                assert!(found.is_empty(), "{depth} calls: {:?}", found.first());
                una_core::label_counters::pass_steps() - before
            });
            assert!(small >= 16, "{labels} labels: {small} steps");
            assert!(
                large <= 6 * small,
                "{labels} labels: {small} steps, then {large}"
            );
        }
    };
    let thread = std::thread::Builder::new().stack_size(256 << 20);
    thread.spawn(count).unwrap().join().unwrap();
}
