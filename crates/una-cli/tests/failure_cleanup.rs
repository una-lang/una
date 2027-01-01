//! The failure paths of native code share their cleanup (#3345): every failure exit of a
//! function jumps once to the block that releases the words its scope owns, a ladder of blocks
//! that the exits with the same owned words share, instead of releasing each word inline. A
//! function of `n` operations that may fail, each leaving an owned word alive to the end, so
//! makes O(n) code, not the O(n^2) that one release per owned word at each exit made.
//!
//! The exits share the rungs in whatever order the words are given up (#3376): a word that moved
//! away before an exit keeps its rung, which the exit passes without a release. So values
//! consumed oldest first, each with an exit after its move, make O(n) code too. The rungs an
//! exit passes stay in proportion to the words it owns, which the unit tests of the lowering
//! check on the paths themselves.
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
use object::{Architecture, Object, ObjectSection, ObjectSymbol, RelocationTarget, SectionKind};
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

/// `n` lists made first, then each given up to a call that may fail, the oldest first: the k-th
/// call's failure exit owns the `n - k` lists made last, so no two exits own the same words
/// from the oldest one on.
fn oldest_first(n: usize) -> String {
    let mut source = String::from(
        "module main

pub kind Limit = | Over

--- The length of `items` with one item more, failing when it is over `limit`.
grown(items: List[Int], limit: Int) -> Int
  fails Limit
=
  const more = items.append(item: 1)
  if more.len > limit
    fail Over
  more.len

--- Lists made first, then given up oldest first.
drained(limit: Int) -> Int
  fails Limit
=
",
    );
    for i in 0..n {
        source.push_str(&format!("  const x{i} = [{i}]\n"));
    }
    for i in 0..n {
        source.push_str(&format!(
            "  const s{i} = grown(x{i}, limit: limit)\n    if error pass\n"
        ));
    }
    let sums: Vec<String> = (0..n).map(|i| format!("s{i}")).collect();
    source.push_str(&format!("  {}\n", sums.join(" + ")));
    source.push_str(
        "
pub main() -> Unit
  uses @console: Console[print]
=
  const n = drained(1000000)
    if error use 0
  @console.print(\"{n}\")
",
    );
    source
}

/// `n` rounds that each thread the `lists` through a call that may fail, each list made from
/// the one the call takes: as many lists are owned at a time, however long the function, and one
/// less at each failure exit.
fn threaded(n: usize, lists: &[&str]) -> String {
    let mut body = String::new();
    for (i, list) in lists.iter().enumerate() {
        body.push_str(&format!("  const {list}0 = [{i}]\n"));
    }
    for i in 0..n {
        for list in lists {
            body.push_str(&format!(
                "  const {list}{} = grown({list}{i}, limit: limit)\n    if error pass\n",
                i + 1
            ));
        }
    }
    turned(&format!("{body}  {}\n", lens(n, lists)))
}

/// [`threaded`] in the body of a loop.
fn threaded_in_a_loop(n: usize, lists: &[&str]) -> String {
    let mut body = String::from("  var total = 0\n  for i in 0..<limit\n");
    for list in lists {
        body.push_str(&format!("    const {list}0 = [i]\n"));
    }
    for i in 0..n {
        for list in lists {
            body.push_str(&format!(
                "    const {list}{} = grown({list}{i}, limit: limit)\n      if error pass\n",
                i + 1
            ));
        }
    }
    turned(&format!(
        "{body}    total = total + {}\n  total\n",
        lens(n, lists)
    ))
}

/// The sum of the lengths of the `lists` after round `n`.
fn lens(n: usize, lists: &[&str]) -> String {
    let lens: Vec<String> = lists.iter().map(|list| format!("{list}{n}.len")).collect();
    lens.join(" + ")
}

/// The program whose function `turned` has the body `body`, which calls `grown`.
fn turned(body: &str) -> String {
    format!(
        "module main

pub kind Limit = | Over

--- `items` with one item more, failing when it is longer than `limit`.
grown(items: List[Int], limit: Int) -> List[Int]
  fails Limit
=
  const more = items.append(item: 1)
  if more.len > limit
    fail Over
  more

--- Lists, grown in turn.
turned(limit: Int) -> Int
  fails Limit
=
{body}
pub main() -> Unit
  uses @console: Console[print]
=
  const n = turned(1000)
    if error use 0
  @console.print(\"{{n}}\")
"
    )
}

/// The object of the program `source`, compiled as `una build` compiles it, in the directory
/// `name`.
fn program(name: &str, source: &str) -> Vec<u8> {
    let dir = scratch(name);
    package(&dir, source);
    let checked = una_cli::check(&dir, Tier::Zero).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let object = una_codegen::compile(&checked.program, "main", &|_| "{}".to_owned()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    object
}

/// The code size of [`program`].
fn program_size(name: &str, source: &str) -> (usize, u64) {
    code_size(&program(name, source))
}

/// The most stack that the prologue of a function of `object` takes: what it saves and its slots.
/// The object holds a function that takes some, so none found is a prologue that went unread.
fn largest_frame(object: &[u8]) -> u64 {
    let file = object::File::parse(object).unwrap();
    let architecture = file.architecture();
    assert!(
        matches!(architecture, Architecture::Aarch64 | Architecture::X86_64),
        "the prologue of {architecture:?} is not known to this test"
    );
    let mut largest = 0;
    for symbol in file.symbols() {
        let Some(index) = symbol.section_index() else {
            continue;
        };
        let section = file.section_by_index(index).unwrap();
        if section.kind() != SectionKind::Text {
            continue;
        }
        let start = usize::try_from(symbol.address() - section.address()).unwrap();
        let code = &section.data().unwrap()[start..];
        largest = largest.max(if architecture == Architecture::Aarch64 {
            aarch64_frame(code)
        } else {
            x86_64_frame(code)
        });
    }
    assert!(largest > 0, "no function of the object takes any stack");
    largest
}

/// The bytes that the arm64 `code` of a function takes from the stack pointer before its first
/// call: its saves, and its slots as a constant or, past what the instruction holds, a register.
fn aarch64_frame(code: &[u8]) -> u64 {
    // A signed field of `bits` bits from bit `low` of `word`, for a push: the bytes it takes.
    let pushed = |word: u32, low: u32, bits: u32, scale: u64| {
        let field = u64::from((word >> low) & ((1 << bits) - 1));
        ((1 << bits) - field) * scale
    };
    let mut constants = [None::<u64>; 32];
    let mut frame = 0;
    for word in code.as_chunks::<4>().0.iter().take(24) {
        let word = u32::from_le_bytes(*word);
        let register = (word & 31) as usize;
        let part = u64::from((word >> 5) & 0xFFFF) << (16 * ((word >> 21) & 3));
        if word & 0xFC00_0000 == 0x9400_0000
            || word & 0xFC00_0000 == 0x1400_0000
            || word == 0xD65F_03C0
        {
            // `bl`, `b` and `ret`.
            break;
        } else if word & 0xFFC0_03E0 == 0xA980_03E0 || word & 0xFFC0_03E0 == 0x6D80_03E0 {
            // `stp x, x, [sp, #-n]!`, and the same of `d` registers.
            frame += pushed(word, 15, 7, 8);
        } else if word & 0xFBE0_0FE0 == 0xF800_0FE0 {
            // `str x, [sp, #-n]!`, and the same of a `d` register.
            frame += pushed(word, 12, 9, 1);
        } else if word & 0x7F80_0000 == 0x5280_0000 {
            // `movz`.
            constants[register] = Some(part);
        } else if word & 0x7F80_0000 == 0x7280_0000 {
            // `movk`, into a part that `movz` left 0.
            constants[register] = constants[register].map(|low| low | part);
        } else if word & 0xFF80_03FF == 0xD100_03FF {
            // `sub sp, sp, #n`, with or without `lsl #12`.
            frame += u64::from((word >> 10) & 0xFFF) << (12 * ((word >> 22) & 1));
        } else if word & 0xFFE0_03FF == 0xCB20_03FF {
            // `sub sp, sp, x`.
            let size = constants[((word >> 16) & 31) as usize];
            frame += size.expect("the size of a large frame is a constant this test can read");
        }
    }
    frame
}

/// The bytes that the x86-64 `code` of a function takes from the stack pointer: the saved `rbp`,
/// and the constant subtracted in its first 64 bytes. 0 when it does not begin as a frame does.
fn x86_64_frame(code: &[u8]) -> u64 {
    // `push rbp; mov rbp, rsp`.
    if !code.starts_with(&[0x55, 0x48, 0x89, 0xE5]) {
        return 0;
    }
    let code = &code[..code.len().min(64)];
    let taken = code.windows(7).find_map(|bytes| match bytes {
        // `sub rsp, imm32` and `sub rsp, imm8`.
        [0x48, 0x81, 0xEC, a, b, c, d] => Some(u32::from_le_bytes([*a, *b, *c, *d])),
        [0x48, 0x83, 0xEC, a, ..] => Some(u32::from(*a)),
        _ => None,
    });
    8 + u64::from(taken.unwrap_or(0))
}

/// The frames that [`largest_frame`] reads: small ones, and one too large for the constant of an
/// arm64 `sub`, whose size a register holds.
#[test]
fn a_prologue_of_any_size_is_read_3376() {
    // `stp x29, x30, [sp, #-16]!; mov x29, sp; str x28, [sp, #-16]!`.
    let saves = [0xA9BF_7BFD_u32, 0x9100_03FD, 0xF81F_0FFC];
    for (slots, size) in [
        (vec![], 32),
        // `sub sp, sp, #96`.
        (vec![0xD101_83FF], 32 + 96),
        // `sub sp, sp, #1, lsl #12`.
        (vec![0xD140_07FF], 32 + 4096),
        // `mov x16, #0x1010; sub sp, sp, x16`.
        (vec![0xD282_0210, 0xCB30_63FF], 32 + 0x1010),
        // `mov w16, #0x10; movk w16, #1, lsl #16; sub sp, sp, x16`.
        (vec![0x5280_0210, 0x72A0_0030, 0xCB30_63FF], 32 + 0x1_0010),
    ] {
        let code: Vec<u8> = saves
            .iter()
            .chain(&slots)
            .flat_map(|word| word.to_le_bytes())
            .collect();
        assert_eq!(aarch64_frame(&code), size, "{slots:x?}");
    }
    let frame = [0x55, 0x48, 0x89, 0xE5, 0x48, 0x81, 0xEC, 0x10, 0x10, 0, 0];
    assert_eq!(x86_64_frame(&frame), 8 + 0x1010);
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
    let measured: Vec<(usize, u64)> = sizes
        .iter()
        .map(|&n| program_size(&format!("chain-{n}"), &chain(n)))
        .collect();
    assert_linear_code(&sizes, &measured);
}

/// #3376: each exit owns another set of words, the newest ones, and the code is linear all the
/// same.
#[test]
fn the_failure_cleanup_grows_linearly_when_values_are_given_up_oldest_first_3376() {
    let sizes = [10, 20, 40, 80];
    let measured: Vec<(usize, u64)> = sizes
        .iter()
        .map(|&n| program_size(&format!("oldest-{n}"), &oldest_first(n)))
        .collect();
    assert_linear_code(&sizes, &measured);
}

/// #3376: the same for a function that threads three lists.
#[test]
fn the_failure_cleanup_grows_linearly_when_values_are_threaded_3376() {
    let sizes = [10, 20, 40, 80];
    let measured: Vec<(usize, u64)> = sizes
        .iter()
        .map(|&n| program_size(&format!("threaded-{n}"), &threaded(n, &THREE)))
        .collect();
    assert_linear_code(&sizes, &measured);
}

/// The lists of [`threaded`], few and more than the registers that a call keeps.
const THREE: [&str; 3] = ["a", "b", "c"];
const NINE: [&str; 9] = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];

/// #3376: the same with nine lists.
#[test]
fn the_failure_cleanup_grows_linearly_when_nine_values_are_threaded_3376() {
    let sizes = [5, 10, 20, 40];
    let measured: Vec<(usize, u64)> = sizes
        .iter()
        .map(|&n| program_size(&format!("nine-{n}"), &threaded(n, &NINE)))
        .collect();
    assert_linear_code(&sizes, &measured);
}

/// #3376: a function that threads lists takes no more stack when it is longer, so a recursive
/// one reaches the same depth: the slot of a list given up is free again for a later one. The
/// frames were measured on arm64 only; on x86-64, where a call keeps fewer registers, this test
/// is the check.
#[test]
fn the_frame_of_a_function_that_threads_values_does_not_grow_with_its_length_3376() {
    // Slots are counted, not only saves: twenty lists alive at a call are more than the registers
    // that a call keeps, and saving those takes less than this.
    let many = largest_frame(&program("frame-oldest", &oldest_first(20)));
    assert!(many >= 160, "twenty live lists take {many} bytes of stack");
    for lists in [&THREE[..2], &THREE[..], &NINE[..]] {
        let [short, long] = [10, 100].map(|n| {
            let name = format!("frame-{}-{n}", lists.len());
            largest_frame(&program(&name, &threaded(n, lists)))
        });
        assert!(
            long <= short + 64,
            "{} threaded lists: {short} bytes of stack for 10 rounds, {long} for 100",
            lists.len()
        );
    }
    // Three lists in a loop, whose code runs most: none given up keeps a slot for a later exit.
    let [short, long] = [2, 10].map(|n| {
        let source = threaded_in_a_loop(n, &THREE);
        largest_frame(&program(&format!("frame-loop-{n}"), &source))
    });
    assert!(
        long <= short + 64,
        "three lists threaded in a loop: {short} bytes of stack for 2 rounds, {long} for 10"
    );
}

/// [`assert_linear`] of the relocations of `una_rt_release` and of the bytes of code.
fn assert_linear_code(sizes: &[usize], measured: &[(usize, u64)]) {
    let releases: Vec<u64> = measured.iter().map(|&(r, _)| r as u64).collect();
    let bytes: Vec<u64> = measured.iter().map(|&(_, b)| b).collect();
    assert_linear(
        "the relocations of una_rt_release",
        sizes,
        &releases,
        measured,
    );
    assert_linear("the bytes of code", sizes, &bytes, measured);
}

/// The notes of `stderr` that the debug runtime wrote, without their prefix.
fn notes(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix(NOTE))
        .map(str::to_owned)
        .collect()
}

/// Builds `source` as the package `name` and runs it with the debug counters on: its exit
/// code, standard output and standard error.
fn build_and_run(name: &str, source: &str) -> (Option<i32>, String, String) {
    let dir = scratch(name);
    package(&dir, source);
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{name}: {built:?}");
    let run = Command::new(dir.join("target/una/cleanup"))
        .current_dir(&dir)
        .env("UNA_DEBUG_COUNTERS", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (
        run.status.code(),
        String::from_utf8_lossy(&run.stdout).into_owned(),
        String::from_utf8_lossy(&run.stderr).into_owned(),
    )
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
            "runtime calls: 1685",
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
            "runtime calls: 64",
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

/// Values given up in orders that leave each failure exit another set of owned words, some
/// before the exit and some after it: oldest first, from the middle, one that two names hold,
/// a different one in each arm of a `when` and each branch of an `if`, under `if error use`
/// and `attempt`, and in a loop's body. `k` is the number of the call that fails, over all of
/// them; a `k` past the last fails none.
const ORDERS: &str = r#"module main

pub kind Limit = | Over(at: Int)

--- The sum of `items` with `i` added, failing when `i` is `k`.
used(items: List[Int], i: Int, k: Int) -> Int
  fails Limit
=
  const more = items.append(item: i)
  if i == k
    fail Over(at: more.len)
  more.sum()

--- Four lists given up oldest first.
oldest(k: Int) -> Int
  fails Limit
=
  const a = [1]
  const b = [2]
  const c = [3]
  const d = [4]
  const w = used(a, i: 0, k: k)
    if error pass
  const x = used(b, i: 1, k: k)
    if error pass
  const y = used(c, i: 2, k: k)
    if error pass
  const z = used(d, i: 3, k: k)
    if error pass
  w + x + y + z

--- Lists given up from the middle, one of them held by two names, between lists made later.
mixed(k: Int) -> Int
  fails Limit
=
  const a = [1]
  const b = [2]
  const c = [3]
  const alias = b
  const w = used(b, i: 0, k: k)
    if error pass
  const d = [4]
  const x = used(a, i: 1, k: k)
    if error pass
  const e = [5]
  const y = used(alias, i: 2, k: k)
    if error pass
  const z = used(d, i: 3, k: k)
    if error pass
  w + x + y + z + c.len + e.len

--- Another list given up in each branch, then the rest in each.
branches(way: Int, k: Int) -> Int
  fails Limit
=
  const a = [1]
  const b = [2]
  const c = [3]
  if way == 0
    const x = used(a, i: 0, k: k)
      if error pass
    const y = used(b, i: 1, k: k)
      if error pass
    x + y + c.len
  else
    const x = used(c, i: 0, k: k)
      if error use 100
    const y = attempt used(a, i: 1, k: k)
    const z = used(b, i: 2, k: k)
      if error pass
    const kept = when y
      is Ok(v) -> v
      is Err(e) -> 200
    x + kept + z

--- Lists given up oldest first in each turn of a loop, whose state is a list.
turns(k: Int) -> Int
  fails Limit
=
  var total: List[Int] = []
  for i in 0..<4
    const a = [i]
    const b = [i, i]
    const x = used(a, i: i, k: k)
      if error pass
    const y = used(b, i: i + 1, k: k)
      if error pass
    total = total.append(item: x + y)
  total.sum()

--- A list given up before a loop, one in each turn of it, and two held across it given up after.
enclosing(k: Int) -> Int
  fails Limit
=
  const a = [1]
  const b = [2]
  const c = [3]
  const d = [4]
  const w = used(a, i: 0, k: k)
    if error pass
  var total: List[Int] = []
  for i in 1..2
    const e = [i, b.len]
    const x = used(e, i: i, k: k)
      if error pass
    total = total.append(item: x + c.len)
  const y = used(b, i: 3, k: k)
    if error pass
  const z = used(c, i: 4, k: k)
    if error pass
  w + total.sum() + y + z + d.len

--- What `r` shows.
shown(r: Result[Int, Limit]) -> Text
=
  when r
    is Ok(v) -> "ok {v}"
    is Err(e) ->
      when e
        is Over(at) -> "over {at}"

pub main() -> Unit
  uses @console: Console[print]
=
  for k in 0..5
    const a = attempt oldest(k)
    const b = attempt mixed(k)
    const c = attempt branches(0, k: k)
    const d = attempt branches(1, k: k)
    const e = attempt turns(k)
    const f = attempt enclosing(k)
    @console.print("{k}: {shown(a)}, {shown(b)}, {shown(c)}, {shown(d)}, {shown(e)}, {shown(f)}")
"#;

/// Each failure exit releases what it owns, once, whichever words were given up before it
/// (#3376): the debug runtime finds no leak and no use of a released value, and the program
/// prints what the interpreter prints.
#[test]
fn failure_paths_release_the_values_given_up_in_any_order_once_3376() {
    let dir = scratch("orders-interpreted");
    package(&dir, ORDERS);
    let interpreted = una(&dir, &["run", "."]);
    assert_eq!(interpreted.status.code(), Some(0), "{interpreted:?}");
    let _ = std::fs::remove_dir_all(&dir);

    let (status, stdout, stderr) = build_and_run("orders", ORDERS);
    assert_eq!(status, Some(0), "{stderr}");
    assert_eq!(stdout, String::from_utf8_lossy(&interpreted.stdout));
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 6, "{stdout}");
    assert_eq!(
        lines[0], "0: over 2, over 2, over 2, ok 106, over 2, over 2",
        "{stdout}"
    );
    assert_eq!(
        lines[5], "5: ok 16, ok 17, ok 5, ok 9, ok 34, ok 24",
        "{stdout}"
    );
    assert!(
        !stderr.contains("internal error"),
        "the debug runtime found a counting fault:\n{stderr}"
    );
    if cfg!(debug_assertions) {
        assert!(!notes(&stderr).is_empty(), "no counts: {stderr}");
    }
}

/// [`ORDERS`]' `oldest` and `turns` with calls that wait instead of failing: call `k` counts
/// for minutes with its list and the caller's alive, so the deadline of the `within` cuts it
/// there; a `k` past the last call waits in none.
const CUTS: &str = r#"module main

import std.time (millisecond)

--- Counts to `n`, one check point per turn.
spin(n: Int) -> Int
=
  var total = 0
  for i in 1..n
    total = total + 1
  total

--- The sum of `items` with `i` added, which says so and takes minutes when `i` is `k`.
used(items: List[Int], i: Int, k: Int) -> Int
  uses @console: Console[print]
=
  const more = items.append(item: i)
  if i == k
    @console.print("call {i} waits")
  const spun = if i == k then spin(4000000000) else 0
  more.sum() + spun

--- Four lists given up oldest first.
oldest(k: Int) -> Int
  uses @console: Console[print]
=
  const a = [1]
  const b = [2]
  const c = [3]
  const d = [4]
  const w = used(a, i: 0, k: k)
  const x = used(b, i: 1, k: k)
  const y = used(c, i: 2, k: k)
  const z = used(d, i: 3, k: k)
  w + x + y + z

--- Lists given up oldest first in each turn of a loop, whose state is a list.
turns(k: Int) -> Int
  uses @console: Console[print]
=
  var total: List[Int] = []
  for i in 0..<4
    const a = [i]
    const b = [i, i]
    const x = used(a, i: i, k: k)
    const y = used(b, i: i + 1, k: k)
    total = total.append(item: x + y)
  total.sum()

pub main() -> Unit
  uses @console: Console[print]
=
  for k in 0..3
    const a = oldest(k) within 250 * millisecond
      if error use -1
    const b = turns(k) within 250 * millisecond
      if error use -1
    @console.print("{k}: {a} {b}")
  const a = oldest(9)
  const b = turns(9)
  @console.print("whole: {a} {b}")
"#;

/// A cancellation leaves a function by the path a failure takes, so it releases what is owned
/// at its exit, once, whichever words were given up before it (#3376): the debug runtime finds
/// no leak and no use of a released value. Each wait prints its call first, so the output shows
/// that the deadline passed in that call and not before it.
#[test]
fn cuts_release_the_values_given_up_oldest_first_once_3376() {
    let (status, stdout, stderr) = build_and_run("cuts", CUTS);
    assert_eq!(status, Some(0), "{stderr}");
    let mut expected: String = (0..4)
        .map(|k| format!("call {k} waits\ncall {k} waits\n{k}: -1 -1\n"))
        .collect();
    expected.push_str("whole: 16 34\n");
    assert_eq!(stdout, expected);
    assert!(
        !stderr.contains("internal error"),
        "the debug runtime found a counting fault:\n{stderr}"
    );
}

/// An abort inside a task ends the run by its own way, past the cleanup, with lists given up
/// before it and lists still owned: call 2 of `oldest` appends past the memory budget.
const ABORTED: &str = r#"module main

pub kind Limit = | Over

--- The length of `items` grown by `n` items; negative lengths fail.
grown(items: List[Int], n: Int) -> Int
  fails Limit
=
  if n < 0
    fail Over
  var more = items
  for i in 1..n
    more = more.append(item: i)
  more.len

--- Three lists given up oldest first, the second grown to `n` items.
oldest(n: Int) -> Int
  fails Limit
=
  const a = [1]
  const b = [2]
  const c = [3]
  const x = grown(a, n: 1)
    if error pass
  const y = grown(b, n: n)
    if error pass
  const z = grown(c, n: 1)
    if error pass
  x + y + z

--- `oldest(n)`, or -1.
handled(n: Int) -> Int
=
  const sum = oldest(n)
    if error use -1
  sum

pub main() -> Unit
  uses @console: Console[print]
=
  const first = handled(3)
  @console.print("first {first}")
  together
    const few = handled(3)
    const many = handled(100000000)
  @console.print("{few} {many}")
"#;

#[test]
fn an_abort_in_a_task_after_values_were_given_up_ends_the_run_cleanly_3376() {
    let dir = scratch("aborted");
    package(&dir, ABORTED);
    let built = una(&dir, &["build", "."]);
    assert_eq!(built.status.code(), Some(0), "{built:?}");
    let run = Command::new(dir.join("target/una/cleanup"))
        .args(["--max-memory", "16"])
        .current_dir(&dir)
        .env("UNA_DEBUG_COUNTERS", "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    assert!(stderr.contains("[U6003]"), "{run:?}");
    assert!(!stderr.contains("internal error"), "{run:?}");
    // The same function had run to its end before, outside a task.
    assert_eq!(String::from_utf8_lossy(&run.stdout), "first 8\n", "{run:?}");
}
