//! The depth floor of a started task at every place where the order of evaluation puts a call
//! before an effect (ADR 0117 amendment of 2026-12-11, B; `spec/27 §8` rule 5; the order is that
//! of `spec/04 §4` and `spec/11 §3`).
//!
//! Each place is one small program, checked four times:
//! - with a recursion that `internal` data decide at the place: every diagnostic is the U4002 of
//!   the depth floor, and there is at least one;
//! - with a recursion that `public` data decide there: accepted;
//! - with `internal` data and no call that they decide there: accepted;
//! - with `internal` data that decide a call there, and no recursion: accepted, since only a call
//!   that reaches a cycle, or code the checker does not see, raises the floor.
//!
//! In a generic body, a recursion that data of the type parameter decide is refused whatever the
//! caller gives (`spec/07 §7` rule 8), and the last program has one that only carries such data.
//!
//! A function value, or a generic function named as one, may run in another function than the one
//! that knows its labels. Those places have the effect there, so the program with `public` data is
//! accepted, and so is one whose recursion only carries `internal` data (amendment of 2026-12-24,
//! item 2). Many of them call a function given as a parameter, which counts as code the checker
//! does not see (B.1), so the program without a recursion is judged there as the same program with
//! functions written for `internal Int` in place of generic ones: a type parameter adds nothing.
//!
//! A new form of the language that evaluates an expression before an effect needs a row here.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_diag::Diagnostic;
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

/// A place: its declarations and the body of the started function. In both, `<E>` is a `public`
/// value and `<D>` one that may be `internal`, each given by the call under test; `<N>` is `<E>`
/// for the parameter `n`; `<K>` and `<L>` are the arguments of a generic function, and `<R>` and
/// `<S>` a recursion in its body, on one value and on a list. In a place where a function value
/// leaves the function that wrote it, `<Z>` is the recursion that it runs, on `x` and `lo`, `<Y>`
/// one on `x` alone, and `<A>` the type of `<K>` and `<L>`.
struct Place {
    /// The name in the messages of this test.
    name: &'static str,
    /// What the place is.
    what: &'static str,
    /// Declarations of its own.
    items: &'static str,
    /// The body of the started function.
    body: &'static str,
}

/// What decides the call at the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    /// A recursion that `internal` data decide.
    Internal,
    /// A recursion that `public` data decide.
    Public,
    /// `internal` data, in a call that reaches no cycle.
    Bounded,
    /// `internal` data that decide whether a call runs, in code that reaches no cycle.
    Called,
    /// `internal` data of a type parameter, which a recursion only carries.
    Carried,
}

/// The declarations that every place shares.
const SHARED: &str = r#"pub kind Bad = Low | High(at: Int)

kind Pair
  x: Int
  y: Int

capability Work
  op go(n: Int) -> Unit

handler loud(n: Int) for Work
  uses @console: Console[print]
  op go(m) = @console.print("w")

deep(n: internal Int) -> internal Int
=
  if n <= 0
    0
  else
    1 + deep(n - 1)

