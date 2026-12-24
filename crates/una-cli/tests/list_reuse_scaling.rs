//! A list that one loop turn updates twice, with a control-flow join or an `edit` call between
//! the two updates, is updated in place in both engines (#3026, `spec/14 §1`, `spec/16 §4` rule
//! 7, ADR 0132 rules 16 and 17): the result of an `if` that carries `edit` state out, and the
//! result of an `edit` call, are tuples, and the list they hold once is held once by the binding
//! that unpacks it. Building `n` items that way is O(n) in total, O(1) amortized per update; a
//! copy per turn made it O(n^2).
//!
//! **Counters, the primary check** (rule 17). Each shape runs at 1,000 and 10,000 turns:
//! - native code: the debug runtime's note of the lists, maps and texts it copied;
//! - the interpreter: `una_interp::copies`, its debug counter of the same copies, on the thread
//!   that runs the program (#3290).
//!
//! Every program ends with a control that copies exactly one list, so a runtime that reports
//! no copies fails rather than passes (a release runtime prints no note, and a missing note is
//! never read as no copy). Each count must be exactly that one copy, at both sizes: before the
//! fix each grew by one per turn. A loop whose turns were already linear, followed by one
//! update of its list, copies nothing either: the loop's tuple is unpacked, so the update after
//! it no longer copies (#2982's native cause). A list swapped out of a map value or a list
//! element by hand grows in place too (#3302): `or_else` at the last use of its option takes the
//! list out of the option.
//! Each check reads only its own counter: other notes of the debug runtime are ignored, and a
//! leak or a use of a released value still fails the run's exit status (ADR 0107 §9).
//!
//! **Value semantics, the twins.** A list that another binding holds is still copied, and that
//! binding still sees the old value: the count grows with `n`, and the output says what the
//! other binding saw. The other holder is a binding, a record field, a map value or a closure
//! that captured the list. The output is the same in both engines.
//!
//! **No time is read** (ADR 0132 rules 17 and 18): a check of every pull request counts copies,
//! and a wall or processor time belongs to the quiet set of the nightly release gates. The
//! counts above pin the same O(n) claim deterministically: a copy per turn would show 1,001 and
//! 10,001 copies, not 1 and 1.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/interp_copies.rs"]
mod interp_copies;
#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::Command;

use native_build::{root, una};

/// The sizes of the counter checks: a small size and one ten times as large (ADR 0132 rule 17).
const SIZES: [usize; 2] = [1_000, 10_000];

/// The helpers of the shapes, before `main`.
const HELPERS: &str = "module main

--- A list and a count kept together.
pub kind Holder
  items: List[Int]
  count: Int

--- The card's first repro: an `if` that appends, then a guarded `set`.
add(edit items: List[Int], value: Int) -> Unit
=
  if value mod 3 != 0
    items = items.append(item: value)
  if items.len > 0
    edit items.set(index: 0, item: value)

--- Two empty lists, which only the result holds.
two_rows() -> List[List[Int]] = [[], []]

--- An `if` that appends, then an append.
add_twice(edit items: List[Int], value: Int) -> Unit
=
  if value mod 3 != 0
    items = items.append(item: value)
  items = items.append(item: value)

--- One append behind an `edit` parameter.
grow(edit items: List[Int], value: Int) -> Unit
=
  items = items.append(item: value)

--- One append of 0 behind an `edit` parameter: the `grow` of the trie review's repro.
grow_one(edit xs: List[Int]) -> Unit
=
  xs = xs.append(item: 0)

--- A `set`, then an `edit` call: the `set_then_grow` of the trie review's repro.
set_then_grow(edit xs: List[Int]) -> Unit
  requires xs.len > 0
=
  edit xs.set(index: 0, item: 1)
  grow_one(edit xs)

--- An `edit` call, then an append: the trie's nested `edit` calls.
place(edit items: List[Int], value: Int) -> Unit
=
  grow(edit items, value)
  items = items.append(item: value)
";

