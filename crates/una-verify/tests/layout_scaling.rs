//! Scaling of the normalization of a goal's layout (`unwrap_layout`): a goal whose calls wrap
//! their arguments over lines is normalized in time linear in its bytes. Moved from the unit
//! tests of `src/generate.rs` (#2993, choice (a)): it uses only the crate's public API, so its
//! bound goes through the policy of time-based checks of `una-cli/tests/common/timing.rs`
//! (Owner decisions 61 and 67), which a unit test of `src` may not call.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::Instant;

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_verify::unwrap_layout;

#[test]
fn goal_normalization_scales_linearly_with_wrapped_delimiters() {
    let per_byte = |size: usize| {
        let unit = "f(value,\n  1\n) + ";
        let goal = unit.repeat(size / unit.len());
        let started = Instant::now();
        let normalized = unwrap_layout(std::hint::black_box(&goal));
        std::hint::black_box(normalized);
        started.elapsed().as_secs_f64() / goal.len() as f64
    };
    per_byte(1 << 15);
    let small = (0..3)
        .map(|_| per_byte(1 << 15))
        .fold(f64::INFINITY, f64::min);
    let large = (0..3)
        .map(|_| per_byte(1 << 19))
        .fold(f64::INFINITY, f64::min);
    // A growth check of the whole time at sixteen times the bytes: the bound of 4 on the time
    // per byte is 64 on the whole, where quadratic is 256. It was `<=`; the helper passes
    // strictly below its bound, a difference no clock reading can tell.
    timing::performance_growth(
        "goal normalization",
        16.0 * large / small,
        16.0,
        64.0,
        || format!("per-byte time grew from {small:e} to {large:e}"),
    );
}
