//! The failure paths of native code share their cleanup (#3345): every failure exit of a
//! function jumps once to the block that releases the words its scope owns, a ladder of blocks
//! that the exits with the same owned words share, instead of releasing each word inline. A
//! function of `n` operations that may fail, each leaving an owned word alive to the end, so
//! makes O(n) code, not the O(n^2) that one release per owned word at each exit made.
//!
//! The ladders keep the order of the releases, the last owned word first, so two exits share
//! the rungs of their common oldest words only. Words that move out oldest first, each with an
//! exit after its move, still give each exit rungs of its own: the code shrinks, but stays
//! quadratic in that shape.
//!
//! Two kinds of evidence, counted, never timed (ADR 0132 rule 17):
//! - the code size of such a function at growing `n`: the relocations that name `una_rt_release`,
//!   one or two per call site, and the bytes of code in the object that `una_codegen::compile`
//!   writes;
//! - the reference counting on the failure paths: programs that fail at the first, a middle and
//!   the last of their operations, with lists, maps, records, texts and closures alive, in
//!   loops, under `attempt`, `if error use` and nested scopes, and out of `main`, run under the
//!   debug runtime, which reports every leak and every use of a released value. Their whole
//!   report of counts is pinned: the same values are released on each path, once, as before.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::Command;

use native_build::{root, una};
use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget, SectionKind};
use una_cli::Tier;

/// The prefix of the debug runtime's notes on standard error.
const NOTE: &str = "note: una-rt (debug build): ";

/// Writes an edition 0.5 package granted `console` in `dir`, whose module `main` is `source`.
fn package(dir: &Path, source: &str) {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita cleanup\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::copy(
        root().join("tests/conformance/runtime/big_integer_thresholds/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), source).unwrap();
}

/// A fresh directory for one package of this test.
fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("una-failure-cleanup-{name}-{}", std::process::id()))
}