/// The body of `main` for `shape`, over `n` turns. A shape it does not know is a bug of the test,
/// so it panics.
#[allow(clippy::panic)]
fn main_body(shape: &str, n: usize) -> String {
    let body = match shape {
        // The card's variant A: the helper `add`, passed the list by `edit`.
        "if_then_set" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    add(edit items, value)\n  @console.print(\"{{items.len}}\")\n"
        ),
        // Variant E: the helper `add_twice`.
        "if_then_append" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    add_twice(edit items, value)\n  @console.print(\"{{items.len}}\")\n"
        ),
        // The card's repro, `if_then_if`: a list of `n` zeros, then two guarded `set`s of the
        // same item in each turn.
        "if_then_if" => format!(
            "  var xs: List[Int] = []\n  for i in 0..<{n}\n    xs = xs.append(item: 0)\n  for i in 0..<{n}\n    if 0 <= i and i < xs.len\n      edit xs.set(index: i, item: 1)\n    if 0 <= i and i < xs.len\n      edit xs.set(index: i, item: 2)\n  const last = xs.at(index: {n} - 1).or_else(default: 7)\n  @console.print(\"{{xs.len}} {{last}}\")\n"
        ),
        // The card's `when_twice`: two `set`s in one `when` arm, with no `if`.
        "when_twice" => format!(
            "  var xs: List[Int] = []\n  for i in 0..<{n}\n    xs = xs.append(item: 0)\n  for i in 0..<{n}\n    when xs.at(index: i)\n      is Some(x) ->\n        edit xs.set(index: i, item: x + 1)\n        edit xs.set(index: i, item: x + 2)\n      is None -> unit\n  const last = xs.at(index: {n} - 1).or_else(default: 7)\n  @console.print(\"{{xs.len}} {{last}}\")\n"
        ),
        // Variant F: variant A inlined in the loop, with no helper.
        "inlined" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    if value mod 3 != 0\n      items = items.append(item: value)\n    if items.len > 0\n      edit items.set(index: 0, item: value)\n  @console.print(\"{{items.len}}\")\n"
        ),
        // The third trigger: an `edit` call, then another update, behind nested `edit` calls.
        "edit_call_then_append" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    place(edit items, value)\n  @console.print(\"{{items.len}}\")\n"
        ),
        // The trie review's repro, `set_if_then_call`: a `set` inside an `if`, then the list
        // passed to an `edit` call.
        "set_if_then_call" => format!(
            "  var xs: List[Int] = [0]\n  for step in 0..<{n}\n    if 0 < xs.len\n      edit xs.set(index: 0, item: 1)\n    grow_one(edit xs)\n  @console.print(\"{{xs.len}}\")\n"
        ),
        // `helper_set_then_call`: the helper's body is an unconditional `set`, then an `edit`
        // call. The guard proves the helper's `requires`; the list never empties.
        "helper_set_then_call" => format!(
            "  var xs: List[Int] = [0]\n  for step in 0..<{n}\n    if 0 < xs.len\n      set_then_grow(edit xs)\n  @console.print(\"{{xs.len}}\")\n"
        ),
        // An `edit` call, then a `set`.
        "call_then_set" => format!(
            "  var xs: List[Int] = [0]\n  for step in 0..<{n}\n    grow_one(edit xs)\n    if 0 < xs.len\n      edit xs.set(index: 0, item: 1)\n  @console.print(\"{{xs.len}}\")\n"
        ),
        // An `edit` call, then another.
        "call_then_call" => format!(
            "  var xs: List[Int] = [0]\n  for step in 0..<{n}\n    grow_one(edit xs)\n    grow_one(edit xs)\n  @console.print(\"{{xs.len}}\")\n"
        ),
        // The twin of `if_then_set`: `kept` holds the list at each turn's start, so every turn
        // copies it, and `kept` keeps the previous turn's first item.
        "kept_each_turn" => format!(
            "  var items: List[Int] = []\n  var kept: List[Int] = []\n  for value in 1..{n}\n    kept = items\n    add(edit items, value)\n  const held = kept.at(index: 0).or_else(default: 0)\n  const latest = items.at(index: 0).or_else(default: 0)\n  @console.print(\"{{items.len}} {{kept.len}} {{held}} {{latest}}\")\n"
        ),
        // The twin of `inlined`: `before` holds the list between the two updates of a turn, so
        // the `set` copies it, and `before` keeps the previous turn's first item.
        "held_between" => format!(
            "  var items: List[Int] = []\n  var seen = 0\n  for value in 1..{n}\n    if value mod 3 != 0\n      items = items.append(item: value)\n    const before = items\n    if items.len > 0\n      edit items.set(index: 0, item: value)\n    seen = seen + before.at(index: 0).or_else(default: 0)\n  @console.print(\"{{items.len}} {{seen}}\")\n"
        ),
        // A loop left by `stop` after the updates of its turn, then an update after the loop
        // (#2982's shape): the loop's tuple is unpacked on the way out, and nothing leaks.
        "stopped_then_set" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    add(edit items, value)\n    stop when value == {n} - 1\n  if items.len > 0\n    edit items.set(index: 0, item: 0)\n  const first = items.at(index: 0).or_else(default: 7)\n  @console.print(\"{{items.len}} {{first}}\")\n"
        ),
        // A loop whose one update per turn is in place on `main` too, then one update after the
        // loop (#2982): its only copy was the `set` after the loop.
        "after_loop_set" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    items = items.append(item: value)\n  if items.len > 0\n    edit items.set(index: 0, item: 0)\n  const first = items.at(index: 0).or_else(default: 7)\n  @console.print(\"{{items.len}} {{first}}\")\n"
        ),
        // The same, with the loop left by `stop`.
        "after_stop_set" => format!(
            "  var items: List[Int] = []\n  for value in 1..{n}\n    items = items.append(item: value)\n    stop when value == {n} - 1\n  if items.len > 0\n    edit items.set(index: 0, item: 0)\n  const first = items.at(index: 0).or_else(default: 7)\n  @console.print(\"{{items.len}} {{first}}\")\n"
        ),
        // The twin of `if_then_set` through a record field: `box.items` holds the list at each
        // turn's start, and keeps the previous turn's first item.
        "kept_in_record" => format!(
            "  var items: List[Int] = []\n  var box = Holder(items: [], count: 0)\n  for value in 1..{n}\n    box = Holder(items: items, count: value)\n    add(edit items, value)\n  const held = box.items.at(index: 0).or_else(default: 0)\n  const latest = items.at(index: 0).or_else(default: 0)\n  @console.print(\"{{items.len}} {{box.items.len}} {{held}} {{latest}}\")\n"
        ),
        // The same through a map value.
        "kept_in_map" => format!(
            "  var items: List[Int] = []\n  var groups: Map[Int, List[Int]] = empty_map()\n  for value in 1..{n}\n    edit groups.set(key: 0, value: items)\n    add(edit items, value)\n  const kept = groups.get(key: 0).or_else(default: [])\n  const held = kept.at(index: 0).or_else(default: 0)\n  const latest = items.at(index: 0).or_else(default: 0)\n  @console.print(\"{{items.len}} {{kept.len}} {{held}} {{latest}}\")\n"
        ),
        // The same through a closure that captures the list, through a `const`, before the
        // turn's updates and reads it after them: it sees the turn's old first item, 0 at the
        // first turn, whose list is empty, and `value - 1` at each later one.
        "kept_in_closure" => format!(
            "  var items: List[Int] = []\n  var seen = 0\n  for value in 1..{n}\n    const snapshot = items\n    const peek = fn() -> snapshot.at(index: 0).or_else(default: 0)\n    add(edit items, value)\n    seen = seen + peek()\n  @console.print(\"{{items.len}} {{seen}}\")\n"
        ),
        // #3302: a list swapped out of a map value by hand: read it, empty the slot, append, and
        // put it back.
        "swap_out_of_map" => format!(
            "  var groups: Map[Int, List[Int]] = empty_map()\n  for value in 1..{n}\n    var group = groups.get(key: 0).or_else(default: [])\n    edit groups.set(key: 0, value: [])\n    group = group.append(item: value)\n    edit groups.set(key: 0, value: group)\n  const kept = groups.get(key: 0).or_else(default: [])\n  const last = kept.at(index: {n} - 1).or_else(default: 0)\n  @console.print(\"{{kept.len}} {{last}}\")\n"
        ),
        // The same out of an element of a list of lists, made by a helper or by a literal here:
        // the names that Core gives the literal's items live as long as `main`'s scope.
        "swap_out_of_list" | "swap_out_of_literal" => {
            let rows = if shape == "swap_out_of_list" {
                "two_rows()"
            } else {
                "[[], []]"
            };
            format!(
                "  var rows: List[List[Int]] = {rows}\n  for value in 1..{n}\n    var row = rows.at(index: 1).or_else(default: [])\n    if 1 < rows.len\n      edit rows.set(index: 1, item: [])\n    row = row.append(item: value)\n    if 1 < rows.len\n      edit rows.set(index: 1, item: row)\n  const kept = rows.at(index: 1).or_else(default: [])\n  const last = kept.at(index: {n} - 1).or_else(default: 0)\n  @console.print(\"{{kept.len}} {{last}}\")\n"
            )
        }
        // The same at a new key in each turn, where the default is the list that grows.
        "swap_default" => format!(
            "  var groups: Map[Int, List[Int]] = empty_map()\n  for value in 1..{n}\n    var group = groups.get(key: value).or_else(default: [])\n    group = group.append(item: value)\n    edit groups.set(key: value, value: group)\n  const kept = groups.get(key: {n}).or_else(default: [])\n  const last = kept.at(index: 0).or_else(default: 0)\n  @console.print(\"{{groups.len}} {{last}}\")\n"
        ),
        // The twin of `swap_out_of_map`: `found`, the option, is read again after the append, so
        // it still holds the list, which every turn after the first copies.
        "swap_option_kept" => format!(
            "  var groups: Map[Int, List[Int]] = empty_map()\n  var seen = 0\n  for value in 1..{n}\n    const found = groups.get(key: 0)\n    var group = found.or_else(default: [])\n    edit groups.set(key: 0, value: [])\n    group = group.append(item: value)\n    edit groups.set(key: 0, value: group)\n    const before = found.or_else(default: [])\n    seen = seen + before.len\n  const kept = groups.get(key: 0).or_else(default: [])\n  @console.print(\"{{kept.len}} {{seen}}\")\n"
        ),
        // The twin whose slot keeps the list: the map holds it at the append.
        "swap_slot_kept" => format!(
            "  var groups: Map[Int, List[Int]] = empty_map()\n  var seen = 0\n  for value in 1..{n}\n    var group = groups.get(key: 0).or_else(default: [])\n    group = group.append(item: value)\n    const before = groups.get(key: 0).or_else(default: [])\n    seen = seen + before.len\n    edit groups.set(key: 0, value: group)\n  const kept = groups.get(key: 0).or_else(default: [])\n  @console.print(\"{{kept.len}} {{seen}}\")\n"
        ),
        other => panic!("no shape {other}"),
    };
    format!("{HELPERS}\npub main() -> Unit\n  uses @console: Console[print]\n=\n{body}{CONTROL}")
}

