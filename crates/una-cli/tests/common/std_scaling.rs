//! The method of the standard library's scaling tests (ADR 0132 rules 16 to 22), shared by the
//! files `std_<family>_scaling.rs`.
//!
//! A family is a table of [`Row`]s. Each row is one bound of the cost table of `spec/14 §5`
//! (or of the chapter it points to), written as the body of a function of an Una program that
//! runs the operation at a size `SIZE`, `CALLS` times where the bound is per call, from inputs
//! the program builds from a fixed seed (rule 21), and prints one line that the test checks.
//!
//! - [`counters`] is the check of every pull request (rule 17): the rows of a group run as one
//!   program at two sizes ten times apart, in the interpreter (`una run`) and as a native
//!   executable (`una build`), each output checked, and the copies the debug runtime reports
//!   (`values::copies`, its note on standard error) held to what the bound allows. No time is
//!   read, so no load makes it fail.
//! - [`timed`] is the check of the nightly (rule 18): one row at a time, in both engines, by the
//!   processor time of the run (`cpu::cpu_output`, #2448), past the fixed cost of the same
//!   program at a tiny size, by `timing::assert_growth` (#341) at the ratio and threshold of rule
//!   19 for its [`Bound`]. The native build is not timed.

// Each test file uses its own subset of these helpers.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::cpu;
use super::native_build::{root, una};
use super::timing;

/// The bound a row holds, with the ratio of its sizes and the threshold of ADR 0132 rule 19.
#[derive(Clone, Copy, Debug)]
pub enum Bound {
    /// O(1) per call, `CALLS` calls at sizes n and 16n: growth 1 expected, 16 for a linear
    /// call, threshold 4. Also a bound that does not depend on the size measured (a comparison
    /// that stops at the first difference).
    PerCall,
    /// Linear in the input, at n and 10n: growth 10, 100 for quadratic, threshold 30.
    Linear,
    /// O(n log n), at n and 10n: growth about 12, 100 for quadratic, threshold 40.
    NLogN,
    /// Amortized O(1), n calls at n and 10n: growth 10, 100 for a copy per call, threshold 30.
    Amortized,
}

impl Bound {
    /// The ratio r of rule 19 between the two sizes.
    pub fn ratio(self) -> usize {
        match self {
            Bound::PerCall => 16,
            Bound::Linear | Bound::NLogN | Bound::Amortized => 10,
        }
    }

    /// The threshold of rule 19 on the growth from one size to the next.
    pub fn threshold(self) -> f64 {
        match self {
            Bound::PerCall => 4.0,
            Bound::Linear | Bound::Amortized => 30.0,
            Bound::NLogN => 40.0,
        }
    }
}

/// What the copies counter of the debug runtime may show for a group, read at two sizes ten
/// times apart, with as many calls as elements for a per-call bound.
#[derive(Clone, Copy, Debug)]
pub enum Copies {
    /// The same count at both sizes: no copy whose number grows with the size or the calls (a
    /// value held once is updated in place, a read borrows it).
    Fixed,
    /// Exactly one copy more for each call more: a value another binding holds is copied once
    /// at each update (ADR 0132 rule 7), never more.
    OnePerCall,
}

/// One bound of the cost table, as a program.
pub struct Row {
    /// The name of the function that runs it, and of the row in the messages.
    pub name: &'static str,
    /// The row of the specification it holds.
    pub cite: &'static str,
    /// The body of a function `uses @console: Console[print]`, indented two spaces, with the
    /// placeholders `SIZE` and `CALLS`; it prints one line that starts with `name`.
    pub body: &'static str,
    pub bound: Bound,
    /// The line it prints at a size and a number of calls.
    pub expected: fn(usize, usize) -> String,
    /// The smaller size of the counter check (the larger is ten times it), and its calls are as
    /// many, for a per-call row.
    pub counted: usize,
    /// The smaller size of the timed check, and its calls.
    pub timed: (usize, usize),
}

/// The functions every program of a family may call, before the rows.
pub struct Family {
    pub name: &'static str,
    pub helpers: &'static str,
}

/// The source of a program of `family` that runs each of `rows` at `size` with `calls(row)`
/// calls, one function `row_<name>` per row, called in order by `main`.
pub fn program(
    family: &Family,
    rows: &[&Row],
    size: usize,
    calls: impl Fn(&Row) -> usize,
) -> String {
    let mut source = format!("module main\n\n{}", family.helpers);
    for row in rows {
        source.push_str(&format!(
            "\nrow_{}() -> Unit\n  uses @console: Console[print]\n=\n{}",
            row.name,
            row.body
                .replace("SIZE", &size.to_string())
                .replace("CALLS", &calls(row).to_string())
        ));
    }
    source.push_str("\npub main() -> Unit\n  uses @console: Console[print]\n=\n");
    for row in rows {
        source.push_str(&format!("  row_{}()\n", row.name));
    }
    source
}

/// A package of edition 0.5 in `dir`, granted `console`, whose entry module is `source`, with
/// the lock of a conformance case of the same edition (ADR 0122).
pub fn package(dir: &Path, source: &str) {
    package_within(dir, source, None);
}

