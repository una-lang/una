//! Scaling assertions that scheduler noise cannot fail (#341, #1197), shared by every scaling
//! test of the workspace (`una-cli`, `una-check`, `una-link` and `una-project` include this file
//! by path).
//!
//! Counted first: where the algorithm has a deterministic measure of its work (a test-only
//! counter of `una_core::label_counters` behind the feature `counters`, the debug runtime's
//! copies, a count of bytes or queries), [`assert_count_growth`] bounds that count, which no
//! load on the machine moves. Timed as well, or alone where no counter exists:
//! [`assert_growth`] measures each size once, and only when a growth bound is missed measures
//! every size again, in interleaved rounds, up to [`ROUNDS`] in all, keeping each size's
//! shortest time and judging again after each round. In those rounds a smaller size is run
//! about as many times as its measured time fits into the largest size's, at most
//! [`REPEATS`] times, so that each size gets about the same wall time of measurement and the
//! retry costs about one run of the largest size per size and round, whatever the fixed cost.
//!
//! Every time kept is the shortest of all runs of its size, never a mean. A run is never
//! shorter than its real cost, so each kept time is at least that cost, and a retry can only
//! bring it closer. The judged quantity is a ratio: a smaller size kept too high (its
//! denominator) would lower it. The smaller size, though, is run at least as often as the
//! larger in every round, so its shortest time is the closer to its real cost, and the
//! retries lean towards a higher ratio, that is towards failing. What a retry does hide is a
//! burst of load on the larger size, which is what it is for; it cannot turn a cost that grows
//! past the bound in every run into a pass.

//!
//! A missed bound is judged by the policy of time-based checks (Owner decisions 61 and 67,
//! #2827; `docs/release-gates.md` §2 "Time-based checks"): a scaling bound or a duration budget
//! is a performance check, which warns until the workspace reaches 1.0.0. A duration budget
//! fails before that only at [`RED_FACTOR`] times its limit ([`performance`]); a growth ratio
//! fails before that from the midpoint between its bound and the ratio of the next complexity
//! class at its scale ([`performance_growth`]), so a jump of complexity class is never only a
//! warning. A count bound ([`assert_count_growth`]) reads no clock, so no load moves it, and it
//! always fails.

// Each test file uses its own subset of these helpers.
#![allow(dead_code)]

use std::io::Write as _;

/// The factor of its limit at which a duration budget or a throughput floor fails before 1.0.0
/// (Owner decisions 61 and 67, #2827): over its limit and under this many times it, it only
/// warns. A growth ratio has its own threshold ([`growth_red_at`]).
pub const RED_FACTOR: f64 = 3.0;

/// The workspace version these tests were built with: every crate takes it from
/// `[workspace.package]`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How a performance check's measurement is judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgement {
    /// Within its limit.
    Within,
    /// Over its limit, under [`RED_FACTOR`] times it, before 1.0.0: a warning and a performance
    /// card for the next release, never a failure.
    Warn,
    /// A failure: at [`RED_FACTOR`] times its limit or more, any miss from 1.0.0 on, or a
    /// measurement or a version that cannot be read (fail closed).
    Red,
}

/// Whether performance checks only warn at `version`: before 1.0.0, that is a major version of
/// 0. A version that does not start with a number blocks (fail closed).
pub fn performance_warns(version: &str) -> bool {
    version.split('.').next() == Some("0")
}

/// The judgement of `measured` against `limit`, where lower is better and a pass is strictly
/// below the limit (the bounds' own comparison), at `version`. A measurement or a limit that is
/// not a finite number, or a limit that is not positive, is [`Judgement::Red`].
pub fn judge(measured: f64, limit: f64, version: &str) -> Judgement {
    if !measured.is_finite() || !limit.is_finite() || limit <= 0.0 {
        return Judgement::Red;
    }
    if measured < limit {
        Judgement::Within
    } else if performance_warns(version) && measured < RED_FACTOR * limit {
        Judgement::Warn
    } else {
        Judgement::Red
    }
}