/// The positive control that ends every program: it copies exactly one list, which
/// `witness_kept` holds when `witness` grows. A count of no copy is then a count of 1, the control's, so a
/// runtime that reports no copies (a release one prints no note) fails the check rather than
/// passing it: a missing note is never read as no copy (the lesson of #3274).
const CONTROL: &str = "  var witness: List[Int] = [0]\n  const witness_kept = witness\n  witness = witness.append(item: 1)\n  @console.print(\"control {witness_kept.len} {witness.len}\")\n";

/// What [`CONTROL`] prints.
const CONTROL_OUTPUT: &str = "control 1 2";

/// How many of `1..n` are not multiples of 3: the appends of `add`.
fn not_thirds(n: usize) -> usize {
    n - n / 3
}

/// The line `main` prints for `shape` over `n` turns, from the program's text.
/// A shape it does not know is a bug of the test, so it panics.
#[allow(clippy::panic)]
fn expected(shape: &str, n: usize) -> String {
    match shape {
        "if_then_set" | "inlined" => not_thirds(n).to_string(),
        "if_then_if" | "when_twice" => format!("{n} 2"),
        "if_then_append" => (not_thirds(n) + n).to_string(),
        "edit_call_then_append" => (2 * n).to_string(),
        "set_if_then_call" | "helper_set_then_call" | "call_then_set" => (n + 1).to_string(),
        "call_then_call" => (2 * n + 1).to_string(),
        // `kept` is the list before the last turn, whose `set` wrote `n - 1` at index 0; the
        // last turn's `set` wrote `n` on a copy.
        "kept_each_turn" => format!("{} {} {} {}", not_thirds(n), not_thirds(n - 1), n - 1, n),
        // `before` holds item 0 as the previous turn's `set` left it: 1 at the first turn,
        // which appended 1, and `value - 1` at each later one, so the sum is 1 + (n - 1) n / 2.
        // Were the `set` seen through `before`, it would be n (n + 1) / 2.
        "held_between" => format!("{} {}", not_thirds(n), 1 + (n - 1) * n / 2),
        // The loop stops after the turn `n - 1`.
        "stopped_then_set" => format!("{} 0", not_thirds(n - 1)),
        "after_loop_set" => format!("{n} 0"),
        "after_stop_set" => format!("{} 0", n - 1),
        "kept_in_record" | "kept_in_map" => {
            format!("{} {} {} {}", not_thirds(n), not_thirds(n - 1), n - 1, n)
        }
        "swap_out_of_map" | "swap_out_of_list" | "swap_out_of_literal" | "swap_default" => {
            format!("{n} {n}")
        }
        // `before` is the list before the turn's append: `value - 1` items.
        "swap_option_kept" | "swap_slot_kept" => format!("{n} {}", (n - 1) * n / 2),
        // The sum of `value - 1` over the turns 2 to n.
        "kept_in_closure" => format!("{} {}", not_thirds(n), (n - 1) * n / 2),
        other => panic!("no shape {other}"),
    }
}

