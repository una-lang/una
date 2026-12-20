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
//! - the minimal shapes of #3161 (`at` then `or_else` over a `List[Int]`), #3162 (`==` on
//!   `Option[U8]`) and an append to a list in a record field across calls (#3026, #3065).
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

/// Builds and runs `kernel` at its two sizes, checks its output at each, and, with a debug
/// runtime, checks its report against the pinned one.
fn check(kernel: &Kernel) {
    let counted = cfg!(debug_assertions);
    let mut outputs = Vec::new();
    let mut reports = Vec::new();
    for size in kernel.sizes {
        let dir = scratch(kernel.name, size);
        let executable = package(kernel, size, &dir);
        let built = una(&dir, &["build", "."]);
        assert_eq!(
            built.status.code(),
            Some(0),
            "{} {size}: {built:?}",
            kernel.name
        );
        let run = Command::new(dir.join("target/una").join(&executable))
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
        outputs.push(String::from_utf8_lossy(&run.stdout).into_owned());
        reports.push(notes(&run.stderr));
        let _ = std::fs::remove_dir_all(&dir);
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
                "runtime calls: 3965",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 1973",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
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
                "runtime calls: 43801",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_enter: 21891",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_host_instance: 1",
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
                "objects allocated: 1004",
                "retains: 1",
                "releases: 1004",
                "runtime calls: 6025",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1001",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 1001",
                "runtime calls to una_rt_release: 1004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 1",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 10004",
                "retains: 1",
                "releases: 10004",
                "runtime calls: 60025",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 10001",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 10001",
                "runtime calls to una_rt_release: 10004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 1",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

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
                "objects allocated: 1006",
                "retains: 2002",
                "releases: 3007",
                "runtime calls: 13031",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_closure: 1",
                "runtime calls to una_rt_closure_code: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 1001",
                "runtime calls to una_rt_enter: 1001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 1001",
                "runtime calls to una_rt_release: 2007",
                "runtime calls to una_rt_retain: 1001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 1",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 10006",
                "retains: 20002",
                "releases: 30007",
                "runtime calls: 130031",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_closure: 1",
                "runtime calls to una_rt_closure_code: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 10001",
                "runtime calls to una_rt_enter: 10001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10001",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 10001",
                "runtime calls to una_rt_release: 20007",
                "runtime calls to una_rt_retain: 10001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 1",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

// ADR 0107's kit: a small record per iteration, a list of `U8` built then read, two `Int`s.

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
                "objects allocated: 2004",
                "retains: 1",
                "releases: 2004",
                "runtime calls: 16025",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 2001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_fixed: 3000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 4002",
                "runtime calls to una_rt_release: 2004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2002",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 20004",
                "retains: 1",
                "releases: 20004",
                "runtime calls: 160025",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 20001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_fixed: 30000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 40002",
                "runtime calls to una_rt_release: 20004",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 20002",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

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
                "objects allocated: 3503",
                "retains: 3500",
                "releases: 7001",
                "runtime calls: 22029",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 2002",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 4000",
                "runtime calls to una_rt_fixed: 3000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_literal: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 3003",
                "runtime calls to una_rt_release: 5253",
                "runtime calls to una_rt_retain: 1750",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 35048",
                "retains: 35043",
                "releases: 70089",
                "runtime calls: 220117",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_count: 1",
                "runtime calls to una_rt_data: 20002",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 40000",
                "runtime calls to una_rt_fixed: 30000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_literal: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 30003",
                "runtime calls to una_rt_release: 52569",
                "runtime calls to una_rt_retain: 17522",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3",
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
                "objects allocated: 1006",
                "retains: 0",
                "releases: 1004",
                "runtime calls: 7029",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2002",
                "runtime calls to una_rt_release: 1004",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 2",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "objects allocated: 10006",
                "retains: 0",
                "releases: 10004",
                "runtime calls: 70029",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 10001",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 20002",
                "runtime calls to una_rt_release: 10004",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 2",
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

#[test]
fn adr_0108_k5() {
    check(&Kernel {
        name: "k5",
        source: Source::Shape(K5),
        sizes: [1_000, 10_000],
        output: ["7000 left\n", "70000 left\n"],
        counts: [
            &[
                "objects allocated: 1008",
                "retains: 3",
                "releases: 1007",
                "runtime calls: 9035",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1002",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_fixed: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 1004",
                "runtime calls to una_rt_release: 1006",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 4",
            ],
            &[
                "objects allocated: 10008",
                "retains: 3",
                "releases: 10007",
                "runtime calls: 90035",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 10002",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_fixed: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 10004",
                "runtime calls to una_rt_release: 10006",
                "runtime calls to una_rt_retain: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 4",
            ],
        ],
    });
}

#[test]
fn adr_0108_k6() {
    check(&Kernel {
        name: "k6",
        source: Source::Shape(K6),
        sizes: [1_000, 10_000],
        output: ["1002000\n", "100020000\n"],
        counts: [
            &[
                "objects allocated: 2004",
                "retains: 3001",
                "releases: 5004",
                "runtime calls: 30025",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 2001",
                "runtime calls to una_rt_enter: 3000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_fixed: 4000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 3000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 4002",
                "runtime calls to una_rt_release: 5004",
                "runtime calls to una_rt_retain: 3001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3002",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 20004",
                "retains: 30001",
                "releases: 50004",
                "runtime calls: 300025",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 20001",
                "runtime calls to una_rt_enter: 30000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_fixed: 40000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 30000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 40002",
                "runtime calls to una_rt_release: 50004",
                "runtime calls to una_rt_retain: 30001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 30002",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}

#[test]
fn adr_0108_k6c() {
    check(&Kernel {
        name: "k6c",
        source: Source::Shape(K6C),
        sizes: [1_000, 10_000],
        output: ["5000 3\n", "50000 3\n"],
        counts: [
            &[
                "objects allocated: 1007",
                "retains: 1000",
                "releases: 2005",
                "runtime calls: 13032",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 1002",
                "runtime calls to una_rt_enter: 2000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1000",
                "runtime calls to una_rt_fixed: 1000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 2000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 1003",
                "runtime calls to una_rt_release: 2005",
                "runtime calls to una_rt_retain: 1000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 1002",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
            &[
                "objects allocated: 10007",
                "retains: 10000",
                "releases: 20005",
                "runtime calls: 130032",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 10002",
                "runtime calls to una_rt_enter: 20000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 10000",
                "runtime calls to una_rt_fixed: 10000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 2",
                "runtime calls to una_rt_leave: 20000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 10003",
                "runtime calls to una_rt_release: 20005",
                "runtime calls to una_rt_retain: 10000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 4",
                "runtime calls to una_rt_take_field: 10002",
                "runtime calls to una_rt_text_append_owned: 2",
                "runtime calls to una_rt_text_literal: 2",
            ],
        ],
    });
}

#[test]
fn adr_0108_k7() {
    check(&Kernel {
        name: "k7",
        source: Source::Shape(K7),
        sizes: [1_000, 10_000],
        output: ["1000\n", "45010000\n"],
        counts: [
            &[
                "objects allocated: 2011",
                "retains: 5008",
                "releases: 7018",
                "runtime calls: 31061",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 2008",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 5000",
                "runtime calls to una_rt_fixed: 3000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 5021",
                "runtime calls to una_rt_release: 6012",
                "runtime calls to una_rt_retain: 3001",
                "runtime calls to una_rt_reuse: 1",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3003",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 20038",
                "retains: 50035",
                "releases: 70072",
                "runtime calls: 310205",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 20035",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 50000",
                "runtime calls to una_rt_fixed: 30000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 50102",
                "runtime calls to una_rt_release: 60039",
                "runtime calls to una_rt_retain: 30001",
                "runtime calls to una_rt_reuse: 10",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 30003",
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

/// #3026, #3065: an append to a list in a record field, by a function that takes the record by
/// `edit`, once per call.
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

#[test]
fn at_or_else_over_a_list_of_int() {
    check(&Kernel {
        name: "sum_pairs",
        source: Source::Shape(SUM_PAIRS),
        sizes: [1_000, 10_000],
        output: ["998001\n", "9989001\n"],
        counts: [
            &[
                "objects allocated: 4003",
                "retains: 2002",
                "releases: 6004",
                "runtime calls: 20022",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_at: 1998",
                "runtime calls to una_rt_budget: 1999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 2001",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 1999",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 1000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_or_else: 1998",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 2001",
                "runtime calls to una_rt_release: 5004",
                "runtime calls to una_rt_retain: 1001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 40003",
                "retains: 20002",
                "releases: 60004",
                "runtime calls: 200022",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_at: 19998",
                "runtime calls to una_rt_budget: 19999",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 20001",
                "runtime calls to una_rt_enter: 1",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 19999",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_mod: 10000",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_or_else: 19998",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 20001",
                "runtime calls to una_rt_release: 50004",
                "runtime calls to una_rt_retain: 10001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 2",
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
                "objects allocated: 5007",
                "retains: 4003",
                "releases: 9009",
                "runtime calls: 36037",
                "runtime calls to una_rt_append_owned: 2000",
                "runtime calls to una_rt_at: 2000",
                "runtime calls to una_rt_budget: 2000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 3002",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_equal_at: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 5000",
                "runtime calls to una_rt_fixed: 2000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_list: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 6004",
                "runtime calls to una_rt_release: 7009",
                "runtime calls to una_rt_retain: 2001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 1003",
                "runtime calls to una_rt_take_field: 1004",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "objects allocated: 50007",
                "retains: 40003",
                "releases: 90009",
                "runtime calls: 360037",
                "runtime calls to una_rt_append_owned: 20000",
                "runtime calls to una_rt_at: 20000",
                "runtime calls to una_rt_budget: 20000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 30002",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_equal_at: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 50000",
                "runtime calls to una_rt_fixed: 20000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_list: 2",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 60004",
                "runtime calls to una_rt_release: 70009",
                "runtime calls to una_rt_retain: 20001",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 10003",
                "runtime calls to una_rt_take_field: 10004",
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
                "objects allocated: 2007",
                "retains: 4003",
                "releases: 6009",
                "runtime calls: 23033",
                "runtime calls to una_rt_append_owned: 1000",
                "runtime calls to una_rt_budget: 1000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 2002",
                "runtime calls to una_rt_enter: 1000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 2000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 1000",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 5003",
                "runtime calls to una_rt_release: 5008",
                "runtime calls to una_rt_retain: 1001",
                "runtime calls to una_rt_reuse: 1000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 3002",
                "runtime calls to una_rt_text_literal: 1",
            ],
            &[
                "lists, maps and texts copied: 1",
                "objects allocated: 20007",
                "retains: 40003",
                "releases: 60009",
                "runtime calls: 230033",
                "runtime calls to una_rt_append_owned: 10000",
                "runtime calls to una_rt_budget: 10000",
                "runtime calls to una_rt_console_print: 1",
                "runtime calls to una_rt_data: 20002",
                "runtime calls to una_rt_enter: 10000",
                "runtime calls to una_rt_event: 1",
                "runtime calls to una_rt_event_arg: 1",
                "runtime calls to una_rt_event_end: 1",
                "runtime calls to una_rt_field: 20000",
                "runtime calls to una_rt_host_instance: 1",
                "runtime calls to una_rt_int_text: 1",
                "runtime calls to una_rt_leave: 10000",
                "runtime calls to una_rt_list: 1",
                "runtime calls to una_rt_list_len: 1",
                "runtime calls to una_rt_op_code: 1",
                "runtime calls to una_rt_operation_begin: 1",
                "runtime calls to una_rt_operation_end: 1",
                "runtime calls to una_rt_poll: 1",
                "runtime calls to una_rt_push: 50003",
                "runtime calls to una_rt_release: 50008",
                "runtime calls to una_rt_retain: 10001",
                "runtime calls to una_rt_reuse: 10000",
                "runtime calls to una_rt_start: 1",
                "runtime calls to una_rt_stopped: 3",
                "runtime calls to una_rt_take_field: 30002",
                "runtime calls to una_rt_text_literal: 1",
            ],
        ],
    });
}
