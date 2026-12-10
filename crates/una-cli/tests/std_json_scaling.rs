//! Scaling tests for JSON (#1347): the bounds of `spec/23 §6` rule 1 and of the rows
//! `parse_json`, `to_json`, `quote_json` and `is_json_number` of `spec/14 §5`, by the method of
//! ADR 0132 rules 16 to 22.
//!
//! Each test runs its program at growing sizes in both engines, `una run` for the interpreter
//! and an executable of `una build` for native code (the build untimed), checks the program's
//! output against a model of it in Rust, and cites its spec row.
//!
//! - Counted (rule 17), in every pull request: the length of what `quote_json` builds, at
//!   1,000 and 10,000 bytes, against its bound of 6b + 2 bytes.
//! - Space (rule 20), in every pull request: parsing and writing an object of 20,000 keys
//!   within a memory budget of 32 MiB, which linear space needs a small part of and quadratic
//!   space would pass many times over.
//! - Timed (rule 18), in the nightly release gates only: the processor time of each run
//!   (`cpu::cpu_output`), the fixed cost measured at a tiny size subtracted, judged by
//!   `timing::assert_growth` against the thresholds of rule 19.
//!
//! No counter observes the work of `parse_json`, `to_json` or `is_json_number`, and the memory
//! budget does not observe the copy that native `is_json_number` makes of its text (#2537), so
//! those rows are timed only (open point of the pull request). Inputs are deterministic
//! (rule 21): permutations by a fixed prime, and texts of one repeated character.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/cpu.rs"]
mod cpu;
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

/// The memory budget of every program here, in MiB, unless a test names another.
const BUDGET: usize = 4096;

/// A package of edition 0.5 named `name`, whose one module `main` is `source`, granted
/// `console`, with one `checked` (`is_json_number` is reached only through it) and a memory
/// budget of `budget` MiB, in a fresh directory of this test binary; for native code, built
/// (untimed).
fn prepared(name: &str, source: &str, budget: usize, engine: Engine) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("std_json_scaling")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.5\n\nescapes\n  checked per module 1\n\nrun\n  entry main\n  max_memory {budget}\n  grants\n    console\n"
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/json_run/ita.lock"),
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

