//! `log`, correctly rounded, by the strategy of the module above.

use std::cmp::Ordering;

use crate::bigint::{BigInt, BigUint};
use crate::float::{CANONICAL_NAN, decode};

use super::{FIRST_PRECISION, decide, k_ln2};

/// `log(x)`, the natural logarithm, correctly rounded to nearest, ties to even (no input is a
/// tie). NaN and every value below zero, `-∞` included, give the canonical NaN;
/// `log(±0) = -∞`, `log(+∞) = +∞`, `log(1) = +0`, the only exact finite case. For any other
/// positive rational `x`, `log(x)` is transcendental (Lindemann-Weierstrass), so it is never a
/// rounding boundary and the loop ends. O(1).
pub fn log(x: f64) -> f64 {
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_nan() || x < 0.0 {
        return f64::from_bits(CANONICAL_NAN);
    }
    if x == f64::INFINITY {
        return x;
    }
    if x == 1.0 {
        return 0.0;
    }
    let (_, m, e) = decode(x);
    let mut p = FIRST_PRECISION;
    loop {
        if let Some(y) = log_round(m, e, p) {
            return y;
        }
        p = p.saturating_mul(2);
    }
}

/// One round of [`log`] at precision `p`, for `x = m × 2^e`: the result, or `None` when the
/// bracket straddles a rounding boundary.
fn log_round(m: u64, e: i64, p: u64) -> Option<f64> {
    let scale = i64::try_from(p).ok()?;
    let (value, err) = log_fixed(m, e, p);
    decide(&value, err, -scale)
}

/// `log(m × 2^e) × 2^p` for `0 < m < 2^53`, and a bound on its error in units.
///
/// `m × 2^e = 2^k M` with `M = m / 2^s` in `[1/√2, √2)`, so
/// `log = k ln 2 + 2 atanh(t)`, `t = (M - 1) / (M + 1) = (m - 2^s) / (m + 2^s)`, and
/// `|t| <= (√2 - 1) / (√2 + 1) < 0.1716`.
pub(super) fn log_fixed(m: u64, e: i64, p: u64) -> (BigInt, u64) {
    let bits = u64::BITS - m.leading_zeros();
    // M = m / 2^bits is in [1/2, 1); it is at least 1/√2 when 2 m² >= 2^(2 bits). Below that,
    // M = m / 2^(bits - 1) is in [1, √2).
    let square = u128::from(m) * u128::from(m);
    let above = square.checked_shr(2 * bits - 1).unwrap_or(0) != 0;
    let s = if above { bits } else { bits - 1 };
    let one = 1u64 << s;
    // |t| × 2^p, rounded down: an error < 1 unit. m + 2^s < 2^54.
    let t = (BigUint::from(m.abs_diff(one)) << p) / (m + one);
    let (atanh, err_atanh) = atanh_series(&t, p);
    let magnitude = BigInt::from(atanh << 1u8);
    let part = match m.cmp(&one) {
        Ordering::Less => -magnitude,
        _ => magnitude,
    };
    let (multiple, err_multiple) = k_ln2(e + i64::from(s), p);
    let err = err_atanh.saturating_mul(2).saturating_add(err_multiple);
    (part + multiple, err)
}

/// `atanh(t) × 2^p` rounded down, for `t` within one unit above `t_low × 2^-p` and
/// `0 <= t < 0.1716`, and a bound on its error in units: `atanh(t) = Σ t^(2j+1) / (2j + 1)`.
///
/// Every step rounds down, so every error has one sign. `S = floor(T² / 2^p)` is below `t²` by
/// less than `2t + 1 < 1.35` units, and `t² < 1/32`. The power `P_0 = T` errs by less than 1,
/// and `P_(j+1) = floor(P_j S / 2^p)` by less than `e_j / 32 + 0.1716 × 1.35 + 1`, so every
/// `e_j < 1.3`. Term j is `floor(P_j / (2j + 1))`, an error < 2.3. The sum stops at the first
/// zero power `P_J`, where the tail is below `1.3 / (1 - 1/32) < 1.35`. So the error is
/// `< 2.3 J + 1.35 < 3J + 2`.
fn atanh_series(t_low: &BigUint, p: u64) -> (BigUint, u64) {
    let square = (t_low * t_low) >> p;
    let mut power = t_low.clone();
    let mut sum = BigUint::default();
    let mut j: u64 = 0;
    while !power.is_zero() {
        sum += &power / (2 * j + 1);
        power = (&power * &square) >> p;
        j += 1;
    }
    (sum, j.saturating_mul(3).saturating_add(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bigint::Sign;

    #[test]
    fn the_reduction_keeps_the_series_argument_small() {
        // |t| < 0.1716 at both ends of [1/√2, √2), where the series is slowest: the significands
        // on each side of √2, 0x3FF6A09E667F3BCC and the next.
        for x in [
            0x3FF6_A09E_667F_3BCC,
            0x3FF6_A09E_667F_3BCD,
            0x3FFF_FFFF_FFFF_FFFF,
        ] {
            let (_, m, e) = decode(f64::from_bits(x));
            let (value, err) = log_fixed(m, e, 128);
            assert!(err < 400, "{err}");
            assert_eq!(value.sign(), Sign::Plus);
        }
    }

    #[test]
    fn a_power_of_two_is_a_multiple_of_ln2() {
        // log(2) = 0x3FE62E42FEFA39EF, and log(1/2) its negation; the series is empty.
        let (value, _) = log_fixed(1 << 52, -51, 128);
        let (ln2, _) = k_ln2(1, 128);
        assert_eq!(value, ln2);
        assert_eq!(log(2.0).to_bits(), 0x3FE6_2E42_FEFA_39EF);
        assert_eq!(log(0.5).to_bits(), 0xBFE6_2E42_FEFA_39EF);
    }

    #[test]
    fn every_sampled_input_is_decided_by_the_second_round() {
        // ADR 0141 rule 7.5: the largest number of rounds any sampled input needs is 2 (128 and
        // 256 bits), in every binade and next to 1, where the result loses leading bits.
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for i in 0u64..12 * 2047 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let bits = if i % 4 == 0 {
                (1.0f64).to_bits() - 2048 + (state >> 52)
            } else {
                (i % 2047) << 52 | state >> 12
            };
            let x = f64::from_bits(bits);
            if x == 1.0 || x == 0.0 {
                continue;
            }
            let (_, m, e) = decode(x);
            let decided = [FIRST_PRECISION, 2 * FIRST_PRECISION]
                .iter()
                .any(|&p| log_round(m, e, p).is_some());
            assert!(decided, "log({x:e}) needs a third round");
        }
    }
}
