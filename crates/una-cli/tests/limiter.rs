//! `std.limit` in both engines (ADR 0117 rule 9, `spec/27 §10`): the same program, interpreted
//! and native, under `--virtual-time`, where a wait for a refill moves the clock and takes no
//! wall time, so both engines write the same `Clock.now` readings, `internal` since they follow the
//! limiter's waits (#898), and agree on the trace. The
//! program would wait 15 s on the real clock; each engine must finish well under that.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "common/native_build.rs"]
mod native_build;

use native_build::{root, una};

/// `una` itself in `dir`, with no runtime library built first: the interpreter needs none, and
/// a timed run must not include cargo's check of it.
fn una_direct(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

/// Launches `program` once with a flag it refuses, before a timed run of it. The system checks
/// a new executable at its first launch, and on a loaded machine, with other new executables
/// queued for the same check, that took 11.9 s in a full run of the suite (#2001): only the run
/// itself may be timed, not the check.
fn launched_once(program: &std::path::Path, dir: &std::path::Path) {
    let refused = Command::new(program)
        .arg("--no-such-flag")
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
}

/// A package of edition 0.4 named `name`, granted `console` and `clock`, whose one module
/// `name` is `program`.
fn package(name: &str, program: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("una-limiter-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.4\n\nrun\n  entry {name}\n  grants\n    console\n    clock\n"
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/for_ever_on_stop/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join(format!("src/{name}.una")), program).unwrap();
    dir
}

const PACED: &str = r#"module paced

import std.limit (Limit, limiter)
import std.time (second)

--- Takes a token and writes when the call returned, on the run's clock. Whether it failed is
--- `internal`, as `Limited` is (S-46), so it is not printed: a call that failed would return at
--- once, and the readings show that each waited for its token.
tick(n: Int) -> Unit
  uses @gate: Limit[acquire]
  uses @clock: Clock[now]
  uses @files: Files[write]
=
  let got = attempt @gate.acquire()
  let now = @clock.now()
  let written = attempt @files.write("data/t{n}", content: "{n} at {now}")
  unit

--- Five calls at two per ten seconds: at 0, 0, 5, 10 and 15 seconds of the run's clock.
run() -> Unit
  uses @gate: Limit[acquire]
  uses @clock: Clock[now]
  uses @files: Files[write]
=
  for n in 1..5
    tick(n)

pub main() -> Unit
  uses @clock: Clock[now]
  uses @console: Console[print]
  uses @files: Files[write]
=
  run() with @gate = limiter(at_most: 2, per: 10 * second, waiting: 8)
  @console.print("done")
"#;

/// The readings `PACED` wrote under `data/`, in order, and a fresh empty directory for the next
/// engine. They follow the waits at the limiter, whose outcome is `internal`, so each reading is
/// `internal` (ADR 0116 amendment of 2026-11-09, #898) and goes to a file, not to the console.
fn readings(dir: &std::path::Path) -> Vec<String> {
    let found = (1..=5)
        .map(|n| std::fs::read_to_string(dir.join(format!("data/data/t{n}"))).unwrap())
        .collect();
    std::fs::remove_dir_all(dir.join("data")).unwrap();
    std::fs::create_dir_all(dir.join("data/data")).unwrap();
    found
}

#[test]
fn a_limiter_under_virtual_time_gives_the_same_readings_in_both_engines() {
    let dir = package("paced", PACED);
    let manifest = std::fs::read_to_string(dir.join("ita.una")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!("{manifest}    files \"data/\" write\n"),
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("data/data")).unwrap();
    let expected = ["1 at 0", "2 at 0", "3 at 5000", "4 at 10000", "5 at 15000"];

    launched_once(&pinned_una::una_with_runtime(), &dir);
    let started = Instant::now();
    let interpreted = una_direct(&dir, &["--json", "run", ".", "--virtual-time"]);
    let interpreted_time = started.elapsed();
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let document: serde_json::Value = serde_json::from_slice(&interpreted.stdout).unwrap();
    assert_eq!(
        document["output"],
        serde_json::json!(["done"]),
        "{document}"
    );
    assert_eq!(readings(&dir), expected);
    assert!(
        interpreted_time < Duration::from_secs(5),
        "the interpreter waited on the wall clock: {interpreted_time:?}"
    );

    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let trace_file = dir.join("trace.json");
    launched_once(&dir.join("target/una/paced"), &dir);
    let started = Instant::now();
    let native = Command::new(dir.join("target/una/paced"))
        .args(["--virtual-time", "--trace"])
        .arg(&trace_file)
        .current_dir(&dir)
        .output()
        .unwrap();
    let native_time = started.elapsed();
    assert_eq!(native.status.code(), Some(0), "{native:?}");
    let printed: Vec<&str> = std::str::from_utf8(&native.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(printed, ["done"]);
    assert_eq!(readings(&dir), expected);
    assert!(
        native_time < Duration::from_secs(5),
        "the executable waited on the wall clock: {native_time:?}"
    );
    let native_trace: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(trace_file).unwrap()).unwrap();
    assert_eq!(document["trace"], native_trace);
    // The instance of `limiter` is numbered as a handler's, and each `acquire` is an event.
    let acquires = native_trace
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["op"] == "acquire" && event["instance"] == "with:limiter#1")
        .count();
    assert_eq!(acquires, 5);
}

