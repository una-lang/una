//! The cost of finding overlapping serve listeners (`una_core::http::serve::overlapping`):
//! O(g log g) in the grants. Moved from the unit tests of `src/http/serve/tests.rs` (#2993,
//! choice (a)): it uses only the crate's public API, so its budget goes through the policy of
//! time-based checks of `una-cli/tests/common/timing.rs` (Owner decision 61), which a unit test
//! of `src` may not call.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_core::http::serve::overlapping;

#[test]
fn overlap_scales_linearly_in_grants() {
    // 1,000 to 100,000 distinct grants: the check is O(g log g), so the larger one stays
    // within a constant factor of the smaller per grant. A quadratic check would take
    // seconds on the largest. Each size has a duration budget of 5 s, which warns before
    // 1.0.0 under three times it (Owner decision 61, #2993).
    for count in [1_000u32, 10_000, 100_000] {
        let listeners = (0..count).map(|i| {
            let [_, a, b, c] = i.to_be_bytes();
            (IpAddr::V4(Ipv4Addr::new(10, a, b, c)), 8080)
        });
        let started = std::time::Instant::now();
        assert!(overlapping(listeners).is_empty());
        let took = started.elapsed().as_secs_f64();
        timing::performance("overlapping grants", took, 5.0, || {
            format!("{count} grants took {took}s, against a budget of 5 s")
        });
    }
}
