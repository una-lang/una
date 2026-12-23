//! Scaling tests for the methods of maps (#1346): the bounds of `spec/21 §2` and of the rows
//! `Map.*` and `empty_map` of `spec/14 §5`, by the method of ADR 0132 rules 16 to 22.
//!
//! Each test runs its program at growing sizes in both engines, `una run` for the interpreter
//! and an executable of `una build` for native code (the build untimed), checks the program's
//! output against a model of it in Rust, and cites its spec row.
//!
//! - Counted (rule 17), in every pull request: the debug runtime's copies of lists, maps and
//!   texts (`values::copies`, printed by a debug executable), at 1,000 and 10,000 entries. An
//!   update of a map held once, or given up at the call, copies nothing; an update of a map
//!   another binding holds copies it once. A copy per call would show `n` copies, ten times as
//!   many at the larger size. The interpreter's copies are read from its own debug counter
//!   (`una_interp::copies`, #3290), in a run inside the test's process, and held to the same
//!   counts.
//! - Timed (rule 18), in the nightly release gates only: the processor time of each run
//!   (`cpu::cpu_output`), the fixed cost measured at a tiny size subtracted, judged by
//!   `timing::assert_growth` against the thresholds of rule 19.
//!
//! Inputs come from a fixed linear congruential sequence (rule 21), so every run is the same.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/cpu.rs"]
mod cpu;
#[path = "common/interp_copies.rs"]
mod interp_copies;
#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;
#[path = "common/timing.rs"]
mod timing;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use native_build::{root, una};

/// Writes `line` to standard error, which the test harness does not capture, so that the
/// gate's log keeps each measurement.
fn note(line: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{line}");
}

/// The engine a program runs in.
#[derive(Clone, Copy, Debug)]
enum Engine {
    /// `una run`.
    Interpreter,
    /// `una build`, then the executable.
    Native,
}

const ENGINES: [Engine; 2] = [Engine::Interpreter, Engine::Native];

/// A package of edition 0.5 named `name`, whose one module `main` is `source`, granted
/// `console`, in a fresh directory of this test binary; for native code, built (untimed).
fn prepared(name: &str, source: &str, engine: Engine) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("std_maps_scaling")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n"
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/map_update_initial_empty/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), source).unwrap();
    if let Engine::Native = engine {
        let built = una(&dir, &["build", "."]);
        assert_eq!(built.status.code(), Some(0), "{built:?}");
    }
    dir
}

/// The command that runs the package `name` in `dir` in `engine`.
fn command(dir: &Path, name: &str, engine: Engine) -> Command {
    let mut command = match engine {
        Engine::Interpreter => {
            native_build::runtime();
            let mut command = Command::new(pinned_una::una_with_runtime());
            command
                .env("HOME", env!("CARGO_TARGET_TMPDIR"))
                .env_remove("UNA_PROOF_KEY")
                .env("NO_COLOR", "1")
                .args(["run", "."]);
            command
        }
        Engine::Native => Command::new(dir.join("target/una").join(name)),
    };
    command.current_dir(dir);
    command
}

/// The copies of lists, maps and texts that a debug executable reports on its standard error,
/// 0 when it reports none; every other line of its standard error fails the test.
fn copies(output: &Output) -> usize {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut copies = 0;
    for line in stderr.lines() {
        if let Some(count) =
            line.strip_prefix("note: una-rt (debug build): lists, maps and texts copied: ")
        {
            copies = count.parse().unwrap();
        } else {
            assert!(
                line.starts_with("note: una-rt (debug build): "),
                "unexpected standard error: {stderr}"
            );
        }
    }
    copies
}

/// Runs `source_of(n)` at each of `sizes` natively, checks its output against `expected(n)`,
/// and returns the copies each run reports.
fn native_copies(
    name: &str,
    sizes: &[usize],
    source_of: impl Fn(usize) -> String,
    expected: impl Fn(usize) -> String,
) -> Vec<usize> {
    sizes
        .iter()
        .map(|&n| {
            let package = format!("{name}_{n}");
            let dir = prepared(&package, &source_of(n), Engine::Native);
            let output = command(&dir, &package, Engine::Native).output().unwrap();
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), expected(n));
            let count = copies(&output);
            let _ = std::fs::remove_dir_all(&dir);
            count
        })
        .collect()
}

