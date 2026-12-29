---
construct: when
editions: ["0.1", "0.2", "0.3", "0.4", "0.5"]
spec: ["spec/01 §5", "spec/02 §6", "spec/02 §8", "spec/10 §4", "spec/10 §11", "spec/10 §12", "spec/12 §3", "spec/12 §4", "spec/07 §3", "spec/07 §7", "spec/18 §2"]
codes: [U0101, U1002, U2001, U2007, U2008, U2022, U4002, U4008, U5001]
---

# `when`

## What it does

`when v` chooses an arm, one of the lines below it that each say what to do for some values, by the value of `v`. An arm can match:

- a variant of a sum, one of the alternatives a sum kind lists, binding its payload fields, the values the variant carries;
- a literal;
- a range;
- anything, with `else`.

Variant arms must cover every variant (U2007). Range and literal arms without `else` must be proven to cover every value. `when` is Una's only pattern match: `match` is not a keyword.

The samples on this page that bind names or declare tests are of edition `0.5`, marked `-- edition 0.5`: it writes `const` and `var` where editions `0.1` to `0.4` write `let` and `let edit`, and `test` where editions `0.1` and `0.2` write `example`, with the same rules ([`let edit`](../control-flow/let-edit.md), [`test`](../examples/test.md)).

Learn more: [Taking a sum apart: when](/learn/kinds/taking-a-sum-apart-when/).

```una
-- edition 0.5
module shop

pub kind Seats = Int in 0..5000

pub kind Availability = SoldOut | Few | Open

pub kind Lookup = Found(name: Text) | Missing

pub label(status: Availability) -> Text
=
  when status
    is SoldOut -> "sold out"
    is Few -> "few seats left"
    is Open -> "open"

pub name_of(lookup: Lookup) -> Text
=
  when lookup
    is Found(name) -> name
    is Missing -> "unknown"

pub band(remaining: Seats) -> Availability
=
  when remaining
    in 0..0 -> SoldOut
    in 1..<20 -> Few
    in 20..5000 -> Open
```

## Forms

In the grammar below, each rule gives a name, `=`, what the name stands for and `;`, quoted words are written as shown, NEWLINE, INDENT and DEDENT stand for a line break and for one more or one less level of indentation, `[ ]` marks an optional part, `{ }` a part that may repeat, `|` separates alternatives, `( )` groups them, and `(* *)` holds a comment.

```ebnf
when_expr       = "when" line_expr NEWLINE INDENT arm { arm } DEDENT ;
arm             = pattern "->" ( line_expr NEWLINE | NEWLINE INDENT block DEDENT ) ;
pattern         = "is" upper_ident [ "(" bind { "," bind } ")" ]
                | "is" literal
                | "in" range
                | "else" ;
bind            = lower_ident [ ":" lower_ident ] ;       (* field, or field: local name *)
```