/// `chain` of `n` calls that may fail, each making a list that stays alive to the end: the
/// k-th call's failure exit has k owned lists in scope.
fn chain(n: usize) -> String {
    let mut source = String::from(
        "module main

pub kind Limit = | Over

--- Gives `i`, failing when it is over `limit`.
step(i: Int, limit: Int) -> Int
  fails Limit
=
  if i > limit
    fail Over
  i

--- Calls that may fail, each making a list that stays alive to the end.
chain(limit: Int) -> Int
  fails Limit
=
",
    );
    for i in 0..n {
        source.push_str(&format!(
            "  const s{i} = step({i}, limit: limit)\n    if error pass\n  const x{i} = [s{i}]\n"
        ));
    }
    let lens: Vec<String> = (0..n).map(|i| format!("x{i}.len")).collect();
    source.push_str(&format!("  {}\n", lens.join(" + ")));
    source.push_str(
        "
pub main() -> Unit
  uses @console: Console[print]
=
  const n = chain(1000000)
    if error use 0
  @console.print(\"{n}\")
",
    );
    source
}

/// The relocations naming `una_rt_release` in `object`, one or two per call site by target,
/// and the bytes of its code sections.
fn code_size(object: &[u8]) -> (usize, u64) {
    let file = object::File::parse(object).unwrap();
    let mut releases = 0;
    let mut bytes = 0;
    for section in file.sections() {
        if section.kind() == SectionKind::Text {
            bytes += section.size();
        }
        for (_, relocation) in section.relocations() {
            if let RelocationTarget::Symbol(index) = relocation.target()
                && file
                    .symbol_by_index(index)
                    .and_then(|symbol| symbol.name())
                    .is_ok_and(|name| name.ends_with("una_rt_release"))
            {
                releases += 1;
            }
        }
    }
    (releases, bytes)
}

/// The code size of [`chain`] at `n`, compiled as `una build` compiles it.
fn chain_size(n: usize) -> (usize, u64) {
    let dir = scratch(&format!("chain-{n}"));
    package(&dir, &chain(n));
    let checked = una_cli::check(&dir, Tier::Zero).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let object = una_codegen::compile(&checked.program, "main", &|_| "{}".to_owned()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    code_size(&object)
}

/// Each doubling of `n` must add about what the one before added: twice as much, plus or minus
/// what is constant. A quadratic size adds four times as much at each doubling.
fn assert_linear(what: &str, sizes: &[usize], counts: &[u64], measured: &[(usize, u64)]) {
    for (window, ns) in counts.windows(3).zip(sizes.windows(3)) {
        let (a, b, c) = (window[0], window[1], window[2]);
        assert!(
            b > a && c > b,
            "{what} at {sizes:?} is {counts:?}: it does not grow at {ns:?} \
             (relocations, bytes): {measured:?}"
        );
        let ratio = (c - b) as f64 / (b - a) as f64;
        assert!(
            ratio < 2.5,
            "{what} at {sizes:?} is {counts:?}: from {ns:?}, doubling n multiplies its growth \
             by {ratio:.2}, above the 2 of a linear size (4 is quadratic); (relocations, bytes): \
             {measured:?}"
        );
    }
}

#[test]
fn the_failure_cleanup_of_a_function_grows_linearly_with_its_length_3345() {
    let sizes = [10, 20, 40, 80];
    let measured: Vec<(usize, u64)> = sizes.iter().map(|&n| chain_size(n)).collect();
    let releases: Vec<u64> = measured.iter().map(|&(r, _)| r as u64).collect();
    let bytes: Vec<u64> = measured.iter().map(|&(_, b)| b).collect();
    assert_linear(
        "the relocations of una_rt_release",
        &sizes,
        &releases,
        &measured,
    );
    assert_linear("the bytes of code", &sizes, &bytes, &measured);
}

/// The notes of `stderr` that the debug runtime wrote, without their prefix.
fn notes(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix(NOTE))
        .map(str::to_owned)
        .collect()
}

/// Builds `source` as the package `name` and runs it with the debug counters on, with every check
/// point in the runtime (`--virtual-time`) and then with those of calls, returns and iterations
/// tested in place (ADR 0102, amendment of 2026-12-25, #3520): the first run's exit code,
/// standard output and standard error. The second one ends the same, with the same objects,
/// references and runtime calls but for those of the check points.
fn build_and_run(name: &str, source: &str) -> (Option<i32>, String, String) {
    let dir = scratch(name);
    package(&dir, source);
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{name}: {built:?}");
    let [closed, open] = [&["--virtual-time"][..], &[]].map(|args| {
        let run = Command::new(dir.join("target/una/cleanup"))
            .args(args)
            .current_dir(&dir)
            .env("UNA_DEBUG_COUNTERS", "1")
            .output()
            .unwrap();
        (
            run.status.code(),
            String::from_utf8_lossy(&run.stdout).into_owned(),
            String::from_utf8_lossy(&run.stderr).into_owned(),
        )
    });
    let _ = std::fs::remove_dir_all(&dir);
    let others = |stderr: &str| -> Vec<String> {
        let of_check_points = [
            "runtime calls: ",
            "runtime calls to una_rt_enter: ",
            "runtime calls to una_rt_leave: ",
            "runtime calls to una_rt_budget: ",
        ];
        notes(stderr)
            .into_iter()
            .filter(|line| !of_check_points.iter().any(|name| line.starts_with(name)))
            .collect()
    };
    assert_eq!((closed.0, &closed.1), (open.0, &open.1), "{name}");
    assert_eq!(others(&closed.2), others(&open.2), "{name}");
    closed
}

/// Runs `source` and checks its exit code and output, that the debug runtime found no leak and
/// no use of a released value, and, with a debug runtime, its pinned report of counts.
fn check_balance(name: &str, source: &str, code: i32, output: &str, counts: &[&str]) {
    let (status, stdout, stderr) = build_and_run(name, source);
    assert_eq!(status, Some(code), "{name}: {stderr}");
    assert_eq!(stdout, output, "{name}");
    if code == 1 {
        assert!(stderr.contains("[U6001]"), "{name}: {stderr}");
    }
    assert!(
        !stderr.contains("internal error"),
        "{name}: the debug runtime found a counting fault:\n{stderr}"
    );
    let report = notes(&stderr);
    if !cfg!(debug_assertions) {
        assert!(
            report.is_empty(),
            "{name}: a release runtime reported counts"
        );
        return;
    }
    // #3444 moved the counts once: an interpolation of three parts or more makes its text in
    // one call, from a list of its parts, with no intermediate text (fewer objects, a list and
    // a push per part more); the balance of objects, retains and releases is unchanged.
    // #3378 moved them once more: a loop's state moves to the next iteration, so 54 values pass
    // on without a retain and a release; the balance is again unchanged.
    // #3561 then stopped a lambda's entry from loading the capabilities its body does not read:
    // one `una_rt_field` fewer in `MAIN_FAILS`, whose `keep` is made in the scope of `@console`.
    // #3520 added the calls of `una_rt_hot_v1`, one per activation that reaches a call or a loop:
    // in `KINDS`, `main` and, for each of its five values, `looped`, `nested` and `straight`
    // twice, since `nested` calls it too; in `MAIN_FAILS`, `main`. `check`, `shown` and the
    // lambdas call nothing.
    assert!(
        report == counts,
        "{name}: the counts are not the pinned ones, which the failure paths before #3345 \
         gave. The counts now:\n{report:#?}"
    );
}

/// Operations that may fail with a list, a text, a map, a record and a closure that captures
/// two of them alive, and a list that moves into an update in place between two of them; a
/// loop whose state is a list and a map, failing in its body (ADR 0107 rule 6); a failure
/// handled in a loop's body by `if error use`, and an `attempt` in a nested scope followed by a
/// failure that the scope passes on. Each fails at its first operation, a middle one and its
/// last, and not at all.
const KINDS: &str = r#"module main

pub kind Limit = | Over(at: Int, note: Text)

kind Bag
  name: Text
  items: List[Int]

--- Gives `i`, failing when it is `k`.
check(i: Int, k: Int) -> Int
  fails Limit
=
  if i == k
    fail Over(at: i, note: "stopped at {i}")
  i

--- Seven operations that may fail, with a list, a text, a map, a record and a closure alive,
--- and a list that moves into an update in place between two of them.
straight(k: Int) -> Int
  fails Limit
=
  const c0 = check(0, k: k)
    if error pass
  const xs = [c0, 1]
  const c1 = check(1, k: k)
    if error pass
  const label = "label {c1}"
  var seen: Map[Int, Text] = empty_map()
  const c2 = check(2, k: k)
    if error pass
  edit seen.set(key: c2, value: label)
  const bag = Bag(name: label, items: xs)
  const scale = fn(x: Int) -> x * bag.items.len + xs.len
  const early = [c0, c1]
  const c3 = check(3, k: k)
    if error pass
  const scaled = scale(c3)
  const grown = early.append(item: scaled)
  const c4 = check(4, k: k)
    if error pass
  const more = xs.append(item: c4)
  const shown = "{bag.name} {seen} {more}"
  const c5 = check(5, k: k)
    if error pass
  const c6 = check(6, k: k)
    if error pass
  scaled + c5 + c6 + more.len + shown.len + grown.len

--- A loop whose state is a list and a map, failing in its body at iteration `k`.
looped(k: Int) -> Int
  fails Limit
=
  var acc: List[Int] = []
  var names: Map[Int, Text] = empty_map()
  for i in 0..<5
    const t = "n{i}"
    const v = check(i, k: k)
      if error pass
    acc = acc.append(item: v)
    edit names.set(key: i, value: t)
  acc.len + names.len

--- A failure handled inside a loop's body, and one that nested scopes pass on.
nested(k: Int) -> Int
  fails Limit
=
  var total: List[Int] = []
  for i in 0..<4
    const here = [i, i]
    const got = check(i, k: k)
      if error use -1
    total = total.append(item: got + here.len)
  const outer = "outer {total}"
  if total.len > 2
    const inner = [outer]
    const deeper = attempt straight(k)
    const value = when deeper
      is Ok(v) -> v
      is Err(e) -> -1
    const again = check(value, k: -1)
      if error pass
    again + inner.len + total.len
  else
    0

--- What `r` shows.
shown(r: Result[Int, Limit]) -> Text
=
  when r
    is Ok(v) -> "ok {v}"
    is Err(e) ->
      when e
        is Over(at, note) -> "over {at} ({note})"

pub main() -> Unit
  uses @console: Console[print]
=
  for k in [0, 3, 4, 6, 9]
    const a = attempt straight(k)
    const b = attempt looped(k)
    const c = attempt nested(k)
    @console.print("{k}: {shown(a)} {shown(b)} {shown(c)}")
"#;

/// `main` failing with a list, a map, a text and a closure alive: U6001 and exit code 1.
const MAIN_FAILS: &str = r#"module main

pub kind Limit = | Over(at: Int, note: Text)

--- Gives `i`, failing when it is `k`.
check(i: Int, k: Int) -> Int
  fails Limit
=
  if i == k
    fail Over(at: i, note: "stopped at {i}")
  i

pub main() -> Unit
  uses @console: Console[print]
  fails Limit
=
  const xs = [1, 2]
  var seen: Map[Int, Text] = empty_map()
  edit seen.set(key: 1, value: "one {xs}")
  const keep = fn(x: Int) -> x + xs.len
  @console.print("before {seen} {keep(1)}")
  const c = check(2, k: 2)
    if error pass
  @console.print("after {c}")
"#;

#[test]
fn failure_paths_release_each_owned_value_once_3345() {
    check_balance(
        "kinds",
        KINDS,
        0,
        "0: over 0 (stopped at 0) over 0 (stopped at 0) over -1 (stopped at -1)\n\
         3: over 3 (stopped at 3) over 3 (stopped at 3) over -1 (stopped at -1)\n\
         4: over 4 (stopped at 4) over 4 (stopped at 4) over -1 (stopped at -1)\n\
         6: over 6 (stopped at 6) ok 10 over -1 (stopped at -1)\n\
         9: ok 57 ok 10 ok 62\n",
        &[
            "lists, maps and texts copied: 8",
            "objects allocated: 293",
            "retains: 189",
            "releases: 471",
            "runtime calls: 1706",
            "runtime calls to una_rt_append_owned: 47",
            "runtime calls to una_rt_budget: 45",
            "runtime calls to una_rt_closure: 8",
            "runtime calls to una_rt_closure_code: 6",
            "runtime calls to una_rt_console_print: 5",
            "runtime calls to una_rt_count: 1",
            "runtime calls to una_rt_data: 46",
            "runtime calls to una_rt_enter: 134",
            "runtime calls to una_rt_event: 5",
            "runtime calls to una_rt_event_arg: 5",
            "runtime calls to una_rt_event_end: 5",
            "runtime calls to una_rt_field: 65",
            "runtime calls to una_rt_host_instance: 1",
            "runtime calls to una_rt_hot_v1: 21",
            "runtime calls to una_rt_int_neg: 11",
            "runtime calls to una_rt_int_text: 65",
            "runtime calls to una_rt_leave: 134",
            "runtime calls to una_rt_list: 63",
            "runtime calls to una_rt_list_len: 45",
            "runtime calls to una_rt_map_empty: 13",
            "runtime calls to una_rt_map_len: 2",
            "runtime calls to una_rt_map_with_owned: 25",
            "runtime calls to una_rt_op_code: 5",
            "runtime calls to una_rt_operation_begin: 5",
            "runtime calls to una_rt_operation_end: 5",
            "runtime calls to una_rt_poll: 5",
            "runtime calls to una_rt_push: 223",
            "runtime calls to una_rt_release: 314",
            "runtime calls to una_rt_retain: 36",
            "runtime calls to una_rt_start: 1",
            "runtime calls to una_rt_stopped: 88",
            "runtime calls to una_rt_tag: 31",
            "runtime calls to una_rt_take_field: 4",
            "runtime calls to una_rt_text_append_owned: 46",
            "runtime calls to una_rt_text_concat: 54",
            "runtime calls to una_rt_text_concat_all: 11",
            "runtime calls to una_rt_text_len: 2",
            "runtime calls to una_rt_text_literal: 111",
            "runtime calls to una_rt_write: 13",
        ],
    );
}

/// The four built-in loops over a list with a function that fails at the second element, over no
/// element, one and four (#3561).
const LOOPS: &str = r#"module main

pub kind Limit = | Over(note: Text)

--- `x` with a mark, failing at the second element.
marked(x: Text) -> Text
  fails Limit
=
  if x == "k1" then fail Over(note: "at {x}") else "{x}!"

--- Whether `x` comes before the second element, at which it fails.
early(x: Text) -> Bool
  fails Limit
=
  if x == "k1" then fail Over(note: "at {x}") else false

--- `line` and `x`, failing at the second element.
joined(line: Text, x: Text) -> Text
  fails Limit
=
  if x == "k1" then fail Over(note: "{line} {x}") else "{line} {x}"

--- `k0` to `k{n - 1}`.
named(n: Int) -> List[Text]
=
  var xs: List[Text] = []
  for i in 0..<n
    xs = xs.append(item: "k{i}")
  xs

--- What `r` shows.
shown[T](r: Result[T, Limit]) -> Text
=
  when r
    is Ok(v) -> "ok"
    is Err(e) ->
      when e
        is Over(note) -> note

pub main() -> Unit
  uses @console: Console[print]
=
  for n in [0, 1, 4]
    const xs = named(n)
    const a = attempt xs.map(each: marked)
    const b = attempt xs.filter(keep: early)
    const c = attempt xs.first_where(keep: early)
    const d = attempt xs.fold(initial: "s{n}", step: joined)
    @console.print("{shown(a)}, {shown(b)}, {shown(c)}, {shown(d)}")
"#;

/// A failure of the function at the second element leaves each of the four loops over a list,
/// which read the function's code once, before the first element, with each value released once:
/// the list or the state the loop made, and the element given to the function (#3561). The dense
/// loops take no function that fails.
#[test]
fn a_built_in_loop_that_fails_at_its_second_element_releases_each_value_once_3561() {
    let (status, stdout, stderr) = build_and_run("loops", LOOPS);
    assert_eq!(status, Some(0), "{stderr}");
    assert_eq!(
        stdout,
        "ok, ok, ok, ok\nok, ok, ok, ok\nat k1, at k1, at k1, s4 k0 k1\n"
    );
    assert!(
        !stderr.contains("internal error"),
        "the debug runtime found a counting fault:\n{stderr}"
    );
    let report = notes(&stderr);
    if !cfg!(debug_assertions) {
        assert!(report.is_empty(), "a release runtime reported counts");
        return;
    }
    // None of the four loops over no element, then each of the four over one and over four.
    let reads = "runtime calls to una_rt_closure_code: 8";
    assert!(report.iter().any(|line| line == reads), "{report:#?}");
}

#[test]
fn a_failure_out_of_main_releases_each_owned_value_once_3345() {
    check_balance(
        "main-fails",
        MAIN_FAILS,
        1,
        "before {1: \"one [1, 2]\"} 3\n",
        &[
            "objects allocated: 18",
            "retains: 8",
            "releases: 21",
            "runtime calls: 65",
            "runtime calls to una_rt_closure: 1",
            "runtime calls to una_rt_closure_code: 1",
            "runtime calls to una_rt_console_print: 1",
            "runtime calls to una_rt_data: 1",
            "runtime calls to una_rt_enter: 2",
            "runtime calls to una_rt_event: 1",
            "runtime calls to una_rt_event_arg: 1",
            "runtime calls to una_rt_event_end: 1",
            "runtime calls to una_rt_field: 1",
            "runtime calls to una_rt_host_instance: 1",
            "runtime calls to una_rt_hot_v1: 1",
            "runtime calls to una_rt_int_text: 2",
            "runtime calls to una_rt_leave: 2",
            "runtime calls to una_rt_list: 2",
            "runtime calls to una_rt_list_len: 1",
            "runtime calls to una_rt_main_failed: 1",
            "runtime calls to una_rt_map_empty: 1",
            "runtime calls to una_rt_map_with_owned: 1",
            "runtime calls to una_rt_op_code: 1",
            "runtime calls to una_rt_operation_begin: 1",
            "runtime calls to una_rt_operation_end: 1",
            "runtime calls to una_rt_poll: 1",
            "runtime calls to una_rt_push: 10",
            "runtime calls to una_rt_release: 12",
            "runtime calls to una_rt_start: 1",
            "runtime calls to una_rt_stopped: 6",
            "runtime calls to una_rt_text_concat: 2",
            "runtime calls to una_rt_text_concat_all: 1",
            "runtime calls to una_rt_text_literal: 5",
            "runtime calls to una_rt_write: 2",
        ],
    );
}
