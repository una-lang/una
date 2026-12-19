//! A list held in a record field and appended to through that field is updated in place in
//! both engines (#3065, #30, #201): a read `r.f` after which the code never reads `r.f`, nor `r`
//! whole, takes the field out of a record nothing else holds, so the list is held once and its
//! append happens in place. The three forms of the edit, the record rebuilt, the field assigned
//! and the record passed by `edit` to a helper, each build a list of `n` items in O(n) in total,
//! O(1) amortized per append; a copy of the list at each append would make them O(n^2).
//!
//! The interpreter's run is timed, the shortest of five per size, and a miss is measured again
//! (#341). The native run is counted: the debug runtime reports every copy of a list, which is
//! the same small constant at every size (the list the record starts from, which the binding
//! of `[]` still holds at the first append), never one per append.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;
#[path = "common/timing.rs"]
mod timing;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use native_build::{root, una};
use una_cli::Tier;
use una_interp::{FileFault, Host, Limits, NotText, World};

/// A world nothing reaches.
struct Quiet;

impl World for Quiet {
    fn print(&mut self, _line: &str) {}
    fn now(&mut self) -> i64 {
        0
    }
    fn env_var(&mut self, _name: &str) -> Result<Option<String>, NotText> {
        Ok(None)
    }
    fn read_file(&mut self, _path: &Path) -> Result<String, FileFault> {
        Err(FileFault::NotFound)
    }
    fn write_file(&mut self, _path: &Path, _content: &str) -> Result<(), FileFault> {
        Err(FileFault::NotFound)
    }
    fn canonical(&mut self, _path: &Path) -> Option<PathBuf> {
        None
    }
    fn is_link(&mut self, _path: &Path) -> bool {
        false
    }
}

/// The three forms of an append through a record field (#3065).
const FORMS: [(&str, &str); 3] = [
    (
        "rebuilt",
        "box = Holder(items: box.items.append(item: turn), count: box.count + 1)",
    ),
    ("assigned", "box.items = box.items.append(item: turn)"),
    ("edited", "grow(edit box, item: turn)"),
];

/// `main` appending `n` items to the list of a record, one per iteration, by the form `step`,
/// then printing the list's length.
fn program(step: &str, n: usize) -> String {
    format!(
        "module main\n\npub kind Holder\n  items: List[Int]\n  count: Int\n\ngrow(edit box: Holder, item: Int) -> Unit\n=\n  box.items = box.items.append(item)\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  var box = Holder(items: [], count: 0)\n  for turn in 0..<{n}\n    {step}\n  @console.print(\"{{box.items.len}}\")\n"
    )
}

/// A package of edition 0.5 in `dir` with `source` as its one module, `main`, locked by the lock
/// of a conformance case (ADR 0122).
fn package(dir: &Path, source: &str) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita scaling\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/types/memory_field_form/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), source).unwrap();
}

/// The seconds the interpreter's `run_main` takes on `source`, the shortest of five runs.
fn run_seconds(dir: &Path, source: &str) -> f64 {
    package(dir, source);
    let checked = una_cli::check(dir, Tier::Zero).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let program = checked.program;
    let host = Host {
        grants: vec![una_interp::Grant::Console],
        keys: BTreeMap::new(),
        virtual_time: false,
        cost_clock: false,
    };
    let stack = una_interp::stack_bytes(10_000).unwrap();
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(scope, || {
                (0..5)
                    .map(|_| {
                        let started = Instant::now();
                        let run = una_interp::run_main(
                            &program,
                            "main",
                            &mut Quiet,
                            &host,
                            Limits::depth(10_000),
                        )
                        .unwrap();
                        assert!(matches!(run.completion, una_interp::Completion::Ok(_)));
                        started.elapsed().as_secs_f64()
                    })
                    .fold(f64::INFINITY, f64::min)
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

#[test]
fn appends_through_a_record_field_take_linear_time_in_the_interpreter() {
    // From 20,000 to 40,000 appends, twice as many take about twice as long; a copy of the list
    // at each append would take about four times. The bound, 3, lies between the two.
    for (form, step) in FORMS {
        let dir =
            std::env::temp_dir().join(format!("una-field-append-{form}-{}", std::process::id()));
        let fixed = run_seconds(&dir, &program(step, 1));
        timing::assert_growth(form, &[20_000, 40_000], fixed, 1e-6, 3.0, |n| {
            run_seconds(&dir, &program(step, n))
        });
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The copies of lists, maps and texts the debug runtime reports on `stderr`, or `None` when it
/// reports none. Every program here copies the list it starts from once, so the debug runtime
/// always reports; a release runtime, which `cargo test --release` links, reports nothing.
fn copied(stderr: &[u8]) -> Option<u64> {
    String::from_utf8_lossy(stderr)
        .lines()
        .find_map(|line| line.split("copied: ").nth(1))
        .and_then(|count| count.trim().parse().ok())
}

#[test]
fn appends_through_a_record_field_copy_no_list_per_append_in_native_code() {
    // At 1,000, 4,000 and 16,000 appends, each form copies exactly one list, the one the record
    // starts from: never one per append. The output is the interpreter's. The count is read
    // from the debug runtime's report, which must be there: a missing report is never read as
    // no copy. A release runtime reports no count, so there only the outputs are compared.
    let counted = cfg!(debug_assertions);
    if !counted {
        eprintln!("note: a release runtime reports no copies; only the outputs are compared");
    }
    for (form, step) in FORMS {
        let mut counts = Vec::new();
        for n in [1_000, 4_000, 16_000] {
            let dir = std::env::temp_dir().join(format!(
                "una-field-append-native-{form}-{n}-{}",
                std::process::id()
            ));
            package(&dir, &program(step, n));
            let interpreted = una(&dir, &["run", "."]);
            assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
            assert_eq!(
                String::from_utf8_lossy(&interpreted.stdout),
                format!("{n}\n"),
                "{form} {n}"
            );
            let built = una(&dir, &["build", "."]);
            assert_eq!(built.status.code(), Some(0), "{built:?}");
            let output = Command::new(dir.join("target/una/scaling"))
                .current_dir(&dir)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                format!("{n}\n"),
                "{form} {n}"
            );
            if counted {
                let count = copied(&output.stderr);
                assert!(
                    count.is_some(),
                    "{form} {n}: the debug runtime reported no copy count: {output:?}"
                );
                counts.push(count);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
        assert!(
            counts.iter().all(|&count| count == Some(1)),
            "{form}: lists copied at 1,000, 4,000 and 16,000 appends: {counts:?}"
        );
    }
}
