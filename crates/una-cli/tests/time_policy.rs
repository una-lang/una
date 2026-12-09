//! The policy of performance checks (Owner decision 61, #2827; `docs/release-gates.md` §2
//! "Time-based checks"), as `common/timing.rs` applies it to every scaling bound and duration
//! budget that goes through it: within its limit nothing, over it and under 3 times it a warning
//! before 1.0.0, at 3 times it or over it from 1.0.0 on a failure. These tests read no clock:
//! they judge given measurements.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable
)]

#[path = "common/timing.rs"]
mod timing;

use timing::{Judgement, judge, performance_warns};

#[test]
fn a_performance_check_warns_before_one_point_zero_and_fails_at_three_times_its_limit() {
    // Before 1.0.0: within, warn, red at exactly 3 times the limit.
    assert_eq!(judge(0.5, 1.0, "0.5.5"), Judgement::Within);
    assert_eq!(judge(1.0, 1.0, "0.5.5"), Judgement::Warn);
    assert_eq!(judge(2.99, 1.0, "0.5.5"), Judgement::Warn);
    assert_eq!(judge(3.0, 1.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge(24.0 * 2.9, 24.0, "0.99.0"), Judgement::Warn);
    // From 1.0.0 the limit blocks again.
    assert_eq!(judge(0.5, 1.0, "1.0.0"), Judgement::Within);
    assert_eq!(judge(1.0, 1.0, "1.0.0"), Judgement::Red);
    assert_eq!(judge(1.5, 1.0, "2.3.4"), Judgement::Red);
    // Fail closed: a version that cannot be read, a measurement or a limit that is not a number.
    assert_eq!(judge(1.5, 1.0, ""), Judgement::Red);
    assert_eq!(judge(1.5, 1.0, "x.y"), Judgement::Red);
    assert_eq!(judge(f64::NAN, 1.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge(f64::INFINITY, 1.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge(0.5, 0.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge(0.5, f64::NAN, "0.5.5"), Judgement::Red);
    assert!(performance_warns("0.5.5"));
    assert!(!performance_warns("1.0.0"));
    assert!(!performance_warns("10.0.0"));
}

#[test]
fn the_policy_reads_the_workspace_version() {
    // `[workspace.package]` of Cargo.toml, which every crate inherits.
    let manifest =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml")).unwrap();
    let section = manifest
        .split("[workspace.package]")
        .nth(1)
        .expect("a [workspace.package] section");
    let version = section
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("its version");
    assert_eq!(timing::VERSION, version);
}

#[test]
fn a_performance_check_over_its_limit_warns_and_writes_its_line() {
    if !performance_warns(timing::VERSION) {
        return;
    }
    // Under 3 times the limit: the test goes on, and the line goes to UNA_TIME_WARNINGS when
    // set; here the warning is only checked not to fail. A floor (higher is better) and a band
    // are judged the same way.
    timing::performance("policy", 2.0, 1.0, || "two against one".to_owned());
    timing::performance_floor("policy floor", 40.0, 50.0, || "40 against 50".to_owned());
    timing::performance_band("policy band", 2.0, 4.0, 16.0, || "below".to_owned());
    timing::performance_band("policy band", 20.0, 4.0, 16.0, || "above".to_owned());
    timing::performance("policy", 0.5, 1.0, || unreachable!("within its limit"));
}

#[test]
#[should_panic(expected = "three against one")]
fn a_performance_check_at_three_times_its_limit_fails() {
    timing::performance("policy", 3.0, 1.0, || "three against one".to_owned());
}

#[test]
#[should_panic(expected = "a tenth of the floor")]
fn a_floor_missed_by_three_times_fails() {
    timing::performance_floor("policy floor", 5.0, 50.0, || {
        "a tenth of the floor".to_owned()
    });
}

#[test]
#[should_panic(expected = "zero throughput")]
fn a_floor_against_nothing_fails() {
    timing::performance_floor("policy floor", 0.0, 50.0, || "zero throughput".to_owned());
}

#[test]
#[should_panic(expected = "a quarter of the low end")]
fn a_band_missed_below_a_third_of_its_low_end_fails() {
    // The mirror of the high side (review L3 of #2827): 1 against a low end of 4 is under 4 / 3.
    timing::performance_band("policy band", 1.0, 4.0, 16.0, || {
        "a quarter of the low end".to_owned()
    });
}

#[test]
#[should_panic(expected = "nothing measured")]
fn a_band_at_zero_fails() {
    timing::performance_band("policy band", 0.0, 4.0, 16.0, || {
        "nothing measured".to_owned()
    });
}

#[test]
#[should_panic(expected = "a negative ratio")]
fn a_band_below_zero_fails() {
    timing::performance_band("policy band", -2.0, 4.0, 16.0, || {
        "a negative ratio".to_owned()
    });
}
