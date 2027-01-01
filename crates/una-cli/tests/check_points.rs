//! The check points that compiled code tests in place (ADR 0102, amendment of 2026-12-25, item
//! 10, #3520): the limits of depth, stack and memory, a cancellation, a stop request and the end
//! of a task's turn each take effect in code that calls no runtime function of its own, on
//! `main`'s thread and in a task, as they do when every check point goes to the runtime. Under
//! `--virtual-time` every one does, which closes the path in place.
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use native_build::{faulty_runtime, root, runtime};

/// A function that holds more memory at each iteration, and makes and drops a text: nothing it
/// calls checks the memory budget, so only the loop's check point does.
const BUILD: &str = r#"
kind Chain = End | Link(item: Int, rest: Chain)

build(n: Int) -> Int
=
  var chain = End
  var sizes = 0
  for i in 0..<n
    const note = "{i} of a chain whose text is made and dropped"
    sizes = (sizes + note.len) mod 1000
    chain = Link(item: i, rest: chain)
  when chain
    is End -> sizes
    is Link(item, rest) -> item + sizes
"#;

/// A recursion that does nothing but call itself.
const DEPTH: &str = "
depth(n: Int) -> Int = if n <= 0 then 0 else 1 + depth(n - 1)
";

/// A loop of tagged arithmetic, which calls no runtime function.
const SPIN: &str = "
spin(n: Int) -> Int
=
  var total = 0
  for i in 0..<n
    total = (total + i) mod 1000003
  total
";

/// The executable of a package named `name`, whose `main` is `body` after the functions `given`,
/// built against the runtime library `library` or the one beside `una`.
fn executable(name: &str, given: &str, body: &str, library: Option<&Path>) -> PathBuf {
    runtime();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("check-points")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n"
        ),
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/decimal_run/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(
        dir.join("src/m.una"),
        format!(
            "module m\n{given}\npub main() -> Unit\n  uses @console: Console[print]\n=\n{body}"
        ),
    )
    .unwrap();
    let exe = dir.join(name);
    let mut una = Command::new(pinned_una::una_with_runtime());
    una.env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .env("NO_COLOR", "1")
        .args(["build", ".", "--out", exe.to_str().unwrap()])
        .current_dir(&dir);
    if let Some(library) = library {
        una.env("UNA_RT_LIB", library);
    }
    let built = una.output().unwrap();
    assert!(
        built.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    exe
}

/// What a run showed: its exit code, its output and its trace.
#[derive(Debug, PartialEq, Eq)]
struct Shown {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    trace: String,
}

/// Runs `exe` with `args` and a trace.
fn run(exe: &Path, args: &[&str]) -> Shown {
    let trace = exe.with_extension("trace");
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(exe)
        .args(args)
        .arg("--trace")
        .arg(&trace)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    Shown {
        code: status.code(),
        stdout: String::from_utf8(stdout).unwrap(),
        stderr: String::from_utf8(stderr).unwrap(),
        trace: std::fs::read_to_string(&trace).unwrap_or_default(),
    }
}

/// Runs `exe` with `args` on the path in place and with it closed: both show the same, which is
/// returned.
fn both(exe: &Path, args: &[&str]) -> Shown {
    let open = run(exe, args);
    let closed = run(exe, &[args, &["--virtual-time"]].concat());
    assert_eq!(open, closed, "{args:?}");
    open
}

/// Asserts that a run ended with U6003 and `message`, after it printed `printed`, with its trace.
fn stopped(shown: &Shown, printed: &str, message: &str) {
    assert_eq!(shown.code, Some(1), "{shown:?}");
    assert_eq!(shown.stdout, printed, "{shown:?}");
    assert!(shown.stderr.contains("[U6003]"), "{shown:?}");
    assert!(shown.stderr.contains(message), "{shown:?}");
    // The trace is whole, with what the run printed before it stopped.
    assert!(
        shown.trace.starts_with('[') && shown.trace.trim_end().ends_with(']'),
        "{shown:?}"
    );
    assert_eq!(
        shown.trace.matches("\"op\":\"print\"").count(),
        printed.lines().count(),
        "{shown:?}"
    );
}

#[test]
fn the_call_depth_stops_at_its_limit_on_main_and_in_a_task() {
    let message = "this call exceeds the maximum call depth of 100";
    // `main`'s call of `depth` is one call, and `depth(n)` makes `n` more: 99 is the last that
    // fits a depth of 100.
    let fits = executable(
        "depth_fits",
        DEPTH,
        "  @console.print(\"{depth(99)}\")\n",
        None,
    );
    let shown = both(&fits, &["--max-depth", "100"]);
    assert_eq!(
        (shown.code, shown.stdout.as_str()),
        (Some(0), "99\n"),
        "{shown:?}"
    );
    let over = executable(
        "depth_over",
        DEPTH,
        "  @console.print(\"before\")\n  @console.print(\"{depth(100)}\")\n",
        None,
    );
    stopped(&both(&over, &["--max-depth", "100"]), "before\n", message);
    let task = executable(
        "depth_task",
        DEPTH,
        "  @console.print(\"before\")\n  together\n    const a = depth(50)\n    const b = depth(200)\n  @console.print(\"{a + b}\")\n",
        None,
    );
    stopped(&both(&task, &["--max-depth", "100"]), "before\n", message);
}

