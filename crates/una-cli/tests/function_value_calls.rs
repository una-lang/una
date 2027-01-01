//! A call of a function value checks what it calls, in both engines: a value that is no
//! function, or a function that takes another number of arguments, stops the run with U8001,
//! the interpreter's message and exit code 3, and native code names the call. The checker
//! refuses such a program, so each one here is a checked program whose Core is changed after
//! the check: the body of the function that gives the function value is replaced by the body of
//! one that gives something else. The changed Core is run by the interpreter, and compiled,
//! linked and run as `una build` does, so the generated call itself is what runs: in `main`, in
//! a task, in the loop of `map`, and where `if error use` handles the function's failures, which
//! the stop is not one of. The unchanged programs run to their end. Each of the eight built-in
//! loops, which reads its function's code once, before its first element (#3561), stops the same
//! way with one element, and with none calls nothing and runs on.
#![cfg(unix)]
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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use native_build::{root, runtime};
use serde_json::json;
use una_core::{Decl, Fun, Program};
use una_interp::{Abort, Completion, FileFault, Host, Limits, NotText, World};

/// What gives the function values, `pick`, whose body the tests replace by that of `word`, no
/// function, or of `pair`, a function of two parameters; and `tried`, which calls the one it is
/// given and can fail.
const VALUES: &str = "module m

pub kind Oops = | Bad

pub pick() -> fn(Int) -> Int = fn(n) -> n + 1

pub word() -> Text = \"seven\"

pub pair() -> fn(Int, Int) -> Int = fn(a, b) -> a + b

pub tried(n: Int, f: fn(Int) -> Int) -> Int
  fails Oops
=
  if n > 100 then fail Bad else f(n)

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"before\")
";

/// The places of a call: a name, the rest of `main`, the text of the call, and what the
/// unchanged program prints there.
const PLACES: [(&str, &str, &str, &str); 4] = [
    (
        "main",
        "  const f = pick()\n  const v = f(1)\n  @console.print(\"{v}\")\n",
        "f(1)",
        "2",
    ),
    (
        "task",
        "  const f = pick()\n  together\n    const a = f(1)\n    const b = 5\n  @console.print(\"{a} {b}\")\n",
        "f(1)",
        "2 5",
    ),
    (
        "map",
        "  const f = pick()\n  const xs = [1, 2].map(each: f)\n  @console.print(\"{xs}\")\n",
        "[1, 2].map",
        "[2, 3]",
    ),
    (
        "error",
        "  const v = tried(1, f: pick())\n    if error use 0\n  @console.print(\"{v}\")\n",
        "f(n)",
        "2",
    ),
];

/// The changes: a name, the function whose body takes the place, and the message of the stop.
const CHANGES: [(&str, &str, &str); 2] = [
    ("kind", "word", "a call of a value that is not a function"),
    (
        "arity",
        "pair",
        "a call of a function value that takes another number of arguments",
    ),
];

/// What gives the functions of the built-in loops, `one`, `odd` and `two`, whose bodies the tests
/// replace, the lists and dense values they loop over, and `updated`, which updates one.
const LOOPS: &str = "module m

pub one() -> fn(F64) -> F64 = fn(x) -> x + 1.0

pub odd() -> fn(F64) -> Bool = fn(x) -> x == 1.0

pub two() -> fn(F64, F64) -> F64 = fn(x, y) -> x + y

pub word() -> Text = \"seven\"

pub listed(n: Nat) -> List[F64] = array_filled(length: n, value: 1.0).to_list()

pub dense(n: Nat) -> Array[F64]
  ensures result.len == n
=
  array_filled(length: n, value: 1.0)

pub updated(n: Nat) -> Int
=
  var xs = dense(n)
  edit xs.update(each: one())
  xs.len

pub main() -> Unit
  uses @console: Console[print]
