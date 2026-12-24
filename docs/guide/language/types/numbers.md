---
construct: the numeric foundation
editions: ["0.5"]
spec: ["spec/01 §5", "spec/13 §7", "spec/29 §2", "spec/29 §5", "spec/29 §6", "spec/29 §16", "spec/29 §17", "spec/29 §18", "spec/29 §19"]
codes: [U0103, U2001, U2033, U2037, U5001]
---

# The numeric foundation: `Decimal`, `F32`, `Complex`, dense values and their kernels

## What it does

Edition `0.3` gave Una one floating-point type, `F64`. Edition `0.5` adds the numbers that real programs need beyond it:

- **`Decimal[s]`**, an exact base-10 number with `s` digits after the point. It is for money and for any quantity whose rules are written in decimal places: a decimal never rounds unless the program says where and how.
- **`F32`**, the 32-bit binary float of IEEE 754 (binary32). It holds about 7 significant decimal digits where `F64` holds about 16, in a format of 32 bits instead of 64. It is for data that is stored or exchanged in that format, such as sensor readings, audio samples and graphics.
- **`Complex[F64]` and `Complex[F32]`**, complex numbers whose two parts, `re` and `im`, are floats of one format. They are for signal processing, electrical engineering and iterated maps.
- **Dense values**, `Array[T]`, `Matrix[T]` and `Tensor[T]`: fixed-shape blocks of numbers stored side by side. With them come the **kernels**, the methods that compute over a whole block at once: `sum`, `dot`, the matrix product `multiply`, `add_product`, and the factorizations and solves `lu`, `cholesky`, `solve` and `solve_array`.
- **`simd` as an ordinary name**, and **`with` and `and` as argument labels**, as in `a.dot(with: b)` and `c.add_product(of: a, and: b)`.

What these share is the rule that runs through every number in Una: each result is defined exactly, so the interpreter and native code, on every supported machine, compute the same value, bit for bit, and the checker can reason about it. A decimal is exact or rounded by the mode the program names. A float operation is the IEEE result, rounded once. A kernel adds its terms in an order that the specification fixes, never in whatever order a processor finds fastest.

The first example is a loan. The monthly payment is a formula over a power, and every intermediate value is a `Decimal` whose rounding is written where it happens:

`ita.una`

```una
ita loan
  version 0.1.0
  edition 0.5

run
  entry loan
  grants
    console
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/loan.una`

```una
module loan

--- (1 + rate) to the power `months`, kept at 12 places, each step rounded once, half to even.
growth(rate: Decimal[4], months: Int in 1..600) -> Decimal[12]
=
  var g: Decimal[12] = 1.0
  for step in 1..months
    g = (g * (1.0 + rate)).rescale(scale: 12, rounding: HalfEven)
  g

--- The level payment that repays `principal` in `months` payments: P r g / (g - 1), rounded
--- away from zero to the cent, so the last payment is never the largest. With no growth (a
--- zero rate) it is the principal over the months.
payment(principal: Decimal[2], rate: Decimal[4], months: Int in 1..600) -> Decimal[2]
=
  const g = growth(rate, months)
  if g > 1.0
    (principal * rate * g).divide(by: g - 1.0, scale: 2, rounding: AwayFromZero)
  else
    principal.divide(by: months.to_decimal(), scale: 2, rounding: AwayFromZero)

pub main() -> Unit
  uses @console: Console[print]
=
  const principal: Decimal[2] = 10000.00
  const rate: Decimal[4] = 0.0050
  const months = 12
  const level = payment(principal, rate, months)
  @console.print("level payment {level}")
  var balance = principal
  var paid_interest: Decimal[2] = 0.00
  for m in 1..months
    const interest = (balance * rate).rescale(scale: 2, rounding: HalfEven)
    const due = if m == months then balance + interest else level
    balance = balance + interest - due
    paid_interest = paid_interest + interest
    @console.print("{m}: interest {interest}, paid {due}, owed {balance}")
  @console.print("total interest {paid_interest}")

test "a loan at no interest is the principal over the months"
  do payment(1200.00, rate: 0.0000, months: 12)
  expect result == 100.00

test "a payment of a fraction of a cent rounds up to the next cent"
  do payment(10000.00, rate: 0.0050, months: 12)
  expect result == 860.67
```

