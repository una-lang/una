//! ADR 0109 rule 8: the `overflow` obligations of a `systems` package are linear in its `Int`
//! operations, each a quantifier-free query of the size of a fixed-width one. A module with
//! 10, 100 and 1,000 `Int` operations, each proven, verifies in time linear in their number: the
//! cost per operation stays within a factor of 3 from one size to the next, ten times larger.
//! Only the verification is timed, by its processor time in a child of the test binary
//! (`common/cpu.rs`, #1662), and a miss is measured twice more (#341).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/cpu.rs"]
mod cpu;
#[path = "common/timing.rs"]
mod timing;

use std::path::Path;

use una_cli::Tier;

/// A `systems` package of edition `edition` in `dir` with `source` as its one module, `main`,
/// described by `ita.una` and locked by `ita.lock`, the lock of a conformance case of edition
/// 0.4. It has no `run` section, so it declares no budget.
fn package(dir: &Path, edition: &str, source: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!("ita scaling\n  version 0.1.0\n  edition {edition}\n  profile systems\n"),
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/conformance/verification/until_measure/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), source).unwrap();
}

/// A module whose `n` functions each add two bounded `Int` values: one `overflow` obligation
/// each, proven from the refinement of the operands.
fn additions(n: usize) -> String {
    let mut out =
        String::from("module main\n\npub kind Small = Int where it >= 0 and it <= 1000\n");
    for i in 0..n {
        out.push_str(&format!("\npub f{i}(a: Small, b: Small) -> Int = a + b\n"));
    }
    out
}

/// The `overflow` obligations of one pair of [`decimals`]: the sum's result, and the
/// remainder's aligned dividend, quotient, product by the divisor and result.
const PER_PAIR: usize = 5;

/// A module of `n` pairs of functions over bounded decimals, a sum and a remainder by a
/// literal, whose [`PER_PAIR`] `overflow` obligations are proven from the refinement of the
/// operands.
fn decimals(n: usize) -> String {
    let mut out = String::from("module main\n\npub kind Amount = Decimal[2] in 0.00..999.99\n");
    for i in 0..n {
        out.push_str(&format!(
            "\npub f{i}(a: Amount, b: Amount) -> Decimal[2] = a + b\n\npub g{i}(a: Amount) -> Decimal[2] = a.remainder(by: 3.00, scale: 0)\n"
        ));
    }
    out
}

/// ADR 0120 rule 19: the same for decimals in edition 0.5, whose operations carry one
/// obligation per coefficient they compute, a number that depends on the operation only.
#[test]
fn decimal_overflow_obligations_verify_in_linear_cpu_time() {
    if let Some(argument) = cpu::child() {
        let (n, dir) = argument.split_once(' ').unwrap();
        verify_here(Path::new(dir), PER_PAIR * n.parse::<usize>().unwrap());
        cpu::ran();
        return;
    }
    let dir = std::env::temp_dir().join(format!("una-decimal-scaling-{}", std::process::id()));
    let verify = |n: usize| {
        package(&dir, "0.5", &decimals(n));
        cpu::in_child(
            "decimal_overflow_obligations_verify_in_linear_cpu_time",
            &format!("{n} {}", dir.display()),
        )
    };
    let fixed = timing::best_of_three(|| verify(1));
    timing::assert_growth(
        "decimal overflow obligations",
        &[4, 40, 400],
        fixed,
        1e-3,
        30.0,
        verify,
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn int_overflow_obligations_verify_in_linear_cpu_time() {
    if let Some(argument) = cpu::child() {
        let (n, dir) = argument.split_once(' ').unwrap();
        verify_here(Path::new(dir), n.parse().unwrap());
        cpu::ran();
        return;
    }
    let dir = std::env::temp_dir().join(format!("una-systems-scaling-{}", std::process::id()));
    let verify = |n: usize| {
        package(&dir, "0.4", &additions(n));
        cpu::in_child(
            "int_overflow_obligations_verify_in_linear_cpu_time",
            &format!("{n} {}", dir.display()),
        )
    };
    let fixed = timing::best_of_three(|| verify(1));
    // Ten times as many operations take about ten times as long past the fixed cost: within
    // 30, a cost per operation that grows by less than 3; quadratic growth would take 100.
    timing::assert_growth(
        "`Int` overflow obligations",
        &[10, 100, 1_000],
        fixed,
        1e-3,
        30.0,
        verify,
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The measured step, in the child: the tier-1 check of the package in `dir`, whose `n`
/// `overflow` obligations are all proven.
fn verify_here(dir: &Path, n: usize) {
    let checked = una_cli::check(dir, Tier::One).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    // Every coefficient or result carries its obligation, and every one is proven.
    let overflow: Vec<_> = checked
        .verification
        .iter()
        .flat_map(|verification| verification.obligations.iter().zip(&verification.outcomes))
        .filter(|(obligation, _)| obligation.kind == una_diag::ObligationKind::Overflow)
        .collect();
    assert_eq!(overflow.len(), n);
    assert!(
        overflow
            .iter()
            .all(|(_, outcome)| outcome.status == una_diag::ObligationStatus::Proven)
    );
}
