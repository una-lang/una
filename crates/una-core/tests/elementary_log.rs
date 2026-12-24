//! `una_core::elementary::log` is correctly rounded (ADR 0141 rules 2 and 7, #1061): checked
//! against an oracle independent of the routine (`common/elementary_oracle.rs`). The routine sums
//! an `atanh` series; the oracle uses `exp` alone. For the midpoints `a`, `b` around the returned
//! value it decides `exp(a) < x < exp(b)`, which is `a < log(x) < b` since `exp` increases: the
//! returned value is then the correct rounding, and nothing weaker is accepted. An input the
//! oracle cannot decide at 8192 bits fails the test.
#![allow(clippy::unwrap_used, clippy::panic)]

#[path = "common/elementary_oracle.rs"]
mod oracle;

use std::cmp::Ordering;

use oracle::{Dyadic, PRECISIONS, Xorshift, corpus, exp_bounds, rounding_interval};
use una_core::elementary::log;

/// `exp(±t)` compared with `x`, `t > 0`, decided by the oracle's bounds of `exp(t)`.
fn exp_against(t: &Dyadic, negative: bool, x: &Dyadic) -> Ordering {
    let unit = Dyadic::new(1u8, 0);
    for q in PRECISIONS {
        let (lo, hi) = exp_bounds(t, q);
        let scale = -i64::try_from(q).unwrap();
        let (lo, hi) = (Dyadic::new(lo, scale), Dyadic::new(hi, scale));
        // exp(-t) < x exactly when 1 < x exp(t).
        let (at_lo, at_hi) = if negative {
            (unit.cmp(&x.mul(&lo)), unit.cmp(&x.mul(&hi)))
        } else {
            (lo.cmp(x), hi.cmp(x))
        };
        if at_lo == at_hi && at_lo != Ordering::Equal {
            return at_lo;
        }
    }
    panic!("undecided: exp of {t:?} against {x:?}");
}

/// Whether `y` is `log(x)` correctly rounded, for a finite `x > 0` other than 1.
fn correctly_rounded(x: f64, y: f64) -> bool {
    if y.is_nan() || y.is_infinite() || y == 0.0 {
        return false;
    }
    let negative = y.is_sign_negative();
    if negative != (x < 1.0) {
        return false;
    }
    let x = Dyadic::of(x);
    // |log x| lies between the midpoints a and b around |y|.
    let (a, b) = rounding_interval(y);
    let (a, b) = (a.unwrap(), b.unwrap());
    let (beyond_a, before_b) = if negative {
        (Ordering::Greater, Ordering::Less)
    } else {
        (Ordering::Less, Ordering::Greater)
    };
    exp_against(&a, negative, &x) == beyond_a && exp_against(&b, negative, &x) == before_b
}

fn check(x: f64) {
    let y = log(x);
    assert!(
        correctly_rounded(x, y),
        "log({x:e} = {:#018x}) gave {y:e} ({:#018x})",
        x.to_bits(),
        y.to_bits()
    );
}

#[test]
fn special_values() {
    // Every NaN result is the canonical one, read as raw bits.
    for x in [
        f64::from_bits(0x7FF8_0000_0000_0000),
        f64::from_bits(0xFFF8_0000_0000_0000),
        f64::from_bits(0x7FF0_0000_0000_0001),
        f64::from_bits(u64::MAX),
        f64::NEG_INFINITY,
        f64::MIN,
        -1.0,
        -f64::MIN_POSITIVE,
        -5e-324,
    ] {
        assert_eq!(log(x).to_bits(), 0x7FF8_0000_0000_0000, "log({x:e})");
    }
    assert_eq!(log(0.0).to_bits(), f64::NEG_INFINITY.to_bits());
    assert_eq!(log(-0.0).to_bits(), f64::NEG_INFINITY.to_bits());
    assert_eq!(log(f64::INFINITY).to_bits(), f64::INFINITY.to_bits());
    assert_eq!(log(1.0).to_bits(), 0);
    for x in [
        5e-324,
        f64::from_bits((1 << 52) - 1),
        f64::MIN_POSITIVE,
        f64::MAX,
        f64::from_bits(1.0f64.to_bits() - 1),
        f64::from_bits(1.0f64.to_bits() + 1),
    ] {
        check(x);
    }
}

#[test]
fn every_binade() {
    // Three random significands in every binade, the subnormals included.
    let mut rng = Xorshift(0x9E37_79B9_7F4A_7C15);
    for biased in 0u64..=2046 {
        for _ in 0..3 {
            check(f64::from_bits(
                biased << 52 | (rng.next() & ((1 << 52) - 1)),
            ));
        }
    }
    for k in 0..52 {
        check(f64::from_bits(1 << k | (rng.next() & ((1 << k) - 1))));
    }
}

#[test]
fn dense_grid_around_one_is_monotone() {
    // 8,001 points from 0.5 to 2.1, a step that is not a binary fraction.
    let mut last = f64::NEG_INFINITY;
    for i in 0..=8_000 {
        let x = 0.5 + f64::from(i) * (1.6 / 8_000.0);
        let y = log(x);
        assert!(y >= last, "log is not monotone at {x:e}");
        last = y;
        if x != 1.0 {
            check(x);
        }
    }
}

#[test]
fn the_neighbors_of_one() {
    // log(1 + u) = u - u²/2 + ...: the leading bits cancel in the value, not in the result.
    let one = 1.0f64.to_bits();
    for k in 0..52 {
        for d in [1u64 << k, (1 << k) + 1, (1 << k) | (1 << (k / 2))] {
            check(f64::from_bits(one + d));
            check(f64::from_bits(one - d));
        }
    }
}

#[test]
fn the_oracle_refuses_each_neighbor_of_the_result() {
    // The accepted twin is log(x) itself; a result one unit off either way is refused.
    let mut rng = Xorshift(0x2545_F491_4F6C_DD1D);
    for _ in 0..300 {
        let x = f64::from_bits(rng.next() % 0x7FF0_0000_0000_0000);
        if x == 0.0 || x == 1.0 {
            continue;
        }
        let y = log(x);
        assert!(correctly_rounded(x, y));
        for off in [y.to_bits() - 1, y.to_bits() + 1] {
            let z = f64::from_bits(off);
            assert!(
                !correctly_rounded(x, z),
                "log({x:e}): {z:e} accepted beside {y:e}"
            );
        }
    }
}

#[test]
fn the_corpus() {
    // ADR 0141 rule 7.3: every line against the routine, and against the oracle here.
    let cases = corpus(include_str!("elementary/log.txt"));
    assert_eq!(cases.len(), 6287);
    for case in cases {
        let x = *case.arguments.first().unwrap();
        assert_eq!(log(x).to_bits(), case.result, "log({x:e}), {}", case.class);
        if x.is_finite() && x > 0.0 && x != 1.0 {
            check(x);
        }
    }
}
