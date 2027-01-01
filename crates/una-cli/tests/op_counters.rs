//! The work of native kernels, pinned as counts (#1982, ADR 0132 rule 17): the objects the
//! runtime allocates, the references it adds and drops, and the runtime calls the executable
//! makes, by entry point, which the debug runtime reports at the end of a run when
//! `UNA_DEBUG_COUNTERS` is set (`values::counters`). No time is read, so no load makes a test
//! fail.
//!
//! Each kernel runs at two sizes ten times apart, or, for `fib`, at two arguments whose calls
//! are about eleven times apart, and its whole report is pinned at each. A change that adds work
//! to a kernel fails here; a change that removes work updates the pinned numbers in the same
//! pull request, which the failure prints ready to paste.
//!
//! The kernels:
//! - the Una kits of ADR 0106 (`fib`, `mix`, `listsum`) and ADR 0107 (`k1`, `k2`, `k3`) under
//!   `docs/adr/evidence/`, built as they are, with the size of their `main` replaced;
//! - ADR 0108's kernels k5, k6, k6c and k7, whose kit is C only, written here in Una from the
//!   ADR's Evidence (k1 is ADR 0107's);
//! - FNV-1a over 32 bits of a `List[U8]` (ADR 0107 rules 1 and 4, P1), whose `U32` methods
//!   are inline and call no `una_rt_fixed`;
//! - `min`, `max` and generic comparisons of small integers (#3313), which call no runtime
//!   comparison;
//! - unary `-` on `I32`, of a raw value and of a parameter, with raw `+`, `-`, `*` and
//!   conversions beside it (ADR 0107 rules 1 and 4, P2a, #3351), which call no `una_rt_int_neg`;
//! - Euclidean `/` and `mod` on `I32` by literals of each sign (ADR 0107 rule 1, #3352), which
//!   call no `una_rt_int_div` nor `una_rt_int_mod`;
//! - since #3320 (ADR 0107 rules 1 and 4), `I64` and `U64` raw: k1, k5, k6, k6c and k7 call no
//!   `una_rt_fixed`, their `I64` and `U64` methods being inline, and k2 (FNV-1a over 64 bits)
//!   allocates nothing per byte, its hash being the loop's state as its raw 64 bits; and a
//!   64-bit mixer whose values cross a call, a return, a loop and a join raw;
//! - a damped oscillator on two `F64`s (ADR 0107 rules 1 and 4 and its note of 2026-10-16,
//!   #3336), whose loop state and intermediate values are raw and never boxed; the logistic
//!   map, whose one raw item is boxed once, where its text is made; and a filter whose `F64`s
//!   cross a call, a return, a loop and a join raw;
//! - the minimal shapes of #3161 (`at` then `or_else` over a `List[Int]`), #3162 (`==` on
//!   `Option[U8]`) and an append to a list in a record field across calls (#3026, #3065);
//! - kernels 2 to 4 of the ADR 0107 amendment of 2026-12-20, item 12: `at` then `or_else` over a
//!   `List[U8]` and a `List[Bool]`, an option from `at` passed to generic code three times, and
//!   an option read from a `List[Option[Int]]` passed to generic code; and kernels 1 and 5
//!   (`==` of two options read by `at` over a `List[U8]`, #3162) at the amendment's sizes,
//!   10^5, 10^6 and 10^7, by their allocations alone.
//! - `set` on a list held once, in a loop (ADR 0107 rule 6, #1497, R6c), whose two results
//!   reach the loop with no tuple.
//! - a loop whose state items are a `U8`, a `U16` and a `U32`, updated through an `if` of
//!   `U8` (ADR 0107 rules 1, 4 and 6, #3353), whose items and join value travel raw.
//! - the values that an `if` and a `when` carry to their joins in a loop (ADR 0107 rule 6,
//!   amendment of 2026-12-20 on joins, #3359), which reach the join with no tuple, and a join
//!   whose arm fails while a list of the scope is live (#3470).
//!
//! Since #3520 (ADR 0102, amendment of 2026-12-25) compiled code tests the check points of calls,
//! returns and iterations in place, so a run makes almost none of their runtime calls. The pinned
//! runs use `--virtual-time`, where every check point still goes to the runtime: their
//! `una_rt_enter`, `una_rt_leave` and `una_rt_budget` stay the numbers of calls, returns and
//! iterations. Each kernel then runs once more on the real clock, where the same report must lack
//! them, but for the first call, which charges the stack ([`in_place`]). `una_rt_hot_v1` counts
//! the activations that reach a call or a loop, in both: `main`; the function it calls that loops,
//! once; `through` of k6c, once per iteration; and, in `fib(n)`, each of the F(n + 1) - 1 that call
//! `fib` again. A function with neither a call nor a loop makes none.
//!
//! The counts were observed on aarch64-apple-darwin. Nothing in them is known to depend on the
//! platform: the generated code's calls follow the lowering, and the objects and references
//! follow the runtime's code, the same on every target.
//!
//! A release runtime, which `cargo test --release` links, has no counters: there the tests check
//! the output and that the executable reports no count.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::Command;

use native_build::{root, una};

/// The prefix of the debug runtime's notes on standard error.
const NOTE: &str = "note: una-rt (debug build): ";

