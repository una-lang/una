//! The policy of performance checks (Owner decisions 61 and 67, #2827; `docs/release-gates.md`
//! §2 "Time-based checks"), as `common/timing.rs` applies it to every scaling bound and duration
//! budget that goes through it: within its limit nothing; before 1.0.0 a duration budget over it
//! and under 3 times it, or a growth ratio over its bound and under the midpoint to the next
//! complexity class, a warning; anything past those, or any miss from 1.0.0 on, a failure. These
//! tests read no clock: they judge given measurements.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unreachable
)]

#[path = "common/timing.rs"]
mod timing;

use timing::{Judgement, judge, judge_growth, performance_warns};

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
    timing::performance_band("policy band", 2.0, 8.0, 4.0, 16.0, || "below".to_owned());
    timing::performance_band("policy band", 20.0, 8.0, 4.0, 16.0, || "above".to_owned());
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
    timing::performance_band("policy band", 1.0, 8.0, 4.0, 16.0, || {
        "a quarter of the low end".to_owned()
    });
}

#[test]
#[should_panic(expected = "nothing measured")]
fn a_band_at_zero_fails() {
    timing::performance_band("policy band", 0.0, 8.0, 4.0, 16.0, || {
        "nothing measured".to_owned()
    });
}

#[test]
#[should_panic(expected = "a negative ratio")]
fn a_band_below_zero_fails() {
    timing::performance_band("policy band", -2.0, 8.0, 4.0, 16.0, || {
        "a negative ratio".to_owned()
    });
}

#[test]
fn a_growth_check_is_red_from_the_midpoint_to_the_next_complexity_class() {
    // Owner decision 67 (#2827): 3x applies to time budgets only. At 4 times the size with a
    // bound of 8, linear is 4 and quadratic 16: a warning from 8, red from 12.
    assert_eq!(timing::growth_red_at(4.0, 8.0), 12.0);
    assert_eq!(judge_growth(7.9, 4.0, 8.0, "0.5.5"), Judgement::Within);
    assert_eq!(judge_growth(10.0, 4.0, 8.0, "0.5.5"), Judgement::Warn);
    assert_eq!(judge_growth(12.0, 4.0, 8.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge_growth(16.0, 4.0, 8.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge_growth(10.0, 4.0, 8.0, "1.0.0"), Judgement::Red);
    // At 8 times with a bound of 24 (linear 8 with slack), quadratic is 64: red from 44, where
    // 3 times the bound would have been 72.
    assert_eq!(timing::growth_red_at(8.0, 24.0), 44.0);
    assert_eq!(judge_growth(64.0, 8.0, 24.0, "0.5.5"), Judgement::Red);
    // A bound that is a power of the scale allows that degree: 16 at 4 times is quadratic, so
    // the next class is cubic, 64, red from 40.
    assert_eq!(timing::growth_red_at(4.0, 16.0), 40.0);
    // Doubling a quadratic cost with a bound of 7 (the RSA modulus band): cubic is 8, red from 7.5.
    assert_eq!(timing::growth_red_at(2.0, 7.0), 7.5);
    // A constant cost at 2 times with a bound of 1.5: linear is 2, red from 1.75.
    assert_eq!(timing::growth_red_at(2.0, 1.5), 1.75);
    // No scale to judge by, or a broken value: no warning band.
    assert_eq!(timing::growth_red_at(1.0, 8.0), 8.0);
    assert_eq!(timing::growth_red_at(f64::NAN, 8.0), 8.0);
    assert_eq!(judge_growth(f64::NAN, 4.0, 8.0, "0.5.5"), Judgement::Red);
    assert_eq!(judge_growth(9.0, 1.0, 8.0, "0.5.5"), Judgement::Red);
    // For every scale from 1.5 to 64 and every bound under the quadratic ratio of a linear cost,
    // a quadratic cost (scale squared) is never a warning.
    let mut scale = 1.5_f64;
    while scale <= 64.0 {
        let mut bound = scale;
        while bound < scale * scale {
            assert_eq!(
                judge_growth(scale * scale, scale, bound, "0.5.5"),
                Judgement::Red,
                "scale {scale}, bound {bound}"
            );
            bound *= 1.07;
        }
        scale *= 1.3;
    }
}

#[test]
#[should_panic(expected = "4x the requests")]
fn the_serve_runs_case_of_a_linear_cost_turned_quadratic_is_red() {
    // serve_runs.rs `a_serve_section_takes_constant_cpu_time_per_request`: 4 times the requests,
    // a bound of 8; a per-request cost that turned linear gives 16 (review 1 L2, decision 67).
    timing::performance_growth("serve", 16.0, 4.0, 8.0, || {
        "4x the requests took 16x as long".to_owned()
    });
}

#[test]
#[should_panic(expected = "a band jumped a class")]
fn a_band_above_its_next_complexity_class_fails() {
    // A linear band at 8 times the size, high end 16: quadratic is 64, red from 40.
    timing::performance_band("policy band", 64.0, 8.0, 4.0, 16.0, || {
        "a band jumped a class".to_owned()
    });
}

#[test]
fn a_growth_over_its_bound_under_the_midpoint_warns() {
    if !performance_warns(timing::VERSION) {
        return;
    }
    timing::performance_growth("policy growth", 10.0, 4.0, 8.0, || "ten".to_owned());
    timing::performance_band("policy band", 30.0, 8.0, 4.0, 16.0, || "thirty".to_owned());
}
