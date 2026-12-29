#!/usr/bin/env python3
"""The bit-for-bit corpus of the elementary functions of F64 (ADR 0141 rule 7.3, issue #1061).

Writes crates/una-core/tests/elementary/<function>.txt: one case per line, the arguments'
bits, the bits of the correctly rounded result and the class of the case. The results come from
oracle.py beside this script, integer interval arithmetic with reductions that differ from the
routine's. The Rust test of each function checks every line twice: against the routine, and
against the oracle written in Rust.

The classes:
  special    the special values, the smallest and the largest numbers of each kind
  binade     fixed-seed random significands, in every binade of the function's domain
  range      fixed-seed uniform arguments where the result varies most
  threshold  the neighbors of a limit: overflow, underflow, 1
  near-one   1 +- 2^-k and their neighbors, or a result near 1
  reduction  the finite numbers nearest to a multiple of pi / 2
  exact      results that are a number of the format, or halfway between two
  hard       published hard cases, hard-cases.txt beside this script

Usage: corpus.py FUNCTION...           writes the files
       corpus.py --check FUNCTION...   fails when a file differs from what it would write
"""

import os
import sys
from fractions import Fraction

import oracle
from oracle import INF, NAN, SIGN, bits, rounded, value

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "..", "crates", "una-core", "tests", "elementary")
ONE = bits(1.0)
EDGES = [1, 2, (1 << 52) - 1, 1 << 52, (1 << 52) + 1, INF - 1]
NANS = [NAN, NAN | SIGN, INF + 1, (1 << 64) - 1]


class Xorshift:
    """xorshift64 with the shifts 13, 7, 17, as in the Rust tests."""

    def __init__(self, seed):
        self.state = seed

    def next(self):
        s = self.state
        s ^= s << 13 & (1 << 64) - 1
        s ^= s >> 7
        s ^= s << 17 & (1 << 64) - 1
        self.state = s
        return s

    def uniform(self, lo, hi):
        """The F64 nearest to a uniform point of [lo, hi), of integers or fractions."""
        t = Fraction(lo) + (Fraction(hi) - Fraction(lo)) * (self.next() >> 11) / (1 << 53)
        return of(t)


def of(t):
    """The bits of the F64 nearest to a fraction, by more than enough bits of it."""
    n, d = abs(t.numerator), t.denominator
    shift = max(0, 120 - n.bit_length() + d.bit_length())
    return oracle.nearest((n << shift) // d, -shift, int(t < 0))


def both(b):
    return [b, b | SIGN]


def around(b, n):
    return range(b - n, b + n + 1)


def special_unary():
    cases = [0, SIGN, INF, INF | SIGN, *NANS]
    for b in [*EDGES, ONE, bits(2.0), bits(0.5)]:
        cases += both(b)
    return cases


def binades(rng, biased, n):
    return [e << 52 | rng.next() & (1 << 52) - 1 for e in biased for _ in range(n)]


def subnormals(rng):
    return [1 << k | rng.next() & (1 << k) - 1 for k in range(52)]


def powers_near_one():
    out = []
    for k in range(1, 53):
        out += around(of(1 + Fraction(1, 1 << k)), 1)
        out += around(of(1 - Fraction(1, 1 << k + 1)), 1)
    return [b for b in out if b != ONE]


def hard(name):
    out = []
    with open(os.path.join(HERE, "hard-cases.txt"), encoding="ascii") as f:
        for line in f:
            fields = line.split()
            if fields and fields[0] == name:
                out.append(tuple(int(h, 16) for h in fields[1:]))
    return out


def one(cases):
    return [(b,) for b in cases]


def exp_cases():
    rng = Xorshift(0x9E3779B97F4A7C15)
    yield "special", one(special_unary())
    grid = binades(rng, range(1023 - 80, 1023 + 9), 6) + binades(rng, range(1, 943), 1)
    yield "binade", one(b for a in grid + subnormals(rng) for b in both(a))
    yield "range", one(rng.uniform(-746, 710) for _ in range(1500))
    edges = [709.782712893384, -708.3964185322641, -744.4400719213812, -745.1332191019412]
    yield "threshold", one(b for x in edges for b in around(bits(x), 6))
    near = [b for k in range(1, 70) for b in around(1023 - k << 52, 1)]
    yield "near-one", one(b for a in near for b in both(a))
    yield "hard", hard("exp")


def log_cases():
    rng = Xorshift(0x2545F4914F6CDD1D)
    yield "special", one(special_unary())
    yield "binade", one(binades(rng, range(1, 2047), 2) + subnormals(rng))
    yield "range", one(rng.uniform(Fraction(1, 2), 2) for _ in range(1500))
    yield "threshold", one(b for e in range(1, 2047, 31) for b in around(e << 52, 1))
    yield "near-one", one(powers_near_one())
    yield "hard", hard("log")


FUNCTIONS = {"exp": exp_cases, "log": log_cases}


def render(name):
    lines = [
        f"# {name}: arguments, the correctly rounded result, the class (ADR 0141 rule 7.3).",
        "# Written by scripts/elementary/corpus.py, which documents it; do not edit. The class",
        "# hard holds arguments of CORE-MATH's lists: scripts/elementary/hard-cases.txt has",
        "# their source and license.",
    ]
    seen = set()
    for kind, cases in FUNCTIONS[name]():
        for case in cases:
            if case not in seen:
                seen.add(case)
                fields = [f"{b:016x}" for b in (*case, rounded(name, *case))]
                lines.append(" ".join([*fields, kind]))
    return "\n".join(lines) + "\n"


def main(args):
    check = "--check" in args
    names = [a for a in args if a != "--check"] or list(FUNCTIONS)
    status = 0
    for name in names:
        path, text = os.path.join(OUT, f"{name}.txt"), render(name)
        if not check:
            with open(path, "w", encoding="ascii") as f:
                f.write(text)
        elif open(path, encoding="ascii").read() != text:
            print(f"{path} differs from what corpus.py writes", file=sys.stderr)
            status = 1
        print(f"{name}: {text.count(chr(10)) - 4} cases")
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