- **`is V`** or **`is V(field)`**: a variant, binding its fields by name, or under another name with `field: name`.

  **A bound name is new.** Each name in `is V(...)` declares a new local, visible in that arm only. `is Node(left, right)` is short for `is Node(left: left, right: right)`: each field bound to a local of the same name. Write `field: name` to bind a field under another name. You must rename when the field's name is already a local of an enclosing scope, such as a parameter: a local cannot rebind an enclosing local (U1002), so in a function with a parameter `key`, `is Node(key)` is refused and `is Node(key: here)` binds the node's key as `here`. An example is under [Edge cases](#edge-cases).

- **`is 200`**: a literal of the value's type. A pattern's literal is a constant, so a text literal there cannot interpolate a value: `is "{s}"` is U4008. Compare with `==` instead.
- **`in a..b`** or **`in a..<b`**: a range, inclusive or excluding its upper bound.
- **`else`**: every value no earlier arm matched. It is the last arm.
- An arm's body is one expression on the line, or an indented block.

## Examples

A payload bound under another name, a block arm, and literal arms with `else`:

```una
-- edition 0.5
module shop

pub kind Registration
  name: Text

pub kind Lookup = Found(registration: Registration) | Missing

pub name_again(lookup: Lookup) -> Text
=
  when lookup
    is Found(registration: r) -> r.name
    is Missing -> "unknown"

pub reason(code: Int) -> Text
=
  when code
    is 200 -> "ok"
    is 404 -> "not found"
    else -> "other"

pub greeting(found: Lookup) -> Text
=
  when found
    is Missing ->
      const note = "try another name"
      note
    else -> "welcome"
```

A missing variant is rejected:

```una
-- fails with U2007
-- edition 0.5
module shop

pub kind Availability = SoldOut | Few | Open

pub label(status: Availability) -> Text
=
  when status
    is SoldOut -> "sold out"
    is Few -> "few"
```

Ranges that leave a gap are refuted: here `20` is not covered, and the counterexample shows it:

```una
-- fails with U5001
-- edition 0.5
module shop

pub kind Seats = Int in 0..5000

pub kind Availability = SoldOut | Few | Open

pub band(remaining: Seats) -> Availability
=
  when remaining
    in 0..0 -> SoldOut
    in 1..<20 -> Few
    in 21..5000 -> Open
```

## Edge cases

**`else` is last, and every arm is reachable**:

```una
-- fails with U2008
-- edition 0.5
module shop

pub kind Availability = SoldOut | Few | Open

pub label(status: Availability) -> Text
=
  when status
    else -> "other"
    is SoldOut -> "sold out"
```

**No nested patterns.** Bind the field, then match it in a second `when` inside the arm:

```una
-- fails with U0101
-- edition 0.5
module shop

pub kind Parcel = Tube(length: Int) | Box(width: Int)

pub tube_length(parcel: Option[Parcel]) -> Int
=
  when parcel
    is Some(Tube(length)) -> length
    else -> 0
```

**A pattern name cannot rebind a parameter.** `is Slot(key, count)` would declare a local `key` while the parameter `key` is in scope:

```una
-- edition 0.5
-- fails with U1002
module shop

pub kind Shelf = Slot(key: Text, count: Int) | Empty

pub count_for(shelf: Shelf, key: Text) -> Int
=
  when shelf
    is Slot(key, count) -> count
    is Empty -> 0
```

Bind the field under another name, and both values stay in reach:

```una
-- edition 0.5
module shop

pub kind Shelf = Slot(key: Text, count: Int) | Empty

pub count_for(shelf: Shelf, key: Text) -> Int
=
  when shelf
    is Slot(key: here, count) -> if here == key then count else 0
    is Empty -> 0
```

**Variant arms need a sum.** A record has no variants to match:

```una
-- fails with U2001
-- edition 0.5
module shop

pub kind Address
  number: Int

pub house_number(address: Address) -> Int
=
  when address
    is Address(number) -> number
```

**Labeled values raise the program counter** (the label of the conditions that decide whether a line runs; see [Branches and failures: implicit flows](/learn/information-flow/branches-and-failures-implicit-flows/)). Every arm runs under the label of the value, so an arm cannot `fail` on `secret` data:

```una
-- fails with U4002
-- edition 0.5
module shop

pub kind CreditError = | Frozen

pub spendable(balance: secret Int) -> secret Int
  fails CreditError
=
  when balance
    is 0 -> fail Frozen
    else -> balance
```

Further rules:

- **A single-field variant** binds its field under any name: `is Some(r)`.
- **Results of `attempt`** are matched with `is Ok(value)` and `is Err(failure)`. See [`attempt`](../errors/attempt.md).
- **An arm may `fail`,** so a binding takes the value of the arms that do not. See [`fail`](../errors/fail.md).
- **In a `reflect` predicate.** In edition `0.6`, in development, a `when` over a sum kind may be the body of a [`reflect` predicate](../types/predicate.md), so a contract can speak of the fields of a variant.
- **Fixed-width values.** In edition `0.2`, arms over a fixed-width integer take its type, and a bound that does not fit it is U2022.
- **Facts in arms.** Inside an arm the verifier, the part of `una check` that proves what the program must keep, knows the arm's condition, and the payload's fields.

## Diagnostics

- [U0101](../../../../crates/una-explain/explain/U0101.md): a nested pattern.
- [U1002](../../../../crates/una-explain/explain/U1002.md): a pattern name that rebinds a local of an enclosing scope, such as a parameter.
- [U2001](../../../../crates/una-explain/explain/U2001.md): variant arms on a value that is not of a sum kind.
- [U2007](../../../../crates/una-explain/explain/U2007.md): variant arms that miss a variant, without `else`.
- [U2008](../../../../crates/una-explain/explain/U2008.md): an unreachable arm, or an `else` that is not last.
- [U2022](../../../../crates/una-explain/explain/U2022.md): a range bound that does not fit a fixed-width type.
- [U4002](../../../../crates/una-explain/explain/U4002.md): a failure in an arm under a labeled value.
- [U4008](../../../../crates/una-explain/explain/U4008.md): a text literal with interpolation in a pattern.
- [U5001](../../../../crates/una-explain/explain/U5001.md): range or literal arms that do not cover every value.

## Edition

`when` is the same in editions `0.1` and `0.2`. Edition `0.2` adds fixed-width integer types, whose arms take the value's type.

## Normative source

- `spec/01 §5`: keywords; `spec/02 §6`: the grammar; `spec/02 §8`: the place of `else`.
- `spec/10 §4`: T-Case and exhaustiveness over variants; `spec/10 §11` rule 2: pattern bindings and parameters are locals, and rule 5: a local that rebinds a local of an enclosing scope (U1002); `spec/10 §12` rule 1: variant arms on a value that is not of a sum kind (U2001), and rule 3: unreachable and repeated arms (U2008).
- `spec/12 §3`: hypotheses in arms and the `exhaustive` obligation; `spec/12 §4`: its encoding.
- `spec/07 §3` rule 3: failures under the program counter; `spec/07 §7` rule 3: a text literal with interpolation in a pattern (U4008).
- `spec/18 §2`: literals of fixed-width types.
