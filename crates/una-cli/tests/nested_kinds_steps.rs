//! The cost of comparing the two types of a flow: linear in the size of the types, in every
//! comparison that a check makes, of labels (ADR 0046 rule 2), of refinements and of function
//! types (ADR 0103 rule 4), in the checker and in tier 1. The argument of an invariant parameter
//! is compared both ways, and doing so by two walks at every level would double the work with
//! each one. The test counts the steps (`una_core::label_counters::flow_steps`) and reads no
//! clock. It is alone in its binary, since the counter is the process's.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::path::Path;

use una_cli::Tier;

/// `inner` as the argument of `depth` kinds, one in another, each invariant in its parameter;
/// with `through`, each holds a function type that takes the next.
fn nested(depth: usize, through: bool, inner: &str) -> String {
    (0..depth).fold(inner.to_owned(), |ty, _| {
        if through {
            format!("C[fn({ty}) -> Int]")
        } else {
            format!("C[{ty}]")
        }
    })
}

/// A module whose values of a type nested `depth` deep flow into parameters, binders and results.
fn source(depth: usize, through: bool) -> String {
    let ty = nested(depth, through, "fn(Pos) -> Int");
    format!(
        "module m\n\npub kind Pos = Int where it > 0\n\npub kind C[T]\n  run: fn(T) -> Int\n\ncount(c: {ty}) -> Int = 1\n\npub same(c: {ty}) -> {ty}\n=\n  const again: {ty} = c\n  const n = count(again)\n  if n > 0 then again else c\n"
    )
}

/// The steps that a tier-1 check of the module takes, which reports nothing.
fn steps(dir: &Path, depth: usize, through: bool) -> usize {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita nested_kinds\n  version 0.1.0\n  edition 0.5\n",
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/conformance/verification/invariant_argument_deep_proven/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/m.una"), source(depth, through)).unwrap();
    let before = una_core::label_counters::flow_steps();
    let checked = una_cli::check(dir, Tier::One).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    una_core::label_counters::flow_steps() - before
}

#[test]
fn a_flow_between_nested_kinds_takes_steps_in_proportion_to_its_depth_by_counters() {
    let dir = std::env::temp_dir().join(format!("una-nested-kinds-{}", std::process::id()));
    for through in [false, true] {
        // From the smallest on, so that a walk that doubles with each level fails at 10, before
        // a depth at which it would not end.
        let mut last = steps(&dir, 5, through);
        assert!(last >= 5, "the counter counts: {last}");
        for depth in [10, 20, 40] {
            let now = steps(&dir, depth, through);
            // Twice the depth takes about twice the steps; a quadratic walk would take four
            // times as many, and one that doubles with each level 32 times at the first of these.
            assert!(
                now <= 3 * last,
                "through a function: {through}: {now} steps at depth {depth}, {last} at half of it"
            );
            last = now;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
