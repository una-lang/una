---
construct: "predicate: reflect and opaque"
editions: ["0.1", "0.2", "0.3", "0.4", "0.5", "0.6"]
spec: ["spec/03 §3", "spec/03 §4", "spec/12 §4", "spec/02 §3", "spec/06 §6", "spec/05 §2", "spec/13 §7"]
codes: [U1001, U2007, U2014, U2015, U2016, U5001, U7003]
---

# `predicate`: `reflect` and `opaque`

## What it does

A predicate is a named, pure (it acts on nothing outside the program), total (it gives a result for every input, without failing) boolean function that refinements and contracts can call. Refinements are the conditions a type adds to its values; contracts are a function's `requires` and `ensures` clauses. It comes in two forms, which differ in what the solver, the program that decides each fact the compiler must prove, knows:

- **`reflect`:** its body is in the refinement language, the small set of expressions the solver can decide, and the solver sees it as a definition. A value obtains its fact by proof.
- **`opaque`:** its body is any pure expression that cannot fail, and the solver sees only a name. A value obtains its fact at run time, through [`checked`](../errors/checked.md), or from a capability operation's `ensures`.

```una
-- edition 0.5
module shop

pub predicate reflect adult(age: Int) -> Bool = age >= 18

pub kind Adult = Int where adult(it)

pub grow(a: Adult) -> Adult = a + 1
```

The samples on this page are of edition `0.5`, each marked by its `ita.una` or by a `-- edition 0.5` line.

Learn more: [Refined kinds and predicates](/learn/contracts/refined-kinds-and-predicates/).

## Forms

In the grammar below, each rule gives a name, `=`, what the name stands for and `;`, quoted words are written as shown, NEWLINE, INDENT and DEDENT stand for a line break and for one more or one less level of indentation, `[ ]` marks an optional part, `{ }` a part that may repeat, `|` separates alternatives, `( )` groups them, and `(* *)` holds a comment.

```ebnf
predicate_decl  = [ "pub" ] "predicate" ( "reflect" | "opaque" ) lower_ident
                  "(" [ params ] ")" "->" type "=" inline_or_block ;
```

The kinds of predicate:

| Form | Body | Visible to the solver | How a value obtains the fact |
| --- | --- | --- | --- |
| `predicate reflect` | In the refinement language, or in edition `0.6` a `when` over a sum kind, not recursive | Yes, as a definition | Proven statically |
| `predicate opaque` | Any pure, non-failing expression | No, only as a name whose meaning it does not know | `checked` at run time, or a capability operation's `ensures` |

## Examples

The solver proves `grow`'s result from `adult`'s definition: `a >= 18` implies `a + 1 >= 18`.

An opaque predicate holds a test the solver cannot reason about, such as `is_digits`. A value gets its fact through [`checked`](../errors/checked.md), which counts against the escape budget, the number of run-time tests each module may use in place of a proof:

`ita.una`

```una
ita shop
  version 0.1.0
  edition 0.5

escapes
  checked per module 1
```

`src/shop.una`

```una
module shop

pub kind Phone = Text where valid_phone(it)

pub kind PhoneError = | Malformed

pub predicate opaque valid_phone(t: Text) -> Bool = t.len == 11 and is_digits(t)

pub parse_phone(raw: Text) -> Phone
  fails PhoneError
=
  checked(raw, valid_phone(it)) else fail Malformed
```

## A nonlinear relation checked at run time

The refinement language does not let the solver derive a general nonlinear equation such as `area = side * side`. An opaque predicate can express that runtime test; `checked` establishes the refined kind only when the test succeeds. With `checked per module 1` in `ita.una`, the package spends one escape for this check.

`ita.una`

```una
ita demo
  version 0.1.0
  edition 0.5

escapes
  checked per module 1
```

`src/demo.una`

```una
module demo

pub predicate opaque square_pair(value: Pair) -> Bool = value.area == value.side * value.side

pub kind Pair
  side: Int
  area: Int

pub kind Square = Pair where square_pair(it)

pub kind ValidationError = | WrongArea

pub validate(value: Pair) -> Square
  fails ValidationError
=
  checked(value, square_pair(it)) else fail WrongArea

test "valid"
  do validate(Pair(side: 3, area: 9))
  expect result.side == 3

test "invalid"
  do validate(Pair(side: 3, area: 8))
  expect fails WrongArea
```

The solver knows only the predicate's name; it does not prove or learn the square equation. Each `checked` counts against the module's budget.

## A property of a variant's fields

In edition `0.6`, which is in development, the body of a `reflect` predicate may be a [`when`](../control-flow/when.md) over a sum kind. Each arm says what holds for one variant, and reads the fields of that variant through its bindings, so a contract can state the link between a verdict and what it carries. Here the solver proves that a verdict below the floor always names a shortfall of at least 1:

```una
-- edition 0.6
module covenant

pub kind Cents = Int in 0..900000000000000

pub kind Verdict = Meets(headroom: Cents) | BelowFloor(shortfall: Cents)

--- Whether `v` falls short by `at_least` or more.
pub predicate reflect short_by(v: Verdict, at_least: Int) -> Bool =
  when v
    is BelowFloor(shortfall) -> shortfall >= at_least
    is Meets -> false

--- The verdict on `held` assets against a `net` obligation.
pub assess(net: Cents, held: Cents) -> Verdict
  ensures result is BelowFloor implies short_by(result, at_least: 1)
=
  if held >= net
    Meets(headroom: held - net)
  else
    BelowFloor(shortfall: net - held)
```

A stronger claim is refuted: when `held` is 1 below `net`, the shortfall is 1, and the diagnostic gives such values.

