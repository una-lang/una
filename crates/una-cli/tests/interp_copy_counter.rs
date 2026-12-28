//! The interpreter's debug copy counter (#3290, ADR 0132 rules 17 and 19), read around whole
//! programs: a list, a map and a text that another binding holds at each turn of a loop count
//! one copy per turn, and the same loops without that binding count none, at a size and at ten
//! times it. `una_interp`'s own tests hold each clone site of the machine by itself, and
//! `copy_sites.rs` there keeps a new one from going uncounted.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "common/interp_copies.rs"]
mod interp_copies;

use std::path::{Path, PathBuf};

/// The turns of the loops: a small number and one ten times as large.
const SIZES: [usize; 2] = [200, 2_000];

/// The copies the interpreter makes in `body`, the body of `main`, and what it prints.
fn run(name: &str, body: &str) -> (usize, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("interp_copy_counter")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        format!(
            "ita {name}\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n"
        ),
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/conformance/runtime/map_update_initial_empty/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    let diverges = if body.contains("for ever") {
        "  diverges\n"
    } else {
        ""
    };
    std::fs::write(
        dir.join("src/main.una"),
        format!(
            "module main\n\npub main() -> Unit\n  uses @console: Console[print]\n{diverges}=\n{body}"
        ),
    )
    .unwrap();
    let ran = interp_copies::run(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    ran
}

/// Asserts that a loop that makes `update` to `v`, which starts as `start`, copies it once per
/// turn when `kept` holds it across the update, and never when nothing does.
fn assert_copies_only_when_shared(name: &str, start: &str, update: &str) {
    for n in SIZES {
        let (copies, printed) = run(
            &format!("{name}_shared_{n}"),
            &format!(
                "  var v{start}\n  var seen = 0\n  for i in 0..<{n}\n    const kept = v\n    {update}\n    seen = seen + kept.len\n  @console.print(\"{{v.len}} {{seen}}\")\n"
            ),
        );
        assert_eq!(printed, format!("{n} {}\n", n * (n - 1) / 2), "{name} {n}");
        assert_eq!(copies, n, "{name} {n}: held by another binding");
        let (copies, printed) = run(
            &format!("{name}_alone_{n}"),
            &format!(
                "  var v{start}\n  var seen = 0\n  for i in 0..<{n}\n    {update}\n    seen = seen + v.len\n  @console.print(\"{{v.len}} {{seen}}\")\n"
            ),
        );
        assert_eq!(printed, format!("{n} {}\n", n * (n + 1) / 2), "{name} {n}");
        assert_eq!(copies, 0, "{name} {n}: held alone");
    }
}

#[test]
fn a_list_is_counted_once_per_append_only_while_another_binding_holds_it() {
    assert_copies_only_when_shared("list", ": List[Int] = []", "v = v.append(item: i)");
}

#[test]
fn a_map_is_counted_once_per_set_only_while_another_binding_holds_it() {
    assert_copies_only_when_shared(
        "map",
        ": Map[Int, Int] = empty_map()",
        "edit v.set(key: i, value: i)",
    );
}

#[test]
fn a_text_is_counted_once_per_append_only_while_another_binding_holds_it() {
    assert_copies_only_when_shared("text", " = \"\"", "v = \"{v}x\"");
}

#[test]
fn the_list_a_together_for_visits_is_counted_once_at_any_size() {
    for n in SIZES {
        let (copies, printed) = run(
            &format!("together_{n}"),
            &format!(
                "  var xs: List[Int] = []\n  for i in 0..<{n}\n    xs = xs.append(item: i)\n  const ys = together for x in xs\n    x + 1\n  @console.print(\"{{ys.sum()}}\")\n"
            ),
        );
        assert_eq!(printed, format!("{}\n", n * (n + 1) / 2));
        assert_eq!(copies, 1, "{n}");
    }
}

#[test]
fn a_text_that_an_on_stop_block_reads_is_copied_once_and_nothing_after_the_loop_is() {
    // The loop keeps its state from before it began, so the first turn's append copies the text
    // whatever the block reads, and the turns after it hold their copy alone: the count shows
    // that the block's read adds no copy a turn. That the block still finds `first` whole is
    // what the printed text shows. Once the loop has ended, nothing of it stays among the later
    // code: the next loop appends to its list in place, which the count does show. It is a list
    // since a text that later code still reads is concatenated anew, which counts no copy.
    for n in SIZES {
        let (copies, printed) = run(
            &format!("on_stop_{n}"),
            &format!(
                "  const word = \"abc\"\n  const first = \"{{word}}!\"\n  var t = first\n  var n = 0\n  for ever\n    stop when n == {n}\n    n = n + 1\n    t = \"{{t}}y\"\n  on stop\n    @console.print(\"{{t.len}} {{first}}\")\n  var xs: List[Int] = []\n  for i in 0..<{n}\n    xs = xs.append(item: i)\n  @console.print(\"{{xs.len}}\")\n"
            ),
        );
        assert_eq!(printed, format!("{} abc!\n{n}\n", n + 4));
        assert_eq!(copies, 1, "{n}");
    }
}

#[test]
#[should_panic(expected = "has no copy counter")]
fn a_missing_count_fails_and_is_not_read_as_zero() {
    interp_copies::between(None, None);
}