`una check --tier 1` proves every obligation, `una test` passes both tests, and `una run` prints:

```text
level payment 860.67
1: interest 50.00, paid 860.67, owed 9189.33
2: interest 45.95, paid 860.67, owed 8374.61
3: interest 41.87, paid 860.67, owed 7555.81
4: interest 37.78, paid 860.67, owed 6732.92
5: interest 33.66, paid 860.67, owed 5905.91
6: interest 29.53, paid 860.67, owed 5074.77
7: interest 25.37, paid 860.67, owed 4239.47
8: interest 21.20, paid 860.67, owed 3400.00
9: interest 17.00, paid 860.67, owed 2556.33
10: interest 12.78, paid 860.67, owed 1708.44
11: interest 8.54, paid 860.67, owed 856.31
12: interest 4.28, paid 860.59, owed 0.00
total interest 327.96
```

Read it as a contract with the reader of the numbers. `rate` has 4 places, so `balance * rate` has 2 + 4 = 6, exactly; `rescale` brings it back to cents once, half to even, the rule of most interest calculations. `divide` takes the scale and the rounding of its quotient as arguments, because a quotient such as 1/3 has no exact decimal form. The `if g > 1.0` is not decoration: the verifier proves that the divisor `g - 1.0` is not zero only on that branch, and without the guard it refutes the division with a loan whose rate is negative (see Examples).

## Forms

**`Decimal[s]`** (`spec/29 §16`). `s` is an integer literal from 0 to 38. The value is an integer coefficient c, unbounded as `Int` is, times 10^-s.

| Form | Result | Notes |
| --- | --- | --- |
| `const p: Decimal[2] = 19.90` | a decimal | a float literal where a decimal is expected; padded (`5.0` is `5.00`), never rounded |
| `x + y`, `x - y` | `Decimal[max(a, b)]` | exact; the smaller scale is aligned |
| `x * y` | `Decimal[a + b]` | exact; a scale above 38 is U2037 |
| `x == y`, `x < y` and the other comparisons | `Bool` | by value across scales: `1.0 == 1.00` |
| `x.widen(scale: s)` | `Decimal[s]` | exact, to a larger scale |
| `x.rescale(scale: s, rounding: r)` | `Decimal[s]` | to a smaller scale, rounded once by `r` |
| `x.rescale_exact(scale: s)` | `Decimal[s]` | to a smaller scale; the verifier proves no nonzero digit is dropped |
| `x.divide(by: y, scale: s, rounding: r)` | `Decimal[s]` | the exact quotient rounded once; the verifier proves `y != 0` |
| `x.remainder(by: y, scale: s)` | `Decimal[max(a, b + s)]` | `x - y * q`, with `q` the quotient rounded toward zero |
| `x.to_int(rounding: r)`, `x.to_f64()`, `x.to_f32()`, `n.to_decimal()` | `Int`, `F64`, `F32`, `Decimal[0]` | conversions; a float is the nearest one, ties to even, rounded once |
| `f.to_decimal(scale: s, rounding: r)` of an `F64` or an `F32` | `Option[Decimal[s]]` | `None` for NaN and the infinities, else the float's exact value rounded once |
| `parse_decimal(t, scale: s)` | `Decimal[s] fails ParseError` | reads `-12.50`; extra fraction digits only when they are zeros |

`r` is a variant of the prelude's `Rounding`: `HalfEven`, `HalfAwayFromZero`, `HalfTowardZero`, `TowardZero`, `AwayFromZero`, `TowardPositive` or `TowardNegative`. No operation has a default: every rounding is written.

**`F32`** (`spec/29 §18`). Every rule of `F64` holds, at binary32. A float literal is an `F32` where the context expects one: a binding of type `F32`, an argument, a list element, or the other operand of an operator or a comparison. It is rounded once, from its exact decimal value to the nearest binary32 value. `x.to_f64()` is exact; `y.to_f32()` of an `F64` and `n.to_f32()` of an integer round to nearest, ties to even. `parse_f32(t)` and `f32_from_bits(bits:)` complete it. The prelude's refined kinds `Finite64` and `Finite32` hold the finite values only:

```una
-- edition 0.5
module sensor

--- The mean of two finite readings; only finite values reach it.
pub mean(a: Finite32, b: Finite32) -> F32 = (a + b) / 2.0
```