/// The interpreter alone: a `given` line installs `limiter` for an example, on the test's
/// virtual clock, where a bucket of one token that nothing may wait for serves one of two calls.
/// The count is `internal`, as `Limited` is (S-46); an `expect` line is not checked for labels.
#[test]
fn a_given_limiter_serves_an_example() {
    let program = r#"module gated

import std.limit (Limit, Limited, limiter)
import std.time (second)

--- One for a token taken, zero for a call that found none.
taken(got: internal Result[Unit, internal Limited]) -> internal Int
=
  when got
    is Ok(took) -> 1
    is Err(failure) -> 0

--- Takes a token, then asks for another at once.
twice() -> internal Int
  uses @gate: Limit[acquire]
=
  let first = attempt @gate.acquire()
  let second = attempt @gate.acquire()
  taken(first) + taken(second)

test "one token of two"
  given @gate = limiter(at_most: 1, per: second, waiting: 0)
  do twice()
  expect result == 1

pub main() -> Unit = unit
"#;
    let dir = package("gated", program);
    let tested = una(&dir, &["--json", "test", "."]);
    assert_eq!(tested.status.code(), Some(0), "{tested:?}");
}

/// Six ways a wait at a limit inside `e within d` moves the virtual clock past the deadline,
/// each followed by more of `e`: a call, a loop, a `together` block, the wait in a task of a
/// block with a sibling after it, a task with no check point after its wait beside one with none
/// at all, and a handler's code that waits while it serves an operation. Every call to `grab` is
/// a check point, and each takes a token.
const CUT: &str = r#"module cut

import release (shown)
import std.limit (Limit, limiter)
import std.time (millisecond, minute)

--- Takes a token, in a call of its own: the call is a check point of both engines.
grab() -> Int
  uses @gate: Limit[acquire]
=
  let got = attempt @gate.acquire()
  1

--- Takes the only token, then waits a minute for a refill, which the deadline cuts: the wait
--- moves the virtual clock to the deadline and fails `RateLimited`, which `attempt` catches.
spent() -> Unit
  uses @gate: Limit[acquire]
=
  let first = attempt @gate.acquire()
  let second = attempt @gate.acquire()
  unit

--- A call after the wait: the deadline has passed, so it never runs.
called() -> Int
  uses @gate: Limit[acquire]
=
  spent()
  grab()

--- A loop after the wait: no iteration runs.
looped() -> Int
  uses @gate: Limit[acquire]
=
  spent()
  let edit total = 0
  for i in 1..3
    let one = grab()
    total = total + one
  total

--- A block after the wait: its tasks are cut, each with its `cancelled` event.
joined() -> Int
  uses @gate: Limit[acquire]