/// [`package`], with a memory budget of `budget` MiB when there is one (`max_memory`,
/// `spec/11 §7`).
pub fn package_within(dir: &Path, source: &str, budget: Option<usize>) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let budget = budget.map_or(String::new(), |mib| format!("  max_memory {mib}\n"));
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita scaling\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n{budget}  grants\n    console\n"
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/big_integer_thresholds/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), source).unwrap();
}

/// A fresh directory for one program of a test.
pub fn scratch(family: &str, what: &str) -> PathBuf {
    std::env::temp_dir().join(format!("una-std-{family}-{what}-{}", std::process::id()))
}

/// The command of a run of the package in `dir` by the interpreter.
pub fn interpreted(dir: &Path) -> Command {
    let mut command = Command::new(super::pinned_una::una_with_runtime());
    command
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .env("NO_COLOR", "1")
        .args(["run", "."])
        .current_dir(dir);
    command
}

/// The native executable of the package in `dir`, built (untimed).
pub fn built(dir: &Path) -> PathBuf {
    let output = una(dir, &["build", "."]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    dir.join("target/una/scaling")
}

/// The copies the debug runtime reports on standard error, 0 when it reports none.
pub fn copied(output: &Output) -> usize {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|line| line.split("lists, maps and texts copied: ").nth(1))
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

/// The lines `rows` print at `size` with `calls(row)` calls.
fn expected(rows: &[&Row], size: usize, calls: impl Fn(&Row) -> usize) -> String {
    rows.iter()
        .map(|row| format!("{}\n", (row.expected)(size, calls(row))))
        .collect()
}

/// The calls of `row` in the counter check of a group held to `copies` at `size`: as many as
/// elements for a per-call bound, so that a copy at each call grows the copies with the size,
/// and for a group whose copies are counted per call; the calls of its timed check otherwise.
fn counted_calls(row: &Row, copies: Copies, size: usize) -> usize {
    match (row.bound, copies) {
        (Bound::PerCall, _) | (_, Copies::OnePerCall) => size,
        _ => row.timed.1,
    }
}

/// A row that every counter check runs last, which copies a list exactly once, whatever the
/// size: the positive control that the executable reports its copies (a debug runtime), so
/// that a group whose copies stay the same cannot pass on a runtime that reports none.
const CONTROL: Row = Row {
    name: "control",
    cite: "the copies counter is live",
    body: "  var xs: List[Int] = []
  xs = xs.append(item: 1)
  const before = xs
  xs = xs.append(item: 2)
  @console.print(\"control {before.len} {xs.len}\")
",
    bound: Bound::PerCall,
    expected: |_, _| "control 1 2".to_owned(),
    counted: 0,
    timed: (0, 0),
};

/// The counter check of a pull request (ADR 0132 rule 17) for `rows`, which share their
/// smaller size: one program at that size and at ten times it ([`counted_calls`]), run by both
/// engines with its output checked, and the native copies held to `copies`. The program ends
/// with [`CONTROL`], so the copies are at least one at each size.
pub fn counters(family: &Family, group: &str, rows: &[&Row], copies: Copies) {
    let small = rows[0].counted;
    assert!(rows.iter().all(|row| row.counted == small), "{group}");
    let sizes = [small, 10 * small];
    let names: Vec<&str> = rows.iter().map(|row| row.name).collect();
    let measured = rows;
    let mut checked: Vec<&Row> = rows.to_vec();
    checked.push(&CONTROL);
    let rows = checked.as_slice();
    let mut counts = Vec::new();
    for size in sizes {
        let dir = scratch(family.name, &format!("{group}-{size}"));
        let calls = |row: &Row| counted_calls(row, copies, size);
        package(&dir, &program(family, rows, size, calls));
        let want = expected(rows, size, calls);
        let run = interpreted(&dir).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "{group} {size}: {run:?}");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            want,
            "{group} {size}: the interpreter"
        );
        let executable = built(&dir);
        let run = Command::new(&executable)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(0), "{group} {size}: {run:?}");
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            want,
            "{group} {size}: native code"
        );
        counts.push(copied(&run));
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(
        counts.iter().all(|&count| count >= 1),
        "{group}: the control's copy was not reported, so the executable's runtime counts no \
         copies (not a debug build?): {counts:?}"
    );
    match copies {
        Copies::Fixed => assert_eq!(
            counts[0], counts[1],
            "{group} {names:?}: copies at sizes {sizes:?} grew with the size: {counts:?}"
        ),
        Copies::OnePerCall => assert_eq!(
            counts[1] - counts[0].min(counts[1]),
            measured
                .iter()
                .map(|row| {
                    counted_calls(row, copies, sizes[1]) - counted_calls(row, copies, sizes[0])
                })
                .sum::<usize>(),
            "{group} {names:?}: copies at sizes {sizes:?} are not one per call: {counts:?}"
        ),
    }
}

/// The engines a timed check measures: the interpreter (`una run`) and native code.
pub const BOTH: [&str; 2] = ["interpreter", "native"];

