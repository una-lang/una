//! The program counter of a function value given to a built-in (`spec/07 §3` rule 4, `§7`
//! rule 9, `spec/28 §7` rule 7, ADR 0120 IF5): the function runs under the call's program
//! counter joined with what decides how often, and whether, the built-in calls it, so the call
//! is quiet when that is above `public` (`spec/26 §6` rule 4), in whatever form the function is
//! given. Each program runs every shape its edition has, twice, with one input changed, in the
//! interpreter (`una --json run`) and as a native executable (`--trace`). With a labeled input
//! the output and the whole trace are the same in both runs; with the same program unlabeled
//! each shape records its events, so no shape passes because its function never ran.
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use native_build::{root, runtime, una};

/// A call of a built-in with a function value, as the body of a function of `d`, `LABEL Int`.
struct Shape {
    name: &'static str,
    /// The first edition that has it.
    since: &'static str,
    /// Whether native code has it: not `HashMap` (`spec/28 §7` rule 9).
    native: bool,
    body: &'static str,
}

const SHAPES: &[Shape] = &[
    Shape {
        name: "map_named",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: stored)
  unit"#,
    },
    Shape {
        name: "map_lambda",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: fn(n) -> stored(n))
  unit"#,
    },
    Shape {
        name: "map_generic",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: same)
  unit"#,
    },
    Shape {
        name: "map_inner_named",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: local)
  unit"#,
    },
    Shape {
        name: "map_inner_lambda",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: fn(n) -> local(n))
  unit"#,
    },
    Shape {
        name: "map_parameter",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = through(xs, f: local)
  unit"#,
    },
    Shape {
        name: "map_field",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const b = Box(run: local)
  const f = b.run
  const r = xs.map(each: f)
  unit"#,
    },
    Shape {
        name: "filter_named",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.filter(keep: seen)
  unit"#,
    },
    Shape {
        name: "filter_lambda",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.filter(keep: fn(n) -> seen(n))
  unit"#,
    },
    Shape {
        name: "filter_inner_named",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.filter(keep: small)
  unit"#,
    },
    Shape {
        name: "fold_named",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.fold(initial: 0, step: add)
  unit"#,
    },
    Shape {
        name: "fold_lambda",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.fold(initial: 0, step: fn(x, y) -> add(x, n: y))
  unit"#,
    },
    Shape {
        name: "fold_inner_named",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.fold(initial: 0, step: plus)
  unit"#,
    },
    Shape {
        name: "first_where_named",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.first_where(keep: seen)
  unit"#,
    },
    Shape {
        name: "first_where_inner_lambda",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.first_where(keep: fn(n) -> small(n))
  unit"#,
    },
    Shape {
        name: "first_where_element",
        since: "0.2",
        native: true,
        body: r#"  const e: List[LABEL Int] = [d, 9]
  const r = e.first_where(keep: big)
  unit"#,
    },
    Shape {
        name: "first_where_result",
        since: "0.2",
        native: true,
        body: r#"  const e = [1, 2, 3]
  const r = e.first_where(keep: fn(n) -> above(n, d: d))
  unit"#,
    },
    Shape {
        name: "first_where_computed_result",
        since: "0.2",
        native: true,
        body: r#"  const e = [1, 2, 3]
  const r = e.first_where(keep: fn(n) -> unchanged(above(n, d: d)))
  unit"#,
    },
    Shape {
        name: "update_named",
        since: "0.5",
        native: true,
        body: r#"  var m: Map[LABEL Int, Int] = empty_map()
  edit m.set(key: d, value: 1)
  edit m.update(key: 1, initial: 0, change: stored)"#,
    },
    Shape {
        name: "update_lambda",
        since: "0.5",
        native: true,
        body: r#"  var m: Map[LABEL Int, Int] = empty_map()
  edit m.set(key: d, value: 1)
  edit m.update(key: 1, initial: 0, change: fn(n) -> stored(n))"#,
    },
    Shape {
        name: "update_inner_named",
        since: "0.5",
        native: true,
        body: r#"  var m: Map[LABEL Int, Int] = empty_map()
  edit m.set(key: d, value: 1)
  edit m.update(key: 1, initial: 0, change: local)"#,
    },
    Shape {
        name: "hash_update_named",
        since: "0.5",
        native: false,
        body: r#"  var m: HashMap[LABEL Int, Int] = empty_hash_map()
  edit m.set(key: d, value: 1)
  edit m.update(key: 1, initial: 0, change: stored)"#,
    },
    Shape {
        name: "array_map_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const a: LABEL Array[I64] = array(xs)
  const r = a.map(each: local64)
  unit"#,
    },
    Shape {
        name: "array_map_lambda",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const a: LABEL Array[I64] = array(xs)
  const r = a.map(each: fn(n) -> local64(n))
  unit"#,
    },
    Shape {
        name: "array_zip_map_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const a: LABEL Array[I64] = array(xs)
  const r = a.zip_map(with: a, each: plus64)
  unit"#,
    },
    Shape {
        name: "array_fold_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const a: LABEL Array[I64] = array(xs)
  const r = a.fold(initial: zero(), step: plus64)
  unit"#,
    },
    Shape {
        name: "array_fold_lambda",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const a: LABEL Array[I64] = array(xs)
  const r = a.fold(initial: zero(), step: fn(x, y) -> plus64(x, n: y))
  unit"#,
    },
    Shape {
        name: "matrix_map_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const m: LABEL Matrix[I64] = matrix(1, columns: xs.len, elements: xs)
  const r = m.map(each: local64)
  unit"#,
    },
    Shape {
        name: "matrix_zip_map_lambda",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const m: LABEL Matrix[I64] = matrix(1, columns: xs.len, elements: xs)
  const r = m.zip_map(with: m, each: fn(x, y) -> plus64(x, n: y))
  unit"#,
    },
    Shape {
        name: "matrix_fold_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const m: LABEL Matrix[I64] = matrix(1, columns: xs.len, elements: xs)
  const r = m.fold(initial: zero(), step: plus64)
  unit"#,
    },
    Shape {
        name: "tensor_map_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const t: LABEL Tensor[I64] = tensor([xs.len], elements: xs)
  const r = t.map(each: local64)
  unit"#,
    },
    Shape {
        name: "tensor_zip_map_named",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const t: LABEL Tensor[I64] = tensor([xs.len], elements: xs)
  const r = t.zip_map(with: t, each: plus64)
  unit"#,
    },
    Shape {
        name: "tensor_fold_lambda",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const t: LABEL Tensor[I64] = tensor([xs.len], elements: xs)
  const r = t.fold(initial: zero(), step: fn(x, y) -> plus64(x, n: y))
  unit"#,
    },
    Shape {
        name: "handler_operation",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  run_all() with @w = visitor(xs)"#,
    },
    Shape {
        name: "late_element",
        since: "0.2",
        native: true,
        body: r#"  var xs = []
  for i in 0..<2
    const r = xs.first_where(keep: big)
    xs = [d, 5]
  unit"#,
    },
    Shape {
        name: "map_function_first",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = map(each: local, xs: xs)
  unit"#,
    },
    Shape {
        name: "filter_function_first",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = filter(keep: small, xs: xs)
  unit"#,
    },
    Shape {
        name: "fold_function_first",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = fold(step: plus, initial: 0, xs: xs)
  unit"#,
    },
    Shape {
        name: "first_where_function_first",
        since: "0.1",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = first_where(keep: small, xs: xs)
  unit"#,
    },
    Shape {
        name: "map_lambda_in_parentheses",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = map(each: (fn(n) -> local(n)), xs: xs)
  unit"#,
    },
    Shape {
        name: "map_function_in_a_branch",
        since: "0.2",
        native: true,
        body: r#"  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: if 1 > 2 then plain else local)
  unit"#,
    },
    Shape {
        name: "update_function_first",
        since: "0.5",
        native: true,
        body: r#"  var m: Map[LABEL Int, Int] = empty_map()
  edit m.set(key: d, value: 1)
  edit m.update(change: local, key: 1, initial: 0)"#,
    },
    Shape {
        name: "array_zip_map_function_first",
        since: "0.5",
        native: true,
        body: r#"  const xs: LABEL List[I64] = if d > 1 then [1, 2, 3] else [1]
  const a: LABEL Array[I64] = array(xs)
  const r = a.zip_map(each: plus64, with: a)
  unit"#,
    },
];