**`Complex[F64]` and `Complex[F32]`** (`spec/29 §19`). `complex(re: x, im: y)` builds one; `z.re` and `z.im` read the parts. `+`, `-`, `*` and `/` combine two complex values of one format, `z.conj()` is the conjugate, `z.scale(by: k)` multiplies by a real `k`, and `z.norm_sqr()` is `re * re + im * im`. Each operation is a fixed formula over the parts, each step rounded once and never fused: the product is `re = a c - b d`, `im = a d + b c`, and the quotient is Smith's algorithm. There is no ordering (`<` is U2001), and no `abs`, `exp` or `sqrt` of a complex value yet.

**Dense values** (`spec/29 §17`). `Array[T]` takes any element type. `Matrix[T]` and `Tensor[T]` take `F64` or `I8` to `U64`, refined or measured. They are immutable values; a method that changes one is written `edit x.m(...)` as a statement and updates it in place when it is held once.

| Form | What it is |
| --- | --- |
| `array(xs)`, `array_filled(length: n, value: v)` | an array |
| `matrix(rows: r, columns: c, elements: xs)`, `matrix_filled(...)`, `matrix_diagonal(values: a)` | a matrix, its elements in row-major order |
| `tensor(shape: [d0, d1, d2], elements: xs)` | a tensor of rank 1 to 8 |
| `a.len`, `m.rows`, `m.columns`, `a.get(index: i)`, `m.get(row: i, column: j)` | shape and elements; the verifier proves every index in range |
| `a.slice(from: i, until: j)`, `m.row(index: i)`, `m.column(index: j)`, `m.block(...)`, `m.transpose()` | views, O(1), sharing the storage |
| `x + y`, `x - y`, `k * x`, `x / k` | element-wise, of one shape; no `*` between two dense values |
| `x.map(each: f)`, `x.zip_map(with: y, each: g)`, `x.fold(initial: v, step: g)` | element-wise functions, row-major order |

**Kernels** (`F64` elements, `spec/29 §17` rules 9, 10 and 28):

| Kernel | Result | Requires |
| --- | --- | --- |
| `a.sum()`, `m.sum()`, `m.row_sums()`, `m.column_sums()` | `F64`, or `Array[F64]` per row or column | |
| `a.dot(with: b)` | `F64` | `a.len == b.len` |
| `a.norm2()` | `F64`, the Euclidean norm, scaled so it overflows only when the norm does | |
| `x.all_finite()` | `Bool`, whether every element is finite | |
| `x.to_finite()` | `Option` of `x` itself with elements of type `Finite64`; `None` when one is NaN or an infinity | |
| `a.multiply(by: b)` | the matrix product | `a.columns == b.rows` |
| `m.multiply_array(by: v)` | the matrix times a vector | `m.columns == v.len` |
| `edit c.add_product(of: a, and: b)` | `c = c + a b`, in place | the shapes agree |
| `a.lu()`, `a.cholesky()` | `Option` of a factorization | `a` is square |
| `a.solve(rhs: b)`, `a.solve_array(rhs: v)` | `Option` of the solution of `a x = b` | `a` is square, `b` of its rows |

`to_finite()` tests a whole value once, at the boundary where it arrives, and the type carries the answer from there on: every element read from the result is a `Finite64`, and its shape is the receiver's, so the code behind the boundary needs no other test.

```una
-- edition 0.5
module sensor

--- A gain applied to a reading that is known to be finite.
amplified(reading: Finite64, gain: F64) -> F64 = reading * gain

--- The first reading of a batch, amplified, or `fallback` when the batch holds a NaN or an
--- infinity.
pub leading(batch: Array[F64], gain: F64, fallback: F64) -> F64
  requires batch.len > 0
=
  when batch.to_finite()
    is Some(clean) -> amplified(clean.get(index: 0), gain: gain)
    is None -> fallback
```