/// The positive control of a count of no copy: statements that copy exactly one map, which
/// [`controlled`] appends to a program. A run whose copies are counted as 1 then copied nothing
/// else, and a runtime that reports no copies (a release one, which prints no note) gives 0 and
/// fails, so a missing note is never read as no copy (the lesson of #3274).
const CONTROL: &str = "  var witness: Map[Int, Int] = empty_map()\n  edit witness.set(key: 0, value: 0)\n  const witness_kept = witness\n  edit witness.set(key: 1, value: 1)\n  @console.print(\"control {witness_kept.len} {witness.len}\")\n";

/// What [`CONTROL`] prints.
const CONTROL_OUTPUT: &str = "control 1 2\n";

/// `source` with [`CONTROL`] at the end of `main`, its last function.
fn controlled(source: String) -> String {
    format!("{source}{CONTROL}")
}

/// `output` with what [`CONTROL`] prints after it.
fn controlled_output(output: String) -> String {
    format!("{output}{CONTROL_OUTPUT}")
}

/// Runs `source_of(n)` at each of `sizes` in the interpreter, checks its output against
/// `expected(n)`, and returns the copies its debug counter saw in each run.
fn interpreter_copies(
    name: &str,
    sizes: &[usize],
    source_of: impl Fn(usize) -> String,
    expected: impl Fn(usize) -> String,
) -> Vec<usize> {
    sizes
        .iter()
        .map(|&n| {
            let package = format!("{name}_interp_{n}");
            let dir = prepared(&package, &source_of(n), Engine::Interpreter);
            let (count, printed) = interp_copies::run(&dir);
            assert_eq!(printed, expected(n), "{name} {n}: the interpreter");
            let _ = std::fs::remove_dir_all(&dir);
            count
        })
        .collect()
}