/// The timed check of the nightly (ADR 0132 rules 18 and 19) for `row`, in both engines.
pub fn timed(family: &Family, row: &Row) {
    timed_in(family, row, &BOTH);
}

/// The timed check of `row` in `engines`, of [`BOTH`]: one engine alone where the other misses
/// the bound today and has a `finding_` test of its own.
#[allow(clippy::print_stderr)]
pub fn timed_in(family: &Family, row: &Row, engines: &[&str]) {
    let (small, calls) = row.timed;
    let sizes = [small, small * row.bound.ratio()];
    // The fixed cost of a run: the same row at a tiny size with no calls.
    let fixed_dir = scratch(family.name, &format!("{}-fixed", row.name));
    package(&fixed_dir, &program(family, &[row], 2, |_| 0));
    built(&fixed_dir);
    let dirs: Vec<PathBuf> = sizes
        .iter()
        .map(|&size| {
            let dir = scratch(family.name, &format!("{}-{size}", row.name));
            package(&dir, &program(family, &[row], size, |_| calls));
            built(&dir);
            dir
        })
        .collect();
    let what = |engine: &str| format!("{} ({}), {engine}", row.name, row.cite);
    let check = |output: &Output, size: usize, engine: &str| {
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}: {output:?}",
            what(engine)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected(&[row], size, |_| calls),
            "{}",
            what(engine)
        );
    };
    for &engine in engines {
        let command = |dir: &Path| {
            if engine == "native" {
                let mut command = Command::new(dir.join("target/una/scaling"));
                command.current_dir(dir);
                command
            } else {
                interpreted(dir)
            }
        };
        let fixed = timing::best_of_three(|| cpu::cpu_output(&command(&fixed_dir)).1);
        timing::assert_growth(
            &what(engine),
            &sizes,
            fixed,
            timing::FLOOR,
            row.bound.threshold(),
            |size| {
                let at = sizes.iter().position(|&s| s == size).unwrap();
                let (output, seconds) = cpu::cpu_output(&command(&dirs[at]));
                check(&output, size, engine);
                // The gate's log keeps each measurement (`--nocapture`).
                eprintln!(
                    "std scaling: {}: size {size}: {seconds:.3} s, fixed {fixed:.3} s",
                    what(engine)
                );
                seconds
            },
        );
    }
    for dir in dirs.iter().chain([&fixed_dir]) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The integers below 1,000,000 that the Una helper `seeded(n)` of a family makes: a linear
/// congruential sequence of seed 7 (ADR 0132 rule 21).
pub fn seeded(n: usize) -> Vec<u64> {
    let mut x: u64 = 7;
    (0..n)
        .map(|_| {
            x = (x * 1_103_515_245 + 12_345) % 2_147_483_648;
            x % 1_000_000
        })
        .collect()
}

/// The space check of a pull request (ADR 0132 rule 20) for `rows`: one program that runs each
/// row once at `size`, within a memory budget of `budget` MiB, in both engines, which MUST finish
/// with its output, never with U6003. The size is one where the stated bound needs at most half
/// of the budget and the next worse bound (quadratic) far more than twice it. The control holds
/// that the budget is enforced: the program of `control` at the same size within 1 MiB stops
/// with U6003 in both engines ([`stops_at_the_budget`]).
pub fn space(
    family: &Family,
    group: &str,
    rows: &[&Row],
    size: usize,
    budget: usize,
    control: &[&Row],
) {
    let want = expected(rows, size, |_| 1);
    for (engine, run) in runs_within(family, &format!("{group}-space"), rows, size, budget) {
        assert_eq!(
            run.status.code(),
            Some(0),
            "{group} at {size} within {budget} MiB, {engine}: {run:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            want,
            "{group} {engine}"
        );
    }
    stops_at_the_budget(family, &format!("{group}-control"), control, size, 1);
}

/// Asserts that the program of `rows` at `size` within `budget` MiB stops with U6003 in both
/// engines (`spec/11 §7`), never otherwise.
pub fn stops_at_the_budget(
    family: &Family,
    group: &str,
    rows: &[&Row],
    size: usize,
    budget: usize,
) {
    for (engine, run) in runs_within(family, group, rows, size, budget) {
        assert!(
            run.status.code() != Some(0) && String::from_utf8_lossy(&run.stderr).contains("U6003"),
            "{group} at {size} within {budget} MiB, {engine}: not stopped with U6003: {run:?}"
        );
    }
}

/// The runs, by the interpreter and by native code, of the program of `rows` at `size` with one
/// call each, within `budget` MiB.
fn runs_within(
    family: &Family,
    group: &str,
    rows: &[&Row],
    size: usize,
    budget: usize,
) -> [(&'static str, Output); 2] {
    let dir = scratch(family.name, &format!("{group}-{budget}"));
    package_within(&dir, &program(family, rows, size, |_| 1), Some(budget));
    let executable = built(&dir);
    let runs = [
        ("interpreter", interpreted(&dir).output().unwrap()),
        (
            "native",
            Command::new(&executable)
                .current_dir(&dir)
                .output()
                .unwrap(),
        ),
    ];
    let _ = std::fs::remove_dir_all(&dir);
    runs
}
