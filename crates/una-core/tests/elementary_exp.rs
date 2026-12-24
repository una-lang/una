//! `una_core::elementary::exp` is correctly rounded (ADR 0114 rule 18, #1061): checked against
//! an oracle independent of the routine (`common/elementary_oracle.rs`). The oracle bounds
//! `e^|x|` by interval arithmetic with directed rounding (every lower bound rounded down, every
//! upper bound up) and a different reduction, `e^n × e^f` with `n` the integer part and `e` from
//! its own series, and decides `a < exp(x) < b` for the midpoints `a`, `b` around the returned
//! value, exactly, in rationals: the returned value is then the correct rounding, and nothing
//! weaker is accepted. An input the oracle cannot decide at 8192 bits fails the test.
#![allow(clippy::unwrap_used)]

#[path = "common/elementary_oracle.rs"]
mod oracle;

use std::cmp::Ordering;

use oracle::{Dyadic, PRECISIONS, Xorshift, corpus, exp_bounds, rounding_interval};
use una_core::elementary::exp;

/// Whether `y` is `exp(x)` correctly rounded, for a finite `x`, decided by the oracle.
fn correctly_rounded(x: f64, y: f64) -> bool {
    if y.is_nan() || y.is_sign_negative() {
        return false;
    }
    let (a, b) = rounding_interval(y);
    let t = Dyadic::of(x);
    let unit = Dyadic::new(1u8, 0);
    for q in PRECISIONS {
        let (lo, hi) = exp_bounds(&t, q);
        let scale = -i64::try_from(q).unwrap();
        let (lo, hi) = (Dyadic::new(lo, scale), Dyadic::new(hi, scale));
        // For x >= 0, exp(x) is in [lo, hi]; for x < 0, it is 1 / v with v in [lo, hi], and
        // a < 1 / v exactly when a v < 1.
        let (above_a, below_a, below_b, above_b) = if x.is_sign_negative() {
            let above = |d: &Dyadic, v: &Dyadic| d.mul(v).cmp(&unit) == Ordering::Less;
            let below = |d: &Dyadic, v: &Dyadic| d.mul(v).cmp(&unit) == Ordering::Greater;
            (
                a.as_ref().is_none_or(|a| above(a, &hi)),
                a.as_ref().is_some_and(|a| !above(a, &lo)),
                b.as_ref().is_none_or(|b| below(b, &lo)),
                b.as_ref().is_some_and(|b| !below(b, &hi)),
            )
        } else {
            (
                a.as_ref().is_none_or(|a| a.cmp(&lo) == Ordering::Less),
                a.as_ref().is_some_and(|a| a.cmp(&hi) != Ordering::Less),
                b.as_ref().is_none_or(|b| hi.cmp(b) == Ordering::Less),
                b.as_ref().is_some_and(|b| lo.cmp(b) != Ordering::Less),
            )
        };
        if above_a && below_b {
            return true;
        }
        if below_a || above_b {
            return false;
        }
    }
    false
}

fn check(x: f64) {
    let y = exp(x);
    assert!(
        correctly_rounded(x, y),
        "exp({x:e} = {:#018x}) gave {y:e} ({:#018x})",
        x.to_bits(),
        y.to_bits()
    );
}

#[test]
fn special_values() {
    for nan in [
        0x7FF8_0000_0000_0000u64,
        0xFFF8_0000_0000_0000,
        0x7FF0_0000_0000_0001,
        u64::MAX,
    ] {
        assert_eq!(exp(f64::from_bits(nan)).to_bits(), 0x7FF8_0000_0000_0000);
    }
    assert_eq!(exp(0.0).to_bits(), 1.0f64.to_bits());
    assert_eq!(exp(-0.0).to_bits(), 1.0f64.to_bits());
    assert_eq!(exp(f64::INFINITY).to_bits(), f64::INFINITY.to_bits());
    assert_eq!(exp(f64::NEG_INFINITY).to_bits(), 0);
    assert_eq!(exp(f64::MAX).to_bits(), f64::INFINITY.to_bits());
    assert_eq!(exp(f64::MIN).to_bits(), 0);
    assert_eq!(exp(1.0).to_bits(), 0x4005_BF0A_8B14_5769);
    for x in [
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        5e-324,
        -5e-324,
        710.0,
        -746.0,
        1.0,
        -1.0,
    ] {
        check(x);
    }
}