**The order of a kernel.** Each element of a kernel's result is one chain of IEEE operations whose operands and order the specification fixes (`spec/29 §17`, "Definitions by scalar chains"). A sum puts element k in lane k mod L, adds each lane from `+0` in order, and combines the lanes in a fixed tree. An inner product, the heart of `dot`, `multiply`, `multiply_array`, `add_product` and the factorizations, cuts its terms into blocks of KB, runs each block as one chain of `fma` from `+0`, and adds the blocks in order. An implementation may vectorize and run independent chains at once, but must not change a chain, so every engine on every target gives the same bits. L is 32 for `F64` and KB is 64, and **both are constants of the language** (ADR 0120, amendment of 2026-12-10): no release changes them in this edition, so the last digits of a sum, a dot product or a matrix kernel are fixed. A program that needs a particular order writes `fold`, which visits the elements left to right.

**`simd`** (`spec/01 §5`) is an ordinary name in edition `0.5`: a field, a parameter, a function or a local may be called `simd`. **`with` and `and`** stay keywords, but right before `:` in a call they are argument labels.

## Examples

**Compensated summation in `F32`.** A sum of many small binary32 values loses their low-order bits at each addition. Kahan's algorithm keeps the lost part in a second variable and feeds it back:

`ita.una`

```una
ita sensor
  version 0.1.0
  edition 0.5

run
  entry sensor
  grants
    console
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/sensor.una`

```una
module sensor

--- A running total of `n` equal readings, added left to right in binary32.
naive(reading: F32, n: Int in 0..1000000) -> F32
=
  var total: F32 = 0.0
  for step in 1..n
    total = total + reading
  total

--- The same total by compensated summation (Kahan, 1965): `carry` keeps the low-order bits
--- that each addition rounds away, and feeds them back into the next one.
compensated(reading: F32, n: Int in 0..1000000) -> F32
=
  var total: F32 = 0.0
  var carry: F32 = 0.0
  for step in 1..n
    const y = reading - carry
    const t = total + y
    carry = (t - total) - y
    total = t
  total

pub main() -> Unit
  uses @console: Console[print]
=
  const reading: F32 = 0.1
  const n = 100000
  @console.print("one reading {reading}, exactly {reading.to_f64()} as an F64")
  @console.print("naive       {naive(reading, n)}")
  @console.print("compensated {compensated(reading, n)}")
  @console.print("exact       {reading.to_f64() * n.to_f64()}")
```

`una run` prints:

```text
one reading 0.1, exactly 0.10000000149011612 as an F64
naive       9998.557
compensated 10000.0
exact       10000.000149011612
```

The literal `0.1` becomes the binary32 value nearest to one tenth, which `to_f64()` shows exactly. After 100,000 additions the naive total is off by 1.44; the compensated one is the binary32 value nearest the true total. No engine may contract or reassociate the four operations of the loop body (`spec/29 §6`), so `carry` is never simplified away.

**An escape-time picture with `Complex[F64]`.** For each point c of the plane, iterate z = z * z + c from zero and count the steps before |z| passes 2. The count picks a shade from an `Array[Text]`:

`ita.una`

```una
ita fractal
  version 0.1.0
  edition 0.5

run
  entry fractal
  grants
    console
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/fractal.una`

```una
module fractal

--- The most steps a point is followed for.
const steps: Int = 63

--- How many steps of z = z * z + c, from z = 0, keep |z| <= 2, up to `steps`.
escape(c: Complex[F64]) -> Int in 0..63
=
  var z = complex(re: 0.0, im: 0.0)
  var count: Int in 0..63 = 0
  for step in 1..steps
    if z.norm_sqr().ieee_le(other: 4.0)
      z = z * z + c
      count = step
  count

--- One row of the picture at height `im`: the points re = -2.0 + k / 32, for k in 0..<width.
row(im: F64, width: Int in 1..100) -> Text
=
  const shades = array([" ", ".", ":", "-", "=", "+", "*", "#", "%", "@"])
  var line = ""
  for k in 0..<width
    const c = complex(re: -2.0 + k.to_f64() / 32.0, im)
    line = "{line}{shades.get(index: escape(c) / 7)}"
  line

pub main() -> Unit
  uses @console: Console[print]
=
  for r in 0..16
    @console.print(row(1.0 - r.to_f64() / 8.0, width: 81))
```

`una run` prints:

```text
                                                         .....:.@                
                                                       ....:@%:...               
                                                   .....-@@@@@@@=....            
                                           ..--=:-.:@@@@@@@@@@@@@@@:@:..:.....   
                                         ..*..:#@@@@@@@@@@@@@@@@@@@@@@@@@@@:..   
                       .:.................-%@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@+::+. 
                     .....-@@-@@@@+%-....@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@..  
                ...-....:@@@@@@@@@@@@@@@-@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@:.   
@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@:...    
                ...-....:@@@@@@@@@@@@@@@-@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@:.   
                     .....-@@-@@@@+%-....@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@..  
                       .:.................-%@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@+::+. 
                                         ..*..:#@@@@@@@@@@@@@@@@@@@@@@@@@@@:..   
                                           ..--=:-.:@@@@@@@@@@@@@@@:@:..:.....   
                                                   .....-@@@@@@@=....            
                                                       ....:@%:...               
                                                         .....:.@                
```

The verifier proves `shades.get(index: escape(c) / 7)` in range: `escape` returns an `Int in 0..63`, so the index is in `0..9`, and `array` of a list of 10 elements has length 10. The test is `ieee_le`, the IEEE comparison "at most", which is false when either side is NaN; `<=` on floats is the total order of `spec/29 §5`, which is about sorting, not arithmetic. Every operation of the iteration is defined to the bit, so the picture is the same in both engines and on every machine.

**A least-squares line with the kernels.** Fit y = b0 + b1 x to eight observations by the normal equations (X^T X) b = X^T y. The Gram matrix X^T X is accumulated batch by batch with `add_product`, as a program that reads its data in pieces would:

`ita.una`

```una
ita fit
  version 0.1.0
  edition 0.5

run
  entry fit
  grants
    console
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/fit.una`

```una
module fit

--- The line y = intercept + slope x that fits the observations best, by least squares: the
--- normal equations (X^T X) beta = X^T y, summed batch by batch, then solved.
pub main() -> Unit
  uses @console: Console[print]
=
  -- One row per observation: the constant 1.0 for the intercept, then x.
  const design = matrix(rows: 8, columns: 2,
    elements: [1.0, 0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0, 4.0, 1.0, 5.0, 1.0, 6.0, 1.0, 7.0]
  )
  const observed = array([1.25, 3.25, 6.25, 8.25, 11.25, 13.25, 16.25, 18.25])
  -- X^T X, accumulated from two batches of four rows: gram = gram + B^T B for each batch B.
  var gram = matrix_filled(rows: 2, columns: 2, value: 0.0)
  for b in 0..<2
    const batch = design.block(row_from: 4 * b, row_until: 4 * b + 4, column_from: 0,
      column_until: 2
    )
    edit gram.add_product(of: batch.transpose(), and: batch)
  const moment = design.transpose().multiply_array(by: observed)
  when gram.solve_array(rhs: moment)
    is Some(beta) ->
      const fitted = design.multiply_array(by: beta)
      const residual = observed - fitted
      @console.print("intercept {beta.get(index: 0)}, slope {beta.get(index: 1)}")
      @console.print("mean of y {observed.sum() / 8.0}")
      @console.print("residual sum of squares {residual.dot(with: residual)}")
      @console.print("residual norm {residual.norm2()}")
    is None -> @console.print("the observations do not determine a line")
```

`una run` prints, in this release:

```text
intercept 1.0833333333333353, slope 2.476190476190476
mean of y 9.75
residual sum of squares 0.4761904761904762
residual norm 0.6900655593423543
```

Every shape in it is proven, not tested: `block`'s bounds for `b` in `0..<2`, that `add_product` keeps `gram` 2 by 2 through the loop, that `moment` has as many elements as `gram` has rows, and that `observed - fitted` subtracts arrays of one length. The values are not proven: the verifier states no fact about the result of a sum or a product (`spec/29 §17` rule 19), which is why a program tests them or checks `all_finite()` at a boundary. `solve_array` gives `None` only for an exactly zero pivot; a nearly singular system gives `Some` with large values. The mean, a sum of quarters, is exact in any order; the digits of the other lines are the chains of this release, which a change of L or KB could move in their last places.

**`simd` as a name.** A description of a target's vector registers can call their width `simd`:

`ita.una`

```una
ita plan
  version 0.1.0
  edition 0.5

run
  entry plan
  grants
    console
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/plan.una`