/// The declarations the shapes use. `stored`, `seen`, `add` and `same` perform an operation of
/// their caller's binding; `local`, `small`, `big`, `above` and `plus` install a handler of
/// their own.
const DECLS: &str = r#"module leak

IMPORTSpub capability Sink
  op put(x: Int) -> Unit
    accepts secret

pub kind Box
  run: fn(Int) -> Int

pub capability Visit
  op each(f: fn(Int) -> Int) -> Unit

pub handler visitor(xs: LABEL List[Int]) for Visit
  op each(f) =
    const r = xs.map(each: f)
    unit

pub handler keep() for Sink
  op put(x) = unit

stored(n: Int) -> Int
  uses @k: Sink[put]
=
  @k.put(n)
  n + 1

seen(n: Int) -> Bool
  uses @k: Sink[put]
=
  @k.put(n)
  n > 100

add(a: Int, n: Int) -> Int
  uses @k: Sink[put]
=
  @k.put(n)
  a + n

run_all() -> Unit
  uses @w: Visit[each]
=
  @w.each(local)

same[T](n: T) -> T
  uses @k: Sink[put]
=
  @k.put(5)
  n

local(n: Int) -> Int
=
  const r = stored(n) with @k = keep()
  r

plain(n: Int) -> Int = n

unchanged[T](n: T) -> T = n

