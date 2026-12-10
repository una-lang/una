//! Scaling tests for the bounds of the text functions (#1345), by the method of ADR 0132 rules
//! 16 to 22 (`common/std_scaling.rs`): the rows `is_digits`, `starts_with`, `trim`, `to_int`
//! and `Text.len` of `spec/14 §5`, every row of `spec/22 §2`, and the append in place of
//! `spec/22 §6` rule 2, each a program run in both engines, `una run` and a native executable
//! from `una build`.
//!
//! - The counter checks run in every pull request (rule 17): each group runs at two sizes ten
//!   times apart (as many calls as bytes for a per-call bound), its output checked in both
//!   engines, and the copies of the native debug runtime held to none that grows with the size.
//! - The timed checks run in the nightly (rule 18): each row alone, by processor time past the
//!   fixed cost, at the ratio and threshold of rule 19 for its bound.
//!
//! The interpreter has no counter that `una run` reports, so its pull-request check is the
//! output; its bounds are held by the timed checks. The earlier timed checks of #1341 in
//! `native.rs` stay where they are until a counter of the comparison steps takes their place in
//! the pull request's check (ADR 0132 rule 18).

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

use std_scaling::{Bound, Copies, Family, Row, counters, timed};

/// The helpers of every program of this family.
const TEXT: Family = Family {
    name: "text",
    helpers: "--- A text of `b` bytes: `head`, then `fill`, one byte, until it is `b` bytes long.
long_text(head: Text, fill: Text, b: Int) -> Text
=
  var t = head
  for i in head.len..<b
    t = \"{t}{fill}\"
  t
",
};

/// The length of `long_text` of a head of `head` bytes at `b`.
fn long(head: usize, b: usize) -> usize {
    head.max(b)
}

/// The value of the digits `7` and then `3` up to `b` digits, modulo 1,000,000,007.
fn sevens_and_threes(b: usize) -> u64 {
    let mut value = 7;
    for _ in 1..b {
        value = (value * 10 + 3) % 1_000_000_007;
    }
    value
}