/// A performance check (Owner decision 61, #2827): `measured` against `limit`, lower is better.
/// Within: nothing. Over it and under [`RED_FACTOR`] times it before 1.0.0: a warning line
/// `time-check: WARN performance: ...` written straight to standard error, which the test
/// harness does not capture, so the gate's log holds it on a passing test, and appended to the
/// file `UNA_TIME_WARNINGS` names when that is set. Otherwise it panics with `message`.
// A missed limit is how a test fails, as the `assert!` it replaces failed.
#[allow(clippy::panic)]
#[track_caller]
pub fn performance(what: &str, measured: f64, limit: f64, message: impl FnOnce() -> String) {
    match judge(measured, limit, VERSION) {
        Judgement::Within => {}
        Judgement::Warn => warn(what, &message(), "over its limit, under 3x it"),
        Judgement::Red => panic!(
            "{} (a performance check: red at {RED_FACTOR}x its limit before 1.0.0, at its limit \
             from 1.0.0; version {VERSION}, Owner decision 61)",
            message()
        ),
    }
}

/// A performance check of a floor, where higher is better (a throughput): `measured` must be
/// strictly above `floor`, and is judged as `floor / measured` against 1.
#[track_caller]
pub fn performance_floor(what: &str, measured: f64, floor: f64, message: impl FnOnce() -> String) {
    let inverse = if measured > 0.0 {
        floor / measured
    } else {
        f64::INFINITY
    };
    performance(what, inverse, 1.0, message);
}

/// The growth ratio at and above which a growth check fails before 1.0.0 (Owner decision 67,
/// #2827): the midpoint between `bound` and the ratio that the next complexity class gives at
/// `scale` times the size. The bound states the class a check allows: a cost of degree `d` grows
/// `scale^d` times, so the largest degree within `bound` is the largest `d` with `scale^d` at most
/// `bound`, and the next class, one degree up, grows `scale^(d + 1)` times, more than `bound`. A
/// cost that jumps a class past the bound therefore always measures at least that ratio, above the
/// midpoint: at 4 times the size with a bound of 8, linear is 4 and quadratic 16, red from 12; at
/// 8 times with a bound of 24, quadratic is 64, red from 44. A scale that is not a finite number above 1, or a
/// bound that is not a positive finite number, leaves no warning band: red at `bound`.
pub fn growth_red_at(scale: f64, bound: f64) -> f64 {
    if !scale.is_finite() || scale <= 1.0 || !bound.is_finite() || bound <= 0.0 {
        return bound;
    }
    // The first power of the scale past the bound, by multiplication (no C library routine,
    // clippy.toml): a bound that is a power of the scale (16 at 4 times) allows that degree, and
    // the small tolerance keeps rounding from taking that power for the next one.
    let mut next = 1.0;
    for _ in 0..4096 {
        if next > bound * (1.0 + 1e-9) {
            break;
        }
        next *= scale;
    }
    if next.is_finite() && next > bound * (1.0 + 1e-9) {
        (bound + next) / 2.0
    } else {
        bound
    }
}

/// The judgement of a growth ratio `growth` at `scale` times the size against `bound`, at
/// `version`: within strictly below the bound; a warning before 1.0.0 under
/// [`growth_red_at`]; red otherwise, and for a value that is not a finite number.
pub fn judge_growth(growth: f64, scale: f64, bound: f64, version: &str) -> Judgement {
    if !growth.is_finite() || !bound.is_finite() || bound <= 0.0 {
        return Judgement::Red;
    }
    if growth < bound {
        Judgement::Within
    } else if performance_warns(version) && growth < growth_red_at(scale, bound) {
        Judgement::Warn
    } else {
        Judgement::Red
    }
}

