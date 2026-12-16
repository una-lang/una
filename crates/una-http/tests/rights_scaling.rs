//! The cost of the rights a serve task holds (`spec/31 §1` rule 9): holding, moving and
//! releasing a right are O(1) each, amortized. Moved from the unit tests of
//! `src/serve/rights.rs` (#2993, choice (a)): it uses only the crate's public API, so its bound
//! goes through the policy of time-based checks of `una-cli/tests/common/timing.rs` (Owner
//! decisions 61 and 67), which a unit test of `src` may not call.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::{Duration, Instant};

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_http::serve::rights::{Rights, Word};

#[test]
fn holding_moving_and_releasing_are_constant_time() {
    // A doubling of the rights held must not double the time per right more than a constant
    // would.
    fn work(n: usize) -> Duration {
        let rights: Rights<usize> = Rights::new();
        let start = Instant::now();
        let words: Vec<Word> = (0..n).map(|i| rights.deliver(0, i).unwrap()).collect();
        for &w in &words {
            assert!(rights.transfer(0, 1, w));
        }
        for &w in words.iter().step_by(2) {
            rights.take(1, w).unwrap();
            rights.release(1, w);
        }
        assert_eq!(rights.end(1).len(), n / 2);
        start.elapsed()
    }
    let small = (0..3).map(|_| work(20_000)).min().unwrap();
    let large = (0..3).map(|_| work(320_000)).min().unwrap();
    // 16 times the rights: linear is 16 times the time, quadratic 256 times. A growth check
    // (Owner decisions 61 and 67, #2993): within 64, red from 160.
    let growth = large.as_secs_f64() / small.as_secs_f64().max(1e-9);
    timing::performance_growth("rights", growth, 16.0, 64.0, || {
        format!("{small:?} for 20,000 rights, {large:?} for 320,000")
    });
}