open(n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + open(n - 1)

nil(n: internal Int) -> Int = 0

p(n: Int) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

pi(n: internal Int) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

p2(a: Int, b: Int) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

pb(b: Bool) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

pl(xs: List[Int]) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

pp(x: Pair) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

po(x: Option[Int]) -> Unit
  uses @console: Console[print]
=
  @console.print("p")

risky(n: Int) -> Int
  uses @console: Console[print]
  fails Bad
=
  @console.print("p")
  n

work(n: Int) -> Unit
  uses @w: Work[go]
=
  @w.go(n)
"#;

/// The declarations that the places of a function value that leaves its writer share.
const LEAVING: &str = r#"lo() -> internal Int = 5

rec_unit[T: Ord](x: T, lo: T, n: Int) -> Unit
=
  if n <= 0 or x < lo
    unit
  else
    rec_unit(x, lo: lo, n: n - 1)

carry[T](x: T, n: Int) -> Unit
=
  if n <= 0
    unit
  else
    carry(x, n: n - 1)

rec_plain(x: internal Int, lo: internal Int, n: Int) -> Unit
=
  if n <= 0 or x < lo
    unit
  else
    rec_plain(x, lo: lo, n: n - 1)

near[T: Ord](x: T, lo: T) -> Unit
=
  if x < lo
    unit
  else
    unit

rec_small[T: Ord](x: T, n: Int) -> Unit
=
  if n <= 0 or "{x}" == "0"
    unit
  else
    rec_small(x, n: n - 1)

then_print(f: fn() -> Unit) -> Unit
  uses @console: Console[print]
=
  f()
  @console.print("p")
"#;

/// A call that the data decide, in code that reaches no cycle, for each kind of place.
const CALLED: &str = r#"single() -> Int = 1

quiet() -> Unit = unit

picked(n: internal Int) -> internal Int
=
  if n <= 0
    0
  else
    single()

chosen[T: Ord](x: T, lo: T) -> Int
=
  turn(x, lo: lo)
  0

chosen_in[T: Ord](xs: List[T], lo: T) -> Int
=
  for x in xs
    turn(x, lo: lo)
  0

turn[T: Ord](x: T, lo: T) -> Unit
=
  if x < lo
    quiet()
  else
    unit
"#;

const PLACES: &[Place] = &[
    // Arguments: the call that an effect waits for is in its receiver or in an argument.
    Place {
        name: "arg",
        what: "spec/04 §4 r5, argument",
        items: r#""#,
        body: r#"  p(<E>)"#,
    },
    Place {
        name: "arg_labeled",
        what: "argument, labeled value",
        items: r#""#,
        body: r#"  pi(<D>)"#,
    },
    Place {
        name: "arg_second",
        what: "second argument",
        items: r#""#,
        body: r#"  p2(1, b: <E>)"#,
    },
    Place {
        name: "arg_deeper",
        what: "argument of an argument",
        items: r#""#,
        body: r#"  p(nil(1 + <E>))"#,
    },
    Place {
        name: "op_arg_handler",
        what: "argument of an operation a handler serves",
        items: r#""#,
        body: r#"  work(<E>) with @w = loud(1)"#,
    },
    Place {
        name: "binary",
        what: "operand of an operator",
        items: r#""#,
        body: r#"  p(1 + <E>)"#,
    },
    Place {
        name: "unary",
        what: "operand of unary -",
        items: r#""#,
        body: r#"  p(-<E>)"#,
    },
    Place {
        name: "short",
        what: "right operand of `or`",
        items: r#""#,
        body: r#"  pb(1 > 2 or <E> == 0)"#,
    },
    Place {
        name: "is_test",
        what: "subject of `is`",
        items: r#""#,
        body: r#"  pb(<E> is 0)"#,
    },
    Place {
        name: "in_test",
        what: "subject of `in`",
        items: r#""#,
        body: r#"  pb(<E> in 0..<3)"#,
    },
    Place {
        name: "if_line",
        what: "condition of a one-line if",
        items: r#""#,
        body: r#"  p(if <E> == 0 then 1 else 2)"#,
    },
    Place {
        name: "list",
        what: "list literal",
        items: r#""#,
        body: r#"  pl([1, <E>])"#,
    },
    Place {
        name: "record",
        what: "record literal",
        items: r#""#,
        body: r#"  pp(Pair(x: 1, y: <E>))"#,
    },
    Place {
        name: "variant",
        what: "variant payload",
        items: r#""#,
        body: r#"  po(Some(<E>))"#,
    },
    Place {
        name: "field_of",
        what: "target of a field",
        items: r#""#,
        body: r#"  p(Pair(x: <E>, y: 2).x)"#,
    },
    Place {
        name: "paren",
        what: "parentheses",
        items: r#""#,
        body: r#"  p((<E>))"#,
    },
    Place {
        name: "let_effect",
        what: "argument in the right side of `const`",
        items: r#""#,
        body: r#"  const d = risky(<E>)
    if error use 0
  unit"#,
    },
    Place {
        name: "attempt",
        what: "argument under `attempt`",
        items: r#""#,
        body: r#"  const d = attempt risky(<E>)
  unit"#,
    },
    Place {
        name: "assign_effect",
        what: "argument in an assignment",
        items: r#""#,
        body: r#"  var x = 0
  x = risky(<E>)
    if error use 0"#,
    },
    Place {
        name: "start_nested",
        what: "argument of a nested `start`, effect of its call",
        items: r#""#,
        body: r#"  tasks
    start p(<E>)"#,
    },
    Place {
        name: "interpolation",
        what: "string interpolation in an argument",
        items: r#"pt(t: Text) -> Unit
  uses @console: Console[print]
=
  @console.print("p")"#,
        body: r#"  pt("{<E>}")"#,
    },
    Place {
        name: "handler_body",
        what: "body of an operation of a handler",
        items: r#"handler inner(key: internal Int) for Work
  uses @console: Console[print]
  op go(m) = p(<E>)"#,
        body: r#"  work(1) with @w = inner(key)"#,
    },
    Place {
        name: "last_effect",
        what: "argument of the last call of a function",
        items: r#"tail(key: internal Int) -> Unit
  uses @console: Console[print]
=
  p(<E>)"#,
        body: r#"  tail(key)"#,
    },
    Place {
        name: "fn_then_arg",
        what: "named function given to `uses of`, unbounded argument after it",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)"#,
        body: r#"  const o = both(tell, n: <E>)
  unit"#,
    },
    Place {
        name: "param_then_arg",
        what: "`uses of` parameter passed on, unbounded argument after it",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)

thru(f: fn(Int) -> Int, key: internal Int) -> Unit
  uses of f
=
  const o = both(f, n: <E>)
  unit"#,
        body: r#"  thru(tell, key: key)"#,
    },
    Place {
        name: "with_body",
        what: "handler with a lambda, unbounded call in the handled call",
        items: r#"capability Other
  op rest() -> Unit

handler calm(n: Int) for Other
  op rest() = unit

handler calls(f: fn(Int) -> Unit uses @console: Console[print]) for Work
  uses @console: Console[print]
  op go(m) = f(m)

handler calls2(f: fn(Int) -> Unit uses @console: Console[print], n: Int) for Work
  uses @console: Console[print]
  op go(m) = f(m)"#,
        body: r#"  work(<E>) with @w = calls(fn(m) -> p(m))"#,
    },
    Place {
        name: "fold_named_first",
        what: "named function given to `fold`, unbounded `initial` after it",
        items: r#"risky2b(a: Int, n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  n"#,
        body: r#"  const o = [1].fold(step: risky2b, initial: <E>)
  unit"#,
    },
    Place {
        name: "typed_then_arg",
        what: "function given to a parameter with written `uses`, unbounded argument after it",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)

typed2(f: fn(Int) -> Int uses @console: Console[print], n: Int) -> Unit
  uses @console: Console[print]
=
  const o = f(n)
  unit"#,
        body: r#"  typed2(tell, n: <E>)"#,
    },
    Place {
        name: "of_param_call",
        what: "call of a `uses of` parameter",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)

hand(f: fn(Int) -> Int, key: internal Int) -> Unit
  uses of f