#[test]
fn every_binade_both_signs() {
    // Eight random significands in every binade from the subnormals to 2^11, both signs.
    let mut rng = Xorshift(0x9E37_79B9_7F4A_7C15);
    for biased in 0u64..=1034 {
        for _ in 0..8 {
            let bits = biased << 52 | (rng.next() & ((1 << 52) - 1));
            check(f64::from_bits(bits));
            check(-f64::from_bits(bits));
        }
    }
}

#[test]
fn dense_grid_over_the_finite_range() {
    // 20,001 points from -746 to 710, a step that is not a binary fraction.
    let step = 1456.0 / 20_000.0;
    let mut last = 0.0;
    for i in 0..=20_000 {
        let x = -746.0 + f64::from(i) * step;
        let y = exp(x);
        assert!(y >= last, "exp is not monotone at {x:e}");
        last = y;
        check(x);
    }
}

#[test]
fn integers_and_hard_cases_near_one() {
    for n in -746i32..=710 {
        check(f64::from(n));
    }
    // exp(±2^-k) and its neighbors lie within 2^-2k of a midpoint or a value of the format:
    // exp(2^-53) = 1 + 2^-53 + 2^-107 + ..., just above the midpoint of 1 and 1 + 2^-52.
    for k in 1..=1074 {
        let x = una_core::float::ldexp(1.0, -k);
        for x in [
            x,
            f64::from_bits(x.to_bits() + 1),
            f64::from_bits(x.to_bits() - 1),
        ] {
            check(x);
            check(-x);
        }
    }
    assert_eq!(
        exp(una_core::float::ldexp(1.0, -53)).to_bits(),
        0x3FF0_0000_0000_0001
    );
}

#[test]
fn the_thresholds() {
    // ln(f64::MAX), where the result overflows; ln(2^-1022), where it becomes subnormal;
    // ln(2^-1074) and ln(2^-1075), where it reaches the smallest subnormal and then zero.
    for edge in [
        709.782712893384,
        -708.3964185322641,
        -744.4400719213812,
        -745.1332191019412,
    ] {
        let bits = f64::to_bits(edge);
        let window: Vec<f64> = (0..=128).map(|d| f64::from_bits(bits - 64 + d)).collect();
        for &x in &window {
            check(x);
        }
        // The windows hold the overflow to +inf and the underflow to +0.
        if edge == 709.782712893384 {
            assert!(exp(window[0]).is_finite() && exp(window[128]).is_infinite());
        }
        if edge == -745.1332191019412 {
            assert_eq!(
                (exp(window[0]).to_bits(), exp(window[128]).to_bits()),
                (1, 0)
            );
        }
    }
}

#[test]
fn the_oracle_refuses_each_neighbor_of_the_result() {
    // The accepted twin is exp(x) itself; a result one unit off either way is refused, so the
    // oracle decides the last bit, not a faithful rounding.
    let mut rng = Xorshift(0x2545_F491_4F6C_DD1D);
    for _ in 0..400 {
        let x = -746.0 + (rng.next() >> 11) as f64 * (1456.0 / (1u64 << 53) as f64);
        let y = exp(x);
        assert!(correctly_rounded(x, y));
        for off in [y.to_bits() - 1, y.to_bits() + 1] {
            let z = f64::from_bits(off);
            assert!(
                !correctly_rounded(x, z),
                "exp({x:e}): {z:e} accepted beside {y:e}"
            );
        }
    }
    assert!(!correctly_rounded(
        1.0,
        f64::from_bits(0x4005_BF0A_8B14_5768)
    ));
    assert!(!correctly_rounded(una_core::float::ldexp(1.0, -53), 1.0));
}

#[test]
fn the_corpus() {
    // ADR 0141 rule 7.3: every line against the routine, and against the oracle here.
    let cases = corpus(include_str!("elementary/exp.txt"));
    assert_eq!(cases.len(), 5159);
    for case in cases {
        let x = *case.arguments.first().unwrap();
        assert_eq!(exp(x).to_bits(), case.result, "exp({x:e}), {}", case.class);
        if x.is_finite() && x != 0.0 && x.abs() < 1000.0 {
            check(x);
        }
    }
}