small(n: Int) -> Bool
=
  const r = local(n)
  n > 100

big(n: LABEL Int) -> LABEL Bool
=
  const r = local(3)
  n > 1

above(n: Int, d: LABEL Int) -> LABEL Bool
=
  const r = local(3)
  n > d

plus(a: Int, n: Int) -> Int
=
  const r = local(n)
  a + n

pub through(xs: LABEL List[Int], f: fn(Int) -> Int) -> LABEL List[Int] = xs.map(each: f)
"#;

/// The element functions of the dense values, from edition `0.5`.
const DENSE: &str = r#"
local64(n: I64) -> I64
=
  const r = local(3)
  n

plus64(a: I64, n: I64) -> I64
=
  const r = local(3)
  a

zero() -> I64 = 0
"#;

/// `const` and `var` as the edition writes them.
fn worded(edition: &str, text: &str) -> String {
    if edition >= "0.5" {
        text.to_owned()
    } else {
        text.replace("const ", "let ").replace("var ", "let edit ")
    }
}

/// The program of every shape of `edition` that `keep` accepts, on the input `input` labeled
/// `label`: after each shape, a public installation of a handler and a line that names it.
fn program(edition: &str, label: &str, input: i64, keep: fn(&Shape) -> bool) -> String {
    let shapes: Vec<&Shape> = SHAPES
        .iter()
        .filter(|shape| shape.since <= edition && keep(shape))
        .collect();
    let imports = if shapes.iter().any(|shape| !shape.native) {
        "import std.collections (HashMap, empty_hash_map)\n\n"
    } else {
        ""
    };
    let mut text = DECLS.replace("IMPORTS", imports);
    if edition >= "0.5" {
        text.push_str(DENSE);
    }
    let mut main = String::from("\npub main() -> Unit\n  uses @console: Console[print]\n=\n");
    for shape in shapes {
        let name = shape.name;
        text.push_str(&format!(
            "\nrun_{name}(d: LABEL Int) -> Unit\n  uses @k: Sink[put]\n=\n{}\n",
            shape.body
        ));
        main.push_str(&format!(
            "  run_{name}({input}) with @k = keep()\n  const z_{name} = stored(7) with @k = keep()\n  @console.print(\"{name} {{z_{name}}}\")\n"
        ));
    }
    text.push_str(&main);
    let label = if label.is_empty() {
        String::new()
    } else {
        format!("{label} ")
    };
    worded(edition, &text.replace("LABEL ", &label))
}

/// A fresh package of `edition` whose module `leak` is `program`.
fn package(name: &str, edition: &str, program: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("una-args-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let (manifest, text, lock, from) = if edition >= "0.4" {
        (
            "ita.una",
            format!(
                "ita {name}\n  version 0.1.0\n  edition {edition}\n\nrun\n  entry leak\n  grants\n    console\n"
            ),
            "ita.lock",
            "tests/conformance/types/float_edition_0_4/ita.lock",
        )
    } else {
        (
            "una.toml",
            format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n\n[run]\nentry = \"leak\"\ngrants = [\"console\"]\n"
            ),
            "verification.lock",
            "verification.lock",
        )
    };
    std::fs::write(dir.join(manifest), text).unwrap();
    let mut pinned = std::fs::read_to_string(root().join(from)).unwrap();
    if edition == "0.6" {
        // The lock of edition 0.6 pins the encoding of that edition (ADR 0147).
        pinned = pinned.replace("una-smt-1", "una-smt-2");
    }
    std::fs::write(dir.join(lock), pinned).unwrap();
    std::fs::write(dir.join("src/leak.una"), program).unwrap();
    dir
}

