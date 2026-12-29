"""An oracle for the correctly rounded elementary functions of F64 (ADR 0141 rule 7.2).

Everything here is integer arithmetic: a real number is held as an interval [lo, hi] of
integers in units of 2^-q, every lower bound rounded down and every upper bound up. No
function of a math library decides anything. The reductions differ from those of
`una_core::elementary`, so the two do not share a mistake:

  exp   e^n * e^f, n the integer part, e from its own series (the routine: k ln 2 + r)
  log   -log(1 - u), u = 1 - 1/m, and log 2 = sum 1 / (n 2^n) (the routine: atanh series)
  sin   x - n pi, pi by Gauss's formula, and sin(3t) = 3 sin t - 4 sin^3 t
        (the routine: a window of 2 / pi, pi by Machin's formula, no tripling)
  pow   e^(y log x), and its rational cases by exact comparison

`rounded(f, *args)` gives the bits of the correct rounding: both ends of an interval that
holds the true value round to it. Rounding is monotone, so the value itself does.
"""

import struct
from fractions import Fraction
from functools import lru_cache

NAN = 0x7FF8000000000000
INF = 0x7FF0000000000000
SIGN = 1 << 63


def bits(x):
    return struct.unpack("<Q", struct.pack("<d", x))[0]


def value(b):
    return struct.unpack("<d", struct.pack("<Q", b))[0]


def decode(b):
    """(negative, m, e) of finite bits: the value is ±m 2^e."""
    biased, fraction = b >> 52 & 0x7FF, b & (1 << 52) - 1
    if biased == 0:
        return b >> 63, fraction, -1074
    return b >> 63, fraction | 1 << 52, biased - 1075


def nearest(m, e, negative=0):
    """The bits of ±m 2^e rounded to nearest, ties to even; m >= 0."""
    if m == 0:
        return negative << 63
    quantum = max(m.bit_length() + e - 53, -1074)
    shift = quantum - e
    if shift <= 0:
        m <<= -shift
    else:
        rest, m = m & (1 << shift) - 1, m >> shift
        half = 1 << shift - 1
        m += rest > half or (rest == half and m & 1)
    if m == 1 << 53:
        m, quantum = m >> 1, quantum + 1
    if quantum > 971:
        return negative << 63 | INF
    if m < 1 << 52:
        return negative << 63 | m
    return negative << 63 | (quantum + 1075) << 52 | m & (1 << 52) - 1


def shr(n, k):
    return n >> k if k >= 0 else n << -k


def up(n, k):
    return -shr(-n, k)


def mul(a, b, q):
    """The product of two intervals of nonnegative numbers."""
    return a[0] * b[0] >> q, up(a[1] * b[1], q)


# exp ------------------------------------------------------------------------------------