/// Writes the package of `source` in `dir`, of edition 0.5, granted `console`, with the lock of
/// a conformance case (ADR 0122).
fn package(dir: &Path, source: &str) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita scaling\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/syntax/long_running_words_in_0_4/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), source).unwrap();
}

/// The directory of `shape` at `n` turns, for `engine`.
fn dir_of(engine: &str, shape: &str, n: usize) -> PathBuf {
    std::env::temp_dir().join(format!(
        "una-list-reuse-{}-{engine}-{shape}-{n}",
        std::process::id()
    ))
}

/// The executable of `shape` at `n` turns, built by `una build`.
fn built(shape: &str, n: usize) -> (PathBuf, PathBuf) {
    let dir = dir_of("native", shape, n);
    package(&dir, &main_body(shape, n));
    let output = una(&dir, &["build", "."]);
    assert_eq!(output.status.code(), Some(0), "{shape} {n}: {output:?}");
    let exe = dir.join("target/una/scaling");
    (dir, exe)
}

/// The copies the debug runtime reports on `stderr`, 0 when it reports none. Its other notes,
/// such as the records and variants it made anew, are not this check's and are ignored; a line
/// that is not a note, such as a leak or a use of a released value, fails the check, as the
/// exit status the caller asserts does (ADR 0107 §9).
fn native_copies(shape: &str, stderr: &str) -> usize {
    let mut copies = 0;
    for line in stderr.lines() {
        if let Some(count) =
            line.strip_prefix("note: una-rt (debug build): lists, maps and texts copied: ")
        {
            copies = count.trim().parse().unwrap();
        } else {
            assert!(
                line.starts_with("note: "),
                "{shape}: the run reported more than notes: {stderr}"
            );
        }
    }
    copies
}