/// The output and the trace that the executable of the package `name` in `dir` gives with `args`.
fn executed(dir: &Path, name: &str, args: &[&str]) -> (Value, Value) {
    let path = dir.join("trace.json");
    let ran = Command::new(dir.join("target/una").join(name))
        .current_dir(dir)
        .args(args)
        .arg("--trace")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(
        ran.status.code(),
        Some(0),
        "{name} {args:?}: {}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let lines: Vec<Value> = String::from_utf8_lossy(&ran.stdout)
        .lines()
        .map(Value::from)
        .collect();
    let trace = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    (Value::from(lines), trace)
}

/// Builds the executable of the package `name` in `dir`.
fn built(dir: &Path, name: &str) {
    runtime();
    let built = una(dir, &["build"]);
    assert_eq!(
        built.status.code(),
        Some(0),
        "{name}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
}

/// The arguments that set the number of workers of an executable: none, for its default, and
/// one worker.
const WORKERS: [&[&str]; 2] = [&[], &["--workers", "1"]];

/// The output and the trace of `program` in the interpreter and, when `native`, of its
/// executable, with its default workers and with one, which must all agree; run with `args`.
fn run(name: &str, edition: &str, program: &str, native: bool, args: &[&str]) -> (Value, Value) {
    let dir = package(name, edition, program);
    let mut run_args = vec!["--json", "run", "."];
    run_args.extend_from_slice(args);
    let ran = una(&dir, &run_args);
    assert_eq!(
        ran.status.code(),
        Some(0),
        "{name}: {}{}",
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    let document: Value = serde_json::from_slice(&ran.stdout).unwrap();
    let (output, trace) = (document["output"].clone(), document["trace"].clone());
    if native {
        built(&dir, name);
        for workers in WORKERS {
            let native = executed(&dir, name, &[args, workers].concat());
            assert_eq!(
                native.0, output,
                "{name} {workers:?}: output of the engines"
            );
            assert_eq!(native.1, trace, "{name} {workers:?}: trace of the engines");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    (output, trace)
}

/// The events of each shape, by the line that ends it, without their `seq` and with no id of an
/// installation, which an earlier shape can move.
fn by_shape(trace: &Value) -> Vec<(String, Vec<Value>)> {
    let mut shapes = Vec::new();
    let mut events = Vec::new();
    for event in trace.as_array().unwrap() {
        if event["op"] == "print" {
            let line = event["args"]["line"].to_string();
            shapes.push((line, std::mem::take(&mut events)));
        } else {
            events.push(json!([
                event["op"],
                event["args"],
                event["outcome"],
                event["task"]
            ]));
        }
    }
    shapes
}

/// The names of the shapes whose events differ between two traces.
fn differing(one: &Value, two: &Value) -> Vec<String> {
    let (one, two) = (by_shape(one), by_shape(two));
    assert_eq!(one.len(), two.len());
    one.into_iter()
        .zip(two)
        .filter(|(a, b)| a != b)
        .map(|((name, _), _)| name)
        .collect()
}

fn check(edition: &str) {
    let tag = edition.replace('.', "");
    for (part, native, keep) in [
        ("n", true, (|shape| shape.native) as fn(&Shape) -> bool),
        ("i", false, |shape| !shape.native),
    ] {
        let count = SHAPES
            .iter()
            .filter(|shape| shape.since <= edition && keep(shape))
            .count();
        if count == 0 {
            continue;
        }
        let both = |label: &str| {
            [1, 2].map(|input| {
                run(
                    &format!("args{tag}{part}{label}{input}"),
                    edition,
                    &program(edition, label, input, keep),
                    native,
                    &[],
                )
            })
        };
        let [one, two] = both("secret");
        let moved = differing(&one.1, &two.1);
        assert!(moved.is_empty(), "edition {edition}: {moved:?}");
        assert_eq!(one, two, "edition {edition}");
        // The control: unlabeled, every shape's events follow its input, so they are recorded.
        let [one, two] = both("");
        let moved = differing(&one.1, &two.1);
        assert_eq!(moved.len(), count, "edition {edition}: only {moved:?}");
    }
}

#[test]
fn function_arguments_follow_the_program_counter_rules_in_edition_0_1() {
    check("0.1");
}

#[test]
fn function_arguments_follow_the_program_counter_rules_in_edition_0_2() {
    check("0.2");
}

#[test]
fn function_arguments_follow_the_program_counter_rules_in_edition_0_3() {
    check("0.3");
}

#[test]
fn function_arguments_follow_the_program_counter_rules_in_edition_0_4() {
    check("0.4");
}

#[test]
fn function_arguments_follow_the_program_counter_rules_in_edition_0_5() {
    check("0.5");
}

#[test]
fn function_arguments_follow_the_program_counter_rules_in_edition_0_6() {
    check("0.6");
}

/// A public task and a public line around a call of `hidden`, whose function argument runs a
/// `tasks` statement for each element.
const ORDER: &str = r#"module leak

noop() -> Unit = unit

block() -> Unit
=
  tasks
    start noop()

blocky(n: Int) -> Int
=
  block()
  n
DENSE
worker(n: Int) -> Unit
  uses @console: Console[print]
=
  @console.print("worker {n}")

hidden(d: LABEL Int) -> Unit
=
BODY
  unit

pub main() -> Unit
  uses @console: Console[print]
=
  tasks
    start worker(1)
    hidden(INPUT)
    @console.print("main")
"#;

/// The bodies of `hidden`, the first two from edition `0.4`, the others from `0.5`.
const ORDER_BODIES: &[(&str, &str)] = &[
    (
        "named",
        "  const xs: LABEL List[Int] = if d > 1 then [1] else []\n  const r = xs.map(each: blocky)",
    ),
    (
        "lambda",
        "  const xs: LABEL List[Int] = if d > 1 then [1] else []\n  const r = xs.map(each: fn(n) -> blocky(n))",
    ),
    (
        "dense",
        "  const xs: LABEL List[I64] = if d > 1 then [1] else []\n  const a: LABEL Array[I64] = array(xs)\n  const r = a.map(each: blocky64)",
    ),
    (
        "denselambda",
        "  const xs: LABEL List[I64] = if d > 1 then [1] else []\n  const a: LABEL Array[I64] = array(xs)\n  const r = a.map(each: fn(n) -> blocky64(n))",
    ),
];

#[test]
fn a_function_argument_that_runs_tasks_keeps_the_order_of_public_tasks() {
    // `spec/27 §7` rule 4: the public events of the run, and so its lines, keep the order of
    // the same run without the quiet code. The input is `internal`: above it a check point is
    // U4002 in a program that starts tasks (`spec/27 §8` rule 5).
    for edition in ["0.4", "0.5", "0.6"] {
        let bodies = if edition == "0.4" { 2 } else { 4 };
        for (name, body) in &ORDER_BODIES[..bodies] {
            let both = |label: &str| {
                [1, 2].map(|input| {
                    let dense = if edition == "0.4" {
                        "\n"
                    } else {
                        "\nblocky64(n: I64) -> I64\n=\n  block()\n  n\n\n"
                    };
                    let text = ORDER
                        .replace("DENSE\n", dense)
                        .replace("BODY", body)
                        .replace("LABEL ", label)
                        .replace("INPUT", &input.to_string());
                    run(
                        &format!("order{}{name}{input}", edition.replace('.', "")),
                        edition,
                        &worded(edition, &text),
                        true,
                        &["--virtual-time"],
                    )
                })
            };
            let [one, two] = both("internal ");
            assert_eq!(one, two, "{edition} {name}");
            assert_eq!(one.0, json!(["main", "worker 1"]), "{edition} {name}");
            // The control: unlabeled, the `tasks` statement parks the task that runs it.
            let [one, two] = both("");
            assert_eq!(one.0, json!(["main", "worker 1"]), "{edition} {name}");
            assert_eq!(two.0, json!(["worker 1", "main"]), "{edition} {name}");
        }
    }
}

/// A started task whose `together for` has one task per element, cancelled with its statement.
const TOGETHER: &str = r#"module leak

pub kind Bad = Boom | Other

spin(n: LABEL Int) -> Unit
=
  var k = 0
  for i in 0..<100000000
    k = k + 1

work(xs: LABEL List[Int]) -> Unit
=
  const r = together for x in xs
    spin(x)
  unit

boom() -> Unit
  fails Bad
=
  var k = 0
  for i in 0..<5000
    k = k + 1
  fail Boom

block(xs: LABEL List[Int]) -> Unit
  fails Bad
=
  tasks
    start work(xs)
    boom()
      if error pass

pub main() -> Unit
  uses @console: Console[print]
=
  const d: LABEL Int = INPUT
  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = attempt block(xs)
  @console.print("done")
"#;

#[test]
fn the_tasks_of_a_together_for_follow_the_label_of_its_source() {
    // `spec/19 §3` rule 1: the tasks run under the top label of the list, which decides how many
    // there are, so none has a `cancelled` event when it is above `public`; the started task
    // itself keeps its own.
    for edition in ["0.4", "0.5", "0.6"] {
        let both = |label: &str, native: bool| {
            [1, 2].map(|input| {
                let text = TOGETHER
                    .replace("LABEL ", label)
                    .replace("INPUT", &input.to_string());
                run(
                    &format!("cut{}{input}", edition.replace('.', "")),
                    edition,
                    &worded(edition, &text),
                    native,
                    &["--virtual-time"],
                )
            })
        };
        let [one, two] = both("internal ", true);
        assert_eq!(one, two, "{edition}");
        assert_eq!(one.1.as_array().unwrap().len(), 2, "{edition}: {}", one.1);
        // The control, in the interpreter.
        let [one, two] = both("", false);
        assert_eq!(one.1.as_array().unwrap().len(), 3, "{edition}: {}", one.1);
        assert_eq!(two.1.as_array().unwrap().len(), 5, "{edition}: {}", two.1);
    }
}

/// A `together for` in a branch that a failure of an earlier branch cuts, with no `tasks`
/// statement, so data above `internal` may decide the list (`spec/27 §8` rule 5). `spin`
/// takes some thirteen times as long as `boom`, so the cut finds the tasks of the list running;
/// it is finite, since one worker runs a branch without a turn for the others.
const BRANCHES: &str = r#"module leak

pub kind Bad = Boom | Other

spin(n: LABEL Int) -> Unit
=
  var k = 0
  for i in 0..<400000000
    k = k + 1

work(xs: LABEL List[Int]) -> Unit
=
  const r = together for x in xs
    spin(x)
  unit

boom() -> Unit
  fails Bad
=
  var k = 0
  for i in 0..<30000000
    k = k + 1
  fail Boom

block(xs: LABEL List[Int]) -> Unit
  fails Bad
=
  together
    const b = boom()
      if error pass
    const a = work(xs)
  unit

pub main() -> Unit
  uses @console: Console[print]
=
  const d: LABEL Int = INPUT
  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = attempt block(xs)
  @console.print("done")
"#;

#[test]
fn a_together_for_in_a_cut_branch_follows_the_label_of_its_source() {
    // In native code only: the interpreter runs the branches in index order, so the second one
    // never starts and has no event (`spec/19 §7`). Each number of workers is compared with
    // itself.
    for edition in ["0.4", "0.5", "0.6"] {
        for (label, one, two) in [
            ("secret ", 1, 1),
            ("internal ", 1, 1),
            // The control: unlabeled, each task of the list has its own event.
            ("", 2, 4),
        ] {
            let runs = [1, 2].map(|input| {
                let name = format!(
                    "branch{}{}{input}",
                    edition.replace('.', ""),
                    label.trim_end()
                );
                let text = BRANCHES
                    .replace("LABEL ", label)
                    .replace("INPUT", &input.to_string());
                let dir = package(&name, edition, &worded(edition, &text));
                built(&dir, &name);
                let runs = WORKERS.map(|workers| executed(&dir, &name, workers));
                let _ = std::fs::remove_dir_all(&dir);
                runs
            });
            let cancelled = |trace: &Value| {
                let events = trace.as_array().unwrap();
                events
                    .iter()
                    .filter(|event| event["outcome"]["kind"] == "cancelled")
                    .count()
            };
            for (workers, (first, second)) in WORKERS.iter().zip(runs[0].iter().zip(&runs[1])) {
                assert_eq!(cancelled(&first.1), one, "{edition} {label}{workers:?}");
                assert_eq!(cancelled(&second.1), two, "{edition} {label}{workers:?}");
                if !label.is_empty() {
                    assert_eq!(first, second, "{edition} {label}{workers:?}");
                }
            }
        }
    }
}

/// A function given to `map` that runs a race. On one worker the first branch starts first and
/// is far from its end when the worker turns to the second one, which returns at once: the first
/// is always the loser, and always cancelled (`spec/27 §6` rules 3 and 6).
///
/// A branch of a race that itself calls `map` with a named function is in [`RACED_CALL`]. When
/// the function installs its own handler, the unlabeled control records no event either, so equal
/// traces prove nothing there; the handler is installed outside the race.
const RACES: &str = r#"module leak

plain(n: Int) -> Int
=
  var k = 0
  for i in 0..<n
    k = k + i
  k

races(n: Int) -> Int
=
  const r = first of
    plain(2000000000)
    plain(n)
  n

run(d: LABEL Int) -> LABEL Int
=
  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: races)
  r.len

pub main() -> Unit
  uses @console: Console[print]
=
  const r = run(INPUT)
  @console.print("done")
"#;

#[test]
fn a_named_function_argument_that_runs_a_race_follows_the_label_of_its_calls() {
    // In native code only: the interpreter runs the branches in index order and stops at the
    // first that returns, so it cancels none (`spec/27 §6` rule 4).
    for edition in ["0.4", "0.5", "0.6"] {
        for (label, one, two) in [
            ("secret ", 0, 0),
            ("internal ", 0, 0),
            // The control: unlabeled, the loser of each race has its event.
            ("", 1, 3),
        ] {
            let [first, second] = [1, 2].map(|input| {
                let name = format!(
                    "race{}{}{input}",
                    edition.replace('.', ""),
                    label.trim_end()
                );
                let text = RACES
                    .replace("LABEL ", label)
                    .replace("INPUT", &input.to_string());
                let dir = package(&name, edition, &worded(edition, &text));
                built(&dir, &name);
                let run = executed(&dir, &name, &["--workers", "1"]);
                let _ = std::fs::remove_dir_all(&dir);
                run
            });
            let cancelled = |trace: &Value| {
                let events = trace.as_array().unwrap();
                events
                    .iter()
                    .filter(|event| event["outcome"]["kind"] == "cancelled")
                    .count()
            };
            assert_eq!(cancelled(&first.1), one, "{edition} {label}");
            assert_eq!(cancelled(&second.1), two, "{edition} {label}");
            if !label.is_empty() {
                assert_eq!(first, second, "{edition} {label}");
            }
        }
    }
}

/// A branch of a race that calls `map` with a named function. The handler is installed outside
/// the race, so its operations have events in the unlabeled control, and its capability accepts
/// `restricted`, the timing label that a named function gives the race (`spec/27 §6` rule 8).
const RACED_CALL: &str = r#"module leak

pub capability Sink
  op put(x: Int) -> Unit
    accepts restricted

pub handler keep() for Sink
  op put(x) = unit

stored(n: Int) -> Int
  uses @k: Sink[put]
=
  @k.put(n)
  n + 1

scan(d: LABEL Int) -> LABEL Int
  uses @k: Sink[put]
=
  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]
  const r = xs.map(each: stored)
  r.len

run(d: LABEL Int) -> restricted Int
  uses @k: Sink[put]
=
  const r = first of
    scan(d)
    scan(1)
  r

pub main() -> Unit
  uses @console: Console[print]
=
  const r = run(INPUT) with @k = keep()
  @console.print("done")
"#;

#[test]
fn a_named_function_argument_in_a_branch_of_a_race_follows_the_label_of_its_calls() {
    // Under virtual time both engines run the branches in index order up to the first that
    // returns, so the first always wins and the trace is exact (`spec/27 §6` rule 4).
    for edition in ["0.4", "0.5", "0.6"] {
        for (label, one, two) in [
            ("secret ", 0, 0),
            ("internal ", 0, 0),
            // The control: unlabeled, each call has its event.
            ("", 1, 3),
        ] {
            let [first, second] = [1, 2].map(|input| {
                let name = format!(
                    "raced{}{}{input}",
                    edition.replace('.', ""),
                    label.trim_end()
                );
                let text = RACED_CALL
                    .replace("LABEL ", label)
                    .replace("INPUT", &input.to_string());
                let text = worded(edition, &text);
                run(&name, edition, &text, true, &["--virtual-time"])
            });
            let puts = |trace: &Value| {
                let events = trace.as_array().unwrap();
                events.iter().filter(|event| event["op"] == "put").count()
            };
            assert_eq!(puts(&first.1), one, "{edition} {label}");
            assert_eq!(puts(&second.1), two, "{edition} {label}");
            if !label.is_empty() {
                assert_eq!(first, second, "{edition} {label}");
            }
        }
    }
}
