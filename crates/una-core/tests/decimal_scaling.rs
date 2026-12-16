//! The costs of reading a decimal text (ADR 0120, Costs and rule 16): a text past the digit cap
//! [`MAX_INT_DIGITS`] is refused in time linear in its digits, before any conversion, and a text
//! under the cap converts in at most quadratic time. Moved from the unit tests of
//! `src/decimal/tests.rs` (#2993, choice (a)): they use only the crate's public API, so their
//! bounds go through the policy of time-based checks of `una-cli/tests/common/timing.rs` (Owner
//! decisions 61 and 67), which a unit test of `src` may not call.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_core::MAX_INT_DIGITS;
use una_core::bigint::BigInt;
use una_core::decimal::{ParseFailure, parse};

/// The least of three timings of `run`, in seconds.
fn best(mut run: impl FnMut()) -> f64 {
    (0..3)
        .map(|_| {
            let start = std::time::Instant::now();
            run();
            start.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn the_digit_cap_is_shared_and_linear() {
    let at = "9".repeat(MAX_INT_DIGITS - 2);
    assert!(parse(&format!("{at}.99"), 2).is_ok());
    let over = "9".repeat(MAX_INT_DIGITS - 1);
    assert_eq!(parse(&format!("{over}.99"), 2), Err(ParseFailure::TooLong));
    // Leading zeros of the fraction do not count; trailing zeros beyond the scale are dropped.
    let zeros = "0".repeat(10_000);
    assert_eq!(parse(&format!("0.{zeros}"), 2), Ok(BigInt::from(0_i64)));
    // A text of 10^6 digits is refused in linear time: a duration budget of 2 s (Owner decision
    // 61, #2993), which warns before 1.0.0 under three times it.
    let huge = "9".repeat(1_000_000);
    let start = std::time::Instant::now();
    assert_eq!(parse(&huge, 0), Err(ParseFailure::TooLong));
    let took = start.elapsed().as_secs_f64();
    timing::performance("refusing 10^6 digits", took, 2.0, || {
        format!("refusing a text of 10^6 digits took {took}s, against a budget of 2 s")
    });
}

#[test]
fn refusing_a_text_past_the_cap_is_linear_in_its_digits() {
    // ADR 0120, Costs: a text past the digit cap is refused in O(b), before any conversion.
    // From 10^4 to 8 × 10^4 to 6.4 × 10^5 digits, each eight times the last, the time grows
    // about eightfold, against 64 for a quadratic step; the bound, 24, leaves a margin, and a
    // floor of a millisecond keeps the clock's noise out of the ratio. Each step is a growth
    // check (Owner decisions 61 and 67, #2993): red from 44, the midpoint to 64.
    let sizes = [10_000usize, 80_000, 640_000];
    let times: Vec<f64> = sizes
        .iter()
        .map(|&n| {
            let text = "9".repeat(n);
            best(|| assert_eq!(parse(&text, 2), Err(ParseFailure::TooLong)))
        })
        .collect();
    for pair in times.windows(2) {
        let (small, large) = (pair[0].max(1e-3), pair[1].max(1e-3));
        timing::performance_growth("refusing past the cap", large / small, 8.0, 24.0, || {
            format!("{sizes:?} took {times:?}")
        });
    }
}

#[test]
fn parsing_under_the_cap_is_at_most_quadratic_in_its_digits() {
    // ADR 0120 rule 16: under the cap, the conversion to a binary coefficient is O(d²), so from
    // 500 to 4,000 digits, eight times as many, the time grows at most 64-fold; the bound, 192,
    // leaves a margin, and texts of 10 and 100 digits parse exactly. A growth check (Owner
    // decisions 61 and 67, #2993): red from 352, the midpoint to the cubic 512.
    for digits in [10usize, 100, 1_000, 4_298] {
        let text = format!("{}.99", "9".repeat(digits));
        let parsed = parse(&text, 2).unwrap();
        assert_eq!(parsed.to_string().len(), digits + 2);
    }
    let time = |n: usize| {
        let text = "7".repeat(n);
        best(|| {
            parse(&text, 0).unwrap();
        })
    };
    let (small, large) = (time(500).max(1e-4), time(4_000).max(1e-4));
    timing::performance_growth("parsing under the cap", large / small, 8.0, 192.0, || {
        format!("{small} {large}")
    });
}