=
  spent()
  together
    let a = grab()
    let b = grab()
  a + b

--- The wait in a task of a block: the deadline of the `within` above it cuts the task's call.
inside() -> Int
  uses @gate: Limit[acquire]
=
  together
    let a = called()
    let b = grab()
  a + b

--- A task that waits and returns with no check point after the wait, beside one with none at
--- all: the start of the second task is the check point that cuts it.
lone() -> Int
  uses @gate: Limit[acquire]
=
  together
    let a = spent_one()
    let b = 2
  a + b

--- The wait, then the value, with no check point after the wait.
spent_one() -> Int
  uses @gate: Limit[acquire]
=
  let first = attempt @gate.acquire()
  let second = attempt @gate.acquire()
  1

--- Work that a handler serves.
pub capability Work
  op run() -> internal Int
    accepts internal

--- A handler whose code waits past the deadline, then calls `grab`: an operation in progress
--- completes, so its call is not cut, and its third `acquire` happens.
pub handler patient() for Work
  uses @gate: Limit[acquire]
  op run() =
    spent()
    grab()

--- The operation, then a call after it: the call is cut.
shielded() -> Int
  uses @gate: Limit[acquire]
  uses @work: Work[run]
=
  let done = @work.run()
  grab()

--- The shielded case, bounded by a deadline of 50 ms: 0 once it is cut.
guarded() -> internal Int
  uses @gate: Limit[acquire]
  uses @work: Work[run]
=
  let got = shielded() within 50 * millisecond
    if error use 0
  got

--- The shielded case with its handler.
served() -> internal Int
  uses @gate: Limit[acquire]
=
  let got = guarded() with @work = patient()
  got

--- Case `n` bounded by a deadline of 50 ms: 0 once it is cut.
bounded(n: Int) -> internal Int
  uses @gate: Limit[acquire]
=
  if n == 1
    let got = called() within 50 * millisecond
      if error use 0
    got
  else if n == 2
    let got = looped() within 50 * millisecond
      if error use 0
    got
  else if n == 3
    let got = joined() within 50 * millisecond
      if error use 0
    got
  else if n == 4
    let got = inside() within 50 * millisecond
      if error use 0
    got
  else if n == 5
    let got = lone() within 50 * millisecond
      if error use 0
    got
  else
    let got = served()
    got

pub main() -> Unit
  uses @clock: Clock[now]
  uses @console: Console[print]
=
  for n in 1..6
    let got = bounded(n) with @gate = limiter(at_most: 1, per: minute, waiting: 4)
    let now = @clock.now()
    @console.print(shown("{n}: {got} at {now}"))
"#;

/// The trusted module that releases the `internal` counts of [`CUT`] and [`SWITCHED`].
const RELEASE: &str = r#"--- Releases what a program decided from whether `acquire` failed, `internal` as `Limited` is.
trusted module release

pub policy shown
  from internal Text
  to Text
  via same
  purpose "show in a test whether a limiter served its calls"
  owner tests

same(text: internal Text) -> Text = text
"#;

/// A package `name` of the program `program` and [`RELEASE`], granted `console` and `clock`.
fn released(name: &str, program: &str) -> PathBuf {
    let dir = package(name, program);
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.4\n\ntrusted\n  release\n\nrun\n  entry {name}\n  grants\n    console\n    clock\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/release.una"), RELEASE).unwrap();
    dir
}

