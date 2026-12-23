//! A guard of the debug copy counter (`src/copies.rs`, ADR 0132 rule 17): each call that can copy
//! shared storage, or that finds out whether storage is shared, is in the table below with the
//! reason why the counter has it right. A new one fails here until it goes through `copies`, or
//! is written down with its reason.
//!
//! What it cannot see: a copy built element by element with a closure, as
//! `items.iter().map(|item| item.clone()).collect()`, and a plain `x.clone()` of storage that no
//! handle holds, which look the same as the making of a new value and the clone of a handle.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::indexing_slicing, clippy::string_slice, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `(*name).clone()`, `(**name).clone()` or `(*a.b).clone()`, a clone of what a handle or a
/// reference points to.
const DEREF_CLONE: &str = "(*_).clone()";

/// `Vec::clone(...)` or the `clone` of any type by its name but `Rc` and `Arc`, whose clone is
/// the clone of a handle.
const TYPE_CLONE: &str = "_::clone(";

/// The other calls the guard looks for.
const CALLS: [&str; 8] = [
    "Rc::make_mut(",
    "Rc::unwrap_or_clone(",
    "Rc::get_mut(",
    "Rc::try_unwrap(",
    "Rc::strong_count(",
    ".as_ref().clone()",
    ".to_vec()",
    ".cloned()",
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
    (
        "host.rs",
        ".to_vec()",
        4,
        "the bytes of a digest or of a hash state, never a value",
    ),
    (
        "machine.rs",
        ".cloned()",
        13,
        "one value, name, label or handle read from a slot, the open scopes of a task, or the arguments of a handler: handles, as many as the program's text fixes",
    ),
    (
        "machine.rs",
        ".to_vec()",
        6,
        "the arguments of a primitive, handles whose number is its arity, and the bytes of a key",
    ),
    (
        "machine/bitsets.rs",
        ".cloned()",
        2,
        "`to_stack` and `to_queue`, whose result is new whoever holds the list",
    ),
    (
        "machine/dense.rs",
        ".cloned()",
        9,
        "one argument (6); the lengths of a tensor, at most 8; the elements of a new dense value; and `copy`, which `owned` counts",
    ),
    (
        "machine/hashes.rs",
        ".to_vec()",
        1,
        "the roots of a walk over the program, not a value",
    ),
    (
        "machine/lists.rs",
        ".cloned()",
        2,
        "`sort`, whose result is new whoever holds the list, and the copy of `append`, counted there",
    ),
    (
        "machine/seqs.rs",
        ".cloned()",
        1,
        "`items`, whose result is new whoever holds the sequence",
    ),
    (
        "machine/serve.rs",
        ".cloned()",
        8,
        "the open scopes of a task, and the worklist of a walk over what a started task captures",
    ),
    (
        "machine/sets.rs",
        ".cloned()",
        1,
        "`items`, whose result is new whoever holds the set",
    ),
    ("tasks.rs", ".cloned()", 1, "the handle of a scope"),
    ("value.rs", ".cloned()", 1, "one element of a dense value"),
    ("value.rs", "Rc::get_mut(", 1, "the drop of a value"),
    ("value.rs", "Rc::try_unwrap(", 11, "the drop of a value"),
];

/// How many times `line` holds a [`DEREF_CLONE`].
fn deref_clones(line: &str) -> usize {
    line.match_indices(").clone()")
        .filter(|&(at, _)| {
            let before = &line[..at];
            let place = before
                .trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '*'));
            place.ends_with('(') && before[place.len()..].starts_with('*')
        })
        .count()
}

/// How many times `line` holds a [`TYPE_CLONE`].
fn type_clones(line: &str) -> usize {
    line.match_indices("::clone(")
        .filter(|&(at, _)| {
            let before = &line[..at];
            let path = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_');
            !matches!(&before[path.len()..], "Rc" | "Arc")
        })
        .count()
}

/// The code of `text`, a source file, without its test module: its last item, or, in `host.rs`,
/// the one of a module inside it too.
fn without_tests(text: &str) -> String {
    let code = text.split("\nmod tests {").next().unwrap();
    match code.split_once("\n    mod tests {") {
        Some((before, rest)) => {
            let (_, after) = rest.split_once("\n    }\n").unwrap();
            format!("{before}\n{after}")
        }
        None => code.to_owned(),
    }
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
        for line in without_tests(&text).lines() {
            let line = line.split("//").next().unwrap();
            let calls = CALLS.map(|call| (call, line.matches(call).count()));
            let shaped = [
                (DEREF_CLONE, deref_clones(line)),
                (TYPE_CLONE, type_clones(line)),
            ];
            for (call, count) in calls.into_iter().chain(shaped) {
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

#[test]
fn the_guard_sees_each_spelling_of_a_copy() {
    assert_eq!(deref_clones("let a = (*x).clone();"), 1);
    assert_eq!(deref_clones("f((**x).clone(), (*self.x).clone())"), 2);
    assert_eq!(deref_clones("self.borrow().clone(); (x).clone()"), 0);
    assert_eq!(type_clones("Vec::clone(&x); BTreeMap::clone(&y)"), 2);
    assert_eq!(type_clones("Rc::clone(&x); std::sync::Arc::clone(&y)"), 0);
    let nested = "a\n    mod tests {\n        x\n    }\nb\nmod tests {\ny";
    assert_eq!(without_tests(nested), "a\nb");
}