```una
module plan

--- A target's vector registers: `simd` is their width in bits.
kind Target
  name: Text
  simd: Int in 64..2048

--- How many register loads a pass over `n` F64 elements takes on `t`: n over the lanes of
--- 64 bits that one register holds, rounded up.
loads(t: Target, n: Int in 0..1000000000) -> Int
=
  const lanes = t.simd / 64
  (n + lanes - 1) / lanes

pub main() -> Unit
  uses @console: Console[print]
=
  for t in [Target(name: "baseline", simd: 128), Target(name: "wide", simd: 512)]
    @console.print("{t.name}: {t.simd / 64} lanes, {loads(t, n: 1000)} loads for 1000 elements")
```

`una run` prints:

```text
baseline: 2 lanes, 500 loads for 1000 elements
wide: 8 lanes, 125 loads for 1000 elements
```

The division by `lanes` is proven safe: `simd` is at least 64, so `lanes` is at least 1.

**The guard the verifier asks for.** The loan's payment without its `if`:

`ita.una`

```una
ita loan
  version 0.1.0
  edition 0.5
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/loan.una`

```una
-- fails with U5001
module loan

--- (1 + rate) to the power `months`, kept at 12 places, each step rounded once, half to even.
growth(rate: Decimal[4], months: Int in 1..600) -> Decimal[12]
=
  var g: Decimal[12] = 1.0
  for step in 1..months
    g = (g * (1.0 + rate)).rescale(scale: 12, rounding: HalfEven)
  g

--- The level payment, with no guard on the divisor.
pub payment(principal: Decimal[2], rate: Decimal[4], months: Int in 1..600) -> Decimal[2]
=
  const g = growth(rate, months)
  (principal * rate * g).divide(by: g - 1.0, scale: 2, rounding: AwayFromZero)
```

`una check` refutes the division obligation `g - 1.0 != 0`, with the counterexample `g = 1.000000000000, months = 1, principal = 0.01, rate = -0.0001`. The verifier knows of `growth` only its signature, so `g` may be any `Decimal[12]`, 1 included; and a rate of zero does give `g = 1` exactly. The repair is the guard of the first example, which also gives a zero-rate loan its own formula.

**A literal that does not fit its scale.** A decimal literal is never rounded, so half a cent cannot be added to a `Decimal[2]`:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/shop.una`

```una
-- fails with U2037
module shop

--- A price with a fee of half a cent: the fee does not fit two places.
pub with_fee(price: Decimal[2]) -> Decimal[2] = price + 0.005
```

Write the fee at the scale it needs, `const fee: Decimal[3] = 0.005`, and round the sum back to cents with `rescale`.

**Two float formats in one operation.** `F32` and `F64` do not mix; the program converts one side and so says which precision it means:

`ita.una`

```una
ita sensor
  version 0.1.0
  edition 0.5
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/sensor.una`

```una
-- fails with U2001
module sensor

