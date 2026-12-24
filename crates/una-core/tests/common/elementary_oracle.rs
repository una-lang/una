//! The oracle of the elementary functions (ADR 0141 rule 7.2), shared by their tests and
//! independent of `una_core::elementary`: interval arithmetic with directed rounding, every
//! lower bound rounded down and every upper bound up, with other reductions than the routine's.
#![allow(dead_code, clippy::unwrap_used, clippy::should_implement_trait)]

use std::cmp::Ordering;

use una_core::bigint::BigUint;

/// The precisions the oracle tries, in bits: an input it cannot decide at the last one fails.
pub const PRECISIONS: [u64; 6] = [256, 512, 1024, 2048, 4096, 8192];

/// A nonnegative rational `m × 2^e`.
#[derive(Clone, Debug)]
pub struct Dyadic {
    /// The significand.
    pub m: BigUint,
    /// The exponent of its last bit.
    pub e: i64,
}

impl Dyadic {
    pub fn new(m: impl Into<BigUint>, e: i64) -> Dyadic {
        Dyadic { m: m.into(), e }
    }

    /// The exact value of a finite `x`, sign dropped.
    pub fn of(x: f64) -> Dyadic {
        let bits = x.to_bits() & !(1 << 63);
        let biased = (bits >> 52) as i64;
        let fraction = bits & ((1 << 52) - 1);
        if biased == 0 {
            Dyadic::new(fraction, -1074)
        } else {
            Dyadic::new(fraction | 1 << 52, biased - 1075)
        }
    }

    pub fn mul(&self, other: &Dyadic) -> Dyadic {
        Dyadic::new(&self.m * &other.m, self.e + other.e)
    }

    pub fn cmp(&self, other: &Dyadic) -> Ordering {
        let e = self.e.min(other.e);
        (&self.m << (self.e - e)).cmp(&(&other.m << (other.e - e)))
    }

    pub fn midpoint(&self, other: &Dyadic) -> Dyadic {
        let e = self.e.min(other.e);
        Dyadic::new(
            (&self.m << (self.e - e)) + (&other.m << (other.e - e)),
            e - 1,
        )
    }
}

/// `n / d` rounded up.
pub fn ceil_div(n: BigUint, d: &BigUint) -> BigUint {
    (n + d - 1u8) / d
}

/// Bounds `[lo, hi] × 2^-q` of `Σ a^k / k!` for `a` within `[a_lo, a_hi] × 2^-q`, `a_hi <= 2^q`.
/// The sum stops at a term whose upper bound is at most 1 unit, past k = 2; the tail beyond
/// term k is at most `T_k / k`, below 1 unit.
pub fn series(a_lo: &BigUint, a_hi: &BigUint, q: u64) -> (BigUint, BigUint) {
    let one = BigUint::from(1u8) << q;
    let (mut lo, mut hi) = (one.clone(), one.clone());
    let (mut t_lo, mut t_hi) = (one.clone(), one.clone());
    let mut k: u64 = 1;
    loop {
        t_lo = ((&t_lo * a_lo) >> q) / k;
        t_hi = ceil_div(&t_hi * a_hi, &(&one * k));
        lo += &t_lo;
        hi += &t_hi;
        if k >= 2 && t_hi <= BigUint::from(1u8) {
            return (lo, hi + 1u8);
        }
        k += 1;
    }
}

/// Bounds `[lo, hi] × 2^-q` of `e^t`, `t >= 0`.
pub fn exp_bounds(t: &Dyadic, q: u64) -> (BigUint, BigUint) {
    let one = BigUint::from(1u8) << q;
    let (n, f_lo, f_hi) = if t.e >= 0 {
        (&t.m << t.e, BigUint::default(), BigUint::default())
    } else {
        let shift = u64::try_from(-t.e).unwrap();
        let n = &t.m >> shift;
        let frac = &t.m - (&n << shift);
        if shift <= q {
            let f = frac << (q - shift);
            (n, f.clone(), f)
        } else {
            let f = frac >> (shift - q);
            (n, f.clone(), f + 1u8)
        }
    };
    let (e_lo, e_hi) = series(&one, &one, q);
    let (mut lo, mut hi) = series(&f_lo, &f_hi, q);
    // × e^n, by squaring, rounding each product outward.
    let mut n = u64::try_from(&n).unwrap();
    let (mut b_lo, mut b_hi) = (e_lo, e_hi);
    while n > 0 {
        if n & 1 == 1 {
            lo = (&lo * &b_lo) >> q;
            hi = ceil_div(&hi * &b_hi, &one);
        }
        b_lo = (&b_lo * &b_lo) >> q;
        b_hi = ceil_div(&b_hi * &b_hi, &one);
        n >>= 1;
    }
    (lo, hi)
}

/// The open interval of reals that round to the magnitude `|y|`: `(a, b)`, with `a` absent for
/// zero and `b` absent for an infinity. No value that a test passes here is a midpoint.
pub fn rounding_interval(y: f64) -> (Option<Dyadic>, Option<Dyadic>) {
    let y = f64::from_bits(y.to_bits() & !(1 << 63));
    let bits = y.to_bits();
    let max = Dyadic::of(f64::MAX);
    if y == f64::INFINITY {
        return (Some(max.midpoint(&Dyadic::new(1u8, 1024))), None);
    }
    let here = Dyadic::of(y);
    let below = (bits > 0).then(|| Dyadic::of(f64::from_bits(bits - 1)).midpoint(&here));
    let next = f64::from_bits(bits + 1);
    let next = if next.is_infinite() {
        Dyadic::new(1u8, 1024)
    } else {
        Dyadic::of(next)
    };
    (below, Some(here.midpoint(&next)))
}

/// A fixed xorshift sequence: the grid is the same on every run.
pub struct Xorshift(pub u64);

impl Xorshift {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// One line of a corpus file of ADR 0141 rule 7.3: the bits of the arguments, the bits of the
/// result and the class.
pub struct Case {
    pub arguments: Vec<f64>,
    pub result: u64,
    pub class: String,
}

/// The cases of a corpus file, which `scripts/elementary/corpus.py` writes.
pub fn corpus(text: &str) -> Vec<Case> {
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines
        .map(|line| {
            let mut fields: Vec<&str> = line.split(' ').collect();
            let class = fields.pop().unwrap().to_owned();
            let mut words: Vec<u64> = fields
                .iter()
                .map(|field| u64::from_str_radix(field, 16).unwrap())
                .collect();
            let result = words.pop().unwrap();
            Case {
                arguments: words.into_iter().map(f64::from_bits).collect(),
                result,
                class,
            }
        })
        .collect()
}