#[test]
fn the_stack_budget_stops_a_recursion_before_the_guard_page() {
    // A depth that no stack holds: the stack budget ends the recursion, on `main`'s thread and in
    // a task, never a signal. Both limits have one message, but the depth limit cannot be the one
    // that ends this: `depth(1000000000)` makes about half the calls that the limit allows.
    // Without the test of the stack in compiled code the recursion would reach the guard page.
    let message = "this call exceeds the maximum call depth of 2000000000";
    for (name, body) in [
        ("stack_main", "  @console.print(\"{depth(1000000000)}\")\n"),
        (
            "stack_task",
            "  together\n    const a = depth(50)\n    const b = depth(1000000000)\n  @console.print(\"{a + b}\")\n",
        ),
    ] {
        let exe = executable(name, DEPTH, body, None);
        stopped(&both(&exe, &["--max-depth", "2000000000"]), "", message);
    }
}

#[test]
fn the_memory_budget_stops_a_loop_that_only_allocates() {
    let message = "this call exceeds the memory limit of 8 MiB";
    let main = executable(
        "memory_main",
        BUILD,
        "  @console.print(\"before\")\n  @console.print(\"{build(10000000)}\")\n",
        None,
    );
    stopped(&both(&main, &["--max-memory", "8"]), "before\n", message);
    // Four tasks at once on four workers, whose memory is one count.
    let tasks = executable(
        "memory_tasks",
        BUILD,
        "  @console.print(\"before\")\n  together\n    const a = build(10000000)\n    const b = build(10000000)\n    const c = build(10000000)\n    const d = build(10000000)\n  @console.print(\"{a + b + c + d}\")\n",
        None,
    );
    let shown = run(&tasks, &["--max-memory", "8", "--workers", "4"]);
    stopped(&shown, "before\n", message);
}

#[test]
fn a_stop_request_and_a_cancellation_arrive_in_a_loop_that_calls_nothing() {
    // The hard stop, one second after the deadline's request, at the loop.
    let spins = executable(
        "stop_spin",
        SPIN,
        "  @console.print(\"before\")\n  @console.print(\"{spin(1000000000000)}\")\n",
        None,
    );
    let shown = run(&spins, &["--deadline", "1", "--stop-grace", "1"]);
    assert_eq!(shown.code, Some(1), "{shown:?}");
    assert_eq!(shown.stdout, "before\n", "{shown:?}");
    assert!(shown.stderr.contains("[U6007]"), "{shown:?}");
    // One worker: the second branch runs only once the first one's turn ends, and the first ends
    // only by the cancellation that the second one's value brings.
    let race = executable(
        "cancel_spin",
        &format!("{SPIN}\nrace() -> Int\n=\n  first of\n    spin(1000000000000)\n    spin(1000)\n"),
        "  @console.print(\"won {race()}\")\n",
        None,
    );
    let shown = run(&race, &["--workers", "1"]);
    assert_eq!(
        (shown.code, shown.stdout.as_str()),
        (Some(0), "won 499500\n"),
        "{shown:?}"
    );
    // Under `--virtual-time` the branches run one after another, in order, each to its end
    // (`spec/27 §8`, native code under virtual time), and every iteration is the runtime's to
    // count. So the first one, of 100,000 iterations, wins with the sum of 0 to 99,999 modulo
    // 1,000,003, though the second is shorter.
    let finite = executable(
        "virtual_race",
        &format!("{SPIN}\nrace() -> Int\n=\n  first of\n    spin(100000)\n    spin(1000)\n"),
        "  @console.print(\"won {race()}\")\n",
        None,
    );
    let shown = run(&finite, &["--virtual-time"]);
    assert_eq!(
        (shown.code, shown.stdout.as_str()),
        (Some(0), "won 935003\n"),
        "{shown:?}"
    );
}

#[test]
fn a_faulty_count_of_the_memory_still_stops_the_run_at_its_budget() {
    // The cross-check (item 4): a count that leaves out half of what is allocated, and one that
    // counts releases twice. Nothing here can be cancelled, so the path in place would go on past
    // the budget, and the allocator's hard ceiling, twice the budget, would end the process with
    // a signal and no trace.
    for fault in ["count-omits", "count-releases-twice"] {
        let library = faulty_runtime(fault);
        let exe = executable(
            &fault.replace('-', "_"),
            BUILD,
            "  @console.print(\"before\")\n  @console.print(\"{build(10000000)}\")\n",
            Some(&library),
        );
        let shown = run(&exe, &["--max-memory", "8"]);
        stopped(
            &shown,
            "before\n",
            "this call exceeds the memory limit of 8 MiB",
        );
    }
}