=
  @console.print(\"before\")
";

/// The eight built-in loops over `N` elements: a name, an expression that runs the loop, the text
/// of the loop's call, the function that gives what it applies, and what the unchanged program
/// prints with one element and with none.
const FORMS: [(&str, &str, &str, &str, &str, &str); 8] = [
    (
        "map",
        "listed(N).map(each: one()).len",
        "listed(1).map",
        "one",
        "1",
        "0",
    ),
    (
        "filter",
        "listed(N).filter(keep: odd()).len",
        "listed(1).filter",
        "odd",
        "1",
        "0",
    ),
    (
        "first-where",
        "listed(N).first_where(keep: odd()).or_else(default: 0.0)",
        "listed(1).first_where",
        "odd",
        "1.0",
        "0.0",
    ),
    (
        "fold",
        "listed(N).fold(initial: 0.0, step: two())",
        "listed(1).fold",
        "two",
        "1.0",
        "0.0",
    ),
    (
        "dense-map",
        "dense(N).map(each: one()).len",
        "dense(1).map",
        "one",
        "1",
        "0",
    ),
    (
        "dense-zip-map",
        "dense(N).zip_map(with: dense(N), each: two()).len",
        "dense(1).zip_map",
        "two",
        "1",
        "0",
    ),
    ("dense-update", "updated(N)", "xs.update", "one", "1", "0"),
    (
        "dense-fold",
        "dense(N).fold(initial: 0.0, step: two())",
        "dense(1).fold",
        "two",
        "1.0",
        "0.0",
    ),
];

/// A world that keeps the printed lines.
#[derive(Default)]
struct Lines(Vec<String>);

impl World for Lines {
    fn print(&mut self, line: &str) {
        self.0.push(line.to_owned());
    }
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

/// The package `name`, in a directory of its own, whose module `m` is `source`.
fn package(name: &str, source: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("function-value-calls")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita calls\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry m\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/decimal_run/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/m.una"), source).unwrap();
    dir
}

/// The function `name` of the module `m`.
fn function<'p>(program: &'p mut Program, name: &str) -> &'p mut Fun {
    program
        .modules
        .iter_mut()
        .filter(|module| module.path == "m")
        .flat_map(|module| module.decls.iter_mut())
        .find_map(|decl| match decl {
            Decl::Fun(fun) if fun.name == name => Some(&mut **fun),
            _ => None,
        })
        .unwrap()
}