/// The copies of a native run of `shape` at `n` turns, after its output is checked.
fn native_run(shape: &str, n: usize) -> usize {
    let (dir, exe) = built(shape, n);
    let output = Command::new(&exe).current_dir(&dir).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{shape} {n}: {output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{}\n{CONTROL_OUTPUT}\n", expected(shape, n)),
        "{shape} {n}"
    );
    let copies = native_copies(shape, &String::from_utf8_lossy(&output.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    copies
}

/// The copies the interpreter makes in a run of `shape` at `n` turns, after its output is
/// checked.
fn interpreted_run(shape: &str, n: usize) -> usize {
    let dir = dir_of("interp", shape, n);
    package(&dir, &main_body(shape, n));
    let (copies, printed) = interp_copies::run(&dir);
    assert_eq!(
        printed,
        format!("{}\n{CONTROL_OUTPUT}\n", expected(shape, n)),
        "{shape} {n}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    copies
}

/// Asserts that `shape` copies no list at all, at either size, in both engines: the one copy
/// counted is the control's. Before #3026, a shape that updates its list twice in a turn
/// copied it about once per turn in both engines (1,001 and 10,001 copies at the two sizes,
/// the control's included), and a shape that updates its list once after a loop copied it once
/// natively (2 copies).
fn copies_no_list(shape: &str) {
    for n in SIZES {
        assert_eq!(
            native_run(shape, n),
            1,
            "{shape} {n}: native copies, the control's one included"
        );
        assert_eq!(
            interpreted_run(shape, n),
            1,
            "{shape} {n}: interpreter copies, the control's one included"
        );
    }
}

/// Asserts that `shape`, whose list another binding holds at each turn, copies it at least
/// `turns(n)` times at each size, in both engines: no update is in place under another name.
fn copies_once_per_turn(shape: &str, turns: impl Fn(usize) -> usize) {
    for n in SIZES {
        let native = native_run(shape, n);
        assert!(
            native >= turns(n),
            "{shape} {n}: native code copied {native} lists, under one per turn"
        );
        let interpreted = interpreted_run(shape, n);
        assert!(
            interpreted >= turns(n),
            "{shape} {n}: the interpreter copied {interpreted} lists, under one per turn"
        );
    }
}

#[test]
fn an_if_that_appends_then_a_set_copies_no_list_in_either_engine() {
    copies_no_list("if_then_set");
}

#[test]
fn the_cards_two_guarded_sets_in_a_turn_copy_no_list_in_either_engine() {
    copies_no_list("if_then_if");
}

#[test]
fn two_sets_in_one_when_arm_copy_no_list_in_either_engine() {
    copies_no_list("when_twice");
}

#[test]
fn an_if_that_appends_then_an_append_copies_no_list_in_either_engine() {
    copies_no_list("if_then_append");
}

#[test]
fn an_if_that_appends_then_a_set_inlined_in_the_loop_copies_no_list_in_either_engine() {
    copies_no_list("inlined");
}

#[test]
fn an_edit_call_then_an_append_copies_no_list_in_either_engine() {
    copies_no_list("edit_call_then_append");
}

#[test]
fn a_set_in_an_if_then_an_edit_call_copies_no_list_in_either_engine() {
    copies_no_list("set_if_then_call");
}

#[test]
fn a_helper_that_sets_then_passes_the_list_on_copies_no_list_in_either_engine() {
    copies_no_list("helper_set_then_call");
}

#[test]
fn an_edit_call_then_a_set_copies_no_list_in_either_engine() {
    copies_no_list("call_then_set");
}

#[test]
fn two_edit_calls_in_a_turn_copy_no_list_in_either_engine() {
    copies_no_list("call_then_call");
}

#[test]
fn a_loop_left_by_stop_then_a_set_copies_no_list_and_leaks_nothing() {
    copies_no_list("stopped_then_set");
}

#[test]
fn an_update_after_a_loop_that_updated_the_list_copies_no_list_in_either_engine() {
    // #2982: on `main`, native code copies the list once here, at the `set` after the loop,
    // which borrowed it from the loop's tuple; the interpreter already gave the tuple up.
    copies_no_list("after_loop_set");
}

#[test]
fn an_update_after_a_loop_left_by_stop_copies_no_list_in_either_engine() {
    copies_no_list("after_stop_set");
}

#[test]
fn a_list_kept_in_a_record_field_at_each_turn_is_copied_and_keeps_its_value() {
    copies_once_per_turn("kept_in_record", |n| n - 2);
}

#[test]
fn a_list_kept_as_a_map_value_at_each_turn_is_copied_and_keeps_its_value() {
    copies_once_per_turn("kept_in_map", |n| n - 2);
}

#[test]
fn a_list_captured_by_a_closure_at_each_turn_is_copied_and_keeps_its_value() {
    copies_once_per_turn("kept_in_closure", |n| n - 2);
}

#[test]
fn a_list_kept_by_another_binding_at_each_turn_is_copied_and_keeps_its_value() {
    // Every turn but the first, whose list is empty, updates a list that `kept` holds.
    copies_once_per_turn("kept_each_turn", |n| n - 2);
}

#[test]
fn a_list_held_between_two_updates_of_a_turn_is_copied_and_keeps_its_value() {
    // Every turn's `set` updates a list that `before` holds.
    copies_once_per_turn("held_between", |n| n - 1);
}

#[test]
fn a_list_swapped_out_of_a_map_value_copies_no_list_in_either_engine_3302() {
    copies_no_list("swap_out_of_map");
}

#[test]
fn a_list_swapped_out_of_a_list_element_copies_no_list_in_either_engine_3302() {
    copies_no_list("swap_out_of_list");
}

/// One copy, of the empty list in the first turn, at every size, and none in a later turn. Core
/// names each item of a list literal before the list takes it (`let t = [] in [.., t]`), and
/// that name holds the item to the end of its scope, here `main`'s: so the first list swapped
/// out has a second holder. The turn puts a list back that no name holds.
/// `swap_out_of_list` is the same program with its literal in a helper, whose names end before
/// the loop: it makes no copy, so the literal's name is what makes this one.
#[test]
fn a_list_swapped_out_of_a_list_literal_is_copied_in_the_first_turn_alone_3302() {
    for n in SIZES {
        let with_control = 2;
        assert_eq!(
            native_run("swap_out_of_literal", n),
            with_control,
            "{n}: native copies, the first turn's and the control's"
        );
        assert_eq!(
            interpreted_run("swap_out_of_literal", n),
            with_control,
            "{n}: interpreter copies, the first turn's and the control's"
        );
    }
}

#[test]
fn a_default_that_grows_copies_no_list_in_either_engine_3302() {
    copies_no_list("swap_default");
}

/// Asserts that `shape`, a control whose list another value still holds at each append, makes
/// `native(n)` native copies at each size, the control's one included, and at least one per
/// turn after the first in the interpreter: `or_else` takes nothing out of an option or a slot
/// that is read again. Before #3302 `swap_slot_kept` made one native copy more, of the default
/// in its first turn; the count of `swap_option_kept` is unchanged.
fn keeps_its_copies(shape: &str, native: impl Fn(usize) -> usize) {
    for n in SIZES {
        assert_eq!(
            native_run(shape, n),
            native(n),
            "{shape} {n}: native copies"
        );
        let interpreted = interpreted_run(shape, n);
        assert!(
            interpreted >= n,
            "{shape} {n}: the interpreter copied {interpreted} lists, the control's one included"
        );
    }
}

/// A copy per turn, the first included: `found` keeps the call from taking the default over.
#[test]
fn a_list_whose_option_is_read_again_is_copied_and_keeps_its_value_3302() {
    keeps_its_copies("swap_option_kept", |n| n + 1);
}

/// A copy per turn after the first, which has no list in the slot and takes the default over.
#[test]
fn a_list_that_its_map_slot_still_holds_is_copied_and_keeps_its_value_3302() {
    keeps_its_copies("swap_slot_kept", |n| n);
}