def exp_series(a, q):
    """e^a for 0 <= a <= 1. Past term k >= 2 the tail is at most that term / k."""
    one = 1 << q
    lo = hi = tlo = thi = one
    k = 1
    while True:
        tlo = (tlo * a[0] >> q) // k
        thi = -(-thi * a[1] // (k << q))
        lo, hi = lo + tlo, hi + thi
        if k >= 2 and thi <= 1:
            return lo, hi + 1
        k += 1


@lru_cache(maxsize=None)
def e_power(i, q):
    """e^(2^i)."""
    if i == 0:
        return exp_series((1 << q, 1 << q), q)
    half = e_power(i - 1, q)
    return mul(half, half, q)


def exp_nonnegative(a, q):
    n = a[0] >> q
    r = exp_series((a[0] - (n << q), min(a[1] - (n << q), 1 << q)), q)
    if a[1] - (n << q) > 1 << q:
        raise ArithmeticError("the interval is too wide")
    i = 0
    while n >> i:
        if n >> i & 1:
            r = mul(r, e_power(i, q), q)
        i += 1
    return r


# log ------------------------------------------------------------------------------------


def minus_log1m(u, q):
    """-log(1 - u) = sum u^n / n for 0 <= u <= 1/2; past a term, the tail is at most it."""
    lo = hi = 0
    plo, phi = u
    n = 1
    while phi > 1:
        lo, hi = lo + plo // n, hi - (-phi // n)
        plo, phi = plo * u[0] >> q, up(phi * u[1], q)
        n += 1
    return lo, hi + 2 * phi


@lru_cache(maxsize=None)
def log2_const(q):
    return minus_log1m((1 << q - 1, 1 << q - 1), q)


def log_interval(m, e, q):
    """log(m 2^e), m > 0, as a signed interval."""
    k = m.bit_length() - 1
    n = e + k  # x = 2^n * m / 2^k, m / 2^k in [1, 2)
    u = ((m - (1 << k)) << q) // m, -(-((m - (1 << k)) << q) // m)
    part = minus_log1m(u, q)
    two = log2_const(q)
    ends = (n * two[0], n * two[1])
    return min(ends) + part[0], max(ends) + part[1]


# sin and cos ----------------------------------------------------------------------------


def atan_inverse(n, q):
    """atan(1 / n), by its alternating series, floors counted one unit each."""
    power, total, j, sign = (1 << q) // n, 0, 0, 1
    while power:
        total += sign * (power // (2 * j + 1))
        power //= n * n
        j, sign = j + 1, -sign
    slack = 3 * j + 3
    return total - slack, total + slack


@lru_cache(maxsize=None)
def pi_interval(q):
    """pi = 48 atan(1/18) + 32 atan(1/57) - 20 atan(1/239) (Gauss)."""
    a, b, c = atan_inverse(18, q), atan_inverse(57, q), atan_inverse(239, q)
    return 48 * a[0] + 32 * b[0] - 20 * c[1], 48 * a[1] + 32 * b[1] - 20 * c[0]


def sin_small(t, q):
    """sin t for 0 <= t <= 0.6, alternating: the partial sums bracket it."""
    lo, hi = t[0], t[1]
    slo, shi = t[0] * t[0] >> q, up(t[1] * t[1], q)
    plo, phi = t
    n = 1
    while True:
        plo = (plo * slo >> q) // (2 * n * (2 * n + 1))
        phi = -(-phi * shi // (2 * n * (2 * n + 1) << q))
        if n % 2:
            lo, hi = lo - phi, hi - plo
        else:
            lo, hi = lo + plo, hi + phi
        if phi <= 1:
            return lo - 1, hi + 1
        n += 1


def cube3(s, q):
    """3s - 4s^3 for s >= 0, which rises to 1 at s = 1/2 and falls beyond it."""

    def f(v):
        return 3 * (v << 2 * q) - 4 * v * v * v

    lo, hi = f(max(s[0], 0)), f(s[1])
    top = 1 << 3 * q if s[0] <= 1 << q - 1 <= s[1] else max(lo, hi)
    return min(lo, hi) >> 2 * q, up(top, 2 * q)


def sin_interval(m, e, quarter, q):
    """sin(m 2^e + quarter * pi / 2), quarter 0 or 1, as a signed interval."""
    big = q + max(0, m.bit_length() + e) + 8
    p = pi_interval(big)
    x = shr(m, -(e + big)), up(m, -(e + big))
    x = x[0] + (quarter * p[0] >> 1), x[1] + up(quarter * p[1], 1)
    n = (2 * x[0] + p[0]) // (2 * p[0])  # the nearest multiple of pi, or beside it
    r = x[0] - n * p[1], x[1] - n * p[0]
    drop = big - q
    r = r[0] >> drop, up(r[1], drop)
    if r[0] < 0 < r[1]:
        lo, hi = r
        bound = max(-lo, hi)
        s = (-bound, bound)
    else:
        negative = r[1] <= 0
        a = (-r[1], -r[0]) if negative else r
        if a[1] >> q >= 2:
            raise ArithmeticError("the reduction left the first half turn")
        t = a[0] // 3, -(-a[1] // 3)
        s = cube3(sin_small(t, q), q)
        s = (-s[1], -s[0]) if negative else s
    return (-s[1], -s[0]) if n % 2 else s


# The functions --------------------------------------------------------------------------


def signed_rounding(lo, hi, q):
    """The common rounding of both ends, or None."""
    if lo <= 0 <= hi:
        return None
    a = nearest(abs(lo), -q, int(lo < 0))
    b = nearest(abs(hi), -q, int(hi < 0))
    return a if a == b else None


def exp_round(b, q):
    negative, m, e = decode(b)
    a = shr(m, -(e + q)), up(m, -(e + q))
    lo, hi = exp_nonnegative(a, q)
    if negative:
        lo, hi = (1 << 2 * q) // hi, -(-(1 << 2 * q) // lo)
    return signed_rounding(lo, hi, q)


def log_round(b, q):
    _, m, e = decode(b)
    return signed_rounding(*log_interval(m, e, q), q)


def trig_round(name):
    def round_at(b, q):
        negative, m, e = decode(b)
        s = sin_interval(m, e, 0, q) if name != "cos" else None
        c = sin_interval(m, e, 1, q) if name != "sin" else None
        if name == "sin":
            r = s
        elif name == "cos":
            return signed_rounding(*c, q)
        else:
            if s[0] <= 0 <= s[1] or c[0] <= 0 <= c[1]:
                return None
            sa = sorted((abs(s[0]), abs(s[1])))
            ca = sorted((abs(c[0]), abs(c[1])))
            r = (sa[0] << q) // ca[1], -(-(sa[1] << q) // ca[0])
            if (s[0] < 0) != (c[0] < 0):
                r = -r[1], -r[0]
        if negative:
            r = -r[1], -r[0]
        return signed_rounding(*r, q)

    return round_at


def pow_round(bx, by, q):
    """|x|^y for finite x != 0, y != 0, |x| != 1."""
    _, m, e = decode(bx)
    ny, my, ey = decode(by)
    if my.bit_length() + ey > 70:
        # |y log x| >= 2^70 * 2^-54: beyond both thresholds, 1024 log 2 and 1075 log 2.
        below_one = Fraction(m) * Fraction(2) ** e < 1
        return 0 if below_one != bool(ny) else INF
    w = q + 80
    lo, hi = log_interval(m, e, w)
    z = sorted((my * lo, my * hi))
    z = shr(z[0], 80 - ey), up(z[1], 80 - ey)
    if ny:
        z = -z[1], -z[0]
    if z[0] > 800 << q:
        return INF
    if z[1] < -800 << q:
        return 0
    if z[0] < 0 < z[1]:
        return None
    if z[0] >= 0:
        return signed_rounding(*exp_nonnegative(z, q), q)
    lo, hi = exp_nonnegative((-z[1], -z[0]), q)
    return signed_rounding((1 << 2 * q) // hi, -(-(1 << 2 * q) // lo), q)


def root(n, k):
    """The exact k-th root of n, or None."""
    lo, hi = 1, 1 << n.bit_length() // k + 1
    while lo < hi:
        mid = (lo + hi) // 2
        if mid**k < n:
            lo = mid + 1
        else:
            hi = mid
    return lo if lo**k == n else None


def pow_rational(bx, by):
    """|x|^y as a Fraction when it is a dyadic rational of at most 60 bits, else None."""
    _, m, e = decode(bx)
    x = Fraction(m) * Fraction(2) ** e
    ny, my, ey = decode(by)
    y = Fraction(my) * Fraction(2) ** ey * (-1 if ny else 1)
    n, d = y.numerator, y.denominator
    top, bottom = x.numerator, x.denominator
    if d > 2048 or abs(n) > 1 << 60:
        return None
    if d > 1:
        top, bottom = root(top, d), root(bottom, d)
        if top is None or bottom is None:
            return None
    if n < 0:
        top, bottom, n = bottom, top, -n
    if bottom & bottom - 1:
        return None
    zeros = (top & -top).bit_length() - 1
    odd = top >> zeros
    if odd > 1 and (n > 60 or (odd**n).bit_length() > 60):
        return None
    return odd**n, (zeros - (bottom.bit_length() - 1)) * n


def loop(round_at, *args):
    q = 192
    while q <= 1 << 14:
        r = round_at(*args, q)
        if r is not None:
            return r
        q *= 2
    raise ArithmeticError(f"undecided: {args}")


def is_nan(b):
    return b & ~SIGN > INF


def rounded(name, *args):
    """The bits of the correct rounding of the function at the arguments' bits."""
    b = args[0]
    a, negative = b & ~SIGN, b >> 63
    if name == "pow":
        return pow_bits(*args)
    if is_nan(b):
        return NAN
    if name == "exp":
        if a == 0:
            return bits(1.0)
        if a == INF or a > bits(1000.0):
            return 0 if negative else INF
        return loop(exp_round, b)
    if name == "log":
        if a == 0:
            return SIGN | INF
        if negative:
            return NAN
        if b in (INF, bits(1.0)):
            return INF if b == INF else 0
        return loop(log_round, b)
    if a == INF:
        return NAN
    if a == 0:
        return bits(1.0) if name == "cos" else b
    # Below 2^-30 the series decides: x - x^3/6 < sin x < x, x < tan x < x + x^3, and
    # 1 - x^2/2 < cos x < 1; both ends round to the same value, computed here exactly.
    if a < bits(2.0**-30):
        _, m, e = decode(b)
        if name == "cos":
            ends = (2 << -2 * e) - m * m, 2 << -2 * e
            shift = 2 * e - 1
        else:
            cube = m**3 if name == "tan" else -(m**3)
            ends = m << -2 * e, (m << -2 * e) + cube
            shift = 3 * e
        r = [nearest(v, shift, negative if name != "cos" else 0) for v in ends]
        assert r[0] == r[1]
        return r[0]
    return loop(trig_round(name), b)


def pow_bits(bx, by):
    """IEEE 754-2019 9.2.1, in the order of ADR 0141 rule 1.3."""
    one = bits(1.0)
    ax, ay = bx & ~SIGN, by & ~SIGN
    nx, ny = bx >> 63, by >> 63
    if ay == 0 or bx == one:
        return one
    if is_nan(bx) or is_nan(by):
        return NAN
    integer = odd = False
    if ay != INF:
        _, m, e = decode(by)
        y = Fraction(m) * Fraction(2) ** e
        integer = y.denominator == 1
        odd = integer and y.numerator % 2 == 1
    if ax == 0:
        size = INF if ny else 0
        return size | (SIGN if nx and odd else 0)
    if ay == INF:
        if ax == one:
            return one
        return INF if (ax > one) != bool(ny) else 0
    if ax == INF:
        size = 0 if ny else INF
        return size | (SIGN if nx and odd else 0)
    if nx and not integer:
        return NAN
    sign = SIGN if nx and odd else 0
    if ax == one:
        return sign | one
    exact = pow_rational(ax, by)
    if exact is not None:
        return sign | nearest(*exact)
    return sign | loop(pow_round, ax, by)
