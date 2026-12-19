//! `una_core::field_reads` (#3065): a read of a record binder is a read of one field only as the
//! record of `a.f` in code that runs in place. A lambda, a `checked` predicate and a task capture
//! what they read whole, so a field read inside one is a read of the whole record: the native
//! backend and the interpreter then never take a field out of a record that such a capture
//! holds, which `start` walks for the reply rights it moves (`spec/31 §1` rule 3 item 2). An
//! `on stop` block runs in place, so its field reads stay field reads.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::path::Path;

use una_cli::Tier;
use una_core::{Decl, FieldReads, field_reads};

/// The program: each function reads `h.count`, the field at position 1, in one place.
const PROGRAM: &str = "module main

pub kind Holder
  items: List[Int]
  count: Int

pub kind Bad = | TooSmall

idle(n: Int) -> Unit = unit

pub direct(h: Holder) -> Int = h.count

pub in_lambda(h: Holder) -> Int
=
  const f = fn(k: Int) -> h.count + k
  f(1)

pub in_predicate(h: Holder, x: Int) -> Int
  fails Bad
=
  const v = checked(x, it > h.count) else fail TooSmall
  v

pub in_task(h: Holder) -> Unit
=
  tasks
    start idle(n: h.count)

pub in_together(h: Holder) -> Int
=
  together
    const a = h.count
    const b = 1
  a + b

pub in_on_stop(h: Holder) -> Int
  diverges
=
  var total = 0
  for ever
    total = total + 1
    stop when total > 3
  on stop
    total = h.count
  total
";

/// How the body of each function of `PROGRAM` reads its binders, by function name.
fn reads() -> Vec<(String, FieldReads)> {
    // One directory per call: the tests of this file run in parallel.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("una-field-reads-{}-{call}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("ita.una"),
        "ita reads\n  version 0.1.0\n  edition 0.5\n\nescapes\n  checked per module 1\n",
    )
    .unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/conformance/types/memory_field_form/ita.lock"),
        dir.join("ita.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.una"), PROGRAM).unwrap();
    let checked = una_cli::check(&dir, Tier::Zero).unwrap();
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let _ = std::fs::remove_dir_all(&dir);
    checked
        .program
        .modules
        .iter()
        .flat_map(|module| &module.decls)
        .filter_map(|decl| match decl {
            Decl::Fun(fun) => {
                let mut reads = FieldReads::default();
                field_reads(&fun.body, &mut reads);
                Some((fun.name.to_string(), reads))
            }
            _ => None,
        })
        .collect()
}

/// The reads of the function `name`.
fn of<'r>(all: &'r [(String, FieldReads)], name: &str) -> &'r FieldReads {
    &all.iter().find(|(fun, _)| fun == name).unwrap().1
}

#[test]
fn a_field_read_in_place_is_a_read_of_that_field_alone() {
    let all = reads();
    let direct = of(&all, "direct");
    assert!(!direct.whole.contains("h"), "{direct:?}");
    assert!(direct.reads_field("h", 1), "{direct:?}");
    assert!(!direct.reads_field("h", 0), "{direct:?}");
}

#[test]
fn a_field_read_that_a_lambda_a_predicate_or_a_task_captures_reads_the_whole_record() {
    let all = reads();
    for name in ["in_lambda", "in_predicate", "in_task", "in_together"] {
        let reads = of(&all, name);
        assert!(reads.whole.contains("h"), "{name}: {reads:?}");
        assert!(reads.reads_field("h", 0), "{name}: {reads:?}");
    }
}

#[test]
fn a_field_read_in_an_on_stop_block_stays_a_field_read() {
    let all = reads();
    let on_stop = of(&all, "in_on_stop");
    assert!(!on_stop.whole.contains("h"), "{on_stop:?}");
    assert!(on_stop.reads_field("h", 1), "{on_stop:?}");
}