/// Where a kernel's program comes from.
enum Source {
    /// A kit package of `docs/adr/evidence/`, whose one module `file` holds `size` once: the
    /// size of its `main`, replaced by `template` with `SIZE` set.
    Kit {
        dir: &'static str,
        file: &'static str,
        size: &'static str,
        template: &'static str,
    },
    /// The module `main` of an edition 0.5 package, with `SIZE` set.
    Shape(&'static str),
}

/// A kernel, its two sizes, and what it prints and reports at each.
struct Kernel {
    name: &'static str,
    source: Source,
    sizes: [usize; 2],
    /// The standard output at each size.
    output: [&'static str; 2],
    /// The debug runtime's notes at each size, without their prefix.
    counts: [&'static [&'static str]; 2],
}

/// A fresh directory for one build of a kernel.
fn scratch(name: &str, size: usize) -> PathBuf {
    std::env::temp_dir().join(format!(
        "una-op-counters-{name}-{size}-{}",
        std::process::id()
    ))
}

/// Writes the package of `kernel` at `size` in `dir`, and gives the name of its executable.
fn package(kernel: &Kernel, size: usize, dir: &Path) -> String {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    match &kernel.source {
        Source::Kit {
            dir: kit,
            file,
            size: literal,
            template,
        } => {
            let kit = root().join("docs/adr/evidence").join(kit);
            for name in ["una.toml", "verification.lock"] {
                std::fs::copy(kit.join(name), dir.join(name)).unwrap();
            }
            let source = std::fs::read_to_string(kit.join("src").join(file)).unwrap();
            assert_eq!(
                source.matches(literal).count(),
                1,
                "{}: the kit's `main` no longer holds `{literal}` once",
                kernel.name
            );
            let sized = template.replace("SIZE", &size.to_string());
            std::fs::write(dir.join("src").join(file), source.replace(literal, &sized)).unwrap();
            let manifest = std::fs::read_to_string(dir.join("una.toml")).unwrap();
            manifest
                .lines()
                .find_map(|line| line.strip_prefix("name = \""))
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap()
                .to_owned()
        }
        Source::Shape(source) => {
            std::fs::write(
                dir.join("ita.una"),
                "ita counted\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n",
            )
            .unwrap();
            std::fs::copy(
                root().join("tests/conformance/runtime/big_integer_thresholds/ita.lock"),
                dir.join("ita.lock"),
            )
            .unwrap();
            std::fs::write(
                dir.join("src/main.una"),
                source.replace("SIZE", &size.to_string()),
            )
            .unwrap();
            "counted".to_owned()
        }
    }
}

/// The notes of `stderr` that the debug runtime wrote, without their prefix.
fn notes(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter_map(|line| line.strip_prefix(NOTE))
        .map(str::to_owned)
        .collect()
}

/// `counts` as the Rust source of a pinned array, ready to paste into the kernel's table.
fn pasted(counts: &[Vec<String>]) -> String {
    let arrays: Vec<String> = counts
        .iter()
        .map(|lines| {
            let items: Vec<String> = lines
                .iter()
                .map(|line| format!("            {line:?},\n"))
                .collect();
            format!("        &[\n{}        ],\n", items.concat())
        })
        .collect();
    format!("    counts: [\n{}    ],", arrays.concat())
}

/// Builds and runs `kernel` at `size`, which must exit with 0: its standard output, and the
/// debug runtime's notes, without their prefix.
fn run(kernel: &Kernel, size: usize) -> (String, Vec<String>) {
    runs(kernel, size, &["--virtual-time"], 1).pop().unwrap()
}

/// The report of a run whose check points are tested in place, from `closed`, that of the same run
/// with every one in the runtime (#3520): no return and no iteration calls the runtime, and of the
/// calls only the first, whose stack is not charged yet. No kernel's stack reaches a second step
/// of 16 KiB, no other task waits for its turn and nothing is over a limit.
fn in_place(closed: &[String]) -> Vec<String> {
    let calls = |name: &str| count(closed, &format!("runtime calls to {name}"));
    let entered = calls("una_rt_enter").min(1);
    let total = count(closed, "runtime calls") + entered
        - calls("una_rt_enter")
        - calls("una_rt_leave")
        - calls("una_rt_budget");
    closed
        .iter()
        .filter_map(|line| match line.split_once(": ")? {
            ("runtime calls", _) => Some(format!("runtime calls: {total}")),
            ("runtime calls to una_rt_leave" | "runtime calls to una_rt_budget", _) => None,
            (name @ "runtime calls to una_rt_enter", _) => Some(format!("{name}: {entered}")),
            _ => Some(line.clone()),
        })
        .collect()
}

/// Builds `kernel` at `size` once and runs it `times` times with the options `args`, each run
/// exiting with 0: the standard output and the debug runtime's notes, without their prefix,
/// of each run.
fn runs(kernel: &Kernel, size: usize, args: &[&str], times: usize) -> Vec<(String, Vec<String>)> {
    runs_with(kernel, size, &vec![args; times])
}

/// [`runs`] with the options of each run given.
fn runs_with(kernel: &Kernel, size: usize, runs: &[&[&str]]) -> Vec<(String, Vec<String>)> {
    let dir = scratch(kernel.name, size);
    let executable = package(kernel, size, &dir);
    let built = una(&dir, &["build", "."]);
    assert_eq!(
        built.status.code(),
        Some(0),
        "{} {size}: {built:?}",
        kernel.name
    );
    let mut results = Vec::with_capacity(runs.len());
    for args in runs {
        let run = Command::new(dir.join("target/una").join(&executable))
            .args(*args)
            .current_dir(&dir)
            .env("UNA_DEBUG_COUNTERS", "1")
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(0),
            "{} {size}: {run:?}",
            kernel.name
        );
        results.push((
            String::from_utf8_lossy(&run.stdout).into_owned(),
            notes(&run.stderr),
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
    results
}

/// The counted ownership balance of each kernel on main before #3377: the objects allocated plus
/// the retains less the releases, read from the pinned reports, the same at both sizes. That of
/// `field_append_handled`, which #3377 adds, was measured with the functions left unmarked, as
/// main lowers them. A
/// change of the lowering that moves a reference (ADR 0107 rule 6, R6b) keeps it, so that a pin
/// copied from output can never hide a lost uniqueness or an extra release (the coordinator's
/// review of the R6b plan, M3).
const BALANCES: &[(&str, i64)] = &[
    ("at_into_generic", 1),
    ("field_append", 1),
    ("field_append_handled", 2),
    ("f64_step", 2),
    ("fib", 1),
    ("first_of_int", 1),
    ("hash_u32", 1),
    ("join_failing_arm", 7),
    ("k1", 1),
    ("k2", 1),
    ("k3", 2),
    ("k5", 4),
    ("k6", 1),
    ("k6c", 2),
    ("k7", 1),
    ("listsum", 1),
    ("mix", 1),
    ("neg_i32", 1),
    ("div_i32", 1),
    ("options_into_generic", 1),
    ("raw_calls_u32", 1),
    ("raw_loop_join", 2),
    ("same_at", 1),
    ("same_at_signed", 1),
    ("same_pairs_bool", 1),
    ("set_in_place", 2),
    ("sum_pairs", 1),
    ("sum_pairs_signed", 1),
    ("sum_pairs_u8", 1),
];

/// The count of the line `name` of `report`, 0 when it has none.
fn count(report: &[String], name: &str) -> i64 {
    let prefix = format!("{name}: ");
    report
        .iter()
        .find_map(|line| line.strip_prefix(prefix.as_str()))
        .map_or(0, |n| n.parse().unwrap())
}

/// The objects `report` counts allocated, plus its retains, less its releases: each reference
/// made is dropped once, so the balance is the same at every size.
fn balance(report: &[String]) -> i64 {
    count(report, "objects allocated") + count(report, "retains") - count(report, "releases")
}

/// Builds and runs `kernel` at its two sizes, checks its output at each, and, with a debug
/// runtime, checks its ownership balance against [`BALANCES`] and its report against the
/// pinned one, and the report of a run with its check points in place against that one.
fn check(kernel: &Kernel) {
    let counted = cfg!(debug_assertions);
    let mut outputs = Vec::new();
    let mut reports = Vec::new();
    for size in kernel.sizes {
        let mut both = runs_with(kernel, size, &[&["--virtual-time"], &[]]);
        let (open_output, open) = both.pop().unwrap();
        let (output, report) = both.pop().unwrap();
        assert_eq!(open_output, output, "{} at {size}", kernel.name);
        assert_eq!(
            open,
            in_place(&report),
            "{} at {size}: the check points tested in place",
            kernel.name
        );
        outputs.push(output);
        reports.push(report);
    }
    assert_eq!(
        outputs,
        kernel.output.map(str::to_owned),
        "{}: the output at {:?}",
        kernel.name,
        kernel.sizes
    );
    if !counted {
        // A release runtime counts nothing and reports nothing, even when asked.
        assert!(
            reports.iter().all(Vec::is_empty),
            "{}: a release runtime reported counts: {reports:?}",
            kernel.name
        );
        return;
    }
    let expected = BALANCES
        .iter()
        .find(|(name, _)| *name == kernel.name)
        .map(|&(_, balance)| balance)
        .expect("every kernel has its balance in BALANCES");
    for (size, report) in kernel.sizes.iter().zip(&reports) {
        assert_eq!(
            balance(report),
            expected,
            "{} at {size}: objects allocated + retains - releases moved: {report:#?}",
            kernel.name
        );
    }
    let pinned: Vec<Vec<String>> = kernel
        .counts
        .iter()
        .map(|lines| lines.iter().map(|line| (*line).to_owned()).collect())
        .collect();
    assert!(
        reports == pinned,
        "{}: the work at {:?} is not the pinned work. A change that adds work is a regression \
         to fix; a change that removes work pins the new counts, which are:\n{}",
        kernel.name,
        kernel.sizes,
        pasted(&reports)
    );
}

// ADR 0106's kit: calls and tagged integers, a loop of integer arithmetic, a list built then
// folded.

#[test]
fn adr_0106_fib() {
    check(&Kernel {
        name: "fib",
        source: Source::Kit {
            dir: "0106/una-fib",
            file: "kernels.una",
            size: "fib(32)",
            template: "fib(SIZE)",
        },
        sizes: [15, 20],
        output: ["610\n", "6765\n"],
        counts: [
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 4952",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1973",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 987",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1973",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 54747",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 21891",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 10946",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 21891",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn adr_0106_mix() {
    check(&Kernel {
        name: "mix",
        source: Source::Kit {
            dir: "0106/una-mix",
            file: "kernels.una",
            size: "mix(50000000)",
            template: "mix(SIZE)",
        },
        sizes: [1_000, 10_000],
        output: ["198180575\n", "927689681\n"],
        counts: [
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 2023",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 20023",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

// Re-pinned by #3561: its `fold` reads the code of its function once, not once per element.
#[test]
fn adr_0106_listsum() {
    check(&Kernel {
        name: "listsum",
        source: Source::Kit {
            dir: "0106/una-listsum",
            file: "kernels.una",
            size: "listsum(5000000)",
            template: "listsum(SIZE)",
        },
        sizes: [1_000, 10_000],
        output: ["499500\n", "4995000\n"],
        counts: [
            &[
                "objects allocated: 5",
                "retains: 1",
                "releases: 5",
                "runtime calls: 6029",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_closure: 1",
                "runtime calls to una_rt_closure_code: 1",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_enter: 1001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 5",
                "retains: 1",
                "releases: 5",
                "runtime calls: 60029",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_closure: 1",
                "runtime calls to una_rt_closure_code: 1",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_enter: 10001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

// ADR 0107's kit: a small record per iteration, a list of `U8` built then read, two `Int`s.
// Re-pinned by #3320: 3 `una_rt_fixed` calls per iteration fewer, the `I64` methods inline.

#[test]
fn adr_0107_k1() {
    check(&Kernel {
        name: "k1",
        source: Source::Kit {
            dir: "0107/una-k1",
            file: "k1.una",
            size: "0..<5000000",
            template: "0..<SIZE",
        },
        sizes: [1_000, 10_000],
        output: ["502500\n", "50025000\n"],
        counts: [
            &[
                "objects allocated: 1003",
                "retains: 1",
                "releases: 1003",
                "runtime calls: 7020",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2000",
                "runtime calls to una_rt_release: 1003",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2000",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 10003",
                "retains: 1",
                "releases: 10003",
                "runtime calls: 70020",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 20000",
                "runtime calls to una_rt_release: 10003",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 20000",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

// Re-pinned by #3320: no `una_rt_fixed` call, and the `U64` hash, past the tagged range about
// three times in four, is the loop's state as its raw 64 bits, from a raw constant: it is
// never boxed nor unboxed in the loop, and its start is no object of the runtime. It is boxed
// once (`una_rt_box_u64`), for its text, when its last value lies past the tagged range, as at
// the first size and not at the second. The one retain, at every size, is that of the text of
// `h`, which `"{h}"`, an interpolation of one part, answers as its result.
#[test]
fn adr_0107_k2() {
    check(&Kernel {
        name: "k2",
        source: Source::Kit {
            dir: "0107/una-k2",
            file: "k2.una",
            size: "0..<2000000",
            template: "0..<SIZE",
        },
        sizes: [1_000, 10_000],
        output: ["14179590954923099957\n", "810539083506514661\n"],
        counts: [
            &[
                "objects allocated: 5",
                "retains: 1",
                "releases: 5",
                "runtime calls: 4025",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_box_u64: 1",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 40023",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn adr_0107_k3() {
    check(&Kernel {
        name: "k3",
        source: Source::Kit {
            dir: "0107/una-k3",
            file: "k3.una",
            size: "0..<10000000",
            template: "0..<SIZE",
        },
        sizes: [1_000, 10_000],
        output: ["498 501\n", "4998 5001\n"],
        counts: [
            &[
                "objects allocated: 5",
                "retains: 0",
                "releases: 3",
                "runtime calls: 1024",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "objects allocated: 5",
                "retains: 0",
                "releases: 3",
                "runtime calls: 10024",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
        ],
    });
}

// ADR 0108's kernels (its Evidence), in Una.

/// k5: a record of two texts and an `I64` passed to an out-of-line function as a shared use.
const K5: &str = "module main

kind Pair
  a: Text
  b: Text
  n: I64

consume(pair: Pair) -> I64 = pair.n

pub main() -> Unit
  uses @console: Console[print]
=
  const pair = Pair(a: \"left\", b: \"right\", n: 7)
  var total: I64 = 0
  for i in 0..<SIZE
    total = total.wrapping_add(by: consume(pair))
  @console.print(\"{total} {pair.a}\")
";

/// k6: a `Point` built each iteration and passed to an out-of-line generic function three
/// times.
const K6: &str = "module main

kind Point
  x: I64
  y: I64

held[T](value: T) -> T = value

pub main() -> Unit
  uses @console: Console[print]
=
  var total: I64 = 0
  var k: I64 = 0
  for i in 0..<SIZE
    const point = Point(x: k, y: 3)
    total = total.wrapping_add(by: held(point).x).wrapping_add(by: held(point).y).wrapping_add(by: held(point).x)
    k = k.wrapping_add(by: 1)
  @console.print(\"{total}\")
";

/// k6c: one `Point`, and a function called each iteration that passes it to generic code.
const K6C: &str = "module main

kind Point
  x: I64
  y: I64

held[T](value: T) -> T = value

through(point: Point) -> I64 = held(point).x

pub main() -> Unit
  uses @console: Console[print]
=
  const point = Point(x: 5, y: 3)
  var total: I64 = 0
  for i in 0..<SIZE
    total = total.wrapping_add(by: through(point))
  @console.print(\"{total} {point.y}\")
";

/// k7: a `Polygon` of three `Point`s built once per 1,000 iterations, and its field `a` read and
/// passed to generic code each iteration.
const K7: &str = "module main

kind Point
  x: I64
  y: I64

kind Polygon
  a: Point
  b: Point
  c: Point

held[T](value: T) -> T = value

pub main() -> Unit
  uses @console: Console[print]
=
  var poly = Polygon(a: Point(x: 0, y: 1), b: Point(x: 2, y: 3), c: Point(x: 4, y: 5))
  var total: I64 = 0
  var k: I64 = 0
  for i in 0..<SIZE
    if i mod 1000 == 0
      poly = Polygon(a: Point(x: k, y: 1), b: Point(x: 2, y: 3), c: Point(x: 4, y: 5))
    const a = held(poly.a)
    total = total.wrapping_add(by: a.x).wrapping_add(by: a.y)
    k = k.wrapping_add(by: 1)
  @console.print(\"{total}\")
";

// Re-pinned by #3320: 1 `una_rt_fixed` call per iteration fewer, the `I64` and
// `U64` methods inline.
#[test]
fn adr_0108_k5() {
    check(&Kernel {
        name: "k5",
        source: Source::Shape(K5),
        sizes: [1_000, 10_000],
        output: ["7000 left\n", "70000 left\n"],
        counts: [
            &[
                "objects allocated: 7",
                "retains: 3",
                "releases: 6",
                "runtime calls: 4032",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 3",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 1",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 4",
            ],
            &[
                "objects allocated: 7",
                "retains: 3",
                "releases: 6",
                "runtime calls: 40032",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 3",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 1",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 4",
            ],
        ],
    });
}

// Re-pinned by #3320: 4 `una_rt_fixed` calls per iteration fewer, the `I64` and
// `U64` methods inline.
#[test]
fn adr_0108_k6() {
    check(&Kernel {
        name: "k6",
        source: Source::Shape(K6),
        sizes: [1_000, 10_000],
        output: ["1002000\n", "100020000\n"],
        counts: [
            &[
                "objects allocated: 1003",
                "retains: 3001",
                "releases: 4003",
                "runtime calls: 20020",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1000",
                "runtime calls to una_rt_enter: 3000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 3000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2000",
                "runtime calls to una_rt_release: 4003",
                "runtime calls to una_rt_retain: 3001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3000",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 10003",
                "retains: 30001",
                "releases: 40003",
                "runtime calls: 200020",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 10000",
                "runtime calls to una_rt_enter: 30000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 30000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 20000",
                "runtime calls to una_rt_release: 40003",
                "runtime calls to una_rt_retain: 30001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 30000",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

// Re-pinned by #3320: 1 `una_rt_fixed` call per iteration fewer, the `I64` and
// `U64` methods inline.
#[test]
fn adr_0108_k6c() {
    check(&Kernel {
        name: "k6c",
        source: Source::Shape(K6C),
        sizes: [1_000, 10_000],
        output: ["5000 3\n", "50000 3\n"],
        counts: [
            &[
                "objects allocated: 6",
                "retains: 1000",
                "releases: 1004",
                "runtime calls: 9029",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1",
                "runtime calls to una_rt_enter: 2000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1001",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 2000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2",
                "runtime calls to una_rt_release: 1004",
                "runtime calls to una_rt_retain: 1000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 1001",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "objects allocated: 6",
                "retains: 10000",
                "releases: 10004",
                "runtime calls: 90029",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1",
                "runtime calls to una_rt_enter: 20000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 10001",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 20000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2",
                "runtime calls to una_rt_release: 10004",
                "runtime calls to una_rt_retain: 10000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 10001",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
        ],
    });
}

// Re-pinned by #3320: 3 `una_rt_fixed` calls per iteration fewer, the `I64` and
// `U64` methods inline.
#[test]
fn adr_0108_k7() {
    check(&Kernel {
        name: "k7",
        source: Source::Shape(K7),
        sizes: [1_000, 10_000],
        output: ["1000\n", "45010000\n"],
        counts: [
            &[
                "objects allocated: 10",
                "retains: 3007",
                "releases: 3016",
                "runtime calls: 13053",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 7",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 18",
                "runtime calls to una_rt_release: 3010",
                "runtime calls to una_rt_retain: 3001",
                "runtime calls to una_rt_reuse: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2000",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 37",
                "retains: 30034",
                "releases: 30070",
                "runtime calls: 130197",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 34",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 99",
                "runtime calls to una_rt_release: 30037",
                "runtime calls to una_rt_retain: 30001",
                "runtime calls to una_rt_reuse: 10",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 20000",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

// The minimal shapes of the cards that measure their progress with these counters.

/// #3161: `at` then `or_else` over a `List[Int]`, twice per element (`sum_pairs`).
const SUM_PAIRS: &str = "module main

sum_pairs(xs: List[Int]) -> Int
=
  var total = 0
  for i in 1..<xs.len
    total = total + xs.at(index: i).or_else(default: 0) + xs.at(index: i - 1).or_else(default: 0)
  total

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[Int] = []
  for i in 0..<SIZE
    xs = xs.append(item: i mod 1000)
  @console.print(\"{sum_pairs(xs)}\")
";

/// #3162: `==` on two `Option[U8]` read from lists (`same_at`), once per element.
const SAME_AT: &str = "module main

same_at(a: List[U8], b: List[U8], i: Int) -> Bool = a.at(index: i) == b.at(index: i)

pub main() -> Unit
  uses @console: Console[print]
=
  var a: List[U8] = []
  var b: List[U8] = []
  var x: U8 = 0
  for i in 0..<SIZE
    a = a.append(item: x)
    b = b.append(item: x.wrapping_mul(by: 3))
    x = x.wrapping_add(by: 7)
  var same = 0
  for i in 0..<SIZE
    if same_at(a, b, i)
      same = same + 1
  @console.print(\"{same}\")
";

/// ADR 0107 amendment of 2026-12-20, item 12, kernel 5: `xs.at(index: i) == ys.at(index: j)`
/// over a `List[U8]`, with `j` 128 past `i`, so that the last 128 reads of `ys` are `None`.
const SAME_AT_IJ: &str = "module main

same_at(xs: List[U8], ys: List[U8], i: Int, j: Int) -> Bool = xs.at(index: i) == ys.at(index: j)

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[U8] = []
  var ys: List[U8] = []
  var x: U8 = 0
  for i in 0..<SIZE
    xs = xs.append(item: x)
    ys = ys.append(item: x.wrapping_mul(by: 3))
    x = x.wrapping_add(by: 7)
  var same = 0
  for i in 0..<SIZE
    if same_at(xs, ys, i, j: i + 128)
      same = same + 1
  @console.print(\"{same}\")
";

/// ADR 0107 amendment of 2026-12-20, item 12, kernel 2: `sum_pairs` over a `List[U8]`.
const SUM_PAIRS_U8: &str = "module main

sum_pairs(xs: List[U8]) -> Int
=
  var total = 0
  for i in 1..<xs.len
    total = total + xs.at(index: i).or_else(default: 0).to_int() + xs.at(index: i - 1).or_else(default: 0).to_int()
  total

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[U8] = []
  var x: U8 = 0
  for i in 0..<SIZE
    xs = xs.append(item: x)
    x = x.wrapping_add(by: 7)
  @console.print(\"{sum_pairs(xs)}\")
";

/// ADR 0107 amendment of 2026-12-20, item 12, kernel 2: the same pairs over a `List[Bool]`.
const SAME_PAIRS_BOOL: &str = "module main

same_pairs(xs: List[Bool]) -> Int
=
  var count = 0
  for i in 1..<xs.len
    const a = xs.at(index: i).or_else(default: false)
    const b = xs.at(index: i - 1).or_else(default: true)
    if a == b
      count = count + 1
  count

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[Bool] = []
  for i in 0..<SIZE
    xs = xs.append(item: i mod 3 == 0)
  @console.print(\"{same_pairs(xs)}\")
";

/// ADR 0107 amendment of 2026-12-20, item 12, kernel 3: an option from `at`, passed to a
/// generic function three times per element.
const AT_INTO_GENERIC: &str = "module main

--- The value of `o`, or `d`: generic, so `o` crosses as a word.
value_or[T](o: Option[T], d: T) -> T = o.or_else(default: d)

sum_thrice(xs: List[Int]) -> Int
=
  var total = 0
  for i in 0..<xs.len
    const o = xs.at(index: i)
    total = total + value_or(o, d: 0) + value_or(o, d: 1) + value_or(o, d: 2)
  total

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[Int] = []
  for i in 0..<SIZE
    xs = xs.append(item: i mod 1000)
  @console.print(\"{sum_thrice(xs)}\")
";

/// ADR 0107 amendment of 2026-12-20, item 12, kernel 4: an option read from a
/// `List[Option[Int]]` and passed to generic code.
const OPTIONS_INTO_GENERIC: &str = "module main

--- The value of `o`, or `d`: generic, so `o` crosses as a word.
value_or[T](o: Option[T], d: T) -> T = o.or_else(default: d)

sum_options(xs: List[Option[Int]]) -> Int
=
  var total = 0
  for o in xs
    total = total + value_or(o, d: 1)
  total

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[Option[Int]] = []
  for i in 0..<SIZE
    xs = xs.append(item: if i mod 2 == 0 then Some(i mod 1000) else None)
  @console.print(\"{sum_options(xs)}\")
";

/// #3313: `min` and `max` at `Int`, and `<`, `==`, `min` and `max` on a type parameter at `Int`,
/// `U8` and `I16`, all on small integers, with one `<` of two texts per iteration, which the runtime
/// compares.
const INTEGER_ORDER: &str = "module main

--- The larger of `a` and `b`.
larger[T: Ord](a: T, b: T) -> T = if a < b then b else a

--- The lesser of `a` and `b`, by the prelude.
lesser[T: Ord](a: T, b: T) -> T = min(a, b: b)

--- The greater of `a` and `b`, by the prelude.
greater[T: Ord](a: T, b: T) -> T = max(a, b: b)

--- 1 when `a` equals `b`, else 0.
same[T: Eq](a: T, b: T) -> Int = if a == b then 1 else 0

pub main() -> Unit
  uses @console: Console[print]
=
  const byte: U8 = 200
  const other: U8 = 100
  const below: I16 = -300
  const above: I16 = 40
  var total = 0
  for i in 0..<SIZE
    const x = i mod 7
    total = total + min(x, b: 3) + max(x, b: 4) + larger(x, b: 2) + lesser(x, b: 5)
    total = total + same(x, b: 6) + larger(byte, b: other).to_int()
    total = total + greater(x, b: 1) + greater(below, b: above).to_int()
    total = total + lesser(below, b: above).to_int() + larger(above, b: below).to_int()
    total = total + same(larger(\"fig\", b: \"pear\"), b: \"pear\")
  @console.print(\"{total}\")
";

/// ADR 0107 rules 1 and 4, P1: FNV-1a over 32 bits of a `List[U8]`, whose `bit_xor` and
/// `wrapping_mul` on `U32` native code computes raw and inline, with no `una_rt_fixed` call.
const HASH_U32: &str = "module main

--- FNV-1a over 32 bits of the bytes of `xs`.
hash(xs: List[U8]) -> U32
=
  var h: U32 = 2166136261
  for x in xs
    h = h.bit_xor(mask: x.to_u32()).wrapping_mul(by: 16777619)
  h

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[U8] = []
  var x: U8 = 0
  for i in 0..<SIZE
    xs = xs.append(item: x)
    x = x.wrapping_add(by: 7)
  @console.print(\"{hash(xs)}\")
";

/// ADR 0107 rules 1, 4 and 7, P2b of #3319: [`HASH_U32`] with one call per byte of a helper
/// whose parameters, a `U32` and a `U8`, and whose `U32` result are raw, in their machine
/// types.
const RAW_CALLS_U32: &str = "module main

--- One step of FNV-1a over 32 bits.
step(h: U32, b: U8) -> U32 = h.bit_xor(mask: b.to_u32()).wrapping_mul(by: 16777619)

--- FNV-1a over 32 bits of the bytes of `xs`, one call of `step` per byte.
hash(xs: List[U8]) -> U32
=
  var h: U32 = 2166136261
  for x in xs
    h = step(h, b: x)
  h

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[U8] = []
  var x: U8 = 0
  for i in 0..<SIZE
    xs = xs.append(item: x)
    x = x.wrapping_add(by: 7)
  @console.print(\"{hash(xs)}\")
";

/// ADR 0107 rules 1 and 4, P2a (#3351): per iteration, unary `-` of a raw `I32`, the result of
/// a method and a conversion, and of a helper's parameter, a word, with raw `+` and `*` and
/// conversions beside them. The word path called `una_rt_int_neg` for each `-`,
/// twice per iteration; the raw path calls nothing.
const NEG_I32: &str = "module main

--- The negation of `x`, a word, computed raw.
flip(x: I32) -> I32
  requires x > -2147483648
=
  -x

--- The sum, over `i` in `0..<n`, of `3 * (i mod 1024) - (i mod 1024)` and of `-i`, as `I32`.
mixed(n: Int) -> I32
  requires n >= 0 and n <= 100000
=
  var total: I32 = 0
  for i in 0..<n
    const low = i.to_u32().bit_and(mask: 1023).to_i32()
    const negated = -low
    const tripled = low * 3
    const step = tripled + negated
    total = total.wrapping_add(by: step).wrapping_add(by: flip(i.to_i32()))
  total

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"{mixed(SIZE)}\")
";

/// ADR 0107 rule 1 (:56), #3352: per iteration, the Euclidean `/` and `mod` of an `I32` that
/// runs from -50,000 upward, by 7 and by -7. The word path called `una_rt_int_div` or
/// `una_rt_int_mod` for each, four times per iteration; the raw path calls neither. (A variable
/// divisor in a verified program needs a guard on `Int`, whose own `/` or `mod` is a word
/// operation; the unit tests of `una-codegen` and `native_faults` cover raw divisors.)
const DIV_I32: &str = "module main

--- The sum, over `i` in `0..<n`, of the Euclidean quotients and remainders of `i - 50000` by
--- 7 and by -7, as `I32`.
mixed(n: Int) -> I32
  requires n >= 0 and n <= 100000
=
  var total: I32 = 0
  for i in 0..<n
    const a = i.to_i32() - 50000
    const q = a / 7
    const r = a mod 7
    const p = a / -7
    const m = a mod -7
    total = total.wrapping_add(by: q).wrapping_add(by: r).wrapping_add(by: p).wrapping_add(by: m)
  total

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"{mixed(SIZE)}\")
";

/// #3026, #3065: an append to a list in a record field, by a function that takes the record by
/// `edit`, once per call. Since #3377 (ADR 0107 rule 6, R6b) `grow` returns the record and its
/// unit as multiple results, which the caller binds directly: per call, no tuple (one object,
/// one `una_rt_data`, two `una_rt_push`, its release), no `una_rt_take_field` and `una_rt_field`
/// to read it back. Since #3378 the callee moves the record into its result and the loop moves
/// it to the next iteration, so generated code retains it at no call.
const FIELD_APPEND: &str = "module main

pub kind Holder
  items: List[Int]
  count: Int

grow(edit box: Holder, item: Int) -> Unit
=
  box.items = box.items.append(item)

pub main() -> Unit
  uses @console: Console[print]
=
  var box = Holder(items: [], count: 0)
  for turn in 0..<SIZE
    grow(edit box, item: turn)
  @console.print(\"{box.items.len}\")
";

/// ADR 0107 rule 6 (#1497, R6b, #3377), a fallback site: the call of `FIELD_APPEND`'s shape
/// under `if error use`, whose result the handling clause takes whole, so the caller makes the
/// tuple of the callee's results (plan 2.5, fidelity M1; the follow-up card #3379). The callee
/// moves the record into its results, and the loop moves it to the next iteration (#3378); the
/// call retains it once, since the handling clause still needs it, so the list is copied at
/// every call.
const FIELD_APPEND_HANDLED: &str = "module main

pub kind Holder
  items: List[Int]
  count: Int

pub kind Fault = | Full

grow(edit box: Holder, item: Int) -> Int
  fails Fault
=
  if item < 0
    fail Full
  box.items = box.items.append(item)
  item

pub main() -> Unit
  uses @console: Console[print]
=
  var box = Holder(items: [], count: 0)
  var sum = 0
  for turn in 0..<SIZE
    const got = grow(edit box, item: turn)
      if error use 0
    sum = sum + got
  @console.print(\"{box.items.len} {sum}\")
";

#[test]
fn append_to_a_list_in_a_record_field_under_if_error_use() {
    check(&Kernel {
        name: "field_append_handled",
        source: Source::Shape(FIELD_APPEND_HANDLED),
        sizes: [1_000, 10_000],
        output: ["1000 499500\n", "10000 49995000\n"],
        counts: [
            &[
                "lists, maps and texts copied: 1000",
                "objects allocated: 3007",
                "retains: 3001",
                "releases: 6006",
                "runtime calls: 19033",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 2001",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 4002",
                "runtime calls to una_rt_release: 4006",
                "runtime calls to una_rt_retain: 1000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 2001",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "lists, maps and texts copied: 10000",
                "objects allocated: 30007",
                "retains: 30001",
                "releases: 60006",
                "runtime calls: 190033",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 20001",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 40002",
                "runtime calls to una_rt_release: 40006",
                "runtime calls to una_rt_retain: 10000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 20001",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
        ],
    });
}

#[test]
fn at_or_else_over_a_list_of_int() {
    check(&Kernel {
        name: "sum_pairs",
        source: Source::Shape(SUM_PAIRS),
        sizes: [1_000, 10_000],
        output: ["998001\n", "9989001\n"],
        counts: [
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 6023",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_at_read: 1998",
                "runtime calls to una_rt_budget: 1999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 60023",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_at_read: 19998",
                "runtime calls to una_rt_budget: 19999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn equality_of_option_u8() {
    check(&Kernel {
        name: "same_at",
        source: Source::Shape(SAME_AT),
        sizes: [1_000, 10_000],
        output: ["8\n", "79\n"],
        counts: [
            &[
                "objects allocated: 5",
                "retains: 1",
                "releases: 5",
                "runtime calls: 8024",
                "runtime calls to una_rt_append_owned: 2000",
                "runtime calls to una_rt_at_read: 2000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_list: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 5",
                "retains: 1",
                "releases: 5",
                "runtime calls: 80024",
                "runtime calls to una_rt_append_owned: 20000",
                "runtime calls to una_rt_at_read: 20000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_list: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 5",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn append_to_a_list_in_a_record_field_across_calls() {
    check(&Kernel {
        name: "field_append",
        source: Source::Shape(FIELD_APPEND),
        sizes: [1_000, 10_000],
        output: ["1000\n", "10000\n"],
        counts: [
            &[
                "lists, maps and texts copied: 1",
                "objects allocated: 6",
                "retains: 1002",
                "releases: 1007",
                "runtime calls: 10029",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2002",
                "runtime calls to una_rt_release: 1006",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_reuse: 1000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2001",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "lists, maps and texts copied: 1",
                "objects allocated: 6",
                "retains: 10002",
                "releases: 10007",
                "runtime calls: 100029",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 20002",
                "runtime calls to una_rt_release: 10006",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_reuse: 10000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 20001",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn at_or_else_over_a_list_of_u8() {
    check(&Kernel {
        name: "sum_pairs_u8",
        source: Source::Shape(SUM_PAIRS_U8),
        sizes: [1_000, 10_000],
        output: ["252951\n", "2547495\n"],
        counts: [
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 5023",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_at_read: 1998",
                "runtime calls to una_rt_budget: 1999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 50023",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_at_read: 19998",
                "runtime calls to una_rt_budget: 19999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn at_or_else_over_a_list_of_bool() {
    check(&Kernel {
        name: "same_pairs_bool",
        source: Source::Shape(SAME_PAIRS_BOOL),
        sizes: [1_000, 10_000],
        output: ["333\n", "3333\n"],
        counts: [
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 6023",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_at_read: 1998",
                "runtime calls to una_rt_budget: 1999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 60023",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_at_read: 19998",
                "runtime calls to una_rt_budget: 19999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn an_option_from_at_into_generic_code() {
    check(&Kernel {
        name: "at_into_generic",
        source: Source::Shape(AT_INTO_GENERIC),
        sizes: [1_000, 10_000],
        output: ["1498500\n", "14985000\n"],
        counts: [
            &[
                "objects allocated: 1004",
                "retains: 1",
                "releases: 1004",
                "runtime calls: 15026",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_at: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 3001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 3001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_or_else: 3000",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 1004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 10004",
                "retains: 1",
                "releases: 10004",
                "runtime calls: 150026",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_at: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 30001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 30001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_or_else: 30000",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 10004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn an_option_from_a_list_of_options_into_generic_code() {
    check(&Kernel {
        name: "options_into_generic",
        source: Source::Shape(OPTIONS_INTO_GENERIC),
        sizes: [1_000, 10_000],
        output: ["250000\n", "2500000\n"],
        counts: [
            &[
                "objects allocated: 504",
                "retains: 501",
                "releases: 1004",
                "runtime calls: 10026",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 500",
                "runtime calls to una_rt_enter: 1001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 1500",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_or_else: 1000",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 500",
                "runtime calls to una_rt_release: 504",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 5004",
                "retains: 5001",
                "releases: 10004",
                "runtime calls: 100026",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 5000",
                "runtime calls to una_rt_enter: 10001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_mod: 15000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_or_else: 10000",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 5000",
                "runtime calls to una_rt_release: 5004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

/// ADR 0107 amendment of 2026-12-20, item 12: kernel 1 at the signed sizes, 10^5, 10^6 and
/// 10^7 iterations, counted only. The objects allocated besides those of `una_rt_data` (the
/// states and tuples of the loops) are as many at every size, so no `at` allocates an `Option`
/// object per read once step A lands. Since rule 6 (#1497), the calls of `una_rt_data` are as
/// many at every size too, so the loop allocates nothing per iteration: "After rule 6 (#1497):
/// **0 allocations in the loop**". The output is checked at each size too.
#[test]
fn at_or_else_allocates_no_option_per_read_at_the_signed_sizes() {
    let kernel = Kernel {
        name: "sum_pairs_signed",
        source: Source::Shape(SUM_PAIRS),
        sizes: [0, 0],
        output: ["", ""],
        counts: [
            &[
                "objects allocated: 2006",
                "retains: 2002",
                "releases: 4007",
                "runtime calls: 16037",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 2002",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 4000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 3003",
                "runtime calls to una_rt_release: 3007",
                "runtime calls to una_rt_retain: 1001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 20006",
                "retains: 20002",
                "releases: 40007",
                "runtime calls: 160037",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 20002",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 40000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 30003",
                "runtime calls to una_rt_release: 30007",
                "runtime calls to una_rt_retain: 10001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    };
    let mut besides = Vec::new();
    let mut tuples = Vec::new();
    for size in [100_000_usize, 1_000_000, 10_000_000] {
        let (output, report) = run(&kernel, size);
        let expected: u64 = (1..size as u64).map(|i| i % 1000 + (i - 1) % 1000).sum();
        assert_eq!(output, format!("{expected}\n"), "sum_pairs at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        let count = |prefix: &str| -> i64 {
            report
                .iter()
                .find_map(|line| line.strip_prefix(prefix))
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("no `{prefix}` at {size}: {report:?}"))
        };
        // An entry point never called has no line in the report.
        let data = called(&report, "una_rt_data");
        besides.push((size, count("objects allocated: ") - data));
        tuples.push((size, data));
    }
    assert!(
        besides.windows(2).all(|pair| pair[0].1 == pair[1].1),
        "the objects allocated besides una_rt_data grow with the size: {besides:?}"
    );
    assert!(
        tuples.windows(2).all(|pair| pair[0].1 == pair[1].1),
        "the calls of una_rt_data grow with the size: {tuples:?}"
    );
}

/// The calls of the runtime's `entry` that `report` counts: 0 when it has no line for it, as
/// for an entry point the run never called.
fn called(report: &[String], entry: &str) -> i64 {
    let prefix = format!("runtime calls to {entry}: ");
    report
        .iter()
        .find_map(|line| line.strip_prefix(prefix.as_str()))
        .map_or(0, |n| n.parse().unwrap())
}

/// A loop of `SIZE` iterations whose state has `k` items, by turns two `Int`s, a `Bool` and a
/// `List[Int]` grown by `append`, and the line it prints: each `Int` item `j` sums `i × (j +
/// 1)`, a `Bool` is `true` after an odd count, and a list's length is printed.
fn state_items(k: usize) -> String {
    let mut declared = String::new();
    let mut updated = String::new();
    let mut printed = Vec::new();
    for j in 0..k {
        match j % 4 {
            0 | 1 => {
                declared.push_str(&format!("  var s{j} = 0\n"));
                updated.push_str(&format!("    s{j} = s{j} + i * {}\n", j + 1));
                printed.push(format!("{{s{j}}}"));
            }
            2 => {
                declared.push_str(&format!("  var s{j} = false\n"));
                updated.push_str(&format!("    s{j} = not s{j}\n"));
                printed.push(format!("{{s{j}}}"));
            }
            _ => {
                declared.push_str(&format!("  var s{j}: List[Int] = []\n"));
                updated.push_str(&format!("    s{j} = s{j}.append(item: i mod 7)\n"));
                printed.push(format!("{{s{j}.len}}"));
            }
        }
    }
    format!(
        "module main\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n{declared}  for i in 0..<SIZE\n{updated}  @console.print(\"{}\")\n",
        printed.join(" ")
    )
}

/// What [`state_items`] of `k` items prints at `size`.
fn state_items_output(k: usize, size: usize) -> String {
    let n = size as u64;
    let line: Vec<String> = (0..k as u64)
        .map(|j| match j % 4 {
            0 | 1 => ((j + 1) * n * (n - 1) / 2).to_string(),
            2 => (n % 2 == 1).to_string(),
            _ => n.to_string(),
        })
        .collect();
    format!("{}\n", line.join(" "))
}

/// ADR 0107 rule 6 (#1497) and its cost table, "loop iteration with k state items: none" (the
/// 1 allocation, k pushes and 1 release of a tuple per iteration before it): a loop of k = 1,
/// 2, 4 and 8 state items at 1,000, 10,000 and 100,000 iterations calls `una_rt_data` and
/// `una_rt_push` as many times at every size. A debug run exits with 0 only when `live()` and
/// `faults()` are 0 once `main` returns (`runtime::run`), which [`run`] checks. The output is
/// checked at each size too.
#[test]
fn loop_state_items_allocate_nothing_per_iteration_1497() {
    for k in [1_usize, 2, 4, 8] {
        let kernel = Kernel {
            name: String::leak(format!("state_items_{k}")),
            source: Source::Shape(String::leak(state_items(k))),
            sizes: [0, 0],
            output: ["", ""],
            counts: [&[], &[]],
        };
        let mut counts = Vec::new();
        for size in [1_000_usize, 10_000, 100_000] {
            let (output, report) = run(&kernel, size);
            assert_eq!(output, state_items_output(k, size), "{k} items at {size}");
            if !cfg!(debug_assertions) {
                assert!(
                    report.is_empty(),
                    "a release runtime reported counts: {report:?}"
                );
                continue;
            }
            counts.push((
                size,
                called(&report, "una_rt_data"),
                called(&report, "una_rt_push"),
            ));
        }
        assert!(
            counts
                .windows(2)
                .all(|pair| (pair[0].1, pair[0].2) == (pair[1].1, pair[1].2)),
            "{k} items: the calls of una_rt_data and una_rt_push grow with the size: {counts:?}"
        );
    }
}

/// ADR 0107 rule 6 (#1497, R6b, #3377), "call with `edit` arguments: no tuple" at a call site
/// that unpacks the results at once: `field_append` at 1,000, 10,000 and 100,000 calls makes as
/// many objects and calls `una_rt_data` as many times at every size (the `Holder` and the
/// run's own), copies its list once, and keeps its ownership balance; the run exits with 0,
/// so the debug runtime found no value still referenced after `main` and none used after its
/// release (`runtime::run`). The output is checked at each size too.
#[test]
fn edit_call_results_allocate_nothing_per_call_1497() {
    let kernel = Kernel {
        name: "field_append_scaled",
        source: Source::Shape(FIELD_APPEND),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut counts = Vec::new();
    for size in [1_000_usize, 10_000, 100_000] {
        let (output, report) = run(&kernel, size);
        assert_eq!(output, format!("{size}\n"), "at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        assert_eq!(
            count(&report, "lists, maps and texts copied"),
            1,
            "at {size}"
        );
        assert_eq!(balance(&report), 1, "at {size}");
        counts.push((
            size,
            count(&report, "objects allocated"),
            called(&report, "una_rt_data"),
        ));
    }
    assert!(
        counts
            .windows(2)
            .all(|pair| (pair[0].1, pair[0].2) == (pair[1].1, pair[1].2)),
        "the objects allocated and the calls of una_rt_data grow with the calls: {counts:?}"
    );
}

/// A loop whose state is a list, a text, a promoted `Int` and an `Int`, the first two updated by
/// a call that takes them by `edit` (ADR 0107 rule 6, #3378).
const TAIL_MOVES: &str = "module main

grow(edit xs: List[Int], edit line: Text, item: Int) -> Int
=
  xs = xs.append(item: item)
  line = \"{line}x\"
  xs.len

pub main() -> Unit
  uses @console: Console[print]
=
  var kept: List[Int] = []
  var marks = \"\"
  var big = 4611686018427387904
  var last = 0
  for i in 0..<SIZE
    last = grow(edit kept, line: edit marks, item: i)
    big = big + 1
  @console.print(\"{kept.len} {marks.len} {big} {last}\")
";

/// ADR 0107 rule 6 (#3378): the state of a loop and the results of a call with `edit` arguments
/// move at the tail. At 10, 100 and 1,000 iterations no tail retains a word. An iteration
/// retains one word, the text that `"{line}x"` converts to text, and releases two: the reference
/// of `line` to that text, before the append in place, and the promoted `Int` that the next one
/// replaces. Two retains stand outside the loop, of the literals that `marks` and `big` start
/// from. One text is copied in a run, at every size: the literal `""`, which the runtime keeps,
/// so the first append makes a new text and the later ones update it in place. No list is
/// copied, and the ownership balance is the same at every size. The run exits with 0, so the
/// debug runtime found no value still referenced after `main` and none used after its release
/// (`runtime::run`). The output is checked at each size too.
#[test]
fn state_and_edit_results_move_at_the_tail_3378() {
    let kernel = Kernel {
        name: "tail_moves",
        source: Source::Shape(TAIL_MOVES),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut counts = Vec::new();
    for size in [10_usize, 100, 1_000] {
        let (output, report) = run(&kernel, size);
        let big = 4_611_686_018_427_387_904_u64 + size as u64;
        assert_eq!(output, format!("{size} {size} {big} {size}\n"), "at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        assert_eq!(
            count(&report, "lists, maps and texts copied"),
            1,
            "at {size}"
        );
        let iterations = i64::try_from(size).unwrap();
        assert_eq!(
            called(&report, "una_rt_retain"),
            iterations + 2,
            "at {size}"
        );
        counts.push((
            size,
            called(&report, "una_rt_release") - 2 * iterations,
            balance(&report),
        ));
    }
    assert!(
        counts
            .windows(2)
            .all(|pair| (pair[0].1, pair[0].2) == (pair[1].1, pair[1].2)),
        "(size, releases less two per iteration, balance) moves with the size: {counts:?}"
    );
}

/// Two lists change places `SIZE` times, then the next iteration fails, with the state that the
/// last one moved to it.
const FAILURE_AFTER_A_MOVE: &str = "module main

pub kind Limit = | Over

turned(n: Int, limit: Int) -> Int
  fails Limit
=
  var a = [1]
  var b = [2, 2]
  for i in 0..<n
    if i == limit
      fail Over
    const before = a
    a = b
    b = before
  a.len

pub main() -> Unit
  uses @console: Console[print]
=
  const got = turned(SIZE + 1, limit: SIZE)
    if error use 0
  @console.print(\"{got} over\")
";

/// Two lists change places `SIZE` times; `stop` ends the last iteration with the new state.
const STOP_AFTER_A_MOVE: &str = "module main

turned(n: Int, last: Int) -> Int
=
  var a = [1]
  var b = [2, 2]
  for i in 0..<n
    const before = a
    a = b
    b = before
    stop when i == last
  a.len * 10 + b.len

pub main() -> Unit
  uses @console: Console[print]
=
  const got = turned(SIZE + 5, last: SIZE - 1)
  @console.print(\"{got} stop\")
";

/// Two lists change places in the `SIZE` iterations of a `for until`.
const UNTIL_MOVES: &str = "module main

turned(n: Int) -> Int
  requires n >= 0
=
  var left: Nat = n
  var a = [1]
  var b = [2, 2]
  for until left == 0 decreases left
    const before = a
    a = b
    b = before
    left = left - 1
  a.len * 10 + b.len

pub main() -> Unit
  uses @console: Console[print]
=
  const got = turned(SIZE)
  @console.print(\"{got} until\")
";

/// Two lists change places in the `SIZE` iterations of a `for ever`, whose `on stop` appends to
/// one of them in place.
const ON_STOP_MOVES: &str = "module main

turned(n: Int) -> Int
  diverges
=
  var left = n
  var a = [1]
  var b = [2, 2]
  for ever
    stop when left == 0
    const before = a
    a = b
    b = before
    left = left - 1
  on stop
    a = a.append(item: 7)
  a.len * 10 + b.len

pub main() -> Unit
  uses @console: Console[print]
  diverges
=
  const got = turned(SIZE)
  @console.print(\"{got} ever\")
";

/// As [`ON_STOP_MOVES`], but the loop fails after `SIZE` iterations: `on stop` has the state from
/// before the loop.
const ON_STOP_AFTER_A_FAILURE: &str = "module main

pub kind Limit = | Over

turned(n: Int) -> Int
  uses @console: Console[print]
  fails Limit
  diverges
=
  var left = n
  var a = [1]
  var b = [2, 2]
  for ever
    if left == 0
      fail Over
    const before = a
    a = b
    b = before
    left = left - 1
  on stop
    a = a.append(item: 7)
    @console.print(\"{a.len} {b.len}\")
  a.len

pub main() -> Unit
  uses @console: Console[print]
  diverges
=
  const got = turned(SIZE)
    if error use 0
  @console.print(\"{got} over\")
";

/// ADR 0107 rule 6 (#3378): the state moves on every way out of a loop's body. Each kernel makes
/// two lists, `a` and `b`, which change places at every iteration, and counts down or compares
/// small integers, which no count touches. The expected counts, from the rules:
///
/// - An iteration calls neither `una_rt_retain` nor `una_rt_release`. `const before = a`, `a = b`
///   and `b = before` are last uses, which move, so the body owns two words at its tail, and
///   the two list items of the state take over both references. A tail that retained its items
///   and released the body's words would add two of each. So the retains, the releases and the
///   objects of a run do not change with its size.
/// - The initial lists move into the loop, at their last use: no retain outside it either. A
///   `for ever` with `on stop` also keeps a copy of its initial state for a failure, and retains
///   each of the two lists once for it, before the loop: 2 calls of `una_rt_retain` in all.
/// - A failure releases the two lists that the failing iteration owns, and a `stop`, a `for
///   until` and a `for ever` hand them to what follows the loop, which releases them.
/// - No list is copied. The `on stop` that appends holds the only reference: after a `stop` the
///   saved copy is released before it runs, and after a failure the loop's state is.
///
/// The sizes are odd, so that the lists end in each other's place and the lengths printed tell
/// `a`, which starts with one item, from `b`, which starts with two. Each run exits with 0, so
/// the debug runtime found no value released too often, used after its release or still
/// referenced at the end.
#[test]
fn the_state_moves_on_every_way_out_of_a_loop_3378() {
    // Each kernel, its source, its output and its calls of `una_rt_retain`.
    let cases = [
        ("tail_failure", FAILURE_AFTER_A_MOVE, "0 over\n", 0),
        ("tail_stop", STOP_AFTER_A_MOVE, "21 stop\n", 0),
        ("tail_until", UNTIL_MOVES, "21 until\n", 0),
        ("tail_on_stop", ON_STOP_MOVES, "31 ever\n", 2),
        (
            "tail_on_stop_failure",
            ON_STOP_AFTER_A_FAILURE,
            "2 2\n0 over\n",
            2,
        ),
    ];
    for (name, source, expected, retained) in cases {
        let kernel = Kernel {
            name,
            source: Source::Shape(source),
            sizes: [0, 0],
            output: ["", ""],
            counts: [&[], &[]],
        };
        let mut counts = Vec::new();
        for size in [11_usize, 101, 1_001] {
            let (output, report) = run(&kernel, size);
            assert_eq!(output, expected, "{name} at {size}");
            if !cfg!(debug_assertions) {
                assert!(
                    report.is_empty(),
                    "a release runtime reported counts: {report:?}"
                );
                continue;
            }
            assert_eq!(
                called(&report, "una_rt_retain"),
                retained,
                "{name} at {size}: {report:?}"
            );
            assert_eq!(
                count(&report, "lists, maps and texts copied"),
                0,
                "{name} at {size}: {report:?}"
            );
            counts.push((
                size,
                ["objects allocated", "retains", "releases"].map(|what| count(&report, what)),
            ));
        }
        assert!(
            counts.windows(2).all(|pair| pair[0].1 == pair[1].1),
            "{name}: (size, [objects, retains, releases]) moves with the size: {counts:?}"
        );
    }
}

/// ADR 0107 rule 6 (#1497, R6c): `set` on a list that only the loop holds, at its last use, so
/// the runtime updates it in place. Before R6c, `una_rt_set_owned` made the tuple of the new
/// list and `unit` at every call, which the loop then took apart: 1,006 objects at 1,000 calls
/// and 10,006 at 10,000, with 2,000 and 20,000 retains, 3,004 and 30,004 releases, and 1,000
/// and 10,000 calls each of `una_rt_field` and `una_rt_take_field`. Now the call returns the
/// list alone, and the objects are the run's own, 6 at every size. The balance, 2, is the
/// same before and after.
const SET_IN_PLACE: &str = "module main

pub main() -> Unit
  uses @console: Console[print]
=
  var xs: List[Int] = [0, 0, 0, 0, 0, 0, 0, 0]
  for i in 0..<SIZE
    set(edit xs, index: i mod 8, item: i)
  @console.print(\"{xs.len} {xs.at(index: 7).or_else(default: 0)}\")
";

#[test]
fn set_on_a_list_held_once_in_a_loop() {
    check(&Kernel {
        name: "set_in_place",
        source: Source::Shape(SET_IN_PLACE),
        sizes: [1_000, 10_000],
        output: ["8 999\n", "8 9999\n"],
        counts: [
            &[
                "objects allocated: 6",
                "retains: 0",
                "releases: 4",
                "runtime calls: 4036",
                "runtime calls to una_rt_at_read: 1",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 8",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_set_owned_list: 1000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 1004",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "objects allocated: 6",
                "retains: 0",
                "releases: 4",
                "runtime calls: 40036",
                "runtime calls to una_rt_at_read: 1",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 8",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_set_owned_list: 10000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 10004",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
        ],
    });
}

/// ADR 0107 rule 6 (#1497, R6c), "the result of `set_owned`: no tuple": `SET_IN_PLACE` at
/// 1,000, 10,000 and 100,000 calls makes as many objects at every size (the run's own), copies
/// no list, calls neither `una_rt_set_owned` nor `una_rt_set`, which make the tuple, nor
/// `una_rt_data`, and keeps its ownership balance. So each call is O(1) and allocates nothing.
/// The run exits with 0, so the debug runtime found no value still referenced after `main`
/// and none used after its release (`runtime::run`). The output is checked at each size too.
#[test]
fn set_results_allocate_nothing_per_call_1497() {
    let kernel = Kernel {
        name: "set_in_place_scaled",
        source: Source::Shape(SET_IN_PLACE),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut counts = Vec::new();
    for size in [1_000_usize, 10_000, 100_000] {
        let (output, report) = run(&kernel, size);
        assert_eq!(output, format!("8 {}\n", size - 1), "at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        assert_eq!(
            count(&report, "lists, maps and texts copied"),
            0,
            "at {size}"
        );
        assert_eq!(balance(&report), 2, "at {size}");
        for entry in ["una_rt_set_owned", "una_rt_set", "una_rt_data"] {
            assert_eq!(called(&report, entry), 0, "{entry} at {size}");
        }
        assert_eq!(
            called(&report, "una_rt_set_owned_list"),
            i64::try_from(size).unwrap(),
            "at {size}"
        );
        counts.push((size, count(&report, "objects allocated")));
    }
    assert!(
        counts.windows(2).all(|pair| pair[0].1 == pair[1].1),
        "the objects allocated grow with the calls: {counts:?}"
    );
}

/// ADR 0107 rule 6, amendment of 2026-12-20 on joins (#3359): an `if` with `else` and a `when`
/// in a loop, which update an `Int`, a `Bool`, a `List[Int]` grown by `append` and a `Text`;
/// its balance is 4 at every size.
/// Before the amendment's lowering, each built the tuple of its value and the bindings it
/// updates at every iteration, with `una_rt_data` and one `una_rt_push` per item, and the code
/// after it took the tuple apart and released it.
const JOIN_ITEMS: &str = "module main

kind Tone = Low | High

pub main() -> Unit
  uses @console: Console[print]
=
  var sum = 0
  var flag = false
  var xs: List[Int] = []
  var line = \"\"
  var highs = 0
  for i in 0..<SIZE
    const t = if i mod 2 == 0 then High else Low
    highs = when t
      is High ->
        sum = sum + 1
        highs + 1
      is Low ->
        line = \"x\"
        highs
    if i mod 3 == 0
      sum = sum + i
      flag = not flag
    else
      xs = xs.append(item: i mod 5)
  @console.print(\"{sum} {flag} {xs.len} {line} {highs}\")
";

/// What [`JOIN_ITEMS`] prints at `size`, 2 or more.
fn join_items_output(size: u64) -> String {
    let thirds = size.div_ceil(3);
    let halves = size.div_ceil(2);
    // The multiples of 3 below `size`: 3 × (0 + 1 + ... + (thirds - 1)).
    let sum = 3 * thirds * (thirds - 1) / 2 + halves;
    format!("{sum} {} {} x {halves}\n", thirds % 2 == 1, size - thirds)
}

/// ADR 0107 rule 6, amendment of 2026-12-20 on joins (#3359), "One heap allocation fewer each
/// time such an `if` or `when` runs, and k pushes and one release fewer for k values":
/// [`JOIN_ITEMS`] and `same_at` (`equality_of_option_u8`) at 1,000, 10,000 and 100,000
/// iterations make as many objects, and call `una_rt_data` and `una_rt_push` as many times, at
/// every size, copy no list and keep their ownership balance. So each execution of a join is
/// O(k) in its k values and allocates nothing. The run exits with 0, so the debug runtime found
/// no value still referenced after `main` and none used after its release (`runtime::run`).
/// The output is checked at each size too.
#[test]
fn join_values_allocate_nothing_per_execution_3359() {
    let kernels = [
        ("join_items_scaled", JOIN_ITEMS, 4),
        ("same_at_scaled", SAME_AT, 1),
    ];
    for (name, source, expected_balance) in kernels {
        let kernel = Kernel {
            name,
            source: Source::Shape(source),
            sizes: [0, 0],
            output: ["", ""],
            counts: [&[], &[]],
        };
        let mut counts = Vec::new();
        for size in [1_000_usize, 10_000, 100_000] {
            let (output, report) = run(&kernel, size);
            if name == "join_items_scaled" {
                assert_eq!(output, join_items_output(size as u64), "{name} at {size}");
            }
            if !cfg!(debug_assertions) {
                assert!(
                    report.is_empty(),
                    "a release runtime reported counts: {report:?}"
                );
                continue;
            }
            assert_eq!(
                count(&report, "lists, maps and texts copied"),
                0,
                "{name} at {size}"
            );
            assert_eq!(balance(&report), expected_balance, "{name} at {size}");
            counts.push((
                size,
                count(&report, "objects allocated"),
                called(&report, "una_rt_data"),
                called(&report, "una_rt_push"),
            ));
        }
        assert!(
            counts
                .windows(2)
                .all(|pair| (pair[0].1, pair[0].2, pair[0].3) == (pair[1].1, pair[1].2, pair[1].3)),
            "{name}: the objects allocated or the calls of una_rt_data and una_rt_push grow with \
             the iterations: {counts:?}"
        );
    }
}

/// A lambda in a scope with three capabilities, called once per iteration by `CALL`.
const LAMBDA_CAPABILITIES: &str = "module main

capability Log
  op write(line: Text) -> Unit

handler silent() for Log
  op write(line) = unit

apply(x: Int, f: fn(Int) -> Unit) -> Unit
  uses of f
=
  f(x)

repeat(times: Int) -> Int
  uses @console: Console[print]
  uses @log: Log[write]
  uses @other: Log[write]
=
  const next = fn(x: Int) -> x + 1
  var calls = 0
  for i in 0..<times
    CALL
  calls

pub main() -> Unit
  uses @console: Console[print]
=
  const n = repeat(SIZE) with @log = silent(), @other = silent()
  @console.print(\"{n}\")
";

/// A built-in loop over a list, `LOOP`, of `SIZE` elements.
const LIST_LOOP: &str = "module main

looped(n: Nat) -> Int
=
  var xs: List[Int] = []
  for i in 0..<n
    xs = xs.append(item: i)
  LOOP

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"{looped(SIZE)}\")
";

/// A built-in loop over a dense value, `LOOP`, of `SIZE` elements.
const DENSE_LOOP: &str = "module main

looped(n: Nat) -> Int
=
  const xs = array_filled(length: n, value: 2.0)
  LOOP

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"{looped(SIZE)}\")
";

/// A built-in loop: its name, its program, its form, and the number the program prints at a size.
type Form = (&'static str, &'static str, &'static str, fn(usize) -> usize);

/// The eight built-in loops read the code of their function once, before the first element
/// (#3561), and the scaling test of that read: at 1, 10, 100 and 1,000 elements a run makes one
/// call of `una_rt_closure_code`, and at none, no call, while the function is applied once per
/// element (`una_rt_enter`).
#[test]
fn a_built_in_loop_reads_the_code_of_its_function_once_3561() {
    let half = |n: usize| n.div_ceil(2);
    let sum = |n: usize| n * n.saturating_sub(1) / 2;
    let same = |n: usize| n;
    let forms: [Form; 8] = [
        ("map", LIST_LOOP, "xs.map(each: fn(x) -> x + 1).len", same),
        (
            "filter",
            LIST_LOOP,
            "xs.filter(keep: fn(x) -> x mod 2 == 0).len",
            half,
        ),
        (
            "first_where",
            LIST_LOOP,
            "xs.first_where(keep: fn(x) -> x < 0).or_else(default: n)",
            same,
        ),
        (
            "fold",
            LIST_LOOP,
            "xs.fold(initial: 0, step: fn(sum, x) -> sum + x)",
            sum,
        ),
        (
            "dense_map",
            DENSE_LOOP,
            "xs.map(each: fn(x) -> x + 1.0).len",
            same,
        ),
        (
            "dense_zip_map",
            DENSE_LOOP,
            "xs.zip_map(with: xs, each: fn(x, y) -> x + y).len",
            same,
        ),
        (
            "dense_update",
            DENSE_LOOP,
            "var ys = xs\n  edit ys.update(each: fn(x) -> x + 1.0)\n  ys.len",
            same,
        ),
        (
            "dense_fold",
            DENSE_LOOP,
            "xs.fold(initial: 0, step: fn(seen, x) -> seen + 1)",
            same,
        ),
    ];
    for (name, shape, looped, printed) in forms {
        let kernel = Kernel {
            name,
            source: Source::Shape(String::leak(shape.replace("LOOP", looped))),
            sizes: [0, 0],
            output: ["", ""],
            counts: [&[], &[]],
        };
        for size in [0_usize, 1, 10, 100, 1_000] {
            let (output, report) = run(&kernel, size);
            assert_eq!(output, format!("{}\n", printed(size)), "{name} at {size}");
            if !cfg!(debug_assertions) {
                assert!(
                    report.is_empty(),
                    "a release runtime reported counts: {report:?}"
                );
                continue;
            }
            let reads = i64::from(size > 0);
            assert_eq!(
                called(&report, "una_rt_closure_code"),
                reads,
                "{name} at {size}: {report:#?}"
            );
            assert!(
                called(&report, "una_rt_enter") >= i64::try_from(size).unwrap(),
                "{name} at {size}: {report:#?}"
            );
        }
    }
}

/// A handler that takes a capability, one of whose operations, `next`, does not read it and
/// runs once per iteration.
const OPERATION_CAPABILITIES: &str = "module main

capability Meter
  op next(n: Int) -> Int
  op show(n: Int) -> Unit

handler metered() for Meter
  uses @console: Console[print]
  op next(n) = n + 1
  op show(n) = @console.print(\"{n}\")

repeat(times: Int) -> Unit
  uses @meter: Meter[next, show]
=
  var calls = 0
  for i in 0..<times
    calls = @meter.next(calls)
  @meter.show(calls)

pub main() -> Unit
  uses @console: Console[print]
=
  repeat(SIZE) with @meter = metered()
";

/// The entry of a lambda and of a handler's operation loads the capabilities its body reads,
/// not each one that the closure or the instance holds (E-Lam, `spec/11 §4`): at 10, 100 and
/// 1,000 calls, a body that reads none makes no `una_rt_field` call of its own, and one that
/// reads one of three makes one per call. So a call costs O(1) in the capabilities in scope that
/// its body does not read. The objects allocated by the body that reads none do not grow either,
/// and the output is checked at each size.
#[test]
fn a_call_loads_only_the_capabilities_its_body_reads() {
    let kernels = [
        (
            "lambda_reads_none",
            LAMBDA_CAPABILITIES.replace("CALL", "calls = next(calls)"),
            0,
        ),
        (
            "lambda_reads_one",
            LAMBDA_CAPABILITIES.replace(
                "CALL",
                "calls = next(calls)\n    apply(i, f: fn(x) -> @log.write(\"x\"))",
            ),
            1,
        ),
        ("operation_reads_none", OPERATION_CAPABILITIES.to_owned(), 0),
    ];
    for (name, source, per_call) in kernels {
        let kernel = Kernel {
            name,
            source: Source::Shape(String::leak(source)),
            sizes: [0, 0],
            output: ["", ""],
            counts: [&[], &[]],
        };
        let mut counts = Vec::new();
        for size in [10_usize, 100, 1_000] {
            let (output, report) = run(&kernel, size);
            assert_eq!(output, format!("{size}\n"), "{name} at {size}");
            if !cfg!(debug_assertions) {
                assert!(
                    report.is_empty(),
                    "a release runtime reported counts: {report:?}"
                );
                continue;
            }
            counts.push((
                size as i64,
                called(&report, "una_rt_field"),
                count(&report, "objects allocated"),
            ));
        }
        for pair in counts.windows(2) {
            let [(fewer, loads, objects), (more, more_loads, more_objects)] = [pair[0], pair[1]];
            assert_eq!(
                more_loads - loads,
                per_call * (more - fewer),
                "{name}: the calls of una_rt_field are not {per_call} per call: {counts:?}"
            );
            if name == "lambda_reads_none" {
                assert_eq!(
                    more_objects, objects,
                    "{name}: the objects allocated grow with the calls: {counts:?}"
                );
            }
        }
    }
}

/// ADR 0107 rule 6, amendment of 2026-12-20 on joins, "On a failure" (#3470, from the review
/// of #3359): a valued `when` in a function with `edit` parameters, whose `High` arm fails
/// after it updated `tally` while `local`, a list of the function's scope that the arms read and
/// the line after the `when` reads again, is still live. A third of the calls take that arm
/// and half of those fail. A failing branch never reaches the join: the failure releases the
/// branch's words and `local` and leaves the caller's bindings at their values from before the
/// call. Its balance was measured with the lowering of the join's tuple, as before #3359.
const JOIN_FAILING_ARM: &str = "module main

kind Tone = Low | Mid | High(level: Int)

kind Refusal = | Refused

pick(edit tally: List[Int], edit seen: Int, tone: Tone) -> Text
  fails Refusal
=
  const local = [\"tmp\", \"{seen}\"]
  const label = when tone
    is High(level) ->
      tally = tally.append(item: level + local.len)
      if level mod 2 == 0
        fail Refused
      seen = seen + 1
      \"high {level}\"
    is Mid ->
      seen = seen + local.len
      \"mid {local.len}\"
    is Low ->
      tally = tally.append(item: 0)
      \"low\"
  \"{label} {local.len}\"

pub main() -> Unit
  uses @console: Console[print]
=
  var tally: List[Int] = []
  var seen = 0
  var refused = 0
  for i in 0..<SIZE
    var tone = Low
    if i mod 3 == 0
      tone = High(level: i)
    if i mod 3 == 1
      tone = Mid
    const label = pick(edit tally, edit seen, tone: tone)
      if error use \"refused\"
    if label == \"refused\"
      refused = refused + 1
  @console.print(\"{tally.len} {seen} {refused}\")
";

#[test]
fn a_join_arm_that_fails_with_a_list_of_the_scope_live_3470() {
    check(&Kernel {
        name: "join_failing_arm",
        source: Source::Shape(JOIN_FAILING_ARM),
        sizes: [100, 1_000],
        output: ["50 83 17\n", "500 833 167\n"],
        counts: [
            &[
                "lists, maps and texts copied: 100",
                "objects allocated: 629",
                "retains: 817",
                "releases: 1439",
                "runtime calls: 4836",
                "runtime calls to una_rt_append: 67",
                "runtime calls to una_rt_budget: 100",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 100",
                "runtime calls to una_rt_enter: 100",
                "runtime calls to una_rt_equal_at: 100",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 34",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_mod: 234",
                "runtime calls to una_rt_int_text: 236",
                "runtime calls to una_rt_leave: 100",
                "runtime calls to una_rt_list: 101",
                "runtime calls to una_rt_list_len: 184",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 534",
                "runtime calls to una_rt_release: 1206",
                "runtime calls to una_rt_retain: 417",
                "runtime calls to una_rt_reuse: 34",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 338",
                "runtime calls to una_rt_tag: 34",
                "runtime calls to una_rt_take_field: 300",
                "runtime calls to una_rt_text_append_owned: 170",
                "runtime calls to una_rt_text_concat: 50",
                "runtime calls to una_rt_text_literal: 386",
            ],
            &[
                "lists, maps and texts copied: 1000",
                "objects allocated: 6179",
                "retains: 8167",
                "releases: 14339",
                "runtime calls: 48036",
                "runtime calls to una_rt_append: 667",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1000",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_equal_at: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 334",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_mod: 2334",
                "runtime calls to una_rt_int_text: 2336",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_list: 1001",
                "runtime calls to una_rt_list_len: 1834",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 5334",
                "runtime calls to una_rt_release: 12006",
                "runtime calls to una_rt_retain: 4167",
                "runtime calls to una_rt_reuse: 334",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3338",
                "runtime calls to una_rt_tag: 334",
                "runtime calls to una_rt_take_field: 3000",
                "runtime calls to una_rt_text_append_owned: 1670",
                "runtime calls to una_rt_text_concat: 500",
                "runtime calls to una_rt_text_literal: 3836",
            ],
        ],
    });
}

/// ADR 0107 amendment of 2026-12-20, item 12, kernel 5 at the signed sizes, 10^5, 10^6 and
/// 10^7 iterations, counted only: `==` of two options read by `at` over a `List[U8]` makes
/// **0** `Option` objects (#3162). The objects allocated besides those of `una_rt_data` (the
/// states and tuples of the loops) are as many at every size, and neither `una_rt_at` nor
/// `una_rt_equal_at` is called. The output is checked at each size too.
#[test]
fn equality_of_two_at_results_allocates_no_option_at_the_signed_sizes() {
    let kernel = Kernel {
        name: "same_at_signed",
        source: Source::Shape(SAME_AT_IJ),
        sizes: [0, 0],
        output: ["", ""],
        counts: [
            &[
                "objects allocated: 2006",
                "retains: 2002",
                "releases: 4007",
                "runtime calls: 16036",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 2002",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 4000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 3003",
                "runtime calls to una_rt_release: 3007",
                "runtime calls to una_rt_retain: 1001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 20006",
                "retains: 20002",
                "releases: 40007",
                "runtime calls: 160036",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 20002",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 40000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 30003",
                "runtime calls to una_rt_release: 30007",
                "runtime calls to una_rt_retain: 10001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    };
    let mut besides = Vec::new();
    for size in [100_000_usize, 1_000_000, 10_000_000] {
        let (output, report) = run(&kernel, size);
        // The items as the kernel builds them: `x` steps by 7, wrapping, and `ys` holds 3x.
        let x = |k: usize| u8::try_from(k * 7 % 256).unwrap();
        let expected = (0..size)
            .filter(|&i| i + 128 < size && x(i) == x(i + 128).wrapping_mul(3))
            .count();
        assert_eq!(output, format!("{expected}\n"), "same_at at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        let count = |prefix: &str| -> i64 {
            report
                .iter()
                .find_map(|line| line.strip_prefix(prefix))
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("no `{prefix}` at {size}: {report:?}"))
        };
        for absent in [
            "runtime calls to una_rt_at: ",
            "runtime calls to una_rt_equal_at: ",
        ] {
            assert!(
                report.iter().all(|line| !line.starts_with(absent)),
                "`{absent}` at {size}: {report:?}"
            );
        }
        besides.push((
            size,
            // No call of `una_rt_data` is no line at all: 0 (#3359, the joins of `same_at`).
            count("objects allocated: ") - called(&report, "una_rt_data"),
        ));
    }
    assert!(
        besides.windows(2).all(|pair| pair[0].1 == pair[1].1),
        "the objects allocated besides una_rt_data grow with the size: {besides:?}"
    );
}

#[test]
fn a_u32_hash_calls_no_fixed_width_method_of_the_runtime_rule_1_4() {
    check(&Kernel {
        name: "hash_u32",
        source: Source::Shape(HASH_U32),
        sizes: [1_000, 10_000],
        output: ["403437717\n", "3557633605\n"],
        counts: [
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 4026",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 40026",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

/// #3313: comparisons of small integers call no runtime function at any size, in generic code
/// and at a concrete type. The text comparisons of the same functions, one `<` and one `==` per
/// iteration, do call it, so the counters see the calls that are left.
#[test]
fn small_integers_compare_with_no_runtime_call_3313() {
    let kernel = Kernel {
        name: "integer_order",
        source: Source::Shape(INTEGER_ORDER),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    for size in [100_usize, 1_000, 10_000] {
        let (output, report) = run(&kernel, size);
        // Besides the terms in `x`, an iteration adds 200 (`U8`), 40 - 300 + 40 (`I16`) and 1.
        let expected: i64 = (0..i64::try_from(size).unwrap())
            .map(|i| i % 7)
            .map(|x| x.min(3) + x.max(4) + x.max(2) + x.min(5) + x.max(1) + i64::from(x == 6) - 19)
            .sum();
        assert_eq!(output, format!("{expected}\n"), "integer_order at {size}");
        if !cfg!(debug_assertions) {
            continue;
        }
        for entry in [
            "una_rt_generic_min",
            "una_rt_generic_max",
            "una_rt_int_compare",
        ] {
            assert_eq!(called(&report, entry), 0, "{entry} at {size}: {report:#?}");
        }
        let texts = i64::try_from(size).unwrap();
        for entry in ["una_rt_generic_compare", "una_rt_generic_equal_at"] {
            assert_eq!(
                called(&report, entry),
                texts,
                "{entry} at {size}: {report:#?}"
            );
        }
    }
}

/// ADR 0107 rules 1 and 4, P2a (#3351), the counted measure of ADR 0132 rule 17: unary `-` of
/// a raw value and of a parameter, with raw `+`, `-` and `*` and conversions beside it, calls
/// no `una_rt_int_neg`, where the word path called it twice per iteration (2,000 and 20,000
/// calls at these sizes). The rest of the report is pinned as observed.
#[test]
fn raw_negation_calls_no_runtime_function_p2a_3351() {
    check(&Kernel {
        name: "neg_i32",
        source: Source::Shape(NEG_I32),
        sizes: [1_000, 10_000],
        output: ["499500\n", "-39953160\n"],
        counts: [
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 3023",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1001",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 30023",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 10001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10001",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

/// ADR 0107 rules 1, 4 and 7, P2b of #3319, a non-regression pin (plan section 4, ruling Q10):
/// [`HASH_U32`] with one call per byte of a helper whose parameters and result are raw. Its
/// work is that kernel's plus one `una_rt_enter` and one `una_rt_leave` per call, with no
/// `una_rt_fixed`, no allocation and no retain or release per call: a raw argument or result
/// costs no runtime call, as a word did not either. The measure that tells the raw call path
/// apart is the CLIF instruction count, pinned in `una-codegen`
/// (`the_raw_call_path_boxes_nothing_p2b`).
#[test]
fn raw_calls_cost_no_runtime_work_per_call_p2b_3319() {
    check(&Kernel {
        name: "raw_calls_u32",
        source: Source::Shape(RAW_CALLS_U32),
        sizes: [1_000, 10_000],
        output: ["403437717\n", "3557633605\n"],
        counts: [
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 6026",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_enter: 1001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 4",
                "retains: 1",
                "releases: 4",
                "runtime calls: 60026",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_enter: 10001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

/// #3419: a function whose body is a `first of` block of two branches over `Int`, called once
/// per iteration. Both branches compute the same value, so the output is fixed whichever wins.
const FIRST_OF_INT: &str = "module main

--- `x` doubled.
twice(x: Int) -> Int = x * 2

--- `x` doubled, by a race of two branches that compute the same value.
raced(x: Int) -> Int
=
  first of
    twice(x)
    twice(x)

pub main() -> Unit
  uses @console: Console[print]
=
  var total = 0
  for i in 0..<SIZE
    total = total + raced(i)
  @console.print(\"{total}\")
";

/// #3419, the counted measure of ADR 0132 rule 17 for `first of`: the losing branch of a race
/// may not start, may return after the winner, or may stop in the middle of its body, by how
/// the workers ran it, and the heap of a branch that stopped is torn down whole
/// (`values::tear_down`) with the references its objects held. Those count as releases, so
/// `objects allocated + retains - releases` is [`BALANCES`]'s at both sizes on every run, as
/// for a kernel with no task: before #3419 the teardown counted none, and the balance grew by
/// about 0.07 per call, by a different amount on each run (55 at 1,000 calls and 743 at
/// 10,000, against 1 under `--virtual-time`, where the losing branch never starts).
///
/// Which branch ran how far is scheduling, so the calls each branch makes are not pinned, only
/// the work that does not depend on it: the objects and retains of the race (5 objects and 4
/// retains per call), the calls of `una_rt_first_of`, and the balance. Each size runs three
/// times. `--workers 2` fixes the warm-up's work (#1254), 3 objects and 3 retains per worker,
/// which would otherwise follow the machine's core count.
#[test]
fn first_of_balance_holds_whatever_the_losing_branch_did_3419() {
    let kernel = Kernel {
        name: "first_of_int",
        source: Source::Shape(FIRST_OF_INT),
        sizes: [1_000, 10_000],
        output: ["999000\n", "99990000\n"],
        counts: [&[], &[]],
    };
    let expected = BALANCES
        .iter()
        .find(|(name, _)| *name == kernel.name)
        .map(|&(_, balance)| balance)
        .unwrap();
    let pinned: [(i64, i64); 2] = [(5_012, 4_007), (50_012, 40_007)];
    for ((size, output), (objects, retains)) in
        kernel.sizes.into_iter().zip(kernel.output).zip(pinned)
    {
        for (out, report) in runs(&kernel, size, &["--workers", "2"], 3) {
            assert_eq!(out, output, "first_of_int at {size}: the output");
            if !cfg!(debug_assertions) {
                assert!(
                    report.is_empty(),
                    "a release runtime reported counts: {report:?}"
                );
                continue;
            }
            let size = i64::try_from(size).unwrap();
            assert_eq!(
                balance(&report),
                expected,
                "first_of_int at {size}: objects allocated + retains - releases moved: {report:#?}"
            );
            assert_eq!(count(&report, "objects allocated"), objects, "{report:#?}");
            assert_eq!(count(&report, "retains"), retains, "{report:#?}");
            assert_eq!(called(&report, "una_rt_first_of"), size, "{report:#?}");
        }
    }
}

/// ADR 0107 rules 1, 4 and 6, #3353: a loop of `SIZE` iterations whose state items are a `U8`,
/// a `U16` and a `U32`, each updated by a raw method, the `U32` from the value of an `if` of
/// `U8`, then printed, words at last.
const RAW_LOOP_JOIN: &str = "module main

pub main() -> Unit
  uses @console: Console[print]
=
  var h: U32 = 2166136261
  var b: U8 = 0
  var count: U16 = 0
  for i in 0..<SIZE
    b = b.wrapping_add(by: 7)
    const step: U8 = if b > 128 then b.bit_and(mask: 15) else 3
    h = h.bit_xor(mask: step.to_u32()).wrapping_mul(by: 16777619)
    count = count.wrapping_add(by: 1)
  @console.print(\"{h} {b} {count}\")
";

/// ADR 0107 rules 1, 4 and 6, #3353, the counted measure of ADR 0132 rule 17 for raw loop
/// state and a raw join: [`RAW_LOOP_JOIN`] makes no allocation, no retain or release and no
/// runtime call per iteration but the iteration's budget, `una_rt_budget`, at both sizes. A
/// raw item of 32 bits or fewer boxes into a tagged word with no allocation and no call, so
/// these counts were the same before #3353: the boxing and unboxing that it removes from each
/// iteration are instructions, which `una-codegen` pins after the mid-end
/// (`raw_loop_state_is_neither_boxed_nor_counted_per_iteration_3353`).
#[test]
fn raw_loop_state_and_join_cost_no_runtime_work_per_iteration_3353() {
    check(&Kernel {
        name: "raw_loop_join",
        source: Source::Shape(RAW_LOOP_JOIN),
        sizes: [1_000, 10_000],
        output: ["3241398936 88 1000\n", "2932966684 112 10000\n"],
        counts: [
            &[
                "objects allocated: 6",
                "retains: 0",
                "releases: 4",
                "runtime calls: 1030",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 3",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 5",
                "runtime calls to una_rt_text_append_owned: 4",
                "runtime calls to una_rt_text_literal: 3",
            ],
            &[
                "objects allocated: 6",
                "retains: 0",
                "releases: 4",
                "runtime calls: 10030",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 1",
                "runtime calls to una_rt_int_text: 3",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 4",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 5",
                "runtime calls to una_rt_text_append_owned: 4",
                "runtime calls to una_rt_text_literal: 3",
            ],
        ],
    });
}

/// The scaling test of #3353 (una CLAUDE.md, Performance): [`RAW_LOOP_JOIN`] at 1,000, 10,000
/// and 100,000 iterations makes as many objects, retains and releases at every size, and its
/// runtime calls other than `una_rt_budget` are the same at every size, while `una_rt_budget`
/// is called once per iteration: an iteration with raw state is O(1), with no work that grows
/// with the run. A debug run exits with 0 only when `live()` and `faults()` are 0 once `main`
/// returns (`runtime::run`), which [`run`] checks.
#[test]
fn raw_loop_state_work_per_iteration_is_constant_3353() {
    let kernel = Kernel {
        name: "raw_loop_join_scaling",
        source: Source::Shape(RAW_LOOP_JOIN),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut fixed = Vec::new();
    for size in [1_000_usize, 10_000, 100_000] {
        let (_, report) = run(&kernel, size);
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        let budget = called(&report, "una_rt_budget");
        assert_eq!(budget, size as i64, "one budget per iteration at {size}");
        fixed.push((
            size,
            count(&report, "objects allocated"),
            count(&report, "retains"),
            count(&report, "releases"),
            count(&report, "runtime calls") - budget,
        ));
    }
    assert!(
        fixed
            .windows(2)
            .all(|pair| (pair[0].1, pair[0].2, pair[0].3, pair[0].4)
                == (pair[1].1, pair[1].2, pair[1].3, pair[1].4)),
        "the work besides the budget grows with the size: {fixed:?}"
    );
}

/// ADR 0107 rule 1 (:56), #3352, the counted measure of ADR 0132 rule 17: Euclidean `/` and
/// `mod` on `I32` by literals of each sign call no `una_rt_int_div` nor `una_rt_int_mod`, where
/// the word path's code calls one of them for each, four times per iteration. The rest of the
/// report is pinned as observed.
#[test]
fn raw_division_calls_no_runtime_function_3352() {
    check(&Kernel {
        name: "div_i32",
        source: Source::Shape(DIV_I32),
        sizes: [1_000, 10_000],
        output: ["6006\n", "59996\n"],
        counts: [
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 1023",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 3",
                "retains: 1",
                "releases: 3",
                "runtime calls: 10023",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

/// A 64-bit mixer (#3320): each iteration steps a `U64` counter, folds its two halves of the
/// range through an `if`, and passes the loop's state to `mix` and its result back.
const RAW_CALLS_U64: &str = "module main

--- One step of a 64-bit mixer.
mix(h: U64, k: U64) -> U64 = h.bit_xor(mask: k).wrapping_mul(by: 1099511628211)

--- The mixer after `n` steps.
mixed(n: Int) -> U64
  requires n >= 0
=
  var h: U64 = 14695981039346656037
  var step: U64 = 1
  for i in 0..<n
    step = step.wrapping_add(by: 11400714819323198485)
    const k: U64 = if step > 9223372036854775808 then step else step.bit_xor(mask: 18446744073709551615)
    h = mix(h, k: k)
  h

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"{mixed(SIZE)}\")
";

/// ADR 0107 rules 1, 4, 6 and 7 (#3320), and the scaling test of raw 64-bit crossings (una
/// CLAUDE.md, Performance): in [`RAW_CALLS_U64`] the `U64` loop state, the value of the `if`,
/// and the arguments and the result of `mix`, most of them past the tagged range, are never
/// boxed nor unboxed. At 1,000, 10,000 and 100,000 iterations the run makes as many objects,
/// retains and releases, but for the one box of the printed result when it lies past the
/// tagged range, and an iteration's runtime calls are its budget and the enter and the leave of
/// its call.
#[test]
fn raw_64_bit_values_cross_calls_loops_and_joins_with_no_allocation_3320() {
    let kernel = Kernel {
        name: "raw_calls_u64",
        source: Source::Shape(RAW_CALLS_U64),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut fixed = Vec::new();
    for (size, mixed) in [
        (1_000_usize, 7_547_595_393_634_851_973_u64),
        (10_000, 10_549_872_383_264_953_373),
        (100_000, 10_641_256_434_529_016_138),
    ] {
        let (output, report) = run(&kernel, size);
        assert_eq!(output, format!("{mixed}\n"), "at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        let iterations = i64::try_from(size).unwrap();
        // The one box of the result, which its text reads: an object, its call and its release.
        let boxed = i64::from(mixed >= 1 << 62);
        assert_eq!(called(&report, "una_rt_box_u64"), boxed, "{report:#?}");
        for entry in [
            "una_rt_int_bits",
            "una_rt_int_fits",
            "una_rt_int_literal",
            "una_rt_fixed",
        ] {
            assert_eq!(called(&report, entry), 0, "{entry} at {size}: {report:#?}");
        }
        assert_eq!(called(&report, "una_rt_budget"), iterations, "{report:#?}");
        // `mix` once per iteration, and `mixed` once.
        for entry in ["una_rt_enter", "una_rt_leave"] {
            assert_eq!(called(&report, entry), iterations + 1, "{report:#?}");
        }
        fixed.push((
            count(&report, "objects allocated") - boxed,
            count(&report, "retains"),
            count(&report, "releases") - boxed,
            count(&report, "runtime calls") - 3 * iterations - 2 * boxed,
        ));
    }
    assert!(
        fixed.windows(2).all(|pair| pair[0] == pair[1]),
        "(objects, retains, releases, other runtime calls) by size: {fixed:?}"
    );
}

/// A damped oscillator stepped `n` times on two `F64`s, the loop's state, with the
/// intermediate values of each step read only by raw operations, and a comparison per step
/// (ADR 0107 rules 1 and 4 and its note of 2026-10-16, #3336).
const F64_STEP: &str = "module main

--- The energy of the oscillator after `n` steps, and how many steps ended below -0.5.
stepped(n: Int) -> Text
  requires n >= 0
=
  var x = 1.0
  var v = 0.0
  var below = 0
  for i in 0..<n
    const a = -x * 0.25
    const dv = a * 0.01
    v = v + dv
    const dx = v * 0.01
    x = x + dx
    below = if x < -0.5 then below + 1 else below
  const kinetic = v * v * 0.5
  const potential = x * x * 0.125
  const energy = kinetic + potential
  \"{energy.to_bits()} {below}\"

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(stepped(SIZE))
";

/// ADR 0107 rules 1, 4 and 6 and its note of 2026-10-16 (#3336), the counted measure of ADR
/// 0132 rule 17: [`F64_STEP`] computes its `F64`s raw, and its two loop items stay in float
/// registers from their constants to the last read, so no step allocates and the one runtime
/// call of a step is its budget.
///
/// With the loop items as words, at 1,000 / 10,000 steps, 2,000 / 20,000 calls of
/// `una_rt_box_f64` and 3,002 / 30,002 of `una_rt_f64_bits` carried them, and two of
/// `una_rt_f64_literal` made their first values, which the runtime keeps for the whole run: the
/// balance was 4, and is 2 without those two objects. Before #3336 the run made 7,016 / 70,016
/// objects, 24,044 / 240,044 runtime calls and 8,006 / 80,006 calls of `una_rt_f64_op`.
#[test]
fn raw_f64_steps_allocate_nothing_3336() {
    check(&Kernel {
        name: "f64_step",
        source: Source::Shape(F64_STEP),
        sizes: [1_000, 10_000],
        output: ["4593677796934060976 419\n", "4593677323968547395 3351\n"],
        counts: [
            &[
                "objects allocated: 5",
                "retains: 0",
                "releases: 3",
                "runtime calls: 1027",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "objects allocated: 5",
                "retains: 0",
                "releases: 3",
                "runtime calls: 10027",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_hot_v1: 2",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_release: 3",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
        ],
    });
}

/// The logistic map (#3336): one `F64` carried through a loop, returned to `main` and printed.
const F64_LOOP: &str = "module main

--- The logistic map from 0.5, `n` times.
iterated(n: Int) -> F64
  requires n >= 0
=
  var x = 0.5
  for i in 0..<n
    x = 3.7 * x * (1.0 - x)
  x

pub main() -> Unit
  uses @console: Console[print]
=
  const r = iterated(SIZE)
  @console.print(\"{r}\")
";

/// ADR 0107 rule 6 (#3336), and the scaling test of a raw `F64` in a loop's state (una
/// CLAUDE.md, Performance): in [`F64_LOOP`] every read of `x` in the loop computes on it, so the
/// state is raw from its constant to the exit. The one word use, the text of the result, makes
/// one boxing (`una_rt_box_f64`) at every size, where a state of words made one at each
/// iteration; the text itself is one `una_rt_f64_op`. An iteration's one runtime call is its budget.
#[test]
fn a_raw_f64_loop_boxes_its_result_once_3336() {
    let kernel = Kernel {
        name: "f64_loop",
        source: Source::Shape(F64_LOOP),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut fixed = Vec::new();
    for (size, printed) in [
        (1_000_usize, "0.7509227861730349"),
        (10_000, "0.9036931305609694"),
        (100_000, "0.9203768694495417"),
    ] {
        let (output, report) = run(&kernel, size);
        assert_eq!(output, format!("{printed}\n"), "at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        let iterations = i64::try_from(size).unwrap();
        // The boxing of the result, and its text.
        for entry in ["una_rt_box_f64", "una_rt_f64_op"] {
            assert_eq!(called(&report, entry), 1, "{entry} at {size}: {report:#?}");
        }
        for entry in ["una_rt_f64_bits", "una_rt_f64_literal"] {
            assert_eq!(called(&report, entry), 0, "{entry} at {size}: {report:#?}");
        }
        assert_eq!(called(&report, "una_rt_budget"), iterations, "{report:#?}");
        fixed.push((
            count(&report, "objects allocated"),
            count(&report, "retains"),
            count(&report, "releases"),
            count(&report, "runtime calls") - iterations,
        ));
    }
    assert!(
        fixed.windows(2).all(|pair| pair[0] == pair[1]),
        "(objects, retains, releases, other runtime calls) by size: {fixed:?}"
    );
}

/// A filter (#3336): each iteration passes the loop's state to `damp` and its result back, and
/// keeps the least value through an `if`. It prints the bits of both, so no word use reads an
/// `F64`.
const RAW_CALLS_F64: &str = "module main

--- One step of the filter.
damp(x: F64, k: F64) -> F64 = x * k + 0.125

--- The bits of the last and of the least value after `n` steps.
filtered(n: Int) -> Text
  requires n >= 0
=
  var v = 1.0
  var least = 0.0
  for i in 0..<n
    const next = damp(v, k: -0.75)
    least = if next < least then next else least
    v = next
  \"{v.to_bits()} {least.to_bits()}\"

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(filtered(SIZE))
";

/// ADR 0107 rules 1, 4, 6 and 7 (#3336), and the scaling test of raw `F64` crossings (una
/// CLAUDE.md, Performance): in [`RAW_CALLS_F64`] the loop's state, the value of the `if`, and the
/// arguments and the result of `damp` stay in float registers. At 1,000, 10,000 and 100,000
/// iterations the run makes as many objects, retains and releases, and an iteration's runtime
/// calls are its budget and the enter and the leave of its call.
#[test]
fn raw_f64_values_cross_calls_loops_and_joins_with_no_allocation_3336() {
    let kernel = Kernel {
        name: "raw_calls_f64",
        source: Source::Shape(RAW_CALLS_F64),
        sizes: [0, 0],
        output: ["", ""],
        counts: [&[], &[]],
    };
    let mut fixed = Vec::new();
    for (size, last, least) in [
        (
            1_000_usize,
            4_589_811_391_665_874_066_u64,
            13_827_176_755_934_265_344_u64,
        ),
        (
            10_000,
            4_589_811_391_665_874_066_u64,
            13_827_176_755_934_265_344_u64,
        ),
        (
            100_000,
            4_589_811_391_665_874_066_u64,
            13_827_176_755_934_265_344_u64,
        ),
    ] {
        let (output, report) = run(&kernel, size);
        assert_eq!(output, format!("{last} {least}\n"), "at {size}");
        if !cfg!(debug_assertions) {
            assert!(
                report.is_empty(),
                "a release runtime reported counts: {report:?}"
            );
            continue;
        }
        let iterations = i64::try_from(size).unwrap();
        for entry in [
            "una_rt_box_f64",
            "una_rt_f64_bits",
            "una_rt_f64_literal",
            "una_rt_f64_op",
        ] {
            assert_eq!(called(&report, entry), 0, "{entry} at {size}: {report:#?}");
        }
        assert_eq!(called(&report, "una_rt_budget"), iterations, "{report:#?}");
        // `damp` once per iteration, and `filtered` once.
        for entry in ["una_rt_enter", "una_rt_leave"] {
            assert_eq!(called(&report, entry), iterations + 1, "{report:#?}");
        }
        fixed.push((
            count(&report, "objects allocated"),
            count(&report, "retains"),
            count(&report, "releases"),
            count(&report, "runtime calls") - 3 * iterations,
        ));
    }
    assert!(
        fixed.windows(2).all(|pair| pair[0] == pair[1]),
        "(objects, retains, releases, other runtime calls) by size: {fixed:?}"
    );
}