/// The interpreter's run of `dir` under `--virtual-time`, then the executable's with
/// `--workers 1` and `4`: the same output, the interpreter's, and the same whole trace. Returns
/// the interpreter's document.
fn both_engines(dir: &std::path::Path, name: &str) -> serde_json::Value {
    let interpreted = una_direct(dir, &["--json", "run", ".", "--virtual-time"]);
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let document: serde_json::Value = serde_json::from_slice(&interpreted.stdout).unwrap();
    let built = una(dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    for workers in ["1", "4"] {
        let trace_file = dir.join(format!("trace-{workers}.json"));
        let native = Command::new(dir.join(format!("target/una/{name}")))
            .args(["--virtual-time", "--workers", workers, "--trace"])
            .arg(&trace_file)
            .current_dir(dir)
            .output()
            .unwrap();
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        let printed: Vec<&str> = std::str::from_utf8(&native.stdout)
            .unwrap()
            .lines()
            .collect();
        assert_eq!(
            serde_json::json!(printed),
            document["output"],
            "--workers {workers}"
        );
        let native_trace: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(trace_file).unwrap()).unwrap();
        assert_eq!(document["trace"], native_trace, "--workers {workers}");
    }
    document
}

/// How many events of `document`'s trace have the outcome `kind`.
fn outcomes(document: &serde_json::Value, kind: &str) -> usize {
    document["trace"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["outcome"]["kind"] == kind)
        .count()
}

#[test]
fn a_wait_at_a_limit_past_the_deadline_cuts_the_within_in_both_engines() {
    // `spec/27 §5` rules 5 and 7, §8 rule 3, #1823: under `--virtual-time` the wait for a
    // refill moves the clock to the covering deadline (§10), and the interpreter cuts `e` at its
    // next check point, the start of a task of a block included, so nothing after it runs.
    // Native code once noticed the passed deadline only when `e` returned, so it performed the
    // `acquire`s after the wait, and the tasks of a block after it, before its `timeout` event.
    // Both engines MUST give the same output and trace.
    let dir = released("cut", CUT);
    let document = both_engines(&dir, "cut");
    let expected = [
        "1: 0 at 50",
        "2: 0 at 100",
        "3: 0 at 150",
        "4: 0 at 200",
        "5: 0 at 250",
        "6: 0 at 300",
    ];
    assert_eq!(
        document["output"],
        serde_json::json!(expected),
        "{document}"
    );
    // The two `acquire`s of each wait, and nothing after it: no third `acquire`, no task of a
    // block after the wait, no sibling of the task that waited. The handler's own `acquire`s
    // are events of quiet code, so case 6 shows only its `run`, and no `grab` after it.
    let trace = document["trace"].as_array().unwrap();
    for instance in 1..=6 {
        let acquires = trace
            .iter()
            .filter(|event| event["instance"] == format!("with:limiter#{instance}"))
            .count();
        assert_eq!(
            acquires,
            if instance <= 5 { 2 } else { 0 },
            "limiter #{instance}: {document}"
        );
    }
    assert_eq!(outcomes(&document, "timeout"), 6, "{document}");
    // `Limited` is `internal`, so each `e` here has the timing `internal`, and its code is quiet
    // by that timing floor: it keeps its operations' events but appends no `cancelled` event of
    // its own (`spec/27 §5` rule 7). The cut tasks of cases 3, 4 and 5 therefore leave none,
    // in both engines.
    assert_eq!(outcomes(&document, "cancelled"), 0, "{document}");
}

/// A root task inside `e within d` and a started task that waits at a limit while the root is
/// switched out: the wait moves the virtual clock past the deadline, and the root's check point
/// that resumes is cut. `PADS` shifts which check point of an iteration, the loop's, the call's
/// or the operation's, is the one where the root's first turn ends.
const SWITCHED: &str = r#"module switched

import release (shown)
import std.limit (Limit, limiter)
import std.time (millisecond, minute)

--- A started task: takes the only token of `@gate`, then waits a minute for a refill, which
--- moves the virtual clock past the root's deadline while the root is switched out.
waiter() -> Unit
  uses @gate: Limit[acquire]
=
  let first = attempt @gate.acquire()
  let second = attempt @gate.acquire()
  unit

--- One call: a check point.
step(i: Int) -> Int = i

--- An operation of a limiter that never waits.
grab() -> Int
  uses @free: Limit[acquire]
=
  let got = attempt @free.acquire()
  1

--- Check points, each iteration a call and an operation, past the root's first turn.
counter() -> Int
  uses @free: Limit[acquire]
