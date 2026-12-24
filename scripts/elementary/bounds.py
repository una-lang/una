#!/usr/bin/env python3
"""Checks the error bounds that una_core::elementary states (ADR 0141 rule 3.1).

A round of the accurate path returns a value and a bound E on its error, in units of 2^-p.
Each function here repeats one routine of crates/una-core/src/elementary/ step by step, on
Python's integers, and the check compares the true error, from the independent intervals of
oracle.py at a higher precision, with E: at every sampled argument, at p = 128, 256 and 512,
the error must be below E. It also runs the whole loop on the corpus and compares the bits.

What this shows is a test of the bounds, on samples; the argument for each bound is the
derivation in the comment of its Rust function, reviewed by a person.

Usage: bounds.py [FUNCTION...]
"""

import os
import sys

import corpus
import oracle
from oracle import INF, bits, decode

GUARD = 32
CHECKS = {}


def check(function):
    def register(f):
        CHECKS[function] = f
        return f

    return register


# The routines, step by step -------------------------------------------------------------


def ln2(p):
    power, total, j = (2 << p) // 3, 0, 0
    while power:
        total += power // (2 * j + 1)
        power //= 9
        j += 1
    return total, 3 * j + 2


def k_ln2(k, p):
    value, err = ln2(p + GUARD)
    return value * k >> GUARD, (abs(k) * err >> GUARD) + 2


def decide(v, err, unit):
    lo, hi = v - err, v + err
    if lo == 0 or lo * hi <= 0:
        return None
    a = oracle.nearest(abs(lo), unit, int(lo < 0))
    return a if a == oracle.nearest(abs(hi), unit, int(hi < 0)) else None


def exp_series(r, p):
    total = term = 1 << p
    n = 1
    while True:
        product = term * r >> p
        term = abs(product) // n * (-1 if product < 0 else 1)
        if term == 0:
            return total, 2 * n + 3
        total += term
        n += 1


def exp_fixed(z, err_z, k, p):
    """(k, v, E): exp(z 2^-p) is within E units of v 2^k."""
    while True:
        multiple, err_multiple = k_ln2(k, p)
        r = z - multiple
        if abs(r).bit_length() < p:
            break
        k += -1 if r < 0 else 1
    v, err = exp_series(r, p)
    return k, v, err + 2 * (err_z + err_multiple)


def atanh_series(t, p):
    square, power, total, j = t * t >> p, t, 0, 0
    while power:
        total += power // (2 * j + 1)
        power = power * square >> p
        j += 1
    return total, 3 * j + 2


def log_fixed(m, e, p):
    n = m.bit_length()
    s = n if 2 * m * m >= 1 << 2 * n else n - 1
    one = 1 << s
    v, err = atanh_series((abs(m - one) << p) // (m + one), p)
    multiple, err_multiple = k_ln2(e + s, p)
    return 2 * (v if m >= one else -v) + multiple, 2 * err + err_multiple


# The checks ------------------------------------------------------------------------------


def rounds(function, round_at, arguments):
    """The routine's loop on the corpus: the same bits, and the most rounds a case needs."""
    most = 0
    for case in arguments:
        p, n = 128, 1
        while (got := round_at(*case, p)) is None:
            p, n = 2 * p, n + 1
        assert got == oracle.rounded(function, *case), (function, [hex(b) for b in case])
        most = max(most, n)
    return most


def finite_cases(function):
    path = os.path.join(corpus.OUT, f"{function}.txt")
    with open(path, encoding="ascii") as f:
        for line in f:
            if not line.startswith("#"):
                yield tuple(int(h, 16) for h in line.split()[:-2])


def worst(ratio, v, err, lo, hi, extra):
    """The largest |v - true| / E, the true value within [lo, hi] at `extra` more bits."""
    distance = max(abs((v << extra) - lo), abs((v << extra) - hi))
    assert distance < err << extra, "a bound is exceeded"
    return max(ratio, distance / (err << extra))


@check("exp")
def exp_check():
    def split(b):
        negative, m, e = decode(b)
        k = round(oracle.value(b) * 1.4426950408889634)
        return (-m if negative else m), e, k

    def fixed(b, p):
        m, e, k = split(b)
        z = oracle.shr(abs(m), -(e + p))
        return exp_fixed(-z if m < 0 else z, int(e + p < 0), k, p)

    def round_at(b, p):
        k, v, err = fixed(b, p)
        return decide(v, err, k - p)

    cases = [
        c
        for c in finite_cases("exp")
        if c[0] << 1 and -746 <= oracle.value(c[0]) <= 710
    ]
    ratio = 0
    for (b,) in cases[::5]:
        for p in (128, 256, 512):
            k, v, err = fixed(b, p)
            q = 2 * p + 1200
            m, e, _ = split(b)
            a = oracle.shr(abs(m), -(e + q)), oracle.up(abs(m), -(e + q))
            lo, hi = oracle.exp_nonnegative(a, q)
            if m < 0:
                lo, hi = (1 << 2 * q) // hi, -(-(1 << 2 * q) // lo)
            ratio = worst(ratio, v, err, oracle.shr(lo, k), oracle.up(hi, k), q - p)
    return len(cases), ratio, rounds("exp", round_at, cases)


@check("log")
def log_check():
    def round_at(b, p):
        _, m, e = decode(b)
        return decide(*log_fixed(m, e, p), -p)

    cases = [c for c in finite_cases("log") if 0 < c[0] < INF and c[0] != bits(1.0)]
    ratio = 0
    for (b,) in cases[::5]:
        _, m, e = decode(b)
        for p in (128, 256, 512):
            v, err = log_fixed(m, e, p)
            ratio = worst(ratio, v, err, *oracle.log_interval(m, e, p + 64), 64)
    return len(cases), ratio, rounds("log", round_at, cases)


def main(names):
    for name in names or CHECKS:
        n, ratio, most = CHECKS[name]()
        print(f"{name}: {n} cases agree, error at most {ratio:.2f} E, {most} rounds at most")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
