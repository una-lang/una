//! The name of a type parameter means nothing outside its declaration (`spec/27 §11` rule 4,
//! #3528): the timing cases of the conformance suite with a type parameter get the same errors at
//! the same places when no two declarations share a name, and when all of them do. The checker
//! keeps the label of a type parameter by its name, so a label that reaches another function
//! under its own name shows here, where the names differ or where they are equal.
//!
//! Every name of these cases is one letter and so is each new one, so no place moves. `una
//! check --tier 0`, no solver and no native build, on three forms of each case.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/hermetic.rs"]
mod hermetic;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// The conformance cases read, by the start of their names.
const FAMILIES: [&str; 4] = [
    "limits_",
    "serve_residue_",
    "tconc_",
    "timing_result_generic",
];

/// The type parameters of the top declaration that `block` starts with, as `near[T: Eq, U]`.
fn parameters(block: &str) -> Vec<char> {
    let head = block.lines().next().unwrap_or_default();
    let head = head.strip_prefix("pub ").unwrap_or(head);
    let head = head.strip_prefix("kind ").unwrap_or(head);
    let name = head.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
    let Some((list, _)) = name.strip_prefix('[').and_then(|rest| rest.split_once(']')) else {
        return Vec::new();
    };
    list.split(',')
        .map(|parameter| {
            let name = parameter.split(':').next().unwrap().trim();
            assert!(
                name.len() == 1 && name.starts_with(|c: char| c.is_ascii_uppercase()),
                "a type parameter of these cases has one letter: {head}"
            );
            name.chars().next().unwrap()
        })
        .collect()
}

/// `text` cut before each line that starts a top declaration or a comment at the margin.
fn blocks(text: &str) -> Vec<String> {
    let mut blocks = vec![String::new()];
    for line in text.split_inclusive('\n') {
        if line.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-') {
            blocks.push(String::new());
        }
        blocks.last_mut().unwrap().push_str(line);
    }
    blocks
}

/// `block` with the words that `names` holds replaced, outside comments and text literals.
fn renamed(block: &str, names: &BTreeMap<char, char>) -> String {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::new();
    for line in block.split_inclusive('\n') {
        let chars: Vec<char> = line.chars().collect();
        let (mut text, mut comment) = (false, false);
        for (i, &c) in chars.iter().enumerate() {
            let before = i.checked_sub(1).map(|at| chars[at]);
            let after = chars.get(i + 1).copied();
            comment |= !text && c == '-' && after == Some('-');
            if c == '"' && before != Some('\\') {
                text = !text;
            }
            let alone = !text && !comment && !word(before) && !word(after);
            out.push(match names.get(&c) {
                Some(&new) if alone => new,
                _ => c,
            });
        }
    }
    out
}

/// The two renamings of `text`: names that no two declarations share, and the same names, in
/// their order, in every declaration. `None` for a text without type parameters.
fn renamings(text: &str) -> Option<[String; 2]> {
    let blocks = blocks(text);
    if blocks.iter().all(|block| parameters(block).is_empty()) {
        return None;
    }
    let mut fresh = 'A'..='Z';
    let (mut apart, mut same) = (String::new(), String::new());
    for block in &blocks {
        let own = parameters(block);
        let new: BTreeMap<char, char> = own
            .iter()
            .map(|&name| {
                (
                    name,
                    fresh.next().expect("a letter for each type parameter"),
                )
            })
            .collect();
        apart.push_str(&renamed(block, &new));
        let new = own.iter().copied().zip('A'..='Z').collect();
        same.push_str(&renamed(block, &new));
    }
    Some([apart, same])
}

/// The errors of the package in `dir`, as `code file:line:col`.
fn errors(dir: &Path) -> BTreeSet<String> {
    let output = Command::new(pinned_una::una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .args(["--json", "check", "--tier", "0", "."])
        .current_dir(dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let report: Value =
        serde_json::from_str(&stdout).expect("the report of `una check --json` is JSON");
    report["diagnostics"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter(|d| d["severity"] == "error")
        .map(|d| {
            let (code, at) = (d["code"].as_str().unwrap(), &d["primary"]);
            let start = &at["start"];
            format!("{code} {}:{}:{}", at["file"], start["line"], start["col"])
        })
        .collect()
}

/// Copies the package `from` to `to`.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.file_name().unwrap() == ".una" {
            continue;
        }
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn the_names_of_type_parameters_change_no_answer_of_the_timing_cases() {
    let security = hermetic::repository().join("tests/conformance/security");
    let base = std::env::temp_dir().join(format!("una-parameter-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    hermetic::seal(&base);
    let mut names: Vec<String> = std::fs::read_dir(&security)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| FAMILIES.iter().any(|family| name.starts_with(family)))
        .collect();
    names.sort();
    let (mut cases, mut refused) = (0, 0);
    let mut changed = Vec::new();
    for name in names {
        let src = security.join(&name).join("src");
        let Ok(entries) = std::fs::read_dir(&src) else {
            continue;
        };
        let forms: Vec<(std::ffi::OsString, [String; 2])> = entries
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.path().extension().is_some_and(|e| e == "una"))
            .filter_map(|entry| {
                let text = std::fs::read_to_string(entry.path()).unwrap();
                Some((entry.file_name(), renamings(&text)?))
            })
            .collect();
        if forms.is_empty() {
            continue;
        }
        cases += 1;
        let dir = base.join(&name);
        copy(&security.join(&name), &dir);
        let written = errors(&dir);
        refused += usize::from(!written.is_empty());
        for (form, what) in ["names apart", "equal names"].into_iter().enumerate() {
            for (file, texts) in &forms {
                std::fs::write(dir.join("src").join(file), &texts[form]).unwrap();
            }
            let found = errors(&dir);
            if found != written {
                changed.push(format!("{name}, {what}: {written:?} became {found:?}"));
            }
        }
    }
    assert!(changed.is_empty(), "{}", changed.join("\n"));
    assert!(
        cases >= 40 && refused >= 15,
        "{cases} cases, {refused} refused"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_renaming_changes_only_the_type_parameters() {
    let text = "-- T\npub near[T: Eq, U](x: T, y: List[U]) -> Text\n=\n  \"T {x}\" -- T\n\nfar[T](x: T) -> Tag = x\n";
    let [apart, same] = renamings(text).unwrap();
    assert_eq!(
        apart,
        "-- T\npub near[A: Eq, B](x: A, y: List[B]) -> Text\n=\n  \"T {x}\" -- T\n\nfar[C](x: C) -> Tag = x\n"
    );
    assert_eq!(
        same,
        "-- T\npub near[A: Eq, B](x: A, y: List[B]) -> Text\n=\n  \"T {x}\" -- T\n\nfar[A](x: A) -> Tag = x\n"
    );
    assert!(renamings("count(n: Int) -> Int = n\n").is_none());
}