=
  let edit total = 0
{PADS}  for i in 1..700
    let one = grab()
    total = total + one
  total

bounded() -> internal Int
  uses @free: Limit[acquire]
=
  let got = counter() within 50 * millisecond
    if error use 0
  got

run() -> internal Int
  uses @gate: Limit[acquire]
  uses @free: Limit[acquire]
=
  let edit got: internal Int = 0
  tasks
    start waiter()
    got = bounded()
  got

--- The run with its free limiter.
freed() -> internal Int
  uses @gate: Limit[acquire]
=
  let got = run() with @free = limiter(at_most: 5000, per: minute, waiting: 4)
  got

pub main() -> Unit
  uses @console: Console[print]
=
  let got = freed() with @gate = limiter(at_most: 1, per: minute, waiting: 4)
  @console.print(shown("got {got}"))
"#;

#[test]
fn a_root_switched_out_inside_a_within_is_cut_when_it_resumes_past_the_deadline() {
    // `spec/27 §5` rule 5, §8 rules 2 and 3, #1823: the interpreter switches at a check point
    // first, then compares the clock with the deadline, so a started task's wait during the
    // switch cuts the root at that check point. Native code once compared before the switch
    // only, and ran the operation it resumed at. Each padding puts the switch on another check
    // point of an iteration, so one of them puts it on the operation's.
    for pads in 0..3 {
        let lines: String = (0..pads)
            .map(|i| format!("  let pad{i} = step({i})\n"))
            .collect();
        let name = format!("switched{pads}");
        let program = SWITCHED
            .replace("module switched", &format!("module {name}"))
            .replace("{PADS}", &lines);
        let dir = released(&name, &program);
        let document = both_engines(&dir, &name);
        assert_eq!(
            document["output"],
            serde_json::json!(["got 0"]),
            "{document}"
        );
        assert_eq!(outcomes(&document, "timeout"), 1, "{document}");
    }
}

/// The reproducer of #2866 (`spec/26 §7` rules 3 and 5, ADR 0116 amendment of 2026-12-09): the
/// deadline of a `for ever within` iteration cuts the wait of `acquire`, so whether the second
/// `acquire` comes in time follows the time a `secret` key makes the iteration take before it,
/// and the program writes that `internal` outcome to a file. `KEY` is the key.
const DEADLINE_LEAK: &str = r#"module gate

import std.limit (Limit, Limited, limiter)
import std.time (millisecond)

crunch(key: secret Int) -> secret Int
=
  var acc: secret Int = 0
  for i in 0..<key
    acc = acc + 1
  acc

second_in_time() -> internal Text
  uses @gate: Limit[acquire]
=
  const first = attempt @gate.acquire()
  const second = attempt @gate.acquire()
  when second
    is Ok(took) -> "in time"
    is Err(failure) -> "cut"

pub main() -> Unit
  uses @files: Files[write]
  diverges
=
  for ever within 100 * millisecond
    const key: secret Int = KEY
    const spent = crunch(key)
    const bit = second_in_time() with @gate = limiter(at_most: 1, per: 50 * millisecond, waiting: 4)
    @files.write(path: "bit.txt", content: bit)
      if error use unit
    stop
  unit
"#;