const LEN: Row = Row {
    name: "len",
    cite: "spec/14 §5 `Text.len`: O(1)",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.len
  @console.print(\"len {total}\")
",
    bound: Bound::PerCall,
    expected: |b, calls| format!("len {}", long(1, b) * calls),
    counted: 1_000,
    timed: (4_000, 300_000),
};

const STARTS_WITH: Row = Row {
    name: "starts_with",
    cite: "spec/14 §5 `starts_with`: O(m), m the bytes of `prefix`",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  const prefix = \"ax\"
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if t.starts_with(prefix: prefix) then 1 else 0)
  @console.print(\"starts_with {hits}\")
",
    bound: Bound::PerCall,
    expected: |_, calls| format!("starts_with {calls}"),
    counted: 1_000,
    timed: (4_000, 200_000),
};

const ENDS_WITH: Row = Row {
    name: "ends_with",
    cite: "spec/22 §2 `ends_with`: O(m)",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  const suffix = \"xx\"
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if t.ends_with(suffix: suffix) then 1 else 0)
  @console.print(\"ends_with {hits}\")
",
    bound: Bound::PerCall,
    expected: |_, calls| format!("ends_with {calls}"),
    counted: 1_000,
    timed: (4_000, 200_000),
};

const SLICE: Row = Row {
    name: "slice",
    cite: "spec/22 §2 `slice`: O(result), a position O(1) on an ASCII text (spec/22 §6 rule 1)",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  const start = SIZE - 10
  var total = 0
  for i in 0..<CALLS
    if 0 <= start and start + 10 <= t.len
      total = total + t.slice(start: start, end: start + 10).len
  @console.print(\"slice {total}\")
",
    bound: Bound::PerCall,
    expected: |b, calls| format!("slice {}", if b >= 10 { 10 * calls } else { 0 }),
    counted: 1_000,
    timed: (4_000, 100_000),
};

const IS_DIGITS: Row = Row {
    name: "is_digits",
    cite: "spec/14 §5 `is_digits`: O(b)",
    body: "  const digits = long_text(\"7\", fill: \"3\", b: SIZE)
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if is_digits(digits) then 1 else 0)
  @console.print(\"is_digits {hits}\")
",
    bound: Bound::Linear,
    expected: |_, calls| format!("is_digits {calls}"),
    counted: 1_000,
    timed: (20_000, 80),
};

const TRIM: Row = Row {
    name: "trim",
    cite: "spec/14 §5 `trim`: O(b)",
    body: "  const t = long_text(\" \", fill: \"x\", b: SIZE)
  const spaced = \"{t} \"
  var total = 0
  for i in 0..<CALLS
    total = total + spaced.trim().len
  @console.print(\"trim {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("trim {}", (long(1, b) - 1) * calls),
    counted: 1_000,
    timed: (20_000, 80),
};

const TRIM_START: Row = Row {
    name: "trim_start",
    cite: "spec/22 §2 `trim_start`: O(result + trimmed)",
    body: "  const t = long_text(\" \", fill: \"x\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.trim_start().len
  @console.print(\"trim_start {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("trim_start {}", (long(1, b) - 1) * calls),
    counted: 1_000,
    timed: (20_000, 80),
};

const TRIM_END: Row = Row {
    name: "trim_end",
    cite: "spec/22 §2 `trim_end`: O(result + trimmed)",
    body: "  const t = long_text(\"x\", fill: \" \", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.trim_end().len
  @console.print(\"trim_end {total}\")
",
    bound: Bound::Linear,
    expected: |_, calls| format!("trim_end {calls}"),
    counted: 1_000,
    timed: (20_000, 80),
};

const TO_INT: Row = Row {
    name: "to_int",
    cite: "spec/14 §5 `to_int`: O(b), at most 4300 digits",
    body: "  const digits = long_text(\"7\", fill: \"3\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + or_else(digits.to_int(), default: 0) mod 1000000007
  @console.print(\"to_int {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("to_int {}", sevens_and_threes(b) * calls as u64),
    counted: 400,
    timed: (400, 10_000),
};

const PARSE_INT: Row = Row {
    name: "parse_int",
    cite: "spec/22 §2 `parse_int`: O(b), at most 4300 digits",
    body: "  const digits = long_text(\"7\", fill: \"3\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    const n = digits.parse_int()
      if error use 0
    total = total + n mod 1000000007
  @console.print(\"parse_int {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("parse_int {}", sevens_and_threes(b) * calls as u64),
    counted: 400,
    timed: (400, 10_000),
};

const SPLIT: Row = Row {
    name: "split",
    cite: "spec/22 §2 `split`: O(b + m)",
    body: "  const t = long_text(\"a\", fill: \",\", b: SIZE)
  const on = \",\"
  var total = 0
  for i in 0..<CALLS
    total = total + t.split(on: on).len
  @console.print(\"split {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("split {}", long(1, b) * calls),
    counted: 1_000,
    timed: (20_000, 15),
};

const JOIN: Row = Row {
    name: "join",
    cite: "spec/22 §2 `join`: O(total bytes)",
    body: "  var parts: List[Text] = []
  for i in 0..<SIZE
    parts = parts.append(item: \"ab\")
  const separator = \",\"
  var total = 0
  for i in 0..<CALLS
    total = total + parts.join(separator: separator).len
  @console.print(\"join {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("join {}", if b == 0 { 0 } else { (3 * b - 1) * calls }),
    counted: 1_000,
    timed: (20_000, 25),
};

const CONTAINS_TEXT: Row = Row {
    name: "contains_text",
    cite: "spec/22 §2 `contains_text`: O(b + m), linear in the worst case (§2 rule 8)",
    body: "  const t = long_text(\"a\", fill: \"a\", b: SIZE)
  const half = long_text(\"a\", fill: \"a\", b: SIZE / 2)
  const part = \"{half}b\"
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if t.contains_text(part: part) then 1 else 0)
  @console.print(\"contains_text {hits}\")
",
    bound: Bound::Linear,
    expected: |_, _| "contains_text 0".to_owned(),
    counted: 1_000,
    timed: (20_000, 60),
};

const FIND: Row = Row {
    name: "find",
    cite: "spec/22 §2 `find`: O(b + m), linear in the worst case (§2 rule 8)",
    body: "  const t = long_text(\"a\", fill: \"a\", b: SIZE)
  const half = long_text(\"a\", fill: \"a\", b: SIZE / 2)
  const part = \"{half}b\"
  var hits = 0
  for i in 0..<CALLS
    hits = hits + (if is_some(t.find(text: part)) then 1 else 0)
  @console.print(\"find {hits}\")
",
    bound: Bound::Linear,
    expected: |_, _| "find 0".to_owned(),
    counted: 1_000,
    timed: (20_000, 60),
};

const REPLACE: Row = Row {
    name: "replace",
    cite: "spec/22 §2 `replace`: O(b + m + result)",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  const pattern = \"x\"
  const by = \"yz\"
  var total = 0
  for i in 0..<CALLS
    total = total + t.replace(pattern: pattern, by: by).len
  @console.print(\"replace {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("replace {}", (2 * long(1, b) - 1) * calls),
    counted: 1_000,
    timed: (20_000, 16),
};

const TO_UPPER: Row = Row {
    name: "to_upper",
    cite: "spec/22 §2 `to_upper`: O(b)",
    body: "  const t = long_text(\"A\", fill: \"b\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.to_upper().len
  @console.print(\"to_upper {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("to_upper {}", long(1, b) * calls),
    counted: 1_000,
    timed: (20_000, 40),
};

const TO_LOWER: Row = Row {
    name: "to_lower",
    cite: "spec/22 §2 `to_lower`: O(b)",
    body: "  const t = long_text(\"a\", fill: \"B\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.to_lower().len
  @console.print(\"to_lower {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("to_lower {}", long(1, b) * calls),
    counted: 1_000,
    timed: (20_000, 40),
};

const CHARS: Row = Row {
    name: "chars",
    cite: "spec/22 §2 `chars`: O(b)",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.chars().len
  @console.print(\"chars {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("chars {}", long(1, b) * calls),
    counted: 1_000,
    timed: (20_000, 15),
};

const BYTES: Row = Row {
    name: "bytes",
    cite: "spec/22 §2 `bytes`: O(b)",
    body: "  const t = long_text(\"a\", fill: \"x\", b: SIZE)
  var total = 0
  for i in 0..<CALLS
    total = total + t.bytes().len
  @console.print(\"bytes {total}\")
",
    bound: Bound::Linear,
    expected: |b, calls| format!("bytes {}", long(1, b) * calls),
    counted: 1_000,
    timed: (20_000, 15),
};

const APPEND_IN_PLACE: Row = Row {
    name: "append_in_place",
    cite: "spec/22 §6 rule 2: an append in place, amortized O(1) per scalar value appended",
    body: "  var acc = \"\"
  for i in 0..<SIZE
    acc = \"{acc}x\"
  @console.print(\"append_in_place {acc.len}\")
",
    bound: Bound::Amortized,
    expected: |b, _| format!("append_in_place {b}"),
    counted: 1_000,
    timed: (100_000, 0),
};

// The counter checks of every pull request (ADR 0132 rule 17).

#[test]
fn text_reads_per_call_copy_nothing_that_grows_with_the_text_by_counters() {
    counters(
        &TEXT,
        "per_call",
        &[&LEN, &STARTS_WITH, &ENDS_WITH, &SLICE],
        Copies::Fixed,
    );
}

#[test]
fn text_passes_copy_nothing_that_grows_with_the_text_by_counters() {
    counters(
        &TEXT,
        "passes",
        &[
            &IS_DIGITS,
            &TRIM,
            &TRIM_START,
            &TRIM_END,
            &SPLIT,
            &JOIN,
            &CONTAINS_TEXT,
            &FIND,
            &REPLACE,
            &TO_UPPER,
            &TO_LOWER,
            &CHARS,
            &BYTES,
            &APPEND_IN_PLACE,
        ],
        Copies::Fixed,
    );
}

#[test]
fn reading_integers_copies_nothing_that_grows_with_the_digits_by_counters() {
    counters(&TEXT, "integers", &[&TO_INT, &PARSE_INT], Copies::Fixed);
}

// The space check of every pull request (ADR 0132 rule 20).

/// The size and the budget, in MiB, of the space check.
const SPACE_SIZE: usize = 100_000;
const SPACE_BUDGET: usize = 128;

#[test]
fn text_results_fit_a_budget_of_linear_space() {
    // `spec/22 §2`: each function takes O(result) space, and `spec/14 §5` gives `trim` O(b);
    // the append in place is amortized O(1) per byte (`spec/22 §6` rule 2). At SPACE_SIZE
    // bytes the rows below run within SPACE_BUDGET MiB, which the linear bound needs a part of
    // (between 16 and 32 MiB together in native code, between 8 and 16 in the interpreter,
    // measured 2026-12-10) and quadratic space (b^2 bytes) would pass many times over. The
    // control: `join` of SPACE_SIZE parts within 1 MiB stops with U6003 in both engines. The
    // rows whose space is O(1) (`is_digits`, `starts_with`, `ends_with`, `contains_text`,
    // `find`) cannot be told from O(b) extra space by a budget, since their input is itself
    // O(b): the next worse bound needs at most twice the stated one, not the factor of 4 that
    // rule 20 asks. Native `is_digits` copies its text (ADR 0132 rule 15, as `is_json_number`,
    // #2537), which no check here observes. `to_int` and `parse_int` read at most 4300 digits,
    // too few for a budget to separate.
    std_scaling::space(
        &TEXT,
        "linear",
        &[
            &TRIM,
            &TRIM_START,
            &TRIM_END,
            &SLICE,
            &SPLIT,
            &JOIN,
            &REPLACE,
            &TO_UPPER,
            &TO_LOWER,
            &CHARS,
            &BYTES,
            &APPEND_IN_PLACE,
        ],
        SPACE_SIZE,
        SPACE_BUDGET,
        &[&JOIN],
    );
}

#[test]
#[ignore = "finding: past the memory budget, the interpreter's split, chars and bytes abort the process (exit 134, a failed allocation) instead of stopping with U6003 (#3025, spec/11 §7)"]
fn finding_split_chars_and_bytes_past_the_budget_stop_with_u6003_in_both_engines() {
    // Measured 2026-12-10: each of the three alone at SPACE_SIZE bytes within 1 MiB, `una run`
    // printed "memory allocation of 80 bytes failed" (4,000,000 bytes for `bytes`) and exited
    // with 134; native code stopped with U6003.
    for row in [&SPLIT, &CHARS, &BYTES] {
        std_scaling::stops_at_the_budget(&TEXT, row.name, &[row], SPACE_SIZE, 1);
    }
}

// The timed checks of the nightly (ADR 0132 rules 18 and 19), one per row.

macro_rules! timed_rows {
    ($($test:ident: $row:ident,)*) => {
        $(
            #[test]
            #[ignore = "std timing scaling: run by the nightly release gates"]
            fn $test() {
                timed(&TEXT, &$row);
            }
        )*
    };
}

timed_rows! {
    text_len_takes_constant_cpu_time_per_call: LEN,
    starts_with_takes_cpu_time_whatever_the_text_size: STARTS_WITH,
    ends_with_takes_cpu_time_whatever_the_text_size: ENDS_WITH,
    slice_of_an_ascii_text_takes_cpu_time_whatever_the_text_size: SLICE,
    is_digits_takes_linear_cpu_time: IS_DIGITS,
    trim_takes_linear_cpu_time: TRIM,
    trim_start_takes_linear_cpu_time: TRIM_START,
    trim_end_takes_linear_cpu_time: TRIM_END,
    to_int_takes_linear_cpu_time: TO_INT,
    parse_int_takes_linear_cpu_time: PARSE_INT,
    split_takes_linear_cpu_time: SPLIT,
    join_takes_linear_cpu_time: JOIN,
    contains_text_takes_linear_cpu_time_in_the_worst_case: CONTAINS_TEXT,
    find_takes_linear_cpu_time_in_the_worst_case: FIND,
    replace_takes_linear_cpu_time: REPLACE,
    to_upper_takes_linear_cpu_time: TO_UPPER,
    to_lower_takes_linear_cpu_time: TO_LOWER,
    chars_takes_linear_cpu_time: CHARS,
    bytes_takes_linear_cpu_time: BYTES,
    an_append_in_place_takes_amortized_constant_cpu_time: APPEND_IN_PLACE,
}
