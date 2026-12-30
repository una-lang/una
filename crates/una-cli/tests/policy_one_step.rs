//! The call of a policy is one step for the other tasks (`spec/27 §8` rule 2): what a `via`
//! does, and how long, moves neither the order nor the number of other tasks' effects, in the
//! interpreter and natively under `--virtual-time`. Each program runs with two or more keys
//! that its `via` reads, and gives the same output and the same whole trace for all of them, in
//! both engines. A policy that never ends still stops at a deadline.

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
use std::process::{Command, Output};

use serde_json::Value;

/// What every trusted module below starts with: a policy `open_it`, whose `via` is `work`, a
/// key, and `count`, which passes `n` check points and one.
const OPEN: &str = r#"trusted module release

import std.host (Console)

pub kind Over = Late | Early

pub policy open_it
  from Int
  to Int
  via work
  purpose "a test"
  owner tests

const key: secret Int = KEY

count(n: Int) -> Int
=
  var t = 0
  for i in 0..<n
    t = if t > 1000 then 0 else t + 1
  t

"#;

/// What every entry module below starts with: `turn`, which passes `n` check points and one,
/// and a task that prints `b` four times, each after more than a turn of work.
const APP: &str = r#"module app

import release (IMPORTS)
import std.host (Console)

turn(n: Int) -> Int
=
  var t = 0
  for i in 0..<n
    t = if t > 1000 then 0 else t + 1
  t

b() -> Unit
  uses @console: Console[print]
=
  for i in 0..<4
    const t = turn(1100)
    @console.print("b")

"#;

/// A task that calls the policy and prints, beside `b`.
const BESIDE_B: &str = r#"a() -> Unit
  uses @console: Console[print]
=
  const v = open_it(1)
  @console.print("a")

pub main() -> Unit
  uses @console: Console[print]
=
  tasks
    start a()
    start b()
"#;

/// A `via` that works in proportion to the key.
const LOOPS: &str = r#"work(n: Int) -> Int
=
  for i in 0..<key
    const t = count(1100)
    unit
  0
"#;

/// A package of edition `0.5` in a fresh directory named after `name`, with the trusted module
/// `release` and the entry `app`, locked.
fn package(name: &str, release: &str, app: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("una-one-step-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita probe\n  version 0.1.0\n  edition 0.5\n\ntrusted\n  release\n\nrun\n  entry app\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/release.una"), release).unwrap();
    std::fs::write(dir.join("src/app.una"), app).unwrap();
    let locked = una(&dir, &["ita", "lock"]);
    assert_eq!(locked.status.code(), Some(0), "{name}: {locked:?}");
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

/// The lines `output` has on standard output.
fn lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The output and the trace of the package in `dir` under `--virtual-time`, which both engines
/// give alike: the interpreter runs it, and its executable, built here.
fn both_engines(dir: &Path, name: &str) -> (Vec<String>, Value) {
    let mut runs = Vec::new();
    let built = una(dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{name}: {built:?}");
    let trace = dir.join("trace.json");
    for native in [false, true] {
        let mut command = if native {
            Command::new(dir.join("target/una/probe"))
        } else {
            let mut command = Command::new(pinned_una::una_with_runtime());
            command
                .env("HOME", env!("CARGO_TARGET_TMPDIR"))
                .args(["run", "."]);
            command
        };
        let output = command
            .env("NO_COLOR", "1")
            .args(["--virtual-time", "--trace"])
            .arg(&trace)
            .current_dir(dir)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}, native {native}: {output:?}"
        );
        let written: Value = serde_json::from_slice(&std::fs::read(&trace).unwrap()).unwrap();
        runs.push((lines(&output), written));
        std::fs::remove_file(&trace).unwrap();
    }
    let native = runs.pop().unwrap();
    let interpreted = runs.pop().unwrap();
    assert_eq!(native.0, interpreted.0, "{name}: the engines' outputs");
    assert_eq!(native.1, interpreted.1, "{name}: the engines' traces");
    interpreted
}

