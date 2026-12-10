//! Scaling tests for the bounds of the prelude's list functions (#1344), by the method of ADR
//! 0132 rules 16 to 22 (`common/std_scaling.rs`): each row of `spec/14 §5` that the card names
//! is a program run in both engines, `una run` and a native executable from `una build`.
//!
//! - The counter checks run in every pull request (rule 17): each group runs at 1,000 and
//!   10,000 elements (as many calls as elements for a per-call bound), its output checked in
//!   both engines, and the copies of the native debug runtime held: none that grows with the
//!   size where the list is held once or only read, exactly one per call where another binding
//!   holds it (ADR 0132 rule 7). `fold` prints the calls of its `step`.
//! - The timed checks run in the nightly (rule 18): each row alone, by processor time past the
//!   fixed cost, at the ratio and threshold of rule 19 for its bound.
//!
//! The interpreter has no counter that `una run` reports (no copies, no equality steps), so its
//! pull-request check is the output; its bounds are held by the timed checks.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/cpu.rs"]
mod cpu;
#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;
#[path = "common/std_scaling.rs"]
mod std_scaling;
#[path = "common/timing.rs"]
mod timing;

use std_scaling::{Bound, Copies, Family, Row, counters, seeded, timed, timed_in};

/// The helpers of every program of this family.
const LISTS: Family = Family {
    name: "lists",
    helpers: "--- `n` integers below 1,000,000 from a linear congruential sequence of seed 7.
seeded(n: Int) -> List[Int]
=
  var xs: List[Int] = []
  var x = 7
  for i in 0..<n
    x = (x * 1103515245 + 12345) mod 2147483648
    xs = xs.append(item: x mod 1000000)
  xs

--- A text of `b` bytes: `head`, then `fill`, one byte, until it is `b` bytes long.
long_text(head: Text, fill: Text, b: Int) -> Text
=
  var t = head
  for i in head.len..<b
    t = \"{t}{fill}\"
  t

--- `base` to the power `e`, by squaring.
power(base: Int, e: Int) -> Int
=
  var outcome = 1
  var square = base
  var rest = e
  for i in 0..<64
    if rest > 0
      if rest mod 2 == 1
        outcome = outcome * square
      rest = rest / 2
      if rest > 0
        square = square * square
  outcome

--- Appends through three call levels, each giving `xs` up at its last use (ADR 0072).
push1(xs: List[Int], item: Int) -> List[Int] = xs.append(item: item)

push2(xs: List[Int], item: Int) -> List[Int] = push1(xs, item: item)

push3(xs: List[Int], item: Int) -> List[Int] = push2(xs, item: item)
",
};

/// The sum of the first `n` naturals.
fn triangle(n: usize) -> u64 {
    (n as u64) * (n as u64).saturating_sub(1) / 2
}

/// The list `seeded(n)` after `calls` sets of `i` at `(i * step) mod n`.
fn after_sets(n: usize, calls: usize, step: usize) -> Vec<u64> {
    let mut xs = seeded(n);
    for i in 0..calls {
        let at = (i * step) % n;
        xs[at] = i as u64;
    }
    xs
}

const IS_EMPTY: Row = Row {
    name: "is_empty",
    cite: "spec/14 §5 `is_empty`: O(1)",
    body: "  const xs = seeded(SIZE)
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if is_empty(xs) then 0 else 1)
  @console.print(\"is_empty {hits}\")
",
    bound: Bound::PerCall,
    expected: |_, calls| format!("is_empty {calls}"),
    counted: 1_000,
    timed: (2_000, 200_000),
};