```una
-- fails with U5001
-- edition 0.6
module covenant

pub kind Cents = Int in 0..900000000000000

pub kind Verdict = Meets(headroom: Cents) | BelowFloor(shortfall: Cents)

--- Whether `v` falls short by `at_least` or more.
pub predicate reflect short_by(v: Verdict, at_least: Int) -> Bool =
  when v
    is BelowFloor(shortfall) -> shortfall >= at_least
    is Meets -> false

--- The verdict on `held` assets against a `net` obligation.
pub assess(net: Cents, held: Cents) -> Verdict
  ensures result is BelowFloor implies short_by(result, at_least: 2)
=
  if held >= net
    Meets(headroom: held - net)
  else
    BelowFloor(shortfall: net - held)
```

The `when` takes this shape:

- **What it examines** is a parameter, a binding of an enclosing arm, or a path of record fields on one, as `when report.verdict`. Its type is a sum kind that a package declares, `Option` or `Result`.
- **Its arms** name variants, and `else` may be the last one. As in code, the arms cover every variant, or the predicate is U2007.
- **The body of an arm** is one line in the refinement language, or another `when` of this shape.

A nested `when` examines what an arm binds:

```una
-- edition 0.6
module covenant

pub kind Verdict = Meets | BelowFloor(shortfall: Int)

pub kind Review = Pending | Done(verdict: Verdict)

pub predicate reflect found_short(review: Review) -> Bool =
  when review
    is Done(verdict) ->
      when verdict
        is BelowFloor(shortfall) -> shortfall > 0
        is Meets -> false
    is Pending -> false
```

A range or literal pattern, a statement such as `const`, and a call of a function that is not a predicate are U2015 in an arm:

```una
-- fails with U2015
-- edition 0.6
module covenant

pub kind Verdict = Meets | BelowFloor(shortfall: Int)

pub predicate reflect short(v: Verdict) -> Bool =
  when v
    is BelowFloor(shortfall) ->
      const doubled = shortfall * 2
      doubled > 0
    is Meets -> false
```

The solver reads a predicate as a definition, for any value of its parameters' types, and does not know there what the type of a field declares, such as a range. A proof that needs that range reads the field in code, with a `when` in the function's body, or states the range in the predicate or the contract. Without that, the contract is U5001 with a counterexample outside the range, and so can be one that reaches a nested `when` through another predicate: call the predicate that holds the `when` in the contract itself.

## Edge cases

A `reflect` predicate can also be called in code, as an ordinary function:

```una
-- edition 0.5
module shop

pub predicate reflect adult(age: Int) -> Bool = age >= 18

pub can_vote(age: Int) -> Bool = adult(age)
```

**`reflect` bodies are in the refinement language**:

```una
-- fails with U2015
-- edition 0.5
module shop

pub predicate reflect digits(t: Text) -> Bool = is_digits(t)
```

**`reflect` predicates do not call themselves**, directly or through others:

```una
-- fails with U2015
-- edition 0.5
module shop

pub predicate reflect even(n: Int) -> Bool = even(n - 2)
```

**Predicates cannot fail.** A body is pure and total:

```una
-- fails with U2015
-- edition 0.5
module shop

pub kind StockError = | Unknown

pub predicate opaque restockable(n: Int) -> Bool = if n > 1 then fail Unknown else true
```

**An opaque predicate is called only in `checked`**, and in the bodies of other opaque predicates. A call anywhere else would establish its fact without counting against the escape budget:

```una
-- fails with U2016
-- edition 0.5
module shop

pub predicate opaque valid_phone(raw: Text) -> Bool = raw.len == 11 and is_digits(raw)

pub looks_valid(raw: Text) -> Bool = valid_phone(raw)
```

Further rules:

- **Naming is not establishing.** The `where` clause of a kind, and the `requires` and `ensures` clauses of a capability operation, may name an opaque predicate, since they state the fact without establishing it.
- **Sound by construction.** The solver knows nothing about an opaque predicate beyond facts established at run time, so it cannot introduce an inconsistency. That holds because a predicate is a function of its arguments: a body that reaches `within`, `first of`, `for ever within` or a `limiter`, whose outcomes depend on the machine's timing, is U2015, in the body or in the code it calls.
- **Budgeted.** Each `checked` counts against the module's escape budget, U7003 beyond it.

## Diagnostics

- [U1001](../../../../crates/una-explain/explain/U1001.md): a field of a variant read on the sum, as `v.shortfall`; a `when` reads it.
- [U2007](../../../../crates/una-explain/explain/U2007.md): a `when` that misses a variant, without `else`.
- [U2014](../../../../crates/una-explain/explain/U2014.md): a refinement or contract outside the refinement language.
- [U2015](../../../../crates/una-explain/explain/U2015.md): an invalid predicate body: impure, failing, recursive, or outside the refinement language for `reflect`.
- [U2016](../../../../crates/una-explain/explain/U2016.md): an opaque predicate called outside `checked`.
- [U5001](../../../../crates/una-explain/explain/U5001.md): a contract that a predicate states and some value breaks.
- [U7003](../../../../crates/una-explain/explain/U7003.md): more `checked` uses than the escape budget allows.

## Edition

Predicates are the same in editions `0.1` and `0.2`, and editions `0.3` to `0.5` keep the rules of edition `0.2`. Edition `0.6`, in development, adds `when` over a sum kind in the body of a `reflect` predicate; in earlier editions it is U2015.

## Normative source

- `spec/03 §4`: predicates; `spec/03 §3`: the refinement language.
- `spec/12 §4`: how the solver reads a `reflect` predicate.
- `spec/02 §3`: the grammar.
- `spec/06 §6`: `checked`; `spec/05 §2`: a capability operation's `ensures`.
- Decision record: ADR 0042, for opaque predicates only in `checked`; ADR 0147, for `when` in a `reflect` predicate.
