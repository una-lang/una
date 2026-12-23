//! A guard of the debug copy counter (`src/copies.rs`, ADR 0132 rule 17): each call that can copy
//! shared storage, or that finds out whether storage is shared, is in the table below with the
//! reason why the counter has it right. A new one fails here until it goes through `copies`, or
//! is written down with its reason.
//!
//! What it cannot see: a copy built element by element from a borrow, as
//! `items.iter().cloned().collect()`, which looks the same as the making of a new value.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::indexing_slicing, clippy::string_slice, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `(*name).clone()`, a clone of what a handle or a reference points to.
const DEREF_CLONE: &str = "(*_).clone()";

/// The other calls the guard looks for.
const CALLS: [&str; 6] = [
    "Rc::make_mut(",
    "Rc::unwrap_or_clone(",
    "Rc::get_mut(",
    "Rc::try_unwrap(",
    "Rc::strong_count(",
    ".as_ref().clone()",
];

/// Each file's calls outside its tests and `copies.rs`, how many, and why the count is right.
const KNOWN: &[(&str, &str, usize, &str)] = &[
    (
        "machine.rs",
        "Rc::get_mut(",
        1,
        "a field taken from a record held alone; else its handle is cloned, O(1)",
    ),
    (
        "machine.rs",
        "Rc::try_unwrap(",
        2,
        "a tuple of `let (...)` or of a loop's state: its arity is fixed by the program's text",
    ),
    (
        "machine.rs",
        ".as_ref().clone()",
        1,
        "the state tuple of an `on stop` block: its arity is fixed by the program's text",
    ),
    (
        "machine.rs",
        DEREF_CLONE,
        3,
        "the two tuples above, and the map of the capabilities in scope at a `with`",
    ),
    (
        "machine/lists.rs",
        "Rc::get_mut(",
        2,
        "`append` and `set` in place; the copy after each is counted where it is made",
    ),
    (
        "machine/texts.rs",
        "Rc::strong_count(",
        1,
        "the reservation of an append, before `copies::make_mut`",
    ),
    (
        "machine/dense.rs",
        "Rc::try_unwrap(",
        1,
        "the header of a dense value, of at most 8 axes",
    ),
    (
        "machine/dense.rs",
        "Rc::get_mut(",
        5,
        "`owned`, whose copy is counted where it is made, and the writes after it",
    ),
    (
        "machine/dense.rs",
        DEREF_CLONE,
        9,
        "the headers of views, of at most 8 axes",
    ),
    (
        "machine/sets.rs",
        DEREF_CLONE,
        2,
        "an item of an intersection and its key, handles, O(1) each",
    ),
    ("value.rs", "Rc::get_mut(", 1, "the drop of a value"),
    ("value.rs", "Rc::try_unwrap(", 11, "the drop of a value"),
];

/// How many times `line` holds `(*name).clone()`.
fn deref_clones(line: &str) -> usize {
    line.match_indices(").clone()")
        .filter(|&(at, _)| {
            line[..at]
                .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
                .ends_with("(*")
        })
        .count()
}

/// The Rust files under `dir`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn every_call_that_can_copy_shared_storage_is_counted_or_known() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut found: BTreeMap<(String, &str), usize> = BTreeMap::new();
    for path in files {
        let name = path.strip_prefix(&src).unwrap().to_str().unwrap();
        let name = name.replace('\\', "/");
        if name == "copies.rs" || name.ends_with("_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        // Each file's test module is its last item.
        let code = text.split("\nmod tests {").next().unwrap();
        for line in code.lines() {
            let line = line.split("//").next().unwrap();
            let calls = CALLS.map(|call| (call, line.matches(call).count()));
            for (call, count) in calls.into_iter().chain([(DEREF_CLONE, deref_clones(line))]) {
                if count > 0 {
                    *found.entry((name.clone(), call)).or_default() += count;
                }
            }
        }
    }
    let known: BTreeMap<(String, &str), usize> = KNOWN
        .iter()
        .map(|&(file, call, count, _)| ((file.to_owned(), call), count))
        .collect();
    assert_eq!(
        found, known,
        "a call that can copy shared storage is new or gone: make it through `copies.rs`, which \
         counts it, or give its reason in `KNOWN`"
    );
}