/// Runs `source` once in `engine` with a budget of `budget` MiB, and checks that it succeeds
/// and prints `expected`.
fn run_once(name: &str, source: &str, budget: usize, engine: Engine, expected: &str) -> Output {
    let package = format!("{name}_{engine:?}").to_lowercase();
    let dir = prepared(&package, source, budget, engine);
    let output = command(&dir, &package, engine).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{engine:?}: {output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        expected,
        "{engine:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    output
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
                (
                    n,
                    (prepared(&package, &source_of(n), BUDGET, engine), package),
                )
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

/// The key of field `i`: a fixed-width number, so the order of the texts is the order of the
/// numbers.
fn key(i: usize) -> String {
    format!("k{}", 100_000_000 + i)
}

/// The field at position `i` of an object of `k` fields: `i` itself when `sorted`, else the
/// permutation `i * 7919 mod k` (7919 is a prime that divides no size used here).
fn field(i: usize, k: usize, sorted: bool) -> usize {
    if sorted { i } else { (i * 7919) % k }
}

/// `spec/23 §6` rule 1, parsing and writing: an object of `k` fields, each key `key(f)` with
/// the value `f mod 997`, written in key order when `sorted`, else in the order of
/// [`field`]; the program parses it, writes it back, and prints the length of what it wrote and
/// whether that is the object in key order, the canonical form of `spec/23 §4` rule 1.
fn object(k: usize, sorted: bool) -> String {
    format!(
        "module main\n\nobject_text(k: Int, sorted: Bool) -> Text\n=\n  var parts: List[Text] = []\n  for i in 0..<k\n    const f = if sorted then i else (i * 7919) mod k\n    const name = 100000000 + f\n    const value = f mod 997\n    parts = parts.append(item: \"\\\"k{{name}}\\\":{{value}}\")\n  const comma = \",\"\n  const body = parts.join(separator: comma)\n  \"\\{{{{body}}\\}}\"\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const t = object_text(k: {k}, sorted: {sorted})\n  const j = t.parse_json()\n    if error use Null\n  const back = j.to_json()\n  const canonical = object_text(k: {k}, sorted: true)\n  @console.print(\"{{back.len}} {{back == canonical}}\")\n"
    )
}

/// What [`object`] prints, in either order.
fn object_output(k: usize) -> String {
    let fields: Vec<String> = (0..k)
        .map(|i| format!("\"{}\":{}", key(field(i, k, true)), i % 997))
        .collect();
    format!("{} true\n", fields.join(",").len() + 2)
}

/// The digits of the numbers [`numbers`] writes: 4,300, the most an `Int` had before #1223
/// lifted the limit, as `spec/23 §6` rule 1 names the case.
const DIGITS: usize = 4_300;

/// `spec/23 §6` rule 1, writing: an array of `n` `Number`s of [`DIGITS`] digits each,
/// `10^4299 + i`, written by `to_json`.
fn numbers(n: usize) -> String {
    let exponent = DIGITS - 1;
    format!(
        "module main\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  var big = 1\n  for i in 0..<{exponent}\n    big = big * 10\n  var items: List[Json] = []\n  for i in 0..<{n}\n    items = items.append(item: Number(value: big + i))\n  const t = Array(items: items).to_json()\n  @console.print(\"{{t.len}}\")\n"
    )
}

/// What [`numbers`] prints.
fn numbers_output(n: usize) -> String {
    format!("{}\n", n * DIGITS + n.saturating_sub(1) + 2)
}

/// `spec/23 §6` rule 1 and `spec/14 §5` row `quote_json`: a text of `b` bytes, each U+0001,
/// which `quote_json` writes as the six bytes `\u0001` (`spec/23 §4` rule 2), the most any
/// byte takes; `rounds` calls of `quote_json` on it, the total length of their results
/// printed.
fn quoted(b: usize, rounds: usize) -> String {
    format!(
        "module main\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const control = \"\\u{{1}}\"\n  var cs: List[Text] = []\n  for i in 0..<{b}\n    cs = cs.append(item: control)\n  const nothing = \"\"\n  const raw = cs.join(separator: nothing)\n  var total = 0\n  for round in 0..<{rounds}\n    total = total + quote_json(raw).len\n  @console.print(\"{{raw.len}} {{total}}\")\n"
    )
}

/// What [`quoted`] prints: each result is 6b + 2 bytes, the bound of `spec/14 §5`.
fn quoted_output(b: usize, rounds: usize) -> String {
    format!("{b} {}\n", rounds * (6 * b + 2))
}

/// How many times [`decimal`] calls `is_json_number`.
const NUMBER_ROUNDS: usize = 20;

/// `spec/23 §6` rule 1 and `spec/14 §5` row `is_json_number`: the text `1.` then `b` digits
/// then `e5`, a JSON number with a fraction and an exponent, checked [`NUMBER_ROUNDS`] times,
/// and the same text without its last byte, which is not one.
fn decimal(b: usize) -> String {
    format!(
        "module main\n\naccepted(t: Text) -> Int\n=\n  const n = attempt number(t)\n  when n\n    is Ok(x) -> 1\n    is Err(e) -> 0\n\nnumber(t: Text) -> JsonNumber\n  fails JsonError\n=\n  checked(t, is_json_number(it)) else fail Syntax(0)\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const seven = \"7\"\n  var ds: List[Text] = []\n  for i in 0..<{b}\n    ds = ds.append(item: seven)\n  const nothing = \"\"\n  const digits = ds.join(separator: nothing)\n  const good = \"1.{{digits}}e5\"\n  const bad = \"1.{{digits}}e\"\n  var total = 0\n  for round in 0..<{NUMBER_ROUNDS}\n    total = total + accepted(good) + accepted(bad)\n  @console.print(\"{{good.len}} {{total}}\")\n"
    )
}

/// What [`decimal`] prints.
fn decimal_output(b: usize) -> String {
    format!("{} {NUMBER_ROUNDS}\n", b + 4)
}

#[test]
fn quote_json_writes_at_most_six_bytes_per_byte_at_any_size() {
    // `spec/14 §5` row `quote_json`: O(b) time and space, "at most 6b + 2 bytes"; `spec/23 §6`
    // rule 1. Counted (ADR 0132 rule 17), the length of what the operation builds: for a text
    // of b bytes that each take the most, the result is exactly 6b + 2 bytes at 1,000 and at
    // 10,000 bytes, so it grows as the text does (rule 19, row "linear in the input").
    let sizes = [1_000, 10_000];
    for engine in ENGINES {
        let lengths: Vec<usize> = sizes
            .iter()
            .map(|&b| {
                run_once(
                    &format!("quoted_{b}"),
                    &quoted(b, 1),
                    BUDGET,
                    engine,
                    &quoted_output(b, 1),
                );
                6 * b + 2
            })
            .collect();
        timing::assert_count_growth("quote_json length", &sizes, &lengths, 1.0);
    }
}

#[test]
fn parsing_and_writing_an_object_fit_a_budget_of_linear_space() {
    // `spec/23 §6` rule 1: parsing and writing take O(n) space; `spec/14 §5` rows `parse_json`
    // and `to_json` (ADR 0132 rule 20). An object of 20,000 fields, out of key order, is
    // built, parsed and written back within a budget of 32 MiB in both engines, never with
    // U6003; quadratic space, 4 x 10^8 units, would pass it many times over. The same holds
    // `quote_json` at 100,000 bytes, whose result is at most 6b + 2 bytes.
    for engine in ENGINES {
        run_once(
            "object_space",
            &object(20_000, false),
            32,
            engine,
            &object_output(20_000),
        );
        run_once(
            "quoted_space",
            &quoted(100_000, 1),
            32,
            engine,
            &quoted_output(100_000, 1),
        );
    }
}

#[test]
fn small_inputs_give_the_model_s_output_in_both_engines() {
    // Rule 21: each program's output is checked, so a fast wrong answer fails. The programs of
    // the timed tests below, at small sizes, in both engines: parsing out of key order (the
    // program's own canonical text is the object in key order), writing numbers of 4,300
    // digits, and `is_json_number`.
    for engine in ENGINES {
        run_once(
            "object_scrambled_small",
            &object(1_000, false),
            BUDGET,
            engine,
            &object_output(1_000),
        );
        run_once(
            "numbers_small",
            &numbers(3),
            BUDGET,
            engine,
            &numbers_output(3),
        );
        run_once(
            "decimal_small",
            &decimal(100),
            BUDGET,
            engine,
            &decimal_output(100),
        );
    }
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn parsing_an_object_in_key_order_takes_linear_time() {
    // `spec/23 §6` rule 1: parsing takes O(n + Σ k log k), "which is O(n) when every object's
    // keys arrive in order, as `to_json` writes them"; writing it back is O(n). Ten times the
    // fields take under 30 times as long (rule 19, row "linear in the input"): linear gives
    // 10, quadratic 100.
    assert_time_growth(
        "object_sorted",
        "parse_json in key order",
        10,
        &[20_000, 200_000],
        30.0,
        |k| object(k, true),
        object_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn parsing_an_object_out_of_key_order_takes_n_log_n_time() {
    // `spec/23 §6` rule 1: parsing an object of k keys in any order takes O(k log k). Ten
    // times the fields, out of order, take under 40 times as long (rule 19, row
    // "O(n log n)"): about 12 against 100 for quadratic.
    assert_time_growth(
        "object_scrambled",
        "parse_json out of key order",
        10,
        &[20_000, 200_000],
        40.0,
        |k| object(k, false),
        object_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn writing_numbers_of_4300_digits_takes_linear_time_in_their_count() {
    // `spec/23 §6` rule 1: writing takes O(n) for n scalar values, each `Number` of d digits
    // O(M(d) log d). With d fixed at 4,300, ten times the numbers take under 30 times as long
    // (rule 19, row "linear in the input").
    assert_time_growth(
        "numbers",
        "to_json of 4300-digit numbers",
        1,
        &[3_000, 30_000],
        30.0,
        numbers,
        numbers_output,
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn quote_json_takes_linear_time() {
    // `spec/14 §5` row `quote_json` and `spec/23 §6` rule 1: O(b). Twenty calls on a text ten
    // times as long take under 30 times as long (rule 19, row "linear in the input").
    assert_time_growth(
        "quoted",
        "quote_json",
        10,
        &[60_000, 600_000],
        30.0,
        |b| quoted(b, 20),
        |b| quoted_output(b, 20),
    );
}

#[test]
#[ignore = "std timing scaling: run by the nightly release gates"]
fn is_json_number_takes_linear_time() {
    // `spec/14 §5` row `is_json_number` and `spec/23 §6` rule 1: O(b) time. Its O(1) space
    // is missed in native code (#2537); no check here observes it. Twenty calls on texts ten
    // times as long take under 30 times as long (rule 19, row "linear in the input").
    assert_time_growth(
        "decimal",
        "is_json_number",
        10,
        &[200_000, 2_000_000],
        30.0,
        decimal,
        decimal_output,
    );
}