/// Asserts, in both engines, that the processor time of `source_of(n)` grows within `bound`
/// from each of `sizes` to the next, past the fixed cost of a run at `tiny`, and that every
/// run prints `expected(n)` (ADR 0132 rules 18 and 19).
fn assert_time_growth(
    name: &str,
    what: &str,
    tiny: usize,
    sizes: &[usize],
    bound: f64,
    source_of: impl Fn(usize) -> String,
    expected: impl Fn(usize) -> String,
) {
    for engine in ENGINES {
        let all: Vec<usize> = std::iter::once(tiny).chain(sizes.iter().copied()).collect();
        let dirs: BTreeMap<usize, (PathBuf, String)> = all
            .iter()
            .map(|&n| {
                let package = format!("{name}_{engine:?}_{n}").to_lowercase();
                (n, (prepared(&package, &source_of(n), engine), package))
            })
            .collect();
        let measure = |n: usize| {
            let (dir, package) = &dirs[&n];
            let (output, seconds) = cpu::cpu_output(&command(dir, package, engine));
            assert_eq!(output.status.code(), Some(0), "{engine:?}: {output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                expected(n),
                "{engine:?}"
            );
            note(&format!("{what} ({engine:?}): size {n}: {seconds:.3} s"));
            seconds
        };
        let fixed = timing::best_of_three(|| measure(tiny));
        timing::assert_growth(
            &format!("{what} ({engine:?})"),
            sizes,
            fixed,
            timing::FLOOR,
            bound,
            measure,
        );
        for (dir, _) in dirs.values() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// The next value of the linear congruential sequence that every program here draws from.
fn next(seed: i64) -> i64 {
    (seed * 1_103_515_245 + 12_345) % 2_147_483_648
}

/// The sequence in Una, the same as [`next`].
const NEXT: &str = "next(seed: Int) -> Int = (seed * 1103515245 + 12345) mod 2147483648\n";

/// The `n` keys a program sets, each in `0..4n`, drawn from the sequence from seed 12345.
fn seeded_keys(n: usize) -> Vec<i64> {
    let mut seed = 12_345;
    (0..n)
        .map(|_| {
            seed = next(seed);
            seed % (4 * n as i64)
        })
        .collect()
}

/// The map that setting `keys[i]` to `i`, in order, leaves.
fn model(keys: &[i64]) -> BTreeMap<i64, i64> {
    keys.iter()
        .enumerate()
        .map(|(i, &k)| (k, i as i64))
        .fold(BTreeMap::new(), |mut m, (k, v)| {
            m.insert(k, v);
            m
        })
}

/// `spec/21 §2` rows `set`, `has`, `get`, `update`, `remove` and `m.len`, on a map held once:
/// `n` seeded `set`s, `has` and `get` of every key in `0..4n`, `update` of each key in `0..n`
/// (one call of `change` each), then `remove` of every key in `0..4n`. The program counts the
/// calls of `change` by what they add: each adds 1.
fn held_once(n: usize) -> String {
    format!(
        "module main\n\n{NEXT}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const n = {n}\n  var m: Map[Int, Int] = empty_map()\n  var seed = 12345\n  for i in 0..<n\n    seed = next(seed)\n    edit m.set(key: seed mod (4 * n), value: i)\n  var found = 0\n  var total = 0\n  for i in 0..<(4 * n)\n    if m.has(key: i)\n      found = found + 1\n    total = total + m.get(key: i).or_else(default: 0)\n  const before = m.values().sum()\n  for i in 0..<n\n    edit m.update(key: i, initial: 0, change: fn(v) -> v + 1)\n  const calls = m.values().sum() - before\n  const size = m.len\n  for i in 0..<(4 * n)\n    edit m.remove(key: i)\n  @console.print(\"{{found}} {{total}} {{calls}} {{size}} {{m.len}}\")\n"
    )
}

/// What [`held_once`] prints.
fn held_once_output(n: usize) -> String {
    let m = model(&seeded_keys(n));
    let total: i64 = m.values().sum();
    let size = m.len() + (0..n as i64).filter(|k| !m.contains_key(k)).count();
    format!("{} {total} {n} {size} 0\n", m.len())
}

/// `spec/21 §2` rows `with` and `without`, on a map given up at each call: `n` seeded `with`s,
/// `has` of every key in `0..4n`, then `without` of every key in `0..4n`.
fn given_up(n: usize) -> String {
    format!(
        "module main\n\n{NEXT}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const n = {n}\n  var m: Map[Int, Int] = empty_map()\n  var seed = 12345\n  for i in 0..<n\n    seed = next(seed)\n    m = m.with(key: seed mod (4 * n), value: i)\n  var found = 0\n  for i in 0..<(4 * n)\n    if m.has(key: i)\n      found = found + 1\n  const size = m.len\n  for i in 0..<(4 * n)\n    m = m.without(key: i)\n  @console.print(\"{{found}} {{size}} {{m.len}}\")\n"
    )
}

/// What [`given_up`] prints.
fn given_up_output(n: usize) -> String {
    let size = model(&seeded_keys(n)).len();
    format!("{size} {size} 0\n")
}

/// How many times [`shared`] updates a map another binding holds, for each of `set`,
/// `remove`, `with` and `without`.
const SHARED_CALLS: usize = 8;

/// `spec/21 §2` rows `set`, `remove`, `with` and `without` on a map another binding holds: a
/// map of `n` seeded keys, then [`SHARED_CALLS`] calls of each while `kept` holds the map, each
/// of which copies it first. The map is held once between the rounds, so nothing else copies.
fn shared(n: usize) -> String {
    format!(
        "module main\n\n{NEXT}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const n = {n}\n  var m: Map[Int, Int] = empty_map()\n  var seed = 12345\n  for i in 0..<n\n    seed = next(seed)\n    edit m.set(key: seed mod (4 * n), value: i)\n  var seen = 0\n  for i in 0..<{SHARED_CALLS}\n    const kept = m\n    edit m.set(key: 4 * n + i, value: i)\n    seen = seen + kept.len\n  for i in 0..<{SHARED_CALLS}\n    const kept = m\n    edit m.remove(key: 4 * n + i)\n    seen = seen + kept.len\n  for i in 0..<{SHARED_CALLS}\n    const grown = m.with(key: 4 * n + i, value: i)\n    seen = seen + grown.len - m.len\n  for i in 0..<{SHARED_CALLS}\n    const shrunk = m.without(key: i)\n    seen = seen + m.len - shrunk.len\n  @console.print(\"{{seen}} {{m.len}}\")\n"
    )
}

/// How many of the keys that [`shared`] takes out with `without` its map of `n` keys holds.
fn shared_held(n: usize) -> usize {
    let m = model(&seeded_keys(n));
    (0..SHARED_CALLS as i64)
        .filter(|k| m.contains_key(k))
        .count()
}

/// What [`shared`] prints.
fn shared_output(n: usize) -> String {
    let m = model(&seeded_keys(n));
    let size = m.len();
    // Each `set` round sees the size before its key goes in; each `remove` round the size
    // with its key in; `with` adds one entry each; `without` removes the keys of `0..8` that
    // the map holds.
    let sets: usize = (0..SHARED_CALLS).map(|i| size + i).sum();
    let removes: usize = (0..SHARED_CALLS).map(|i| size + SHARED_CALLS - i).sum();
    let held = shared_held(n);
    format!("{} {size}\n", sets + removes + SHARED_CALLS + held)
}

/// `spec/21 §2` rows `keys`, `values` and `entries`: a map of `n` seeded keys, then 20 rounds
/// of each, every list summed.
fn listings(n: usize) -> String {
    format!(
        "module main\n\n{NEXT}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const n = {n}\n  var m: Map[Int, Int] = empty_map()\n  var seed = 12345\n  for i in 0..<n\n    seed = next(seed)\n    edit m.set(key: seed mod (4 * n), value: i)\n  var total = 0\n  for round in 0..<20\n    total = total + m.keys().sum() + m.values().sum()\n    for e in m.entries()\n      total = total + e.key - e.value\n  @console.print(\"{{total}} {{m.len}}\")\n"
    )
}

/// What [`listings`] prints.
fn listings_output(n: usize) -> String {
    let m = model(&seeded_keys(n));
    let total: i64 = 20 * m.iter().map(|(k, v)| k + v + k - v).sum::<i64>();
    format!("{total} {}\n", m.len())
}

/// How many calls of `empty_map` and `m.len` [`constant`] makes.
const CONSTANT_CALLS: usize = 200_000;

/// `spec/21 §2` rows `empty_map` and `m.len`: a map of `n` seeded keys, then `calls` rounds of
/// `empty_map()` and `m.len`.
fn constant(n: usize, calls: usize) -> String {
    format!(
        "module main\n\n{NEXT}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const n = {n}\n  var m: Map[Int, Int] = empty_map()\n  var seed = 12345\n  for i in 0..<n\n    seed = next(seed)\n    edit m.set(key: seed mod (4 * n), value: i)\n  var total = 0\n  for i in 0..<{calls}\n    const e: Map[Int, Int] = empty_map()\n    total = total + m.len + e.len\n  @console.print(\"{{total}}\")\n"
    )
}

/// What [`constant`] prints.
fn constant_output(n: usize, calls: usize) -> String {
    format!("{}\n", calls * model(&seeded_keys(n)).len())
}

/// `spec/21 §2` rows `set`, `has` and `get` with text keys of about `length` bytes: 1,000
/// keys, each a padding of `length` bytes, then `-` and a number of the sequence, so that
/// every comparison of two keys reads the whole padding; set once, then 20 rounds of `has` and
/// `get` of every key, looked up by a text built apart from the stored one, so no comparison
/// can stop at the identity of the two texts.
fn text_keys(length: usize) -> String {
    format!(
        "module main\n\n{NEXT}\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const pad_char = \"x\"\n  var pads: List[Text] = []\n  for i in 0..<{length}\n    pads = pads.append(item: pad_char)\n  const nothing = \"\"\n  const pad = pads.join(separator: nothing)\n  var keys: List[Text] = []\n  var probes: List[Text] = []\n  var seed = 12345\n  for i in 0..<1000\n    seed = next(seed)\n    keys = keys.append(item: \"{{pad}}-{{seed}}\")\n    probes = probes.append(item: \"{{pad}}-{{seed}}\")\n  var m: Map[Text, Int] = empty_map()\n  var i = 0\n  for k in keys\n    edit m.set(key: k, value: i)\n    i = i + 1\n  var found = 0\n  var total = 0\n  for round in 0..<20\n    for k in probes\n      if m.has(key: k)\n        found = found + 1\n      total = total + m.get(key: k).or_else(default: 0)\n  @console.print(\"{{found}} {{total}} {{m.len}}\")\n"
    )
}

/// What [`text_keys`] prints, whatever the length: the map of the 1,000 numbers of the
/// sequence, each set to its index.
fn text_keys_output(_length: usize) -> String {
    let mut seed = 12_345;
    let numbers: Vec<i64> = (0..1_000)
        .map(|_| {
            seed = next(seed);
            seed
        })
        .collect();
    let m = model(&numbers);
    let total: i64 = numbers.iter().map(|k| m[k]).sum();
    format!("{} {} {}\n", 20 * numbers.len(), 20 * total, m.len())
}

#[test]
fn held_once_set_remove_and_update_copy_no_map_at_any_size() {
    // `spec/21 §2` and `spec/14 §5` rows `Map.set`, `Map.remove` and `Map.update`: O(log n)
    // comparisons, in place, when the map is held once (ADR 0069, ADR 0072); `Map.has`,
    // `Map.get` and `Map.len` read it. Counted (ADR 0132 rule 17): the copies do not grow
    // with the map, 1,000 entries or 10,000, where a copy per update would make 10,000 and
    // more. The update after each of the two loops that update the map copies nothing either
    // (#2982): the one copy counted is [`CONTROL`]'s. `update` calls `change` exactly once per
    // call: the program counts the calls by what they add.
    let sizes = [1_000, 10_000];
    let counts = native_copies(
        "held_once",
        &sizes,
        |n| controlled(held_once(n)),
        |n| controlled_output(held_once_output(n)),
    );
    assert_eq!(
        counts,
        [1, 1],
        "copies at {sizes:?}, the control's one included"
    );
    timing::assert_count_growth("held-once copies", &sizes, &counts, 0.1);
    let counts = interpreter_copies(
        "held_once",
        &sizes,
        |n| controlled(held_once(n)),
        |n| controlled_output(held_once_output(n)),
    );
    assert_eq!(
        counts,
        [1, 1],
        "the interpreter's copies at {sizes:?}, the control's one included"
    );
}

#[test]
fn given_up_with_and_without_copy_no_map_at_any_size() {
    // `spec/21 §2` and `spec/14 §5` rows `Map.with` and `Map.without`: O(log n) comparisons
    // when the map is given up at the call, its last use (ADR 0072). Counted (rule 17): the
    // copies do not grow with the map. The first `without` after the loop of `with`s copies
    // nothing either (#2982): the one copy counted is [`CONTROL`]'s.
    let sizes = [1_000, 10_000];
    let counts = native_copies(
        "given_up",
        &sizes,
        |n| controlled(given_up(n)),
        |n| controlled_output(given_up_output(n)),
    );
    assert_eq!(
        counts,
        [1, 1],
        "copies at {sizes:?}, the control's one included"
    );
    timing::assert_count_growth("given-up copies", &sizes, &counts, 0.1);
    let counts = interpreter_copies(
        "given_up",
        &sizes,
        |n| controlled(given_up(n)),
        |n| controlled_output(given_up_output(n)),
    );
    assert_eq!(
        counts,
        [1, 1],
        "the interpreter's copies at {sizes:?}, the control's one included"
    );
}

#[test]
fn shared_updates_copy_the_map_once_per_call_whatever_its_size() {
    // `spec/21 §2` and `spec/14 §5` rows `Map.set`, `Map.remove`, `Map.with` and
    // `Map.without` on a map another binding holds: O(n) for a copy first, one copy per call.
    // Counted (rule 17): 4 x 8 copies at 1,000 entries and at 10,000, the same count; each
    // copy's O(n) time is the timed test's.
    let sizes = [1_000, 10_000];
    let counts = native_copies("shared", &sizes, shared, shared_output);
    let expected = 4 * SHARED_CALLS;
    assert_eq!(counts, [expected, expected], "copies at {sizes:?}");
    timing::assert_count_growth("shared copies", &sizes, &counts, 0.1);
    let counts = interpreter_copies("shared", &sizes, shared, shared_output);
    // The interpreter gives the map back with no copy when `without` takes out a key it lacks,
    // where native code copies it first.
    let expected = sizes.map(|n| 3 * SHARED_CALLS + shared_held(n));
    assert_eq!(counts, expected, "the interpreter's copies at {sizes:?}");
}

#[test]
fn listings_and_text_keys_copy_no_map_at_any_size() {
    // `spec/21 §2` rows `keys`, `values` and `entries` (O(n), a new list each), `empty_map`
    // and `m.len` (O(1)), and the lookups and updates with text keys: none of them copies a
    // map, at 1,000 entries nor at 10,000 (rule 17), and each prints what the model says. The
    // text-key program builds each of its 2,000 texts as `"{pad}-{seed}"`, which copies the
    // padding that `pad` still holds: at most one copy per text built, the same count at keys
    // of 16 bytes and of 160, where a copy of the map or of a key per lookup would add 40,000.
    let sizes = [1_000, 10_000];
    assert_eq!(
        native_copies("listings", &sizes, listings, listings_output),
        [0, 0]
    );
    assert_eq!(
        interpreter_copies("listings", &sizes, listings, listings_output),
        [0, 0]
    );
    let constant_small = |n| constant(n, 1_000);
    let constant_small_output = |n| constant_output(n, 1_000);
    assert_eq!(
        native_copies("constant", &sizes, constant_small, constant_small_output),
        [0, 0]
    );
    assert_eq!(
        interpreter_copies("constant", &sizes, constant_small, constant_small_output),
        [0, 0]
    );
    let lengths = [16, 160];
    let counts = native_copies("text_keys", &lengths, text_keys, text_keys_output);
    assert_eq!(counts[0], counts[1], "copies at {lengths:?}");
    assert!(counts[0] <= 2_000, "copies at {lengths:?}: {counts:?}");
    let counts = interpreter_copies("text_keys", &lengths, text_keys, text_keys_output);
    assert_eq!(
        counts[0], counts[1],
        "the interpreter's copies at {lengths:?}"
    );
    assert!(
        counts[0] <= 2_000,
        "the interpreter's copies at {lengths:?}: {counts:?}"
    );
}

/// A map of `n` keys built by `n / 10` rounds of an inner loop of 10 `set`s, each round then
/// setting one more key outside the inner loop, and a loop of `remove`s after it: the map is
/// held once throughout.
fn after_loops(n: usize) -> String {
    let rounds = n / 10;
    format!(
        "module main\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  var m: Map[Int, Int] = empty_map()\n  for j in 0..<{rounds}\n    for i in 0..<10\n      edit m.set(key: j * 10 + i, value: i)\n    edit m.set(key: {n} + j, value: j)\n  const size = m.len\n  for i in 0..<{n}\n    edit m.remove(key: i)\n  edit m.remove(key: {n})\n  @console.print(\"{{size}} {{m.len}}\")\n"
    )
}

#[test]
fn an_update_after_a_loop_that_updated_the_map_does_not_copy_it() {
    // `spec/21 §2` rows `set` and `remove`: O(log n) comparisons when the map is held once,
    // with no copy. A loop that updates the map gives it back at its end (#30, #201, #1196),
    // so the update after it finds it held once (#2982). Native code copied it there, once per
    // outer round: 100 and 1,000 copies of a growing map at these sizes, O(n^2 / 10) in all,
    // where the bound is O(n log n). Counted (rule 17): no copy at either size, but
    // [`CONTROL`]'s one, which proves the runtime counts.
    let sizes = [1_000, 10_000];
    let rounds = |n: usize| n / 10;
    let counts = native_copies(
        "after_loops",
        &sizes,
        |n| controlled(after_loops(n)),
        |n| controlled_output(format!("{} {}\n", n + rounds(n), rounds(n) - 1)),
    );
    assert_eq!(
        counts,
        [1, 1],
        "copies at {sizes:?}, the control's one included"
    );
    let counts = interpreter_copies(
        "after_loops",
        &sizes,
        |n| controlled(after_loops(n)),
        |n| controlled_output(format!("{} {}\n", n + rounds(n), rounds(n) - 1)),
    );
    assert_eq!(
        counts,
        [1, 1],
        "the interpreter's copies at {sizes:?}, the control's one included"
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn held_once_lookups_and_updates_scale_as_n_log_n_in_cpu_time() {
    // `spec/21 §2` rows `set`, `has`, `get`, `update` and `remove`, held once: O(log n)
    // comparisons per call, n calls of each. Rule 19, row "O(log n) per call, n calls": ten
    // times the keys take under 40 times as long; n log n gives about 12, a copy per update
    // about 100.
    assert_time_growth(
        "held_once_time",
        "held-once map operations",
        10,
        &[10_000, 100_000],
        40.0,
        held_once,
        held_once_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn given_up_with_and_without_scale_as_n_log_n_in_cpu_time() {
    // `spec/21 §2` rows `with` and `without`, given up at the call: O(log n) comparisons per
    // call. Rule 19, row "O(log n) per call, n calls": a bound of 40 between about 12 and 100.
    assert_time_growth(
        "given_up_time",
        "given-up with and without",
        10,
        &[10_000, 100_000],
        40.0,
        given_up,
        given_up_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn shared_updates_take_linear_time_in_the_size_of_the_map() {
    // `spec/21 §2` rows `set`, `remove`, `with` and `without` on a shared map: O(n) for the
    // copy first. A fixed number of shared calls on ten times the entries takes under 30
    // times as long (rule 19, row "linear in the input"): linear gives 10, quadratic 100. The
    // map's own building, O(n log n), is in both sizes too and stays under the bound.
    assert_time_growth(
        "shared_time",
        "shared map updates",
        10,
        &[30_000, 300_000],
        30.0,
        shared,
        shared_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn keys_values_and_entries_take_linear_time() {
    // `spec/21 §2` rows `keys`, `values` and `entries`: O(n). Twenty rounds of each on ten
    // times the entries take under 30 times as long (rule 19, row "linear in the input");
    // the building of the map, O(n log n), stays under the bound as well.
    assert_time_growth(
        "listings_time",
        "keys, values and entries",
        10,
        &[8_000, 80_000],
        30.0,
        listings,
        listings_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn empty_map_and_len_take_constant_time_whatever_the_size_of_the_map() {
    // `spec/21 §2` rows `empty_map` and `m.len`: O(1). The same number of calls on a map of
    // 16 times the entries takes under 4 times as long (rule 19, row "O(1) per call"): constant
    // gives 1, linear per call 16. The map's building is not part of the time: each size's
    // run without the calls is subtracted from its run with them.
    for engine in ENGINES {
        let sizes = [1_000, 16_000];
        let dirs: BTreeMap<(usize, usize), (PathBuf, String)> = sizes
            .iter()
            .flat_map(|&n| [(n, 0), (n, CONSTANT_CALLS)])
            .map(|(n, calls)| {
                let package = format!("constant_{engine:?}_{n}_{calls}").to_lowercase();
                let dir = prepared(&package, &constant(n, calls), engine);
                ((n, calls), (dir, package))
            })
            .collect();
        let run = |n: usize, calls: usize| {
            let (dir, package) = &dirs[&(n, calls)];
            let (output, seconds) = cpu::cpu_output(&command(dir, package, engine));
            assert_eq!(output.status.code(), Some(0), "{engine:?}: {output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                constant_output(n, calls)
            );
            note(&format!(
                "empty_map and len ({engine:?}): size {n}, {calls} calls: {seconds:.3} s"
            ));
            seconds
        };
        timing::assert_growth(
            &format!("empty_map and len ({engine:?})"),
            &sizes,
            0.0,
            timing::FLOOR,
            4.0,
            |n| (run(n, CONSTANT_CALLS) - run(n, 0)).max(0.0),
        );
        for (dir, _) in dirs.values() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn text_key_lookups_grow_at_most_linearly_with_the_length_of_the_keys() {
    // `spec/21 §2` rows `set`, `has` and `get` with text keys: O(log n) comparisons, each
    // O(min(s(x), s(y))) (`spec/14 §5` rule 5), so at most linear in the length of the keys
    // for a fixed number of keys. Keys that differ only past a common padding ten times as
    // long take under 30 times as long (rule 19, row "linear in the input"); a comparison
    // quadratic in the length of the texts would pass 100.
    assert_time_growth(
        "text_keys_time",
        "text-key lookups",
        1,
        &[5_000, 50_000],
        30.0,
        text_keys,
        text_keys_output,
    );
}