/// What the interpreter prints and how it ends.
fn interpreted(program: &Program) -> (Vec<String>, Completion) {
    let host = Host {
        grants: vec![una_interp::Grant::Console],
        keys: BTreeMap::new(),
        virtual_time: false,
        cost_clock: false,
    };
    let stack = una_interp::stack_bytes(1_000).unwrap();
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(scope, || {
                let mut lines = Lines::default();
                let run =
                    una_interp::run_main(program, "m", &mut lines, &host, Limits::depth(1_000))
                        .unwrap();
                (lines.0, run.completion)
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// The executable of `program`, in `dir`: compiled as `una build` compiles it, with the
/// description that the runtime reads at start, and linked by the system's `cc`.
fn built(checked: &una_cli::Checked, dir: &Path) -> PathBuf {
    runtime();
    let program = &checked.program;
    let main = program
        .modules
        .iter()
        .filter(|module| module.path == "m")
        .flat_map(|module| &module.decls)
        .find_map(|decl| match decl {
            Decl::Fun(fun) if fun.name == "main" => Some(fun.span),
            _ => None,
        })
        .unwrap();
    let object = una_codegen::compile(program, "m", &|described| {
        let sites: Vec<una_diag::Location> = described
            .sites
            .iter()
            .map(|span| checked.sources.location(*span))
            .collect();
        json!({
            "grants_section": "`run grants`",
            "stops": false,
            "tasks": una_core::has_tasks(program),
            "elision": false,
            "grants": ["console"],
            "uses": [{
                "function": "main",
                "name": "console",
                "capability": "Console",
                "ops": ["print"],
                "location": checked.sources.location(main),
            }],
            "sites": sites,
            "types": described.types,
            "ops": described.ops,
            "float_environment": true,
            "float32_probes": true,
            "hashing": described.hashing,
            "threads": described.threads,
            "frame_bound": described.frame_bound,
        })
        .to_string()
    })
    .unwrap();
    let (file, exe) = (dir.join("m.o"), dir.join("m"));
    std::fs::write(&file, object).unwrap();
    let mut cc = Command::new("cc");
    cc.arg(&file)
        .arg(
            pinned_una::una_with_runtime()
                .parent()
                .unwrap()
                .join("libuna_rt.a"),
        )
        .arg("-o")
        .arg(&exe);
    if cfg!(target_os = "linux") {
        cc.args([
            "-lgcc_s",
            "-lutil",
            "-lrt",
            "-lpthread",
            "-lm",
            "-ldl",
            "-lc",
        ]);
    }
    let linked = cc.output().unwrap();
    assert!(
        linked.status.success(),
        "{}",
        String::from_utf8_lossy(&linked.stderr)
    );
    exe
}

/// Runs `main` with `rest` after its first line in both engines, unchanged and after each change
/// of `pick`.
fn stops_at_the_call((name, rest, call, printed): (&str, &str, &str, &str)) {
    let source = format!("{VALUES}{rest}");
    let line = 1 + source[..source.rfind(call).unwrap()].matches('\n').count();
    let dir = package(name, &source);
    let mut checked = una_cli::check(&dir, una_cli::Tier::Zero).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);

    let native = Command::new(built(&checked, &dir)).output().unwrap();
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert_eq!(native.status.code(), Some(0), "{name}: {stderr}");
    assert_eq!(
        String::from_utf8_lossy(&native.stdout),
        format!("before\n{printed}\n"),
        "{name}"
    );
    let (lines, completion) = interpreted(&checked.program);
    assert_eq!(lines, ["before", printed], "{name}: {completion:?}");
    assert!(matches!(completion, Completion::Ok(_)), "{completion:?}");

    for (change, other, message) in CHANGES {
        let at = format!("{name}, {change}");
        let body = function(&mut checked.program, other).body.clone();
        function(&mut checked.program, "pick").body = body;
        stops(&at, &checked, &dir, line, message);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs the changed program in both engines: each prints `before` and stops with `message`, and
/// native code with U8001, exit code 3 and the call's `line`.
fn stops(at: &str, checked: &una_cli::Checked, dir: &Path, line: usize, message: &str) {
    let native = Command::new(built(checked, dir)).output().unwrap();
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert_eq!(native.status.code(), Some(3), "{at}: {stderr}");
    assert_eq!(String::from_utf8_lossy(&native.stdout), "before\n", "{at}");
    for part in [
        "U8001",
        &format!("evaluation stopped: {message}"),
        &format!("src/m.una:{line}:"),
    ] {
        assert!(stderr.contains(part), "{at}: no `{part}` in {stderr}");
    }
    let (lines, completion) = interpreted(&checked.program);
    assert_eq!(lines, ["before"], "{at}: {completion:?}");
    assert!(
        matches!(&completion, Completion::Aborted(Abort::Fault { message: found, .. }) if found == message),
        "{at}: {completion:?}"
    );
}

/// Runs the program in both engines: each prints `before`, then `printed`, and ends well.
fn runs_on(at: &str, checked: &una_cli::Checked, dir: &Path, printed: &[&str]) {
    let mut expected = vec!["before"];
    expected.extend(printed);
    let native = Command::new(built(checked, dir)).output().unwrap();
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert_eq!(native.status.code(), Some(0), "{at}: {stderr}");
    let stdout = String::from_utf8_lossy(&native.stdout);
    assert_eq!(stdout.lines().collect::<Vec<_>>(), expected, "{at}");
    let (lines, completion) = interpreted(&checked.program);
    assert_eq!(lines, expected, "{at}: {completion:?}");
    assert!(matches!(completion, Completion::Ok(_)), "{completion:?}");
}

/// The function of [`LOOPS`] that takes another number of arguments than `given` does.
fn of_another_arity(given: &str) -> &'static str {
    if given == "two" { "one" } else { "two" }
}

/// #3561: with one element, each built-in loop stops at its call when its function is no
/// function, or one of another arity, as it did when it read the code at every element.
#[test]
fn a_built_in_loop_with_one_element_stops_at_what_is_no_function_of_its_arity_3561() {
    for (name, run, call, given, printed, _) in FORMS {
        let run = run.replace('N', "1");
        let source = format!("{LOOPS}  @console.print(\"{{{run}}}\")\n");
        let line = 1 + source[..source.rfind(call).unwrap()].matches('\n').count();
        let dir = package(&format!("loop-{name}"), &source);
        let mut checked = una_cli::check(&dir, una_cli::Tier::Zero).unwrap();
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        runs_on(name, &checked, &dir, &[printed]);
        let others = ["word", of_another_arity(given)];
        for ((change, _, message), other) in CHANGES.into_iter().zip(others) {
            let body = function(&mut checked.program, other).body.clone();
            function(&mut checked.program, given).body = body;
            stops(&format!("{name}, {change}"), &checked, &dir, line, message);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// #3561: with no element, a built-in loop applies nothing, so it reads and checks no code: the
/// same words let the eight of them run on, in both engines.
#[test]
fn a_built_in_loop_with_no_element_checks_no_function_3561() {
    let mut source = LOOPS.to_owned();
    for (_, run, ..) in FORMS {
        let run = run.replace('N', "0");
        source.push_str(&format!("  @console.print(\"{{{run}}}\")\n"));
    }
    let printed = FORMS.map(|(.., none)| none);
    let dir = package("none", &source);
    let mut checked = una_cli::check(&dir, una_cli::Tier::Zero).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    runs_on("unchanged", &checked, &dir, &printed);
    let others: Vec<_> = ["one", "odd", "two"]
        .iter()
        .map(|given| {
            let other = of_another_arity(given);
            (*given, function(&mut checked.program, other).body.clone())
        })
        .collect();
    for (given, body) in others {
        function(&mut checked.program, given).body = body;
    }
    runs_on("arity", &checked, &dir, &printed);
    for given in ["one", "odd", "two"] {
        let body = function(&mut checked.program, "word").body.clone();
        function(&mut checked.program, given).body = body;
    }
    runs_on("kind", &checked, &dir, &printed);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_in_main_of_what_is_no_function_of_its_arity_stops_the_run() {
    stops_at_the_call(PLACES[0]);
}

#[test]
fn a_call_in_a_task_of_what_is_no_function_of_its_arity_stops_the_run() {
    stops_at_the_call(PLACES[1]);
}

#[test]
fn a_map_with_what_is_no_function_of_one_argument_stops_the_run() {
    stops_at_the_call(PLACES[2]);
}

#[test]
fn if_error_use_does_not_handle_the_stop_of_a_wrong_call() {
    stops_at_the_call(PLACES[3]);
}