/// A growth check (Owner decision 67, #2827): `growth`, the ratio of the times of two sizes
/// `scale` times apart, against `bound`, judged by [`judge_growth`]. A warning is written as
/// [`performance`] writes it; a failure panics with `message`.
// A missed limit is how a test fails, as the `assert!` it replaces failed.
#[allow(clippy::panic)]
#[track_caller]
pub fn performance_growth(
    what: &str,
    growth: f64,
    scale: f64,
    bound: f64,
    message: impl FnOnce() -> String,
) {
    match judge_growth(growth, scale, bound, VERSION) {
        Judgement::Within => {}
        Judgement::Warn => warn(
            what,
            &message(),
            "over its bound, under the midpoint to the next complexity class",
        ),
        Judgement::Red => panic!(
            "{} (a growth check: red before 1.0.0 from {:.1}x, the midpoint between its bound and \
             the next complexity class at {scale}x the size, and at its bound from 1.0.0; version \
             {VERSION}, Owner decision 67)",
            message(),
            growth_red_at(scale, bound)
        ),
    }
}

/// A performance check of a band (a growth ratio, at `scale` times the size, that its cost keeps
/// between `low` and `high`): above `high` it is judged as [`performance_growth`] judges it, so
/// a jump of complexity class fails. Below `low`, which no slow path gives
/// (a fixed cost or noise in the smaller run does), it is the mirror: before 1.0.0 it warns down
/// to a third of `low` and fails below that, and from 1.0.0 it fails below `low`. A value at or
/// below 0, or not a finite number, fails: work was skipped, or the measure is broken.
// A missed limit is how a test fails, as the `assert!` it replaces failed.
#[allow(clippy::panic)]
#[track_caller]
pub fn performance_band(
    what: &str,
    measured: f64,
    scale: f64,
    low: f64,
    high: f64,
    message: impl FnOnce() -> String,
) {
    if measured.is_finite() && measured < low {
        if measured > 0.0 && measured > low / RED_FACTOR && performance_warns(VERSION) {
            warn(
                what,
                &message(),
                "below its band, above a third of its low end",
            );
            return;
        }
        panic!(
            "{} (below its band: red under a third of its low end before 1.0.0, under its low end \
             from 1.0.0, and at 0 or below; version {VERSION}, Owner decision 61)",
            message()
        );
    }
    performance_growth(what, measured, scale, high, message);
}

