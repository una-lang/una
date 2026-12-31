//! `E`, the longest chain of calls that ends in code of a started task, counted from the start of
//! the run (`una_core::Program::run_chain`): `una run` refuses a `--max-depth` below it, with a
//! usage error, before `main` starts, so that whether a started task ends alone never follows the
//! data that choose its chain. Each shape reaches the same task through other frames above its
//! `start`. No native build: `native.rs` holds the executable to the same limit. Every package lies
//! below a sealed directory (#1560).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/hermetic.rs"]
mod hermetic;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A sealed package `name` whose module `app` is `text`.
fn package(name: &str, text: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("una-run-chain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    hermetic::seal(&base);
    let dir = base.join("p");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita p\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry app\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/app.una"), text).unwrap();
    let locked = una(&dir, &["ita", "lock"]);
    assert!(locked.status.success(), "{locked:?}");
    dir
}

/// Runs `una` with `args` in `dir`.
fn una(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// Removes the sealed directory of [`package`].
fn remove(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// `text` with `CONSOLE` replaced by the header of a function that prints.
fn module(text: &str) -> String {
    text.replace("CONSOLE", "  uses @console: Console[print]\n=")
}

/// A task that makes a chain of four calls, `work`, `three`, `two` and `one`, when its `internal`
/// argument is 1, and one call otherwise; then a `public` line.
const WORK: &str = "module app

import std.host (Console)

one(n: Int) -> Int = n + 1

two(n: Int) -> Int = one(n) + 1

three(n: Int) -> Int = two(n) + 1

work(v: internal Int) -> Unit
CONSOLE
  const r = if v is 1 then three(1) else 0
  @console.print(\"worked\")
";

/// `inner`, which starts the task of [`WORK`].
const INNER: &str = "
inner() -> Unit
CONSOLE
  tasks
    start work(KEY)
";

/// `main`, whose first line is `FIRST`.
const MAIN: &str = "
pub main() -> Unit
CONSOLE
  FIRST
  @console.print(\"done\")
";

/// Checks the least `--max-depth` that `una run` takes for the program `text`: `limit`. One less is
/// the usage error of `E`, and at `limit` the run prints the same lines whatever `KEY` is.
fn runs_from(name: &str, text: &str, limit: usize) {
    for key in ["0", "1"] {
        let dir = package(&format!("{name}-{key}"), &module(&text.replace("KEY", key)));
        let below = una(&dir, &["run", ".", "--max-depth", &(limit - 1).to_string()]);
        assert_eq!(below.status.code(), Some(2), "{name} {key}: {below:?}");
        assert!(below.stdout.is_empty(), "{name} {key}: {below:?}");
        assert!(
            String::from_utf8_lossy(&below.stderr).contains(&format!(
                "error: --max-depth {} is below {limit}, the deepest chain of calls that a started task of this program can make, counted from the start of the run",
                limit - 1
            )),
            "{name} {key}: {below:?}"
        );
        for args in [
            &["run", ".", "--max-depth", &limit.to_string()][..],
            &["run", "."],
        ] {
            let output = una(&dir, args);
            assert_eq!(output.status.code(), Some(0), "{name} {key}: {output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "worked\ndone\n",
                "{name} {key} {args:?}"
            );
        }
        remove(&dir);
    }
}

#[test]
fn the_calls_above_a_start_count() {
    // `outer` and `inner`, then the four frames of the task.
    let outer = "\nouter() -> Unit\nCONSOLE\n  inner()\n";
    let main = MAIN.replace("FIRST", "outer()");
    runs_from("calls", &format!("{WORK}{INNER}{outer}{main}"), 6);
}

#[test]
fn a_function_value_above_a_start_counts() {
    // `apply`, two frames for the call of a function value, as in `D`, and `inner`.
    let apply =
        "\napply(f: fn(Int) -> Unit uses @console: Console[print]) -> Unit\nCONSOLE\n  f(1)\n";
    let main = MAIN.replace("FIRST", "apply(fn(n) -> inner())");
    runs_from("value", &format!("{WORK}{INNER}{apply}{main}"), 8);
}

#[test]
fn an_operation_of_a_handler_above_a_start_counts() {
    // `enter`, the body of the operation, and `inner`.
    let door = "\ncapability Door\n  op open() -> Unit\n\nhandler front() for Door\n  uses @console: Console[print]\n  op open() = inner()\n\nenter() -> Unit\n  uses @door: Door[open]\n=\n  @door.open()\n";
    let main = MAIN.replace("FIRST", "enter() with @door = front()");
    runs_from("operation", &format!("{WORK}{INNER}{door}{main}"), 7);
}

#[test]
fn a_chain_goes_on_through_a_start_in_a_started_task() {
    // `outer`, then the task of `middle`, which calls `inner`, which starts the task of `work`.
    let nested = "\nmiddle() -> Unit\nCONSOLE\n  inner()\n\nouter() -> Unit\nCONSOLE\n  tasks\n    start middle()\n";
    let main = MAIN.replace("FIRST", "outer()");
    runs_from("nested", &format!("{WORK}{INNER}{nested}{main}"), 7);
}

#[test]
fn main_adds_no_frame() {
    // The engines enter `main` at depth 0, so with the `start` in `main` the chain from the start
    // of the run is the chain from the `start`, 4: a lower `--max-depth` lowers `--task-depth` with
    // it, whose error comes first, and 4 runs.
    let main = MAIN.replace("FIRST", "tasks\n    start work(1)");
    let dir = package("main", &module(&format!("{WORK}{main}")));
    let below = una(&dir, &["run", ".", "--max-depth", "3"]);
    assert_eq!(below.status.code(), Some(2), "{below:?}");
    assert!(
        String::from_utf8_lossy(&below.stderr).contains("error: --task-depth 3 is below 4,"),
        "{below:?}"
    );
    let output = una(&dir, &["run", ".", "--max-depth", "4"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "worked\ndone\n");
    remove(&dir);
}

#[test]
fn a_public_recursion_above_a_start_sets_no_limit() {
    // A cycle reaches the code of the task, so no chain bounds its depth and the depth floor
    // covers it (ADR 0117 amendment of 2026-12-11, B): the data that decide it are `public` here.
    let text = "module app

import std.host (Console)

one(n: Int) -> Int = n + 1

work(n: Int) -> Unit
CONSOLE
  const r = one(n)
  @console.print(\"worked\")

down(n: Int) -> Unit
CONSOLE
  if n > 0
    down(n - 1)
  else
    tasks
      start work(1)

pub main() -> Unit
CONSOLE
  down(20)
  @console.print(\"done\")
";
    let dir = package("recursion", &module(text));
    for args in [&["run", ".", "--max-depth", "40"][..], &["run", "."]] {
        let output = una(&dir, args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "worked\ndone\n");
    }
    remove(&dir);
}

#[test]
fn a_program_that_starts_no_task_sets_no_limit() {
    let text = "module app

import std.host (Console)

one(n: Int) -> Int = n + 1

two(n: Int) -> Int = one(n) + 1

pub main() -> Unit
CONSOLE
  const v = if false then two(1) else 0
  @console.print(\"done\")
";
    let dir = package("none", &module(text));
    let output = una(&dir, &["run", ".", "--max-depth", "1"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "done\n");
    remove(&dir);
}

/// A task whose chain of 600 calls an argument labeled `label` chooses, started below a chain of
/// `above` functions that `main` enters. O(above) text.
fn long(above: usize, label: &str) -> String {
    let mut text = format!(
        "module app\n\nimport std.host (Console)\n\njob(v: {label}Int) -> Unit\nCONSOLE\n  const r = if v is 1 then c0(1) else 0\n  @console.print(\"after\")\n"
    );
    for i in 1..600 {
        text.push_str(&format!("\nc{}(k: Int) -> Int = c{i}(k) + 1\n", i - 1));
    }
    text.push_str("\nc599(k: Int) -> Int = k\n");
    for i in 1..above {
        text.push_str(&format!("\ng{}() -> Unit\nCONSOLE\n  g{i}()\n", i - 1));
    }
    text.push_str(&format!(
        "\ng{}() -> Unit\nCONSOLE\n  tasks\n    start job(1)\n",
        above - 1
    ));
    text.push_str("\npub main() -> Unit\nCONSOLE\n  g0()\n  @console.print(\"end\")\n");
    module(&text)
}

#[test]
fn a_chain_longer_than_the_default_max_depth_counts_as_a_recursion() {
    // The task's own chain is 601 calls, within the default `--task-depth`. Counted from the start
    // of the run it is as long as the default `--max-depth` in the first program, whose default run
    // is legal, and one call longer in the others: the depth floor then covers it, so an effect
    // after it follows `internal` data, and `public` data are free to decide it.
    let above = una_check::types::DEFAULT_RUN_CHAIN - 601;
    let fits = package("fits", &long(above, "internal "));
    let output = una(&fits, &["run", "."]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "after\nend\n");
    remove(&fits);
    let over = package("over", &long(above + 1, "internal "));
    let output = una(&over, &["check", "."]);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("[U4002]"), "{text}");
    assert!(text.contains("src/app.una:9:3"), "{text}");
    remove(&over);
    let public = package("public", &long(above + 1, ""));
    let output = una(&public, &["check", "."]);
    assert!(output.status.success(), "{output:?}");
    remove(&public);
}