--- A binary32 reading times a binary64 gain: the formats do not mix.
pub scaled(reading: F32, gain: F64) -> F32 = reading * gain
```

The repair is `reading * gain.to_f32()`, which rounds the gain to binary32 first, or `reading.to_f64() * gain`, which computes in binary64 and returns an `F64`.

## Edge cases

- **Comparing a float with zero.** `reading == 0.0` on an `F32` or an `F64` is U2033: `==` is identity of the bits, so it tells `-0.0` from `0.0`. Write `reading.is_zero()`, or an IEEE method such as `reading.ieee_lt(other: 0.0)`.
- **Decimal literals take their type from the context.** `const zero: Decimal[2] = 0.00` is a decimal; `const zero = 0.00` is an `F64`. In an operator, a literal takes the other operand's scale and must fit it: `price * 1.1` is `price * 1.10`, a `Decimal[4]`. In a comparison, it keeps its own digits: `price < 0.005` compares exactly.
- **Scales add under `*`.** Chained products grow the scale: a `Decimal[12]` times a `Decimal[4]` is a `Decimal[16]`, and past 38 places the product is U2037. `rescale` in each step of a loop, as `growth` does, keeps it bounded.
- **In a `systems` package, a coefficient stays in a machine word.** Each operation that computes one, aligning an operand to a larger scale included, carries an `overflow` obligation, which a refined kind such as `Decimal[2] in -999_999_999.99..999_999_999.99`, or a guard on the operands, proves for sums, comparisons, and products and quotients by a literal ([`profile`](../../configure/package/profile.md)).
- **`F32` literals round once.** `0.1` as an `F32` is `0x3DCCCCCD`, the binary32 value nearest one tenth, never the binary32 value nearest the binary64 value of `0.1`. A literal beyond the binary32 range, as `1.0e39` where an `F32` is expected, is U2031.
- **No exception for infinities in `Complex`.** `complex(re: infinity(), im: 0.0) * complex(re: 1.0, im: 0.0)` is `complex(re: inf, im: nan)`, as the formula gives; no rule recovers an infinity after a NaN.
- **A sum of `F64` lists.** `List[F64]` has no `sum`, since a float sum depends on its order; write `fold`, or build an `Array[F64]` and use its `sum`, whose order the specification fixes.
- **Not yet.** Transcendental functions (`exp`, `sin`, `sqrt` of a complex value) are refused until their steps land (`spec/29 §18`, `§19`).
- **Edition `0.6`.** `Array`, `Matrix` and `Tensor` of `F32` or `Complex` elements (U2002 in edition `0.5`) and the `simd required` clause (U0101 at `simd` in edition `0.5`) are edition `0.6` (ADR 0120, amendment of 2026-12-20).

## Diagnostics

- [U0103](../../../../crates/una-explain/explain/U0103.md): in editions `0.1` to `0.4`, `simd` is a reserved word; the message advises edition `0.5`.
- [U2001](../../../../crates/una-explain/explain/U2001.md): operands of different numeric types, such as an `F32` and an `F64`, a decimal and an integer, or a complex and a real value; `/` between two decimals (use `divide`); `*` between two dense values (use `multiply` or `multiply_elements`).
- [U2033](../../../../crates/una-explain/explain/U2033.md): a comparison of an `F64` or an `F32` with a literal zero.
- [U2037](../../../../crates/una-explain/explain/U2037.md): a decimal scale out of place: not a literal from 0 to 38, a literal with a nonzero digit beyond its scale, a product above 38 places, or `widen` and `rescale` in the wrong direction.
- [U5001](../../../../crates/una-explain/explain/U5001.md): a refuted obligation, such as a `divide` whose divisor may be zero or a `get` whose index may be out of range.

## Edition

Edition `0.5`, a preview. Everything on this page exists only in packages of edition `0.5` (`spec/13 §7`). In editions `0.1` to `0.4`, `Decimal`, `F32`, `Complex`, `Matrix` and `Tensor` are ordinary names, `Array` is only the `Json` variant, `simd` is reserved (U0103), and a `with:` or `and:` label is a syntax error (U0101); the diagnostics of edition `0.4` carry the advice to write `edition 0.5`. In edition `0.4` this package fails at its field:

`ita.una`

```una
ita plan
  version 0.1.0
  edition 0.4
```

`ita.lock`

```una
-- Written by `una ita`; do not edit.
lock 1

solver
  encoding "una-smt-1"
  name "z3"
  version "5.1.0"
  logic "QF_UFLIA"
  steps 5000000
  seed 0
```

`src/plan.una`

```una
-- fails with U0103
module plan

--- A target's vector registers: `simd` is their width in bits.
pub kind Target
  name: Text
  simd: Int in 64..2048
```

The lane width L and the block size KB of the kernels are constants of the language: L = 32 for a sum of `F64` and KB = 64 (ADR 0120, amendment of 2026-12-10). They were settled by analysis, not measured, and changing either would change results, so it would need a new record and a new edition. A test may pin the last digits of a kernel's result: every engine, on every target, gives the same bits.

## Normative source

- `spec/29 §16`: `Decimal[s]`, its arithmetic, rounding modes, methods, text and verification.
- `spec/29 §17`: `Array`, `Matrix`, `Tensor` and `Lu`; the element-wise operations, the reductions, the product kernels, the definitions by scalar chains and their constants L and KB; the factorizations; verification and information flow.
- `spec/29 §18`: `F32`, `Finite64` and `Finite32`. `spec/29 §19`: `Complex[F64]` and `Complex[F32]`.
- `spec/29 §2` and `§5`: float literals, equality and order, which `F32` shares with `F64`.
- `spec/01 §5`: `simd` as a name, and `with` and `and` as labels. `spec/13 §7`: the editions.
- Decision record: ADR 0120, the numeric foundation, with ADR 0139 for its move to edition `0.5` and ADR 0121 for the terms of a preview edition.