/// The warning of a performance check over its limit: one line on standard error, unbuffered
/// and outside the test harness's capture, and one line appended to `UNA_TIME_WARNINGS` when
/// set. A failure to write either is ignored: the warning never fails the test.
fn warn(what: &str, message: &str, how: &str) {
    let line = format!(
        "time-check: WARN performance: {what}: {} ({how}; performance checks warn until 1.0.0, \
         version {VERSION}, Owner decision 61, #2827)\n",
        message.replace('\n', " ")
    );
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
    // A test reads the environment here only to find where the warnings go.
    #[allow(clippy::disallowed_methods)]
    if let Some(path) = std::env::var_os("UNA_TIME_WARNINGS")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// The least time, in seconds, that a measurement past the fixed cost counts as: below it, a
/// ratio would measure the clock's noise rather than the work.
pub const FLOOR: f64 = 0.02;

/// What `run` returns, and the seconds it took.
pub fn timed<T>(run: impl FnOnce() -> T) -> (T, f64) {
    let started = std::time::Instant::now();
    let value = run();
    (value, started.elapsed().as_secs_f64())
}

/// The least of three calls of `measure`, in seconds: for a fixed cost, measured on a tiny size,
/// so cheap to take three times.
pub fn best_of_three(mut measure: impl FnMut() -> f64) -> f64 {
    (0..3).map(|_| measure()).fold(f64::INFINITY, f64::min)
}

/// The most rounds of measurement [`assert_growth`] takes, the first included.
pub const ROUNDS: usize = 5;

/// The most runs of one size in a retry round of [`assert_growth`]: a bound on the cost of a
/// retry where a size's time is mostly a fixed cost (#1197).
pub const REPEATS: usize = 16;

/// Asserts that `measure(size)`, the seconds a run of `size` takes, grows past the fixed cost
/// `fixed` within `bound` from each size to the next: measured once, and on a miss again in
/// interleaved rounds, up to [`ROUNDS`] in all, each size run about as often as its time fits
/// into the largest size's (at most [`REPEATS`] times), keeping each size's shortest run (#341,
/// #1197). The growth from one size to the next is the ratio of their times less `fixed`, each
/// at least `floor` seconds. `what` names the case in the messages.
pub fn assert_growth(
    what: &str,
    sizes: &[usize],
    fixed: f64,
    floor: f64,
    bound: f64,
    mut measure: impl FnMut(usize) -> f64,
) {
    let mut times: Vec<f64> = sizes.iter().map(|&size| measure(size)).collect();
    let first = times.clone();
    let mut rounds = 1;
    while rounds < ROUNDS && growths(&times, fixed, floor).iter().any(|&g| g >= bound) {
        // The repeats follow the measured times, the fixed cost included, rather than the sizes:
        // a size whose run is mostly fixed cost is run about as often as the largest (#1197).
        let longest = times.iter().copied().fold(0.0, f64::max);
        let repeats: Vec<usize> = times.iter().map(|&time| repeats(longest, time)).collect();
        for ((time, &size), &runs) in times.iter_mut().zip(sizes).zip(&repeats) {
            // The shortest of the runs, never their mean: see the module documentation.
            for _ in 0..runs {
                *time = time.min(measure(size));
            }
        }
        rounds += 1;
    }
    // Each growth is a growth check (Owner decisions 61 and 67, #2827): over its bound it warns
    // before 1.0.0, and fails from the midpoint to the next complexity class at this step's scale.
    for (step, growth) in growths(&times, fixed, floor).into_iter().enumerate() {
        let ratio = sizes[step + 1] as f64 / sizes[step] as f64;
        performance_growth(what, growth, ratio, bound, || {
            format!(
                "{what}: {ratio}x the size took {growth:.1}x as long, past the fixed cost of \
                 {fixed:.4}s, against a bound of {bound}x (sizes {sizes:?}, best of {rounds} \
                 rounds {times:?}, first times {first:?})"
            )
        });
    }
}

/// Asserts that `counts`, a deterministic measure of the work done at each of `sizes` (a step
/// counter, a number of queries or copies), grows within `bound` times the growth of the size
/// from each size to the next, and that the counter counts at all. Linear work at a doubling
/// size takes a `bound` a little over 1, such as 1.1, for the steps that do not grow; a
/// quadratic one doubles it. `what` names the case in the messages.
pub fn assert_count_growth(what: &str, sizes: &[usize], counts: &[usize], bound: f64) {
    assert_eq!(sizes.len(), counts.len(), "{what}: one count per size");
    assert!(
        counts.first().is_some_and(|&count| count > 0),
        "{what}: the counter counts nothing (is the feature `counters` on?): {counts:?}"
    );
    for (pair, sizes_pair) in counts.windows(2).zip(sizes.windows(2)) {
        let ratio = sizes_pair[1] as f64 / sizes_pair[0] as f64;
        assert!(
            pair[1] as f64 <= bound * ratio * pair[0] as f64,
            "{what}: {ratio}x the size, {} to {}, took {} steps against {}, past {bound} times \
             the growth of the size (sizes {sizes:?}, counts {counts:?})",
            sizes_pair[0],
            sizes_pair[1],
            pair[1],
            pair[0]
        );
    }
}

/// How often a size measured at `time` seconds is run in a retry round: as often as `time`
/// fits into `longest`, the time of the longest size, at least once and at most [`REPEATS`].
fn repeats(longest: f64, time: f64) -> usize {
    // Counted up rather than divided and rounded, which would take the platform's `ceil`.
    let mut runs = 1;
    while runs < REPEATS && (runs as f64) * time < longest {
        runs += 1;
    }
    runs
}

/// The growth from each time to the next, past `fixed`, each time at least `floor`.
fn growths(times: &[f64], fixed: f64, floor: f64) -> Vec<f64> {
    times
        .windows(2)
        .map(|pair| (pair[1] - fixed).max(floor) / (pair[0] - fixed).max(floor))
        .collect()
}