#[test]
fn a_secret_timed_acquire_under_for_ever_within_never_runs() {
    // #2866: before the fix both keys ran, and `out/bit.txt` told them apart ("in time" for a
    // short key, "cut" for a long one). The checks now refuse the program with U4001 at the
    // loop, naming `Limit.acquire` and `RateLimited`, for every key, so neither engine runs it
    // and nothing is written.
    for key in [3, 1000] {
        let name = format!("deadlineleak{key}");
        let dir = std::env::temp_dir().join(format!("una-limiter-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(
            dir.join("ita.una"),
            format!("ita {name}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry gate\n"),
        )
        .unwrap();
        std::fs::copy(
            root().join("tests/conformance/runtime/for_ever_on_stop/ita.lock"),
            dir.join("ita.lock"),
        )
        .unwrap();
        std::fs::write(
            dir.join("src/gate.una"),
            DEADLINE_LEAK.replace("KEY", &key.to_string()),
        )
        .unwrap();
        for args in [
            &["check", "."][..],
            &[
                "run",
                "--virtual-time",
                "--cost-clock",
                "--grant",
                "files:out:write",
                ".",
            ][..],
            &["build", "."][..],
        ] {
            let out = una_direct(&dir, args);
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(out.status.code(), Some(1), "key {key}, {args:?}: {text}");
            assert!(
                text.contains("U4001") && text.contains("`Limit.acquire` fail with `RateLimited`"),
                "key {key}, {args:?}: {text}"
            );
        }
        assert!(!dir.join("out/bit.txt").exists(), "key {key}");
        assert!(!dir.join("target/una/gate").exists(), "key {key}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn an_acquire_past_a_for_ever_within_deadline_takes_no_token_in_both_engines() {
    // `spec/26 §7` rule 3 and `spec/27 §10` rule 3, #3005: once the iteration has passed its
    // deadline, an `acquire` it starts fails at once with `RateLimited`, even at a fresh limiter
    // with a token left; before the deadline the same call takes its token. Both engines once
    // took the free token past the deadline and printed "took" twice. The program is the
    // conformance case, run here under `--virtual-time` in both engines.
    let case = root().join("tests/conformance/runtime/for_ever_within_acquire_past_deadline");
    let name = "for_ever_within_acquire_past_deadline";
    let dir = std::env::temp_dir().join(format!("una-limiter-pastdeadline-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for file in ["ita.una", "ita.lock", "src/gate.una", "src/release.una"] {
        std::fs::copy(case.join(file), dir.join(file)).unwrap();
    }
    let document = both_engines(&dir, name);
    assert_eq!(
        document["output"],
        serde_json::json!(["before the deadline: took", "past the deadline: cut"]),
        "{document}"
    );
    // The iteration that passed its deadline has its one `timeout` event (`spec/26 §7` rule 4),
    // and the fresh limiter's one `acquire` comes after it.
    assert_eq!(outcomes(&document, "timeout"), 1, "{document}");
    let trace = document["trace"].as_array().unwrap();
    let timeout = trace
        .iter()
        .position(|event| event["outcome"]["kind"] == "timeout")
        .unwrap();
    let fresh: Vec<usize> = trace
        .iter()
        .enumerate()
        .filter(|(_, event)| event["instance"] == "with:limiter#3")
        .map(|(at, _)| at)
        .collect();
    assert_eq!(fresh.len(), 1, "{document}");
    assert!(fresh[0] > timeout, "{document}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_started_task_in_a_shielded_operation_takes_no_token_past_its_deadline_in_both_engines() {
    // `spec/27 §7` rule 4 and §10 rule 3, #3081: a handler's operation under `within 10 ms`
    // waits past the deadline, which shields it, then starts a task whose `acquire` at a fresh
    // limiter fails at once, so the token stays for the `acquire` after the `within`. The
    // interpreter once dropped the shielded `within` from the started task, which took the
    // token, and printed "cut" where native code printed "took". The twin makes the same call
    // in a `together` task, which both engines always ran so. Both run here under
    // `--virtual-time`, with their whole traces compared.
    for name in [
        "within_shielded_start_acquire",
        "within_shielded_together_acquire",
    ] {
        let case = root().join("tests/conformance/runtime").join(name);
        let dir = std::env::temp_dir().join(format!("una-shielded-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for file in ["ita.una", "ita.lock", "src/gate.una", "src/release.una"] {
            std::fs::copy(case.join(file), dir.join(file)).unwrap();
        }
        let document = both_engines(&dir, name);
        assert_eq!(
            document["output"],
            serde_json::json!(["after the deadline: took"]),
            "{name}: {document}"
        );
        // The `within` around the operation times out once, after the operation completes.
        assert_eq!(outcomes(&document, "timeout"), 1, "{name}: {document}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
