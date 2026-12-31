//! Where the checker reads the labels of a type (`spec/07 §7` rule 2). The compiler makes each
//! such place name its reader (`types/reader.rs`); these tests hold the few forms that a reader
//! does not see to the places listed here, each with its reason. A new place reads through
//! `Checker::labeled`, `Checker::top_of` or `Checker::deep`, or is added here with its reason.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::Path;

/// The code of each file of the types by its name, without comments and without its tests, one
/// space between words and none at a line's break before `.`, so that a chain reads as one.
fn sources() -> BTreeMap<String, String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/types");
    let mut sources = BTreeMap::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        assert!(
            !path.is_dir(),
            "{name}: a directory of types, which this test does not read"
        );
        if path.extension().is_none_or(|e| e != "rs") || name == "sharing_tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        sources.insert(name, code_of(&text));
    }
    assert!(sources.len() > 40, "{}", sources.len());
    sources
}

/// The code of `text`, as [`sources`] keeps it.
fn code_of(text: &str) -> String {
    let text = text.split("\nmod tests {").next().unwrap();
    let code: Vec<&str> = text
        .lines()
        .map(|line| line.split("//").next().unwrap())
        .collect();
    let words: Vec<&str> = code.iter().flat_map(|l| l.split_whitespace()).collect();
    words.join(" ").replace(" .", ".")
}