/// Runs, in both engines, the package of [`OPEN`] and `via`, and of [`APP`] and `app`, once per
/// key in `keys`: every run gives one output and one trace, which it returns.
fn alike(name: &str, keys: &[u32], via: &str, app: &str) -> (Vec<String>, Value) {
    native_build::runtime();
    let imports = if app.contains("other(") {
        "open_it, other"
    } else {
        "open_it"
    };
    let app = format!("{}{app}", APP.replace("IMPORTS", imports));
    let mut seen: Option<(Vec<String>, Value)> = None;
    for key in keys {
        let release = format!("{OPEN}{via}").replace("KEY", &key.to_string());
        let name = format!("{name}-{key}");
        let dir = package(&name, &release, &app);
        let run = both_engines(&dir, &name);
        if let Some(first) = &seen {
            assert_eq!(&run.0, &first.0, "{name}: the output follows the key");
            assert_eq!(&run.1, &first.1, "{name}: the trace follows the key");
        } else {
            seen = Some(run);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    seen.unwrap()
}

/// [`alike`], with the output `expected`, separated by spaces.
fn prints(name: &str, keys: &[u32], via: &str, app: &str, expected: &str) {
    let (output, _) = alike(name, keys, via, app);
    assert_eq!(output.join(" "), expected, "{name}");
}

#[test]
fn how_long_a_via_works_orders_no_print_of_other_tasks() {
    let app = BESIDE_B.replace("start b()\n", "start b()\n    start b()\n");
    prints("order", &[0, 7, 42], LOOPS, &app, "a b b b b b b b b");
}

#[test]
fn how_long_a_via_works_moves_no_number_of_prints_before_a_cancellation() {
    // Twelve tasks call the policy, whose `via` loops longer above the key, and print; the
    // block then fails and cancels those left.
    let via = r#"pub policy other
  from Int
  to Bool
  via decide
  purpose "a test"
  owner tests

decide(n: Int) -> Bool
=
  const m = if n > key then 200000 else 1
  count(m) > 5000

work(n: Int) -> Int = n
"#;
    let app = r#"ask(n: Int) -> Unit
  uses @console: Console[print]
=
  const ok = other(n)
  @console.print("line")

round() -> Unit
  uses @console: Console[print]
  fails Over
=
  tasks
    for n in 1..<13
      start ask(n)
    const t = turn(20000)
    fail Late

pub main() -> Unit
  uses @console: Console[print]
=
  const r = attempt round()
  @console.print("end")
"#;
    // The entry module declares the failure itself, and does not call `open_it`.
    let app = format!("kind Over = Late | Early\n\n{app}").replace(
        "pub main()",
        "same(n: Int) -> Int = open_it(n)\n\npub main()",
    );
    let expected = format!("{}end", "line ".repeat(12));
    prints("number", &[3, 7], via, &app, &expected);
}

#[test]
fn tasks_that_a_via_starts_run_in_its_place() {
    let note = r#"note(n: Int) -> Unit
=
  const t = count(1100)
  unit

"#;
    // How many it starts, with a bound that they fill, in a function that it calls, and tasks
    // that start tasks.
    let plain = format!(
        "{note}work(n: Int) -> Int\n=\n  tasks\n    for i in 0..<key\n      start note(i)\n  0\n"
    );
    let bounded = plain.replace("  tasks\n", "  tasks at most 2 at once\n");
    let nested = format!(
        "{note}more(n: Int) -> Unit\n=\n  tasks\n    for i in 0..<n\n      start note(i)\n  unit\n\nopened(n: Int) -> Int\n=\n  tasks\n    start more(n)\n    start more(n)\n  0\n\nwork(n: Int) -> Int = opened(key)\n"
    );
    for (name, via) in [
        ("tasks", &plain),
        ("bounded", &bounded),
        ("nested-tasks", &nested),
    ] {
        prints(name, &[0, 3], via, BESIDE_B, "a b b b b");
    }
}

#[test]
fn a_policy_called_in_a_policy_or_in_a_task_it_started_leaves_the_outer_call_in_progress() {
    // After the inner call returns, the `via` and the task it started go on as part of the
    // outer one: neither ends the turn, however long it works.
    let inner = r#"pub policy other
  from Int
  to Int
  via less
  purpose "a test"
  owner tests

less(n: Int) -> Int = count(n)

"#;
    let nested =
        format!("{inner}work(n: Int) -> Int\n=\n  const v = other(5)\n  count(key * 1100)\n");
    let started = format!(
        "{inner}deeper(n: Int) -> Unit\n=\n  const v = other(5)\n  const t = count(n * 1100)\n  unit\n\nwork(n: Int) -> Int\n=\n  tasks\n    start deeper(key)\n  0\n"
    );
    for (name, via) in [("nested", &nested), ("started", &started)] {
        prints(name, &[0, 4], via, BESIDE_B, "a b b b b");
    }
}

#[test]
fn a_policy_in_a_block_of_tasks_a_race_the_root_or_quiet_code_is_one_step_too() {
    let together = BESIDE_B.replace(
        "  const v = open_it(1)\n",
        "  together\n    const x = open_it(1)\n    const y = open_it(2)\n",
    );
    let race = BESIDE_B.replace(
        "  const v = open_it(1)\n",
        "  const v = first of\n    open_it(1)\n    open_it(2)\n",
    );
    for (name, app) in [("together", &together), ("race", &race)] {
        prints(name, &[0, 5], LOOPS, app, "a b b b b");
    }
    let root = r#"pub main() -> Unit
  uses @console: Console[print]
=
  tasks
    start b()
    const v = open_it(1)
    @console.print("root")
"#;
    prints("root", &[0, 5], LOOPS, root, "root b b b b");
    let held = r#"opens(n: Int) -> Unit
=
  const v = open_it(1)
  unit

pub main() -> Unit
  uses @console: Console[print]
=
  const s: internal Int = 1
  tasks
    start b()
    if s > 0
      start opens(1)
    @console.print("root")
"#;
    prints("held", &[0, 5], LOOPS, held, "root b b b b");
}

#[test]
fn the_check_points_before_a_policy_call_count_the_same_in_both_engines() {
    // Around 1,023 check points before the call: the call's own one is counted, and its `via`
    // counts none, so the engines agree at each number, for every key.
    let app = r#"near(n: Int) -> Unit
  uses @console: Console[print]
=
  const t = turn(n)
  const v = open_it(1)
  const w = turn(3)
  @console.print("near {n}")

beside(n: Int) -> Unit
  uses @console: Console[print]
=
  @console.print("beside {n}")

pub main() -> Unit
  uses @console: Console[print]
=
  for n in 1005..<1030
    tasks
      start near(n)
      start beside(n)
"#;
    let (output, _) = alike("edge", &[0, 5], LOOPS, app);
    assert_eq!(output.len(), 50, "{output:?}");
    // The low numbers end before the turn does, the high ones after it.
    assert_eq!(output[..2], ["near 1005", "beside 1005"]);
    assert_eq!(output[48..], ["beside 1029", "near 1029"]);
}

#[test]
fn after_a_policy_call_that_fails_or_ends_its_task_a_turn_ends_as_ever() {
    // The task goes on and works for more than a turn: the other one prints first.
    let fails = r#"pub policy other
  from Int
  to Int
  via broken
  purpose "a test"
  owner tests

broken(n: Int) -> Int
  fails Over
=
  const t = count(key * 1100)
  if n > 0
    fail Late
  t

work(n: Int) -> Int = n
"#;
    let app = r#"quick() -> Unit
  uses @console: Console[print]
=
  @console.print("quick")

long(n: Int) -> Unit
  uses @console: Console[print]
=
  CALL
  const t = turn(1100)
  @console.print("long")

same(n: Int) -> Int = open_it(n)

pub main() -> Unit
  uses @console: Console[print]
=
  tasks
    start long(1)
    start quick()
"#;
    prints(
        "fails",
        &[0, 5],
        fails,
        &app.replace("CALL", "const v = attempt other(1)"),
        "quick long",
    );
    // A `via` that runs past `--task-depth` ends its task alone; the next task counts as ever.
    let deep = r#"pub policy other
  from Int
  to Int
  via down
  purpose "a test"
  owner tests

down(n: Int) -> Int = if n > 0 then 1 + down(n - 1) else 0

work(n: Int) -> Int = n
"#;
    let app = app
        .replace("CALL", "unit")
        .replace(
            "  tasks\n",
            "  tasks\n    start sinks()\n",
        )
        .replace(
            "same(n: Int)",
            "sinks() -> Unit\n  uses @console: Console[print]\n=\n  const v = other(5000)\n  @console.print(\"never\")\n\nsame(n: Int)",
        );
    prints("sinks", &[1], deep, &app, "quick long");
}

#[test]
fn a_via_with_effects_and_a_block_that_fails_gives_the_same_events_in_both_engines() {
    // The code of a `via` is quiet (`spec/26 §6` rule 4): its operations, and the tasks it
    // started that are cancelled before they run, append no event.
    let via = r#"say(n: Int) -> Unit
  uses @console: Console[print]
=
  @console.print("said {n}")

broken(n: Int) -> Unit
  uses @console: Console[print]
  fails Over
=
  tasks
    start say(n)
    start say(n + 1)
    if n > 1
      fail Late

work(n: Int) -> Int
  uses @console: Console[print]
=
  const first = attempt broken(1)
  const second = attempt broken(2)
  const t = count(key * 1100)
  @console.print("via")
  0
"#;
    let (output, trace) = alike("effects", &[0, 5], via, BESIDE_B);
    assert_eq!(output, ["said 1", "said 2", "via", "a", "b", "b", "b", "b"]);
    assert_eq!(trace.as_array().unwrap().len(), 5, "{trace}");
}

/// A task whose policy call never ends within its deadline, then works for more than a turn.
const CUT: &str = r#"timed() -> Unit
  uses @console: Console[print]
=
  const v = attempt open_it(1) within 50 * millisecond
  const t = turn(1100)
  @console.print("after")

quick() -> Unit
  uses @console: Console[print]
=
  @console.print("quick")

pub main() -> Unit
  uses @console: Console[print]
=
  tasks
    start timed()
    start quick()
"#;

/// The package of [`CUT`], whose `via` loops as good as for ever.
fn cut(name: &str) -> PathBuf {
    let release =
        format!("{OPEN}work(n: Int) -> Int = count(100000000000 + key)\n").replace("KEY", "5");
    let app = format!("{APP}{CUT}")
        .replace("IMPORTS", "open_it")
        .replace("(Console)\n", "(Console)\nimport std.time (millisecond)\n");
    package(name, &release, &app)
}

#[test]
fn a_policy_that_never_ends_stops_at_its_deadline() {
    // The check points of a `via` still move the cost clock and still read deadlines: the call
    // is cut inside its turn, and the turn then ends at its 1,024th check point as ever.
    let dir = cut("cut-cost");
    let output = una(&dir, &["run", ".", "--virtual-time", "--cost-clock"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(lines(&output), ["quick", "after"]);
    let _ = std::fs::remove_dir_all(&dir);
    // On the real clock, in both engines.
    native_build::runtime();
    let dir = cut("cut-real");
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let run = Command::new(dir.join("target/una/probe"))
        .current_dir(&dir)
        .output()
        .unwrap();
    for output in [una(&dir, &["run", "."]), run] {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let mut printed = lines(&output);
        printed.sort();
        assert_eq!(printed, ["after", "quick"]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