=
  const o = f(<E>)
  unit"#,
        body: r#"  hand(tell, key: key)"#,
    },
    Place {
        name: "of_param_call_list",
        what: "call of a `uses of` parameter, unbounded call deeper in its argument",
        items: r#"count_all(xs: List[Int]) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  1

hand_list(f: fn(List[Int]) -> Int, key: internal Int) -> Unit
  uses of f
=
  const o = f([1, 2 + <E>])
  unit"#,
        body: r#"  hand_list(count_all, key: key)"#,
    },
    // Statements, conditions, sources and values before the effect.
    Place {
        name: "op_arg",
        what: "argument of an operation",
        items: r#""#,
        body: r#"  @console.print("{<E>}")"#,
    },
    Place {
        name: "receiver",
        what: "receiver of a method",
        items: r#""#,
        body: r#"  <E>.p2(b: 1)"#,
    },
    Place {
        name: "receiver_field",
        what: "receiver of a call without parentheses",
        items: r#""#,
        body: r#"  <E>.p()"#,
    },
    Place {
        name: "with",
        what: "argument of a handler in `with`",
        items: r#""#,
        body: r#"  work(1) with @w = loud(<E>)"#,
    },
    Place {
        name: "with_later",
        what: "handler in `with`, effect of the next statement",
        items: r#""#,
        body: r#"  work(1) with @w = loud(<E>)
  @console.print("p")"#,
    },
    Place {
        name: "if_cond",
        what: "condition of an if block",
        items: r#""#,
        body: r#"  if <E> == 0
    @console.print("p")"#,
    },
    Place {
        name: "if_else",
        what: "condition of an if block, else side",
        items: r#""#,
        body: r#"  if <E> == 1
    unit
  else
    @console.print("p")"#,
    },
    Place {
        name: "when_subject",
        what: "subject of `when`",
        items: r#""#,
        body: r#"  when Some(<E>)
    is Some(n) -> @console.print("p")
    is None -> unit"#,
    },
    Place {
        name: "for_range",
        what: "range of a `for`",
        items: r#""#,
        body: r#"  for i in 0..<(1 + <E>)
    @console.print("p")"#,
    },
    Place {
        name: "for_list",
        what: "list of a `for`",
        items: r#""#,
        body: r#"  for i in [<E>]
    @console.print("p")"#,
    },
    Place {
        name: "until_cond",
        what: "condition of `for until`",
        items: r#""#,
        body: r#"  var i = 2
  for until i <= <E> decreases i
    @console.print("p")
    i = i - 1"#,
    },
    Place {
        name: "stop_when",
        what: "condition of `stop when`",
        items: r#""#,
        body: r#"  for i in 0..<2
    stop when <E> > 0
    @console.print("p")"#,
    },
    Place {
        name: "stop_when_before",
        what: "condition of `stop when`, effect of the next round",
        items: r#""#,
        body: r#"  for i in 0..<2
    @console.print("p")
    stop when <E> > 0"#,
    },
    Place {
        name: "deadline",
        what: "deadline of `within`, next statement",
        items: r#"idle(n: Int) -> Int = n"#,
        body: r#"  const w = attempt idle(1) within (60 + <E>) * second
  @console.print("p")"#,
    },
    Place {
        name: "error_use",
        what: "value of `if error use`, next statement",
        items: r#""#,
        body: r#"  const r = risky(1)
    if error use <E>
  @console.print("p")"#,
    },
    Place {
        name: "let",
        what: "right side of `const`",
        items: r#""#,
        body: r#"  const d = <E>
  @console.print("p")"#,
    },
    Place {
        name: "assign",
        what: "right side of an assignment",
        items: r#""#,
        body: r#"  var x = 0
  x = <E>
  @console.print("p")"#,
    },
    Place {
        name: "checked",
        what: "value of `checked`",
        items: r#"pub kind Small = Int where it < 5

small(n: Int) -> Int
  fails Bad
=
  checked(n, it < 5) else fail Low"#,
        body: r#"  const c = small(<E>)
    if error use 0
  @console.print("p")"#,
    },
    Place {
        name: "fail_operand",
        what: "operand of `fail`, then the caller prints",
        items: r#"failing(key: internal Int) -> Int
  fails Bad
=
  fail High(<E>)"#,
        body: r#"  const c = attempt failing(key)
  @console.print("p")"#,
    },
    Place {
        name: "together",
        what: "a branch of `together`, effect in the next",
        items: r#""#,
        body: r#"  together
    const a = <E>
    const b = risky(1)
      if error use 0
  unit"#,
    },
    Place {
        name: "together_after",
        what: "a branch of `together`, effect after",
        items: r#""#,
        body: r#"  together
    const a = <E>
    const b = 1
  @console.print("p")"#,
    },
    Place {
        name: "first_of",
        what: "a branch of `first of`, effect after",
        items: r#"idle(n: Int) -> Int = n

slow(key: internal Int) -> Int = <E>"#,
        body: r#"  const r = first of
    slow(key)
    idle(1)
  @console.print("p")"#,
    },
    Place {
        name: "tasks_bound",
        what: "bound of `tasks`",
        items: r#""#,
        body: r#"  tasks at most 1 + <E> at once
    start p(1)"#,
    },
    Place {
        name: "start_body",
        what: "statement of a `tasks` block, then `start`",
        items: r#""#,
        body: r#"  tasks
    const d = <E>
    start p(1)"#,
    },
    Place {
        name: "map_receiver_named",
        what: "receiver of `map`, named function",
        items: r#""#,
        body: r#"  const o = [<E>].map(each: p)
  unit"#,
    },
    Place {
        name: "block_value",
        what: "last value of a function, then the caller prints",
        items: r#"last(key: internal Int) -> Int = <E>"#,
        body: r#"  const o = last(key)
  @console.print("p")"#,
    },
    Place {
        name: "value_call",
        what: "argument of a call of a function value",
        items: r#"typed(f: fn(Int) -> Unit uses @console: Console[print], key: internal Int) -> Unit
  uses @console: Console[print]
=
  f(<E>)"#,
        body: r#"  typed(fn(n) -> p(n), key)"#,
    },
    Place {
        name: "callee",
        what: "expression called",
        items: r#"pick(n: Int) -> fn(Int) -> Int = fn(k) -> k"#,
        body: r#"  const c = (pick(<E>))(1)
  @console.print("p")"#,
    },
    Place {
        name: "ever_deadline",
        what: "deadline of `for ever within`",
        items: r#""#,
        body: r#"  var i = 0
  for ever within (60 + <E>) * second
    @console.print("p")
    i = i + 1
    stop when i > 1"#,
    },
    Place {
        name: "together_for",
        what: "source of `together for`",
        items: r#""#,
        body: r#"  const o = together for i in 0..<(1 + <E>)
    risky(i)
      if error use 0
  unit"#,
    },
    Place {
        name: "together_for_body",
        what: "body of `together for`, effect of another element",
        items: r#"both(i: Int, key: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <E>"#,
        body: r#"  const o = together for i in 0..<2
    both(i, key: key)
  unit"#,
    },
    Place {
        name: "none_use",
        what: "value of `if none use`, next statement",
        items: r#""#,
        body: r#"  const r = [1].first_where(keep: fn(n) -> n > 5)
    if none use <E>
  @console.print("p")"#,
    },
    Place {
        name: "error_fail",
        what: "operand of `if error fail`, then the caller prints",
        items: r#"refail(key: internal Int) -> Int
  uses @console: Console[print]
  fails Bad
=
  risky(1)
    if error fail High(<E>)"#,
        body: r#"  const c = attempt refail(key)
  @console.print("p")"#,
    },
    Place {
        name: "arg_then_fn",
        what: "named function given to `uses of`, unbounded argument before it",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)"#,
        body: r#"  const o = both2(<E>, f: tell)
  unit"#,
    },
    Place {
        name: "with_two",
        what: "second handler of one `with`",
        items: r#""#,
        body: r#"  work(1) with @w = loud(1), @v = loud(<E>)"#,
    },
    Place {
        name: "with_later_quiet",
        what: "later handler of one `with`, without effects, effect through an earlier one",
        items: r#"capability Other
  op rest() -> Unit

handler calm(n: Int) for Other
  op rest() = unit

handler calls(f: fn(Int) -> Unit uses @console: Console[print]) for Work
  uses @console: Console[print]
  op go(m) = f(m)

handler calls2(f: fn(Int) -> Unit uses @console: Console[print], n: Int) for Work
  uses @console: Console[print]
  op go(m) = f(m)"#,
        body: r#"  work(1) with @w = loud(1), @v = calm(<E>)"#,
    },
    Place {
        name: "with_lambda_later",
        what: "lambda given to a handler, unbounded argument of a later handler",
        items: r#"capability Other
  op rest() -> Unit

handler calm(n: Int) for Other
  op rest() = unit

handler calls(f: fn(Int) -> Unit uses @console: Console[print]) for Work
  uses @console: Console[print]
  op go(m) = f(m)

handler calls2(f: fn(Int) -> Unit uses @console: Console[print], n: Int) for Work
  uses @console: Console[print]
  op go(m) = f(m)"#,
        body: r#"  work(1) with @w = calls(fn(m) -> p(m)), @v = calm(<E>)"#,
    },
    Place {
        name: "with_lambda_same",
        what: "lambda given to a handler, unbounded argument after it",
        items: r#"capability Other
  op rest() -> Unit

handler calm(n: Int) for Other
  op rest() = unit

handler calls(f: fn(Int) -> Unit uses @console: Console[print]) for Work
  uses @console: Console[print]
  op go(m) = f(m)

handler calls2(f: fn(Int) -> Unit uses @console: Console[print], n: Int) for Work
  uses @console: Console[print]
  op go(m) = f(m)"#,
        body: r#"  work(1) with @w = calls2(fn(m) -> p(m), n: <E>)"#,
    },
    Place {
        name: "ever_body",
        what: "body of `for ever`, effect of the next round",
        items: r#""#,
        body: r#"  var i = 0
  for ever
    @console.print("p")
    i = i + 1
    stop when i > 1
    const d = <E>
    i = i + d"#,
    },
    Place {
        name: "on_stop",
        what: "`on stop` after a body",
        items: r#""#,
        body: r#"  for ever
    const d = <E>
    stop when d == 0
  on stop
    @console.print("p")"#,
    },
    // The body of a lambda.
    Place {
        name: "map_receiver_lambda",
        what: "receiver of `map`, lambda",
        items: r#""#,
        body: r#"  const o = [<E>].map(each: fn(n) -> p(n))
  unit"#,
    },
    Place {
        name: "fold_initial",
        what: "argument `initial` of `fold`",
        items: r#"risky2(n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  n"#,
        body: r#"  const o = [1].fold(initial: <E>, step: fn(a, n) -> risky2(n))
  unit"#,
    },
    Place {
        name: "update_key",
        what: "argument `key` of `Map.update`",
        items: r#""#,
        body: r#"  var m: Map[Int, Unit] = empty_map()
  edit m.update(key: <E>, initial: unit, change: fn(u) -> p(1))"#,
    },
    Place {
        name: "lambda_then_arg",
        what: "lambda given to `uses of`, unbounded argument after it",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)"#,
        body: r#"  const o = both(fn(k) -> tell(k), n: <E>)
  unit"#,
    },
    Place {
        name: "choice_after_lambda",
        what: "two function arguments, the second chosen by an unbounded call",
        items: r#"tell(k: Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  k

both(f: fn(Int) -> Int, n: Int) -> Int
  uses of f
=
  f(n)

both2(n: Int, f: fn(Int) -> Int) -> Int
  uses of f
=
  f(n)

two(f: fn(Int) -> Int, g: fn(Int) -> Int) -> Unit
  uses of f
=
  const o = f(1)
  unit

one1(f: fn(Int) -> Int) -> Unit
  uses of f
=
  const o = f(1)
  unit"#,
        body: r#"  two(fn(k) -> tell(k), g: if <E> == 0 then fn(k) -> k else fn(k) -> k + 1)
  unit"#,
    },
    Place {
        name: "lambda_after",
        what: "lambda after an unbounded statement",
        items: r#""#,
        body: r#"  const d = <E>
  const o = [1, 2].map(each: fn(n) -> p(n))
  unit"#,
    },
    Place {
        name: "lambda_repeats",
        what: "lambda whose own call is unbounded, called again",
        items: r#"one(k: Int, key: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <E>"#,
        body: r#"  const o = [1, 2].map(each: fn(k) -> one(k, key: key))
  unit"#,
    },
    Place {
        name: "lambda_nested",
        what: "lambda in a lambda, the outer one called again",
        items: r#"one(k: Int, key: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <E>"#,
        body: r#"  const o = [1, 2].map(each: fn(k) -> [k].map(each: fn(j) -> one(j, key: key)))
  unit"#,
    },
    Place {
        name: "lambda_update_loop",
        what: "lambda of `Map.update` in a loop",
        items: r#"one(k: Int, key: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <E>"#,
        body: r#"  var m: Map[Int, Int] = empty_map()
  for i in 0..<2
    edit m.update(key: 1, initial: 0, change: fn(u) -> one(u, key: key))"#,
    },
    Place {
        name: "lambda_paren",
        what: "lambda in parentheses",
        items: r#"one(k: Int, key: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <E>"#,
        body: r#"  const o = [1, 2].map(each: (fn(k) -> one(k, key: key)))
  unit"#,
    },
    // A parameter of a function type that is passed on.
    Place {
        name: "typed_pass",
        what: "parameter with written `uses` passed on to `map`",
        items: r#"pd(n: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <N>

every(f: fn(internal Int) -> Int uses @console: Console[print], key: internal Int) -> Unit
  uses @console: Console[print]
=
  const rows: List[internal Int] = [key, key]
  const o = rows.map(each: f)
  unit"#,
        body: r#"  every(fn(n) -> pd(n), key: key)"#,
    },
    Place {
        name: "of_pass",
        what: "`uses of` parameter passed on to `map`",
        items: r#"pd(n: internal Int) -> Int
  uses @console: Console[print]
=
  @console.print("p")
  <N>

every(f: fn(internal Int) -> Int, key: internal Int) -> Unit
  uses of f
=
  const rows: List[internal Int] = [key, key]
  const o = rows.map(each: f)
  unit"#,
        body: r#"  every(fn(n) -> pd(n), key: key)"#,
    },
    // A generic body, by the label of its type parameter.
    Place {
        name: "generic_after",
        what: "body of a generic function, by its type",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  const d = <R>
  @console.print("p")"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "generic_two",
        what: "generic function that calls a generic one",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  const d = <R>
  @console.print("p")

later[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  late(x, lo: lo)"#,
        body: r#"  later(<K>, lo: <L>)"#,
    },
    Place {
        name: "generic_arg",
        what: "argument in the body of a generic function",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

flat[T](n: T) -> Int = 0

late_arg[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  p(1 + flat(<R>))"#,
        body: r#"  late_arg(<K>, lo: <L>)"#,
    },
    Place {
        name: "generic_for",
        what: "loop in a generic function",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late_for[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  for i in 0..<2
    @console.print("p")
    const d = <R>
    unit"#,
        body: r#"  late_for(<K>, lo: <L>)"#,
    },
    Place {
        name: "generic_value",
        what: "generic function called in a lambda, once",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  const d = <R>
  @console.print("p")

once(f: fn(Int) -> Unit) -> Unit
  uses of f
=
  f(1)"#,
        body: r#"  once(fn(k) -> late(<K>, lo: <L>))"#,
    },
    Place {
        name: "generic_of",
        what: "`uses of` parameter called in a generic body",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late_of[T: Ord](x: T, lo: T, f: fn() -> Unit) -> Unit
  uses of f
=
  const d = <R>
  f()"#,
        body: r#"  late_of(<K>, lo: <L>, f: fn() -> p(1))"#,
    },
    Place {
        name: "generic_op",
        what: "operation argument in a generic body",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late_op[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  @console.print("{flat(<R>)}")

flat[T](n: T) -> Int = 0"#,
        body: r#"  late_op(<K>, lo: <L>)"#,
    },
    Place {
        name: "generic_list",
        what: "body of a generic function over `List[T]`",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

small[T: Ord](xs: List[T], lo: T, n: Int) -> Int
=
  if n <= 0 or xs.filter(keep: fn(x) -> x < lo).len > 0
    0
  else
    1 + small(xs, lo: lo, n: n - 1)

walk[T](xs: List[T], i: Int) -> Int
=
  if i >= xs.len
    0
  else
    1 + walk(xs, i: i + 1)

late_list[T: Ord](xs: List[T], lo: T) -> Unit
  uses @console: Console[print]
=
  const d = <S>
  @console.print("p")"#,
        body: r#"  late_list([<K>, <K>], lo: <L>)"#,
    },
    Place {
        name: "generic_lambda",
        what: "lambda of a generic body that recurses, effect after",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

late_lambda[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  const d = [1].map(each: fn(k) -> <R>)
  @console.print("p")"#,
        body: r#"  late_lambda(<K>, lo: <L>)"#,
    },
    Place {
        name: "generic_given",
        what: "lambda of a generic body given to a function of the package, effect after",
        items: r#"lo() -> internal Int = 5

count[T](x: T, n: Int) -> Int
=
  if n <= 0
    0
  else
    1 + count(x, n: n - 1)

rec[T: Ord](x: T, lo: T, n: Int) -> Int
=
  if n <= 0 or x < lo
    0
  else
    1 + rec(x, lo: lo, n: n - 1)

flat[T](n: T) -> Int = 0

hands(f: fn(Int) -> Int) -> Int
  uses of f
=
  const o = f(1)
  0

late_given[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  const d = hands(fn(k) -> flat(<R>))
  @console.print("p")"#,
        body: r#"  late_given(<K>, lo: <L>)"#,
    },
    // A function value that leaves the function that wrote or named it.
    Place {
        name: "leaves_argument",
        what: "argument of a function of the package",
        items: r#"late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  then_print(fn() -> <Z>)"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_argument_of",
        what: "argument given to `uses of`",
        items: r#"of_print(f: fn() -> Unit) -> Unit
  uses of f
  uses @console: Console[print]
=
  f()
  @console.print("p")

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  of_print(fn() -> <Z>)"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_argument_twice",
        what: "argument passed on to a second function",
        items: r#"pass_on(f: fn() -> Unit) -> Unit
  uses @console: Console[print]
=
  then_print(f)

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  pass_on(fn() -> <Z>)"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_result",
        what: "result of the function",
        items: r#"make[T: Ord](x: T, lo: T) -> fn() -> Unit = fn() -> <Z>"#,
        body: r#"  const f = make(<K>, lo: <L>)
  f()
  @console.print("p")"#,
    },
    Place {
        name: "leaves_result_two",
        what: "result of a generic function that calls the writer",
        items: r#"make[T: Ord](x: T, lo: T) -> fn() -> Unit = fn() -> <Z>

outer[T: Ord](x: T, lo: T) -> fn() -> Unit = make(x, lo: lo)"#,
        body: r#"  const f = outer(<K>, lo: <L>)
  f()
  @console.print("p")"#,
    },
    Place {
        name: "leaves_result_named_far",
        what: "result of the writer, named as a value and called by another function",
        items: r#"make[T: Ord](x: T, lo: T) -> fn() -> Unit = fn() -> <Z>

apply(mk: fn(<A>, <A>) -> fn() -> Unit, key: internal Int) -> fn() -> Unit = mk(<K>, <L>)"#,
        body: r#"  const f = apply(make, key: key)
  f()
  @console.print("p")"#,
    },
    Place {
        name: "leaves_field",
        what: "field of a kind",
        items: r#"kind Job
  act: fn() -> Unit
  id: Int

make[T: Ord](x: T, lo: T) -> Job = Job(act: fn() -> <Z>, id: 1)"#,
        body: r#"  const j = make(<K>, lo: <L>)
  const f = j.act
  f()
  @console.print("p")"#,
    },
    Place {
        name: "leaves_variant",
        what: "value of a variant",
        items: r#"make[T: Ord](x: T, lo: T) -> Option[fn() -> Unit] = Some(fn() -> <Z>)"#,
        body: r#"  const r = when make(<K>, lo: <L>)
    is Some(f) -> f()
    is None -> unit
  @console.print("p")"#,
    },
    Place {
        name: "leaves_list",
        what: "element of a list",
        items: r#"make[T: Ord](x: T, lo: T) -> List[fn() -> Unit] = [fn() -> <Z>]"#,
        body: r#"  for f in make(<K>, lo: <L>)
    f()
  @console.print("p")"#,
    },
    Place {
        name: "leaves_handler",
        what: "argument of a handler, effect in the handled function",
        items: r#"capability Duty
  op go(k: Int) -> Unit

handler runs(f: fn() -> Unit) for Duty
  op go(k) = f()

serve(k: Int) -> Unit
  uses @duty: Duty[go]
  uses @console: Console[print]
=
  @duty.go(k)
  @console.print("p")

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  serve(1) with @duty = runs(fn() -> <Z>)"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_operation",
        what: "argument of an operation, effect in the handler",
        items: r#"capability Desk
  op put(f: fn() -> Unit) -> Unit

handler now() for Desk
  uses @console: Console[print]
  op put(f) =
    f()
    @console.print("p")

give[T: Ord](x: T, lo: T) -> Unit
  uses @desk: Desk[put]
=
  @desk.put(fn() -> <Z>)"#,
        body: r#"  give(<K>, lo: <L>) with @desk = now()"#,
    },
    Place {
        name: "leaves_operation_result",
        what: "result of an operation, of a handler that holds it",
        items: r#"capability Desk
  op held() -> fn() -> Unit

handler keeps(f: fn() -> Unit) for Desk
  op held() = f

use_it(k: Int) -> Unit
  uses @desk: Desk[held]
  uses @console: Console[print]
=
  const f = @desk.held()
  f()
  @console.print("p")

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  use_it(1) with @desk = keeps(fn() -> <Z>)"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_start",
        what: "argument of a call in `start`",
        items: r#"late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  tasks
    start then_print(fn() -> <Z>)"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_together",
        what: "argument of a call in `together`",
        items: r#"then_one(f: fn() -> Unit) -> Int
  uses @console: Console[print]
=
  f()
  @console.print("p")
  1

late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  together
    const a = then_one(fn() -> <Z>)
    const b = 1
  unit"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_captured",
        what: "captured by a second lambda",
        items: r#"late[T: Ord](x: T, lo: T) -> Unit
  uses @console: Console[print]
=
  const f = fn() -> <Z>
  then_print(fn() -> f())"#,
        body: r#"  late(<K>, lo: <L>)"#,
    },
    Place {
        name: "leaves_std",
        what: "returned by a standard function, called elsewhere",
        items: r#"make[T: Ord](x: T, lo: T) -> List[fn() -> Unit] = [1].map(each: fn(k) -> fn() -> <Z>)"#,
        body: r#"  for f in make(<K>, lo: <L>)
    f()
  @console.print("p")"#,
    },
    Place {
        name: "leaves_failure",
        what: "value of a failure",
        items: r#"pub kind Held = Empty | Full(f: fn() -> Unit)

open_it(h: Held) -> Unit
=
  when h
    is Full(f) -> f()
    is Empty -> unit

make[T: Ord](x: T, lo: T) -> Int
  fails Held
=
  fail Full(fn() -> <Z>)"#,
        body: r#"  const r = attempt make(<K>, lo: <L>)
  const q = when r
    is Ok(v) -> unit
    is Err(e) -> open_it(e)
  @console.print("p")"#,
    },
    Place {
        name: "named_far",
        what: "generic function named as a value, whose decision is in a function it calls",
        items: r#"mid[T: Ord](x: T, lo: T) -> Unit = <Z>

run_it(f: fn(<A>, <A>) -> Unit, key: internal Int) -> Unit = f(<K>, <L>)"#,
        body: r#"  run_it(mid, key: key)
  @console.print("p")"#,
    },
    Place {
        name: "named_kept",
        what: "generic function named as a value and held in a lambda",
        items: r#"mid[T: Ord](x: T, lo: T) -> Unit = <Z>

hold(f: fn(<A>, <A>) -> Unit, key: internal Int) -> fn() -> Unit = fn() -> f(<K>, <L>)"#,
        body: r#"  const f = hold(mid, key: key)
  f()
  @console.print("p")"#,
    },
    Place {
        name: "named_host",
        what: "generic function named at a call of a standard function",
        items: r#"one1[T: Ord](x: T) -> Int
=
  const r = <Y>
  0"#,
        body: r#"  const o = [<K>].map(each: one1)
  @console.print("p")"#,
    },
    Place {
        name: "named_host_far",
        what: "the same, effect in the caller of the function that names it",
        items: r#"one1[T: Ord](x: T) -> Int
=
  const r = <Y>
  0

run_all(key: internal Int) -> Int
=
  const o = [<K>].map(each: one1)
  0"#,
        body: r#"  const o = run_all(key)
  @console.print("p")"#,
    },
    Place {
        name: "handler_generic",
        what: "generic function called in a handler body, effect in the handled function",
        items: r#"capability Duty
  op go(k: Int) -> Unit

handler holds(x: <A>, lo: <A>) for Duty
  op go(k) = <Z>

serve(k: Int) -> Unit
  uses @duty: Duty[go]
  uses @console: Console[print]
=
  @duty.go(k)
  @console.print("p")"#,
        body: r#"  serve(1) with @duty = holds(<K>, lo: <L>)"#,
    },
    Place {
        name: "handler_lambda",
        what: "lambda in a handler body, effect after in a function it is given to",
        items: r#"capability Duty
  op go(k: Int) -> Unit

handler holds(x: <A>, lo: <A>) for Duty
  uses @console: Console[print]
  op go(k) = then_print(fn() -> <Z>)

serve(k: Int) -> Unit
  uses @duty: Duty[go]
=
  @duty.go(k)"#,
        body: r#"  serve(1) with @duty = holds(<K>, lo: <L>)"#,
    },
    Place {
        name: "named_two",
        what: "generic function named twice, the second name given on",
        items: r#"mid[T: Ord](x: T, lo: T) -> Unit = <Z>

run_it(f: fn(<A>, <A>) -> Unit, key: internal Int) -> Unit = f(<K>, <L>)"#,
        body: r#"  const g: fn(<A>, <A>) -> Unit = mid
  const h = g
  run_it(h, key: key)
  @console.print("p")"#,
    },
    Place {
        name: "named_field",
        what: "generic function named in a field of a kind",
        items: r#"mid[T: Ord](x: T, lo: T) -> Unit = <Z>

kind Job
  act: fn(<A>, <A>) -> Unit
  id: Int

run_job(j: Job, key: internal Int) -> Unit
=
  const f = j.act
  f(<K>, <L>)"#,
        body: r#"  run_job(Job(act: mid, id: 1), key: key)
  @console.print("p")"#,
    },
    Place {
        name: "named_handler",
        what: "generic function named in a handler's operation, effect in the handled function",
        items: r#"mid[T: Ord](x: T, lo: T) -> Unit = <Z>

run_it(f: fn(<A>, <A>) -> Unit, x: <A>, lo: <A>) -> Unit = f(x, lo)

capability Duty
  op go(k: Int) -> Unit

handler holds(x: <A>, lo: <A>) for Duty
  op go(k) = run_it(mid, x: x, lo: lo)

serve(k: Int) -> Unit
  uses @duty: Duty[go]
  uses @console: Console[print]
=
  @duty.go(k)
  @console.print("p")"#,
        body: r#"  serve(1) with @duty = holds(<K>, lo: <L>)"#,
    },
    Place {
        name: "named_fold",
        what: "generic function named at a call of `fold`",
        items: r#"stp[T: Ord](acc: Int, x: T) -> Int
=
  const r = <Y>
  acc"#,
        body: r#"  const o = [<K>].fold(step: stp, initial: 0)
  @console.print("p")"#,
    },
    Place {
        name: "made",
        what: "function value made by a generic call without arguments, its type argument from the expected type",
        items: r#"make[T: Ord]() -> fn(T, T) -> Unit = fn(x, lo) -> <Z>

run_it(f: fn(<A>, <A>) -> Unit, key: internal Int) -> Unit = f(<K>, <L>)"#,
        body: r#"  run_it(make(), key: key)
  @console.print("p")"#,
    },
    Place {
        name: "made_public",
        what: "function value made by a generic call with only a `public` argument",
        items: r#"make[T: Ord](k: T) -> fn(T, T) -> Unit = fn(x, lo) -> <Z>

run_it(f: fn(<A>, <A>) -> Unit, key: internal Int) -> Unit = f(<K>, <L>)"#,
        body: r#"  run_it(make(1), key: key)
  @console.print("p")"#,
    },
    Place {
        name: "made_through",
        what: "the same, made in a second generic function",
        items: r#"make[T: Ord]() -> fn(T, T) -> Unit = fn(x, lo) -> <Z>

passes[T: Ord]() -> fn(T, T) -> Unit = make()

run_it(f: fn(<A>, <A>) -> Unit, key: internal Int) -> Unit = f(<K>, <L>)"#,
        body: r#"  run_it(passes(), key: key)
  @console.print("p")"#,
    },
    Place {
        name: "made_field",
        what: "made in a field of a kind",
        items: r#"make[T: Ord]() -> fn(T, T) -> Unit = fn(x, lo) -> <Z>

kind Job
  act: fn(<A>, <A>) -> Unit
  id: Int

run_job(j: Job, key: internal Int) -> Unit
=
  const f = j.act
  f(<K>, <L>)"#,
        body: r#"  run_job(Job(act: make(), id: 1), key: key)
  @console.print("p")"#,
    },
    Place {
        name: "made_let",
        what: "made and bound first, its type argument from a later call",
        items: r#"make[T: Ord]() -> fn(T, T) -> Unit = fn(x, lo) -> <Z>

run_it(f: fn(<A>, <A>) -> Unit, key: internal Int) -> Unit = f(<K>, <L>)"#,
        body: r#"  const g = make()
  run_it(g, key: key)
  @console.print("p")"#,
    },
];

impl Place {
    /// Whether data of a type parameter decide the call under test.
    fn generic(&self) -> bool {
        self.items.contains("<R>") || self.items.contains("<S>")
    }

    /// Whether a function value leaves the function that wrote or named it.
    fn leaves(&self) -> bool {
        self.items.contains("<Z>") || self.items.contains("<Y>")
    }

    /// Whether the labels of the recursion are known only through a type parameter. A handler's
    /// operation gives them itself, which counts for the data that a recursion carries too.
    fn carries(&self) -> bool {
        self.leaves() && !self.name.starts_with("handler_")
    }
}

/// The program of `place` for `variant`.
fn program(place: &Place, variant: Variant) -> String {
    let (e, d, n) = match variant {
        Variant::Internal => (
            "nil(deep(key * 3000))",
            "deep(key * 3000)",
            "nil(deep(n * 3000))",
        ),
        Variant::Public => ("nil(open(3000))", "open(3000)", "nil(open(3000))"),
        Variant::Bounded | Variant::Carried => ("nil(key)", "key * 3000", "nil(n)"),
        Variant::Called => ("nil(picked(key))", "picked(key)", "nil(picked(n))"),
    };
    let (k, l, a) = match variant {
        Variant::Public => ("1", "5", "Int"),
        Variant::Internal | Variant::Bounded | Variant::Called | Variant::Carried => {
            ("key", "lo()", "internal Int")
        }
    };
    let (z, y) = match variant {
        Variant::Internal | Variant::Public => {
            ("rec_unit(x, lo: lo, n: 200000)", "rec_small(x, n: 200000)")
        }
        Variant::Bounded => ("near(x, lo: lo)", "near(x, lo: x)"),
        Variant::Called => ("turn(x, lo: lo)", "turn(x, lo: x)"),
        Variant::Carried => ("carry(x, n: 200000)", "carry(x, n: 200000)"),
    };
    let leaving = if place.leaves() { LEAVING } else { "" };
    let (r, s) = match variant {
        Variant::Bounded | Variant::Carried => ("count(x, n: 200000)", "walk(xs, i: 0)"),
        Variant::Called => ("chosen(x, lo: lo)", "chosen_in(xs, lo: lo)"),
        Variant::Internal | Variant::Public => {
            ("rec(x, lo: lo, n: 200000)", "small(xs, lo: lo, n: 200000)")
        }
    };
    let called = if variant == Variant::Called {
        CALLED
    } else {
        ""
    };
    let import = if place.body.contains("* second") {
        "import std.time (second)\n\n"
    } else {
        ""
    };
    let diverges = if place.body.contains("for ever") {
        "  diverges\n"
    } else {
        ""
    };
    format!(
        "module m\n\n{import}{SHARED}\n{leaving}\n{called}\n{}\n\nworker(key: internal Int) -> Unit\n  uses @console: Console[print]\n{diverges}=\n{}\n\npub main() -> Unit\n  uses @console: Console[print]\n{diverges}=\n  const key: internal Int = 90\n  tasks\n    start worker(key)\n",
        place.items, place.body
    )
    .replace("<E>", e)
    .replace("<D>", d)
    .replace("<N>", n)
    .replace("<K>", k)
    .replace("<L>", l)
    .replace("<R>", r)
    .replace("<S>", s)
    .replace("<Z>", z)
    .replace("<Y>", y)
    .replace("<A>", a)
}

/// The diagnostics of the checker for `text`, a module of a package of edition 0.5.
fn check(text: &str) -> Vec<Diagnostic> {
    check_with(text, None)
}

/// [`check`], with the source of a second module `release`, which is trusted.
fn check_with(text: &str, release: Option<&str>) -> Vec<Diagnostic> {
    let mut manifest =
        "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.5\"\n".to_owned();
    if release.is_some() {
        manifest.push_str("\n[trusted]\nmodules = [\"release\"]\n");
    }
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest_id = db.add("una.toml", manifest.as_bytes());
    let settings = parse_manifest(&manifest).0;
    let mut trees = Vec::new();
    for (path, text) in [("src/m.una", Some(text)), ("src/release.una", release)] {
        let Some(text) = text else {
            continue;
        };
        let id = db.add(path, text.as_bytes());
        let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_5);
        let parsed = parse(&lexed, id, &interner);
        assert!(
            lexed.errors.is_empty() && parsed.errors.is_empty(),
            "syntax errors: {:?}\n{text}",
            parsed.errors
        );
        trees.push((id, parsed.file));
    }
    let input = PackageInput {
        sources: &db,
        interner: &interner,
        single: false,
        modules: trees
            .iter()
            .map(|(id, tree)| ModuleInput {
                id: *id,
                tree,
                broken: false,
            })
            .collect(),
        manifest: Some(manifest_id),
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    let mut all = check_names(&input);
    all.extend(check_types(&input).diagnostics);
    // The budget of `checked` is a setting of the package, which these programs do not have.
    all.retain(|d| d.code.as_str() != "U7003");
    all
}

/// Whether `diagnostic` is the U4002 of the depth floor.
fn of_the_depth_floor(place: &Place, diagnostic: &Diagnostic) -> bool {
    diagnostic.code.as_str() == "U4002"
        && diagnostic
            .message
            .contains("only if the started task did not end alone in the call at")
        && diagnostic
            .message
            .contains("a type parameter, whose label is known only at each call")
            == place.generic()
}

/// Whether `found`, the diagnostics of `place`, refuse it for the depth floor and nothing else.
fn refused(place: &Place, found: &[Diagnostic]) -> bool {
    !found.is_empty() && found.iter().all(|d| of_the_depth_floor(place, d))
}

/// The places whose program for `variant` does not give what `expected` accepts, with what each
/// gives. All of them, so that one run shows every place that changed.
fn others(variant: Variant, expected: impl Fn(&Place, &[Diagnostic]) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for place in PLACES {
        let found = check(&program(place, variant));
        if !expected(place, &found) {
            let found: Vec<String> = found
                .iter()
                .map(|d| format!("{}: {}", d.code.as_str(), d.message))
                .collect();
            out.push(format!("{} ({}): {found:?}", place.name, place.what));
        }
    }
    out
}

#[test]
fn an_effect_after_a_recursion_that_internal_data_decide_is_refused_at_every_place() {
    let others = others(Variant::Internal, refused);
    assert!(others.is_empty(), "{}", others.join("\n"));
}

#[test]
fn an_effect_after_a_recursion_that_public_data_decide_is_accepted_outside_generic_code() {
    let others = others(Variant::Public, |place, found| {
        if place.generic() {
            refused(place, found)
        } else {
            found.is_empty()
        }
    });
    assert!(others.is_empty(), "{}", others.join("\n"));
}

#[test]
fn an_effect_after_a_bounded_call_on_internal_data_is_accepted_at_every_place() {
    let others = others(Variant::Bounded, |_, found| found.is_empty());
    assert!(others.is_empty(), "{}", others.join("\n"));
}

#[test]
fn a_call_that_internal_data_decide_raises_no_floor_without_a_recursion() {
    let others = others(Variant::Called, |place, found| match place.name {
        // Its lambda is called through a `uses of` parameter, which counts as code the checker
        // does not see (B.1), in a function written for the type too.
        "generic_given" => refused(place, found),
        _ => place.leaves() || found.is_empty(),
    });
    assert!(others.is_empty(), "{}", others.join("\n"));
}

/// The declarations of `place` with functions written for `internal Int` in place of the generic
/// ones.
fn written_for_the_type(place: &Place) -> String {
    place
        .items
        .replace("[T: Ord]", "")
        .replace("(T, T)", "(internal Int, internal Int)")
        .replace(": T,", ": internal Int,")
        .replace(": T)", ": internal Int)")
}

#[test]
fn a_type_parameter_adds_no_floor_to_a_call_without_a_recursion() {
    let mut others = Vec::new();
    let mut accepted = 0;
    for place in PLACES.iter().filter(|place| place.leaves()) {
        let generic = program(place, Variant::Called);
        let items = place
            .items
            .replace("<Z>", "turn(x, lo: lo)")
            .replace("<Y>", "turn(x, lo: x)")
            .replace("<A>", "internal Int")
            .replace("<K>", "key")
            .replace("<L>", "lo()");
        let plain = written_for_the_type(place)
            .replace("<Z>", "turn(x, lo: lo)")
            .replace("<Y>", "turn(x, lo: x)")
            .replace("<A>", "internal Int")
            .replace("<K>", "key")
            .replace("<L>", "lo()");
        assert!(generic.contains(&items), "{}", place.name);
        let found = check(&generic);
        let expected = check(&generic.replace(&items, &plain));
        accepted += usize::from(found.is_empty());
        if found.is_empty() != expected.is_empty() {
            others.push(format!("{} ({})", place.name, place.what));
        }
    }
    assert!(others.is_empty(), "{}", others.join("\n"));
    assert!(accepted > 0, "no place shows an accepted program");
}

#[test]
fn an_effect_after_a_recursion_that_only_carries_internal_data_is_accepted() {
    let others = others(Variant::Carried, |place, found| {
        !place.carries() || found.is_empty()
    });
    assert!(others.is_empty(), "{}", others.join("\n"));
}

/// The body of a policy's `via` prints. Its call is an effect, after its argument is computed.
#[test]
fn a_policy_with_effects_is_checked_after_its_argument() {
    let release = "trusted module release\n\npub policy shown\n  from internal Int\n  to Int\n  via written\n  purpose \"answer whether a balance is positive\"\n  owner tests\n\nwritten(cents: internal Int) -> Int\n  uses @console: Console[print]\n=\n  @console.print(\"p\")\n  0\n";
    for (argument, accepted) in [
        ("deep(key * 3000)", false),
        ("open(3000)", true),
        ("key * 3000", true),
    ] {
        let text = format!(
            "module m\n\nimport release (shown)\n\n{SHARED}\n\nworker(key: internal Int) -> Unit\n  uses @console: Console[print]\n=\n  const t = shown({argument})\n  unit\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  tasks\n    start worker(90)\n"
        );
        let found = check_with(&text, Some(release));
        if accepted {
            assert!(found.is_empty(), "{argument}: {found:?}");
        } else {
            let depth = "only if the started task did not end alone in the call at";
            assert!(
                !found.is_empty()
                    && found
                        .iter()
                        .all(|d| d.code.as_str() == "U4002" && d.message.contains(depth)),
                "{argument}: {found:?}"
            );
        }
    }
}

#[test]
fn every_place_has_its_own_name() {
    let names: std::collections::BTreeSet<&str> = PLACES.iter().map(|p| p.name).collect();
    assert_eq!(names.len(), PLACES.len());
}