/// The files that hold `what`, each with how many times, `except` left out.
fn uses(sources: &BTreeMap<String, String>, what: &str, except: &[&str]) -> Vec<(String, usize)> {
    sources
        .iter()
        .filter(|(name, _)| !except.contains(&name.as_str()))
        .map(|(name, code)| (name.clone(), code.matches(what).count()))
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// `files` as [`uses`] gives them.
fn places(files: &[(&str, usize)]) -> Vec<(String, usize)> {
    files
        .iter()
        .map(|(name, count)| ((*name).to_owned(), *count))
        .collect()
}

#[test]
fn each_reader_that_records_no_read_is_named_only_where_it_applies() {
    let sources = sources();
    let own = ["reader.rs"];
    // Elaboration, after its declaration was checked without an error.
    assert_eq!(
        uses(&sources, "LabelReader::Recorded", &own),
        places(&[("elab.rs", 8)])
    );
    // `flow_checked`, whose flow is then kept in `unsettled_flows`.
    assert_eq!(
        uses(&sources, "LabelReader::Again", &own),
        places(&[("flow.rs", 1)])
    );
    // No other name for a reader.
    for alias in ["LabelReader::*", "LabelReader::{", "LabelReader as"] {
        assert_eq!(uses(&sources, alias, &[]), places(&[]), "{alias}");
    }
}

#[test]
fn each_resolution_that_records_no_read_is_used_only_where_its_labels_are_checked_again() {
    let sources = sources();
    // A label read in another way ends the declaration's check with an internal error.
    assert_eq!(
        uses(&sources, "&& vars.misread()", &[]),
        places(&[("check.rs", 1)])
    );
    // The mode has no name outside the module of the variables.
    assert_eq!(uses(&sources, "ReadMode", &["unify.rs"]), places(&[]));
    for (what, files) in [
        // The two types of a flow that `flow_checked` keeps to check again.
        ("resolve_again(", [("flow.rs", 2)]),
        // `labeled_keeping`: a type that keeps its unsolved variables.
        ("resolve_keeping(", [("flow.rs", 1)]),
        // `timing_label`, whose callers record the label again in `settle_timing`.
        ("deferred_deep(", [("timing.rs", 1)]),
        // `settle_flows`, the first step of the declaration's end.
        ("end_reads(", [("flow.rs", 1)]),
    ] {
        assert_eq!(
            uses(&sources, what, &["unify.rs"]),
            places(&files),
            "{what}"
        );
    }
}

#[test]
fn a_label_is_taken_from_a_type_without_a_reader_only_to_be_kept() {
    let sources = sources();
    // `Ty::kept_label`: the declared result's own label (`carried`) and the actual result's
    // (`raise_at`), each put back on the type it was on.
    assert_eq!(
        uses(&sources, "kept_label", &["ty.rs", "unify.rs"]),
        places(&[("summary.rs", 2)])
    );
    // A pattern that binds the label of a type.
    let mut bound = Vec::new();
    for (name, code) in &sources {
        if ["ty.rs", "unify.rs"].contains(&name.as_str()) {
            continue;
        }
        for (at, _) in code.match_indices("Ty::Labeled(") {
            let rest = &code[at + "Ty::Labeled(".len()..];
            let label = rest.split([',', ')']).next().unwrap().trim();
            // `_`, `..`, or a type that is built.
            let is_name = label
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if is_name && label != "_" {
                bound.push(name.as_str());
            }
        }
    }
    assert_eq!(
        bound,
        [
            // `refined_vars_at_base`: the label is put back on the type.
            "call.rs",
            // `dense_in_unit`, `option_in_unit` and `element_in_unit`: the same.
            "dense.rs",
            "dense.rs",
            "dense.rs",
            // `open`: the same; and `strip`, of the initial value's resolved type.
            "edit_labels.rs",
            "edit_labels.rs",
            // `convert`, to Core IR, after the declaration was checked.
            "elab.rs",
            // What an editor shows.
            "hover.rs",
        ]
    );
}

/// The functions of `ty.rs` that give a label and take no reader, each because it reads no
/// type that can hold a variable, or because its caller only keeps the label.
const WITHOUT_READER: [&str; 5] = [
    // `KindLabels`: the labels that the declared fields of a kind write.
    "own",
    "written",
    // The label a binding writes for an operation.
    "given",
    // Of a label.
    "starred",
    // Of a type that is rebuilt with what it holds.
    "kept_label",
];

/// The names of the functions in `code` that give a label and take no reader.
fn without_reader(code: &str) -> Vec<&str> {
    code.split("fn ")
        .skip(1)
        .filter_map(|function| {
            let signature = function.split(['{', ';']).next()?;
            let result = signature.rsplit("-> ").next()?.trim();
            let gives = ["Label", "Option<Label>"].contains(&result);
            (gives && !signature.contains("LabelReader")).then(|| {
                signature
                    .split(['(', '<'])
                    .next()
                    .unwrap_or_default()
                    .trim()
            })
        })
        .collect()
}

#[test]
fn each_function_of_a_type_that_gives_a_label_takes_a_reader() {
    let sources = sources();
    let mut found = without_reader(&sources["ty.rs"]);
    found.sort_unstable();
    let mut expected = WITHOUT_READER;
    expected.sort_unstable();
    assert_eq!(found, expected);
}

/// The functions that compute a label from a type.
const READS: [&str; 7] = [
    "top_label",
    "deep_label",
    "argument_label",
    "computed_label",
    "every_label",
    "compared_label",
    "sent_label",
];

/// The labels that `code` reads from a type resolved without its labels: directly on the result,
/// or on a name that a `let` of the same function gives it.
fn read_without_labels(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for function in code.split("fn ").skip(1) {
        let mut names = Vec::new();
        for statement in function.split("let ").skip(1) {
            let Some((name, value)) = statement.split_once(" = ") else {
                continue;
            };
            let value = value.split(';').next().unwrap();
            if ["resolve_unlabeled(", ".peel("]
                .iter()
                .any(|without| value.contains(without))
            {
                let name = name.trim_start_matches("mut ").split(':').next().unwrap();
                names.push(name.trim().to_owned());
            }
        }
        for read in READS {
            let call = format!(".{read}(");
            for (at, _) in function.match_indices(&call) {
                let before = &function[..at];
                let named = names.iter().any(|name| {
                    before.strip_suffix(name.as_str()).is_some_and(|rest| {
                        !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
                    })
                });
                // The receiver's chain, back to the start of its statement.
                let start = before.rfind([';', '{', '}', '=', ',']).map_or(0, |i| i + 1);
                let chain = &before[start..];
                if named || chain.contains("resolve_unlabeled(") || chain.contains(".peel(") {
                    let name = function.split(['(', '<']).next().unwrap();
                    found.push(format!("{name}: {read}"));
                }
            }
        }
    }
    found
}

#[test]
fn no_label_is_read_from_a_type_resolved_without_its_labels() {
    for (name, code) in &sources() {
        assert_eq!(read_without_labels(code), Vec::<String>::new(), "{name}");
    }
}

/// The functions that read a whole type, at every position that holds data. The others are read of
/// a part of a type too, where its resolution is out of the sight of this test.
const WHOLE: [&str; 2] = ["deep_label", "sent_label"];

/// The labels that `code` reads of a whole type, for the declaration being checked, without
/// resolving the type in the same chain: a solved variable in it would hide its value's labels.
fn read_unresolved(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for function in code.split("fn ").skip(1) {
        for read in WHOLE {
            for (at, call) in function.match_indices(&format!(".{read}(")) {
                let given = function[at + call.len()..].split([';', '{', '}']).next();
                let before = &function[..at];
                let start = before.rfind([';', '{', '}', '=', ',']).map_or(0, |i| i + 1);
                if given.unwrap().contains("vars.reader()")
                    && !before[start..].contains(".labeled(")
                {
                    let name = function.split(['(', '<']).next().unwrap();
                    found.push(format!("{name}: {read}"));
                }
            }
        }
    }
    found
}

#[test]
fn a_whole_type_is_resolved_with_its_labels_where_they_are_read() {
    let sources = sources();
    let mut read = 0;
    for (name, code) in &sources {
        assert_eq!(read_unresolved(code), Vec::<String>::new(), "{name}");
        read += WHOLE
            .iter()
            .map(|what| {
                code.matches(&format!(
                    ".{what}(&self.env.kind_labels, self.vars.reader()"
                ))
                .count()
            })
            .sum::<usize>();
    }
    // `Checker::deep`, at least: the scan reads what it is about.
    assert!(read > 0);
}

#[test]
fn the_scans_find_what_they_look_for() {
    let named = "fn a(&self) { let shape = self.resolve_unlabeled(&ty);\n let l = shape\n .top_label(by); }";
    assert_eq!(read_without_labels(&code_of(named)), ["a: top_label"]);
    let chained = "fn b(&self) { let l = self.vars.peel(&ty).deep_label(kinds, by); }";
    assert_eq!(read_without_labels(&code_of(chained)), ["b: deep_label"]);
    let resolved = "fn c(&self) { let shape = self.labeled(&ty); let l = shape.top_label(by); }";
    assert!(read_without_labels(&code_of(resolved)).is_empty());
    let raw = "fn f(&self) { ty\n .deep_label(&self.env.kind_labels, self.vars.reader()) }";
    assert_eq!(read_unresolved(&code_of(raw)), ["f: deep_label"]);
    let resolved =
        "fn g(&self) { self.labeled(ty)\n .sent_label(true, kinds, self.vars.reader()) }";
    assert!(read_unresolved(&code_of(resolved)).is_empty());
    let giving = "fn d(&self) -> Label { } fn e(&self, by: LabelReader<'_>) -> Label { }";
    assert_eq!(without_reader(giving), ["d"]);
}
