//! ADR 0107 rule 6, step R6b (#1497, #3377): the results of a call with `edit` arguments are
//! returned as multiple results, `[tag, r1..rk, payload]` (rule 7 item 4), in registers on
//! `CallConv::Tail` for 3 to 6 slots and through an explicit `StructReturn` for 7 or more (the
//! Q1 ruling).
//!
//! - Whole programs compile for x86-64 Linux (glibc and musl), x86-64 Windows and aarch64 Linux
//!   on any host, through the hidden `una_codegen::compile_for_target`, the path of
//!   `una build`: the lowering of the tails, the terminal blocks, the calls and the six host
//!   wrappers (`main`, a driven `init`, `step` and `on_stop`, a served `handle` and `on_stop`).
//!   The Mac runs aarch64 code only; this compiles the x86-64 code on it too.
//! - The driven packages run natively as in the interpreter, which the conformance runner
//!   cannot do for them (`una run` of a driven package stops only when asked).
//! - `una core` exports no `edits` key: the field `Fun::edits` is not exported (ruling 11.1).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::Command;

use native_build::{root, una};
use una_codegen::Start;

/// The targets the programs compile for, besides the host.
const TRIPLES: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
    "aarch64-unknown-linux-musl",
];

/// #3026, #3065: the `field_append` kernel of `op_counters.rs`, an append to a list in a record
/// field by a function that takes the record by `edit`.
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
  for turn in 0..<1000
    grow(edit box, item: turn)
  @console.print(\"{box.items.len}\")
";

/// A fresh scratch directory named `name`.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("una-edit-results-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Copies the directory `from` into `to`, recursively.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// A copy of the conformance package `name` of `tests/conformance/runtime`, for the test
/// `purpose`: each test has its own, since the tests run at once.
fn package(name: &str, purpose: &str) -> PathBuf {
    let dir = scratch(&format!("{purpose}-{name}")).join(name);
    copy_dir(&root().join("tests/conformance/runtime").join(name), &dir);
    dir
}

/// The package of [`FIELD_APPEND`].
fn field_append() -> PathBuf {
    let dir = scratch("field_append");
    std::fs::create_dir_all(dir.join("src")).unwrap();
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
    std::fs::write(dir.join("src/main.una"), FIELD_APPEND).unwrap();
    dir
}

/// Plan 2.6 test 6, as the coordinator's review M1 placed it (#3377): the packages of the
/// conformance cases of rule 6, a driven module whose `step` is marked and one whose `step` is
/// not, a served module and the `field_append` kernel compile, whole, for x86-64 Linux and
/// Windows and aarch64 Linux, through the code path of `una build` with the target's triple.
/// On the M1 a `Regs` entry declared on the default convention would pass every run, since the
/// aarch64 default convention returns eight integers; on x86-64 Cranelift refuses it.
#[test]
fn edit_results_compile_for_x86_64_and_aarch64_linux_and_windows_3377() {
    let programs = [
        (package("edit_results", "compile"), "results", Start::Main),
        (
            package("edit_results_drive", "compile"),
            "tally",
            Start::Drive,
        ),
        (
            package("edit_results_drive_pair", "compile"),
            "pair",
            Start::Drive,
        ),
        (
            package("serve_handle_example", "compile"),
            "health",
            Start::Serve,
        ),
        (field_append(), "main", Start::Main),
    ];
    for (dir, entry, start) in &programs {
        let checked = una_cli::check(dir, una_cli::Tier::Zero).unwrap();
        assert!(
            checked.diagnostics.is_empty(),
            "{}: {:?}",
            dir.display(),
            checked.diagnostics
        );
        for triple in TRIPLES {
            let object = una_codegen::compile_for_target(
                &checked.program,
                entry,
                *start,
                &|_| "{}".to_owned(),
                triple,
            )
            .unwrap_or_else(|error| panic!("{} for {triple}: {error}", dir.display()));
            if triple.contains("windows") {
                // A COFF object for x86-64: the machine 0x8664, little-endian.
                assert_eq!(object.get(..2), Some(&[0x64, 0x86][..]), "{triple}");
            } else {
                assert!(object.starts_with(b"\x7fELF"), "{triple}");
            }
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}

/// The standard output and exit status of a driven package `name` run by `una run` and as
/// built, each stopped after five iterations, as `native.rs` runs a driven example.
fn driven_runs(name: &str) -> [(String, Option<i32>); 2] {
    let dir = package(name, "driven");
    let stop = ["--stop-after-iterations", "5", "--grant", "console"];
    let mut run_args = vec!["run", "."];
    run_args.extend(stop);
    let run = una(&dir, &run_args);
    let exe = dir.join("native-exe");
    let built = una(&dir, &["build", ".", "--out", exe.to_str().unwrap()]);
    assert!(built.status.success(), "{name}: {built:?}");
    let native = Command::new(&exe)
        .current_dir(&dir)
        .args(stop)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    [
        (
            String::from_utf8_lossy(&run.stdout).into_owned(),
            run.status.code(),
        ),
        (
            String::from_utf8_lossy(&native.stdout).into_owned(),
            native.status.code(),
        ),
    ]
}

/// Plan 5.2 case 10 (#3377, fidelity M6, ABI H1): a driven `step` whose tail is its state and
/// unit returns them as multiple results, which the host's loop takes as the next state with
/// no tuple; a `step` whose tail is handled keeps the two-word shape and its tuple. Both run
/// natively as in the interpreter, and the debug runtime of the test build exits with 0 only
/// when no value is still referenced after the run and none was used after its release.
#[test]
fn driven_edit_results_run_natively_as_in_the_interpreter_3377() {
    for (name, expected) in [
        (
            "edit_results_drive",
            "stopped: 5 [7, 1, 4, 9, 16, 25] t23456\n",
        ),
        (
            "edit_results_drive_pair",
            "stopped: 5 [7, 1, 10, 2, 20, 30, 4, 5, 50] t1235\n",
        ),
    ] {
        let [interpreted, native] = driven_runs(name);
        assert_eq!(
            interpreted,
            (expected.to_owned(), Some(0)),
            "{name}: una run"
        );
        assert_eq!(native, interpreted, "{name}: native against una run");
    }
}

/// The ruling 11.1's condition (#3377; ADR 0144 rule 16, ADR 0121 rule 16, `spec/13 §8`):
/// `Fun::edits` is never exported, so `una core` of a package of edit functions has no
/// `edits` key, and the export of the stable editions is unchanged.
#[test]
fn una_core_exports_no_edits_key_3377() {
    let dir = package("edit_results", "core");
    let output = una(&dir, &["--json", "core", "."]);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    // Read as text: the Core of a package nests deeper than `serde_json`'s recursion limit.
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.starts_with("{\"schema\":\"una.core/1\""),
        "{output:?}"
    );
    // The export holds the edit functions, by name, and no key `edits` anywhere: a key is
    // written `"edits":`, and no name or text of the package holds that.
    assert!(text.contains("\"name\":\"four\""));
    assert!(!text.contains("\"edits\":"));
}