const FIRST: Row = Row {
    name: "first",
    cite: "spec/14 §5 `first`: O(1)",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + or_else(xs.first(), default: 0)
  @console.print(\"first {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| format!("first {}", calls as u64 * seeded(n)[0]),
    counted: 1_000,
    timed: (2_000, 200_000),
};

const AT: Row = Row {
    name: "at",
    cite: "spec/14 §5 `at`: O(1)",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + or_else(xs.at(index: (i * 7919) mod SIZE), default: 0)
  @console.print(\"at {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| {
        let xs = seeded(n);
        format!("at {}", (0..calls).map(|i| xs[(i * 7919) % n]).sum::<u64>())
    },
    counted: 1_000,
    timed: (2_000, 200_000),
};

const LEN: Row = Row {
    name: "len",
    cite: "spec/14 §5 `List.len`: O(1)",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + xs.len
  @console.print(\"len {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| format!("len {}", n * calls),
    counted: 1_000,
    timed: (2_000, 300_000),
};

const OPTIONS: Row = Row {
    name: "options",
    cite: "spec/14 §5 `is_some`, `is_ok`, `or_else`: O(1), whatever the size of the value held",
    body: "  const xs = seeded(SIZE)
  const some = Some(xs)
  const ok: Result[List[Int], Text] = Ok(xs)
  const absent: Option[List[Int]] = None
  var total = 0
  for i in 0..<CALLS
    const fallback = or_else(absent, default: xs)
    const s = if is_some(some) then 1 else 0
    const o = if is_ok(ok) then 1 else 0
    total = total + s + o + fallback.len
  @console.print(\"options {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| format!("options {}", calls * (n + 2)),
    counted: 1_000,
    timed: (2_000, 100_000),
};

const MIN_MAX: Row = Row {
    name: "min_max",
    cite: "spec/14 §5 `min`, `max`: O(1) comparisons, each stopping at the first difference (ADR 0132 rule 5)",
    body: "  const p = long_text(\"a\", fill: \"x\", b: SIZE)
  const q = long_text(\"b\", fill: \"x\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + min(p, b: q).len + max(p, b: q).len
  @console.print(\"min_max {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| format!("min_max {}", 2 * n * calls),
    counted: 1_000,
    timed: (2_000, 200_000),
};

const ABS: Row = Row {
    name: "abs",
    cite: "spec/14 §5 `abs`: O(d), d the limbs",
    body: "  const big = power(18446744073709551616, e: SIZE)
  const negative = 0 - big
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if abs(negative) > 0 then 1 else 0)
  @console.print(\"abs {hits}\")
",
    bound: Bound::Linear,
    expected: |_, calls| format!("abs {calls}"),
    counted: 100,
    timed: (1_000, 50_000),
};

const APPEND: Row = Row {
    name: "append",
    cite: "spec/14 §5 `append`: amortized O(1) when `xs` is held once",
    body: "  var ys: List[Int] = []
  for i in 0..<SIZE
    ys = ys.append(item: i)
  const total = sum(ys)
  @console.print(\"append {ys.len} {total}\")
",
    bound: Bound::Amortized,
    expected: |n, _| format!("append {n} {}", triangle(n)),
    counted: 1_000,
    timed: (100_000, 0),
};

const APPEND_GIVEN_UP: Row = Row {
    name: "append_given_up",
    cite: "spec/14 §5 `append`: amortized O(1) when `xs` is given up at the call, through any number of call levels (ADR 0072)",
    body: "  var ys: List[Int] = []
  for i in 0..<SIZE
    ys = push3(ys, item: i)
  const total = sum(ys)
  @console.print(\"append_given_up {ys.len} {total}\")
",
    bound: Bound::Amortized,
    expected: |n, _| format!("append_given_up {n} {}", triangle(n)),
    counted: 1_000,
    timed: (40_000, 0),
};

const SET: Row = Row {
    name: "set",
    cite: "spec/14 §5 `set`: O(1) when `xs` is held once (ADR 0107)",
    body: "  var ys = seeded(SIZE)
  for i in 0..<CALLS
    const at = (i * 7919) mod SIZE
    if 0 <= at and at < ys.len
      edit ys.set(index: at, item: i)
  const total = sum(ys)
  @console.print(\"set {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| format!("set {}", after_sets(n, calls, 7919).iter().sum::<u64>()),
    counted: 1_000,
    timed: (2_000, 100_000),
};

const NESTED: Row = Row {
    name: "nested",
    cite: "spec/14 §5 `set` and `append` when `xs` is held once, from an inner loop: no copy per round of the outer loop",
    body: "  var xs = seeded(1000)
  var ys: List[Int] = []
  for r in 0..<SIZE
    for j in 0..<10
      const at = (r * 10 + j) mod 1000
      if 0 <= at and at < xs.len
        edit xs.set(index: at, item: r)
      ys = ys.append(item: j)
  const total = sum(xs) + sum(ys)
  @console.print(\"nested {total}\")
",
    bound: Bound::Amortized,
    expected: |n, _| {
        let mut xs = seeded(1000);
        for r in 0..n {
            for j in 0..10 {
                xs[(r * 10 + j) % 1000] = r as u64;
            }
        }
        format!("nested {}", xs.iter().sum::<u64>() + 45 * n as u64)
    },
    counted: 1_000,
    timed: (2_000, 0),
};

/// The shape of #2982 for lists: an inner loop of updates, then one update in the outer loop,
/// on the same list held once. Native code copies the list once per outer round, O(k n) for k
/// rounds where `spec/14 §5` states amortized O(1) per update: 101 copies at 100 rounds and
/// 1,001 at 1,000, for `set` and for `append` alike, and 2,001 against 20,001 for the two
/// rows together at 1,000 and 10,000 rounds (measured 2026-12-10).
const NESTED_THEN_SET: Row = Row {
    name: "nested_then_set",
    cite: "spec/14 §5 `set` when `xs` is held once, from an inner loop and then once more in the outer loop (#2982)",
    body: "  var xs = seeded(1000)
  for r in 0..<SIZE
    for j in 0..<10
      const at = (r * 10 + j) mod 1000
      if 0 <= at and at < xs.len
        edit xs.set(index: at, item: r)
    const last = r mod 1000
    if 0 <= last and last < xs.len
      edit xs.set(index: last, item: 0)
  const total = sum(xs)
  @console.print(\"nested_then_set {total}\")
",
    bound: Bound::Amortized,
    expected: |n, _| {
        let mut xs = seeded(1000);
        for r in 0..n {
            for j in 0..10 {
                xs[(r * 10 + j) % 1000] = r as u64;
            }
            xs[r % 1000] = 0;
        }
        format!("nested_then_set {}", xs.iter().sum::<u64>())
    },
    counted: 300,
    timed: (2_000, 0),
};

const NESTED_THEN_APPEND: Row = Row {
    name: "nested_then_append",
    cite: "spec/14 §5 `append` when `xs` is held once, from an inner loop and then once more in the outer loop (#2982)",
    body: "  var xs: List[Int] = []
  for r in 0..<SIZE
    for j in 0..<10
      xs = xs.append(item: j)
    xs = xs.append(item: r)
  const total = sum(xs)
  @console.print(\"nested_then_append {xs.len} {total}\")
",
    bound: Bound::Amortized,
    expected: |n, _| {
        format!(
            "nested_then_append {} {}",
            11 * n,
            45 * n as u64 + triangle(n)
        )
    },
    counted: 300,
    timed: (2_000, 0),
};

const APPEND_SHARED: Row = Row {
    name: "append_shared",
    cite: "spec/14 §5 `append`: O(n) when another binding holds `xs`",
    body: "  var ys = seeded(SIZE)
  var held = 0
  for i in 0..<CALLS
    const before = ys
    ys = ys.append(item: i)
    held = held + before.len
  const total = sum(ys)
  @console.print(\"append_shared {held} {total}\")
",
    bound: Bound::Linear,
    expected: |n, calls| {
        format!(
            "append_shared {} {}",
            n * calls + triangle(calls) as usize,
            seeded(n).iter().sum::<u64>() + triangle(calls)
        )
    },
    counted: 300,
    timed: (5_000, 1_000),
};

const SET_SHARED: Row = Row {
    name: "set_shared",
    cite: "spec/14 §5 `set`: O(n) when another binding holds `xs`",
    body: "  var ys = seeded(SIZE)
  var held = 0
  for i in 0..<CALLS
    const before = ys
    const at = (i * 7919) mod SIZE
    if 0 <= at and at < ys.len
      edit ys.set(index: at, item: i)
    held = held + before.len
  const total = sum(ys)
  @console.print(\"set_shared {held} {total}\")
",
    bound: Bound::Linear,
    expected: |n, calls| {
        format!(
            "set_shared {} {}",
            n * calls,
            after_sets(n, calls, 7919).iter().sum::<u64>()
        )
    },
    counted: 300,
    timed: (5_000, 1_000),
};

const CONTAINS: Row = Row {
    name: "contains",
    cite: "spec/14 §5 `contains`: O(size(xs)), an item that no element equals",
    body: "  const xs = seeded(SIZE)
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if xs.contains(item: 1000000) then 1 else 0)
  @console.print(\"contains {hits}\")
",
    bound: Bound::Linear,
    expected: |_, _| "contains 0".to_owned(),
    counted: 1_000,
    timed: (20_000, 120),
};

/// Measured on 2026-12-10 (under load), native code misses this bound: `values::contains` and
/// `generic::contains` take `list_items`, a copy of the list's cells, before the first
/// comparison, O(n) time and space per call where `spec/14 §5` states O(1) space and a stop at
/// the first equal element (16x the list took 5.1x as long; the interpreter 1.4x). The copy is
/// of cells, not a copy that `values::copies` counts, so only the timed check sees it. The
/// finding is #2984 (ADR 0132 rule 15); the bound stands, and its native timed check is
/// the ignored `finding_` test below, which the gate skips.
const CONTAINS_FIRST: Row = Row {
    name: "contains_first",
    cite: "spec/14 §5 `contains`: stopping at the first element equal to `item`",
    body: "  const xs = seeded(SIZE)
  const item = or_else(xs.first(), default: 0)
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if xs.contains(item: item) then 1 else 0)
  @console.print(\"contains_first {hits}\")
",
    bound: Bound::PerCall,
    expected: |_, calls| format!("contains_first {calls}"),
    counted: 1_000,
    timed: (2_000, 100_000),
};

const CONTAINS_TEXTS: Row = Row {
    name: "contains_texts",
    cite: "spec/14 §5 `contains`: O(size(xs)) over texts, whatever the length of `item` (ADR 0132 rule 5, #1341)",
    body: "  var words: List[Text] = []
  for i in 0..<100
    words = words.append(item: \"{i}\")
  const item = long_text(\"z\", fill: \"z\", b: SIZE)
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if words.contains(item: item) then 1 else 0)
  @console.print(\"contains_texts {hits}\")
",
    bound: Bound::PerCall,
    expected: |_, _| "contains_texts 0".to_owned(),
    counted: 1_000,
    timed: (2_000, 30_000),
};

const MAP: Row = Row {
    name: "map",
    cite: "spec/14 §5 `map`: O(n) and n calls of `each`",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + sum(xs.map(each: fn(x: Int) -> x * 2))
  @console.print(\"map {total}\")
",
    bound: Bound::Linear,
    expected: |n, calls| format!("map {}", 2 * calls as u64 * seeded(n).iter().sum::<u64>()),
    counted: 1_000,
    timed: (20_000, 10),
};

const FILTER: Row = Row {
    name: "filter",
    cite: "spec/14 §5 `filter`: O(n) and n calls of `keep`",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + xs.filter(keep: fn(x: Int) -> x mod 2 == 0).len
  @console.print(\"filter {total}\")
",
    bound: Bound::Linear,
    expected: |n, calls| {
        let even = seeded(n).iter().filter(|&&x| x % 2 == 0).count();
        format!("filter {}", calls * even)
    },
    counted: 1_000,
    timed: (20_000, 10),
};

const FOLD: Row = Row {
    name: "fold",
    cite: "spec/14 §5 `fold`: O(n) and n calls of `step` (the calls counted by the program)",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + xs.fold(initial: 0, step: fn(calls: Int, x: Int) -> calls + 1)
  @console.print(\"fold {total}\")
",
    bound: Bound::Linear,
    expected: |n, calls| format!("fold {}", n * calls),
    counted: 1_000,
    timed: (20_000, 10),
};

const FIRST_WHERE: Row = Row {
    name: "first_where",
    cite: "spec/14 §5 `first_where`: stopping at the first element it accepts",
    body: "  const xs = seeded(SIZE)
  const wanted = or_else(xs.at(index: 5), default: 0)
  var total = 0
  for i in 0..<CALLS
    const found = xs.first_where(keep: fn(x: Int) -> x == wanted)
    total = total + or_else(found, default: 0)
  @console.print(\"first_where {total}\")
",
    bound: Bound::PerCall,
    expected: |n, calls| {
        let xs = seeded(n);
        let wanted = xs.get(5).copied().unwrap_or(0);
        let found = xs.iter().copied().find(|&x| x == wanted).unwrap_or(0);
        format!("first_where {}", calls as u64 * found)
    },
    counted: 1_000,
    timed: (2_000, 50_000),
};

const FIRST_WHERE_NONE: Row = Row {
    name: "first_where_none",
    cite: "spec/14 §5 `first_where`: O(n) and at most n calls of `keep`",
    body: "  const xs = seeded(SIZE)
  var hits = 0
  for i in 0..<CALLS
    const found = xs.first_where(keep: fn(x: Int) -> x >= 1000000)
    hits = hits + (if is_some(found) then 1 else 0)
  @console.print(\"first_where_none {hits}\")
",
    bound: Bound::Linear,
    expected: |_, _| "first_where_none 0".to_owned(),
    counted: 1_000,
    timed: (20_000, 10),
};

const SUM: Row = Row {
    name: "sum",
    cite: "spec/14 §5 `sum`: O(size(xs))",
    body: "  const xs = seeded(SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + sum(xs)
  @console.print(\"sum {total}\")
",
    bound: Bound::Linear,
    expected: |n, calls| format!("sum {}", calls as u64 * seeded(n).iter().sum::<u64>()),
    counted: 1_000,
    timed: (20_000, 50),
};

/// The first, middle and last elements of the sorted list `xs`, as the programs print them.
fn ends(mut xs: Vec<u64>) -> String {
    xs.sort_unstable();
    let middle = xs.get(xs.len() / 2).copied().unwrap_or(0);
    let first = xs.first().copied().unwrap_or(0);
    let last = xs.last().copied().unwrap_or(0);
    format!("{first} {middle} {last}")
}

const SORT: Row = Row {
    name: "sort",
    cite: "spec/14 §5 `sort`: O(n log n) comparisons",
    body: "  const xs = seeded(SIZE)
  var sorted: List[Int] = []
  for i in 0..<CALLS
    sorted = sort(xs)
  const first = or_else(sorted.first(), default: 0)
  const middle = or_else(sorted.at(index: SIZE / 2), default: 0)
  const last = or_else(sorted.at(index: SIZE - 1), default: 0)
  @console.print(\"sort {first} {middle} {last}\")
",
    bound: Bound::NLogN,
    expected: |n, calls| {
        if calls == 0 {
            "sort 0 0 0".to_owned()
        } else {
            format!("sort {}", ends(seeded(n)))
        }
    },
    counted: 1_000,
    timed: (10_000, 30),
};

const SORT_IN_ORDER: Row = Row {
    name: "sort_in_order",
    cite: "spec/14 §5 `sort`: O(n) comparisons when `xs` is already in order",
    body: "  var xs: List[Int] = []
  for i in 0..<SIZE
    xs = xs.append(item: i)
  var sorted: List[Int] = []
  for i in 0..<CALLS
    sorted = sort(xs)
  const first = or_else(sorted.first(), default: 0)
  const middle = or_else(sorted.at(index: SIZE / 2), default: 0)
  const last = or_else(sorted.at(index: SIZE - 1), default: 0)
  @console.print(\"sort_in_order {first} {middle} {last}\")
",
    bound: Bound::Linear,
    expected: |n, calls| {
        if calls == 0 {
            "sort_in_order 0 0 0".to_owned()
        } else {
            format!("sort_in_order {}", ends((0..n as u64).collect()))
        }
    },
    counted: 1_000,
    timed: (20_000, 60),
};

// The counter checks of every pull request (ADR 0132 rule 17).

#[test]
fn list_reads_copy_nothing_that_grows_with_the_list_by_counters() {
    counters(
        &LISTS,
        "reads",
        &[&IS_EMPTY, &FIRST, &AT, &LEN, &OPTIONS, &MIN_MAX],
        Copies::Fixed,
    );
}

#[test]
fn abs_copies_no_list_by_counters() {
    counters(&LISTS, "abs", &[&ABS], Copies::Fixed);
}

#[test]
fn list_updates_of_a_list_held_once_happen_in_place_by_counters() {
    counters(
        &LISTS,
        "held_once",
        &[&APPEND, &APPEND_GIVEN_UP, &SET, &NESTED],
        Copies::Fixed,
    );
}

#[test]
#[ignore = "finding: native code copies a list held once once per outer round after an inner loop of updates (#2982, ADR 0132 rule 15)"]
fn finding_list_updates_after_an_inner_loop_copy_nothing_that_grows_with_the_rounds_by_counters() {
    counters(
        &LISTS,
        "nested_then",
        &[&NESTED_THEN_SET, &NESTED_THEN_APPEND],
        Copies::Fixed,
    );
}

#[test]
fn list_updates_of_a_shared_list_copy_it_once_per_call_by_counters() {
    counters(
        &LISTS,
        "shared",
        &[&APPEND_SHARED, &SET_SHARED],
        Copies::OnePerCall,
    );
}

#[test]
fn list_passes_copy_nothing_that_grows_with_the_list_by_counters() {
    counters(
        &LISTS,
        "passes",
        &[
            &CONTAINS,
            &CONTAINS_FIRST,
            &CONTAINS_TEXTS,
            &MAP,
            &FILTER,
            &FOLD,
            &FIRST_WHERE,
            &FIRST_WHERE_NONE,
            &SUM,
            &SORT,
            &SORT_IN_ORDER,
        ],
        Copies::Fixed,
    );
}

// The space check of every pull request (ADR 0132 rule 20).

#[test]
fn list_results_and_appends_fit_a_budget_of_linear_space() {
    // `spec/14 §5`, Space column: `append` (held once, and given up through call levels),
    // `map`, `filter` and `sort` take O(n) space, the result included. At SPACE_SIZE elements
    // they run within SPACE_BUDGET MiB, which the linear bound needs a part of and quadratic
    // space (n^2 words) would pass many times over (they need between 8 and 16 MiB together, in
    // both engines, measured 2026-12-10); the same program within 1 MiB stops with U6003. The rows whose extra space is O(1) (`contains`, `first_where`, `fold`) cannot be
    // told from O(n) extra space by a budget: their input is itself O(n), so the next worse
    // bound needs at most twice the stated one, not the factor of 4 that rule 20 asks. They
    // are held by time only (#2984 is such a miss).
    std_scaling::space(
        &LISTS,
        "linear",
        &[
            &APPEND,
            &APPEND_GIVEN_UP,
            &MAP,
            &FILTER,
            &SORT,
            &SORT_IN_ORDER,
        ],
        SPACE_SIZE,
        SPACE_BUDGET,
        &[
            &APPEND,
            &APPEND_GIVEN_UP,
            &MAP,
            &FILTER,
            &SORT,
            &SORT_IN_ORDER,
        ],
    );
}

/// The size and the budget, in MiB, of the space check.
const SPACE_SIZE: usize = 100_000;
const SPACE_BUDGET: usize = 64;

// The timed checks of the nightly (ADR 0132 rules 18 and 19), one per row.

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn contains_stops_at_the_first_equal_element_in_the_interpreter_in_cpu_time() {
    timed_in(&LISTS, &CONTAINS_FIRST, &["interpreter"]);
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn set_after_an_inner_loop_takes_amortized_constant_cpu_time_in_the_interpreter() {
    timed_in(&LISTS, &NESTED_THEN_SET, &["interpreter"]);
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn append_after_an_inner_loop_takes_amortized_constant_cpu_time_in_the_interpreter() {
    timed_in(&LISTS, &NESTED_THEN_APPEND, &["interpreter"]);
}

/// The native half of `CONTAINS_FIRST`, which misses its bound today (see the row).
#[test]
#[ignore = "finding: native contains copies the list's cells before its first comparison (#2984, ADR 0132 rule 15)"]
fn finding_native_contains_stops_at_the_first_equal_element_in_cpu_time() {
    timed_in(&LISTS, &CONTAINS_FIRST, &["native"]);
}

macro_rules! timed_rows {
    ($($test:ident: $row:ident,)*) => {
        $(
            #[test]
            #[ignore = "std timing scaling: run by the nightly release gates"]
            fn $test() {
                timed(&LISTS, &$row);
            }
        )*
    };
}

timed_rows! {
    is_empty_takes_constant_cpu_time_per_call: IS_EMPTY,
    first_takes_constant_cpu_time_per_call: FIRST,
    at_takes_constant_cpu_time_per_call: AT,
    list_len_takes_constant_cpu_time_per_call: LEN,
    is_some_is_ok_and_or_else_take_constant_cpu_time_per_call: OPTIONS,
    min_and_max_of_texts_take_cpu_time_whatever_the_text_size: MIN_MAX,
    abs_takes_cpu_time_linear_in_the_limbs: ABS,
    append_held_once_takes_amortized_constant_cpu_time: APPEND,
    append_given_up_through_call_levels_takes_amortized_constant_cpu_time: APPEND_GIVEN_UP,
    set_held_once_takes_constant_cpu_time_per_call: SET,
    nested_loop_updates_of_a_list_held_once_take_amortized_constant_cpu_time: NESTED,
    append_to_a_shared_list_takes_cpu_time_linear_in_the_list: APPEND_SHARED,
    set_on_a_shared_list_takes_cpu_time_linear_in_the_list: SET_SHARED,
    contains_takes_cpu_time_linear_in_the_list: CONTAINS,
    contains_over_texts_does_not_depend_on_the_length_of_the_item_in_cpu_time: CONTAINS_TEXTS,
    map_takes_linear_cpu_time: MAP,
    filter_takes_linear_cpu_time: FILTER,
    fold_takes_linear_cpu_time: FOLD,
    first_where_stops_at_the_first_accepted_element_in_cpu_time: FIRST_WHERE,
    first_where_without_a_match_takes_linear_cpu_time: FIRST_WHERE_NONE,
    sum_takes_linear_cpu_time: SUM,
    sort_takes_n_log_n_cpu_time: SORT,
    sort_of_a_list_in_order_takes_linear_cpu_time: SORT_IN_ORDER,
}
