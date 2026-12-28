//! The arguments of a call are evaluated in the order they are written in (`spec/04 §3`),
//! whatever order the checker reads them in. An argument with effects is not allowed inside a
//! call (`spec/04 §4`, U3013), so the order shows in Core IR, which both engines run: the arguments'
//! calls are bound in it one after the other. The programs then run in the interpreter and as
//! native executables, with the same output and trace.
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::process::Command;

use serde_json::{Value, json};

use native_build::{root, runtime, una};

const PROGRAM: &str = r#"module app

say(n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("{n}")
  n

adds(a: Int, n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("{a} {n}")
  a + n

numbers(n: Int) -> List[Int] = [n, n + 1]

start_at(n: Int) -> Int = n

both(each: fn(Int) -> Int, xs: List[Int], n: Int) -> Int
  uses of each
=
  const ys = map(each: each, xs: xs)
  const m = each(n)
  m

pub main() -> Unit
  uses @console: Console[print]
=
  const r = CALL
  @console.print("end")
"#;

/// Each call, the functions its arguments call in the order they are written in, and the lines
/// the program prints.
const CALLS: &[(&str, &[&str], &[&str])] = &[
    (
        "map(numbers(1), each: say)",
        &["numbers"],
        &["1", "2", "end"],
    ),
    (
        "map(each: say, xs: numbers(1))",
        &["numbers"],
        &["1", "2", "end"],
    ),
    (
        "map(each: (fn(n) -> say(n)), xs: numbers(1))",
        &["numbers"],
        &["1", "2", "end"],
    ),
    (
        "fold(numbers(1), initial: start_at(5), step: adds)",
        &["numbers", "start_at"],
        &["5 1", "6 2", "end"],
    ),
    (
        "fold(step: adds, initial: start_at(5), xs: numbers(1))",
        &["start_at", "numbers"],
        &["5 1", "6 2", "end"],
    ),
    (
        "both(each: say, n: start_at(7), xs: numbers(1))",
        &["start_at", "numbers"],
        &["1", "2", "7", "end"],
    ),
    (
        "both(xs: numbers(1), each: say, n: start_at(7))",
        &["numbers", "start_at"],
        &["1", "2", "7", "end"],
    ),
];

#[test]
fn arguments_are_evaluated_as_written() {
    runtime();
    for (index, (call, order, lines)) in CALLS.iter().enumerate() {
        let name = format!("evalorder{index}");
        let dir = std::env::temp_dir().join(format!("una-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("ita.una"),
            format!("ita {name}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry app\n  grants\n    console\n"),
        )
        .unwrap();
        std::fs::copy(
            root().join("tests/conformance/types/float_edition_0_4/ita.lock"),
            dir.join("ita.lock"),
        )
        .unwrap();
        std::fs::write(dir.join("src/app.una"), PROGRAM.replace("CALL", call)).unwrap();

        let core = una(&dir, &["core", "."]);
        assert!(core.status.success(), "{call}: {core:?}");
        let core = String::from_utf8(core.stdout).unwrap();
        // `main` is the last declaration: the calls of its body only.
        let main = &core[core.rfind("main").unwrap()..];
        let mut found: Vec<(usize, &str)> = ["numbers", "start_at"]
            .iter()
            .filter_map(|callee| Some((main.find(callee)?, *callee)))
            .collect();
        found.sort_unstable();
        let found: Vec<&str> = found.into_iter().map(|(_, callee)| callee).collect();
        assert_eq!(&found, order, "{call}:\n{main}");

        let ran = una(&dir, &["--json", "run", "."]);
        assert!(ran.status.success(), "{call}: {ran:?}");
        let document: Value = serde_json::from_slice(&ran.stdout).unwrap();
        assert_eq!(document["output"], json!(lines), "{call}");
        let built = una(&dir, &["build"]);
        assert!(built.status.success(), "{call}: {built:?}");
        let trace = dir.join("trace.json");
        let ran = Command::new(dir.join("target/una").join(&name))
            .current_dir(&dir)
            .arg("--trace")
            .arg(&trace)
            .output()
            .unwrap();
        let printed = String::from_utf8(ran.stdout).unwrap();
        assert_eq!(&printed.lines().collect::<Vec<_>>(), lines, "{call}");
        let traced: Value = serde_json::from_slice(&std::fs::read(&trace).unwrap()).unwrap();
        assert_eq!(traced, document["trace"], "{call}: trace of the engines");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
