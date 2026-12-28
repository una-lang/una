//! In a clause, a computed term of a measured type is an `Int` of its unit (`spec/18 §2` rule
//! 4, `spec/25 §6`): the conformance cases `types/units_clause_argument_accepted_0_3` and `_0_6`,
//! which print what their clauses answer, run here in both engines, with the same output and
//! trace, the second in the editions 0.4 and 0.5 too, whose own cases hold no grant and print
//! nothing; `types/units_clause_argument_*` are refused before either engine runs.
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use native_build::{root, runtime, una};

/// The editions with units, as the names of the cases write them.
const EDITIONS: [&str; 4] = ["0_3", "0_4", "0_5", "0_6"];

/// A copy of the conformance case `name`, so that a build leaves nothing beside it.
fn copy(name: &str) -> PathBuf {
    let from = root().join("tests/conformance/types").join(name);
    let to = std::env::temp_dir().join(format!("una-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(to.join("src")).unwrap();
    let files = [
        "una.toml",
        "verification.lock",
        "ita.una",
        "ita.lock",
        "src/width.una",
    ];
    for file in files {
        if from.join(file).exists() {
            std::fs::copy(from.join(file), to.join(file)).unwrap();
        }
    }
    to
}

/// A copy of the case that prints what its clauses answer, in `edition`: the case of edition 0.6,
/// written in the editions 0.4 and 0.5 as well, where a binding is a `let` before 0.5.
fn printing(edition: &str) -> PathBuf {
    if edition == "0_3" {
        return copy("units_clause_argument_accepted_0_3");
    }
    let dir = copy("units_clause_argument_accepted_0_6");
    let rewrite = |file: &str, from: &str, to: &str| {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        assert!(text.contains(from), "{file} has no {from:?}");
        std::fs::write(dir.join(file), text.replace(from, to)).unwrap();
    };
    let version = edition.replace('_', ".");
    rewrite("ita.una", "edition 0.6", &format!("edition {version}"));
    if edition != "0_6" {
        // The lock of an edition up to 0.5 pins the encoding of those editions (ADR 0147).
        rewrite("ita.lock", "una-smt-2", "una-smt-1");
    }
    if edition == "0_4" {
        rewrite("src/width.una", "\n  const ", "\n  let ");
    }
    dir
}

/// What the executable at `path` prints, and its trace.
fn native(dir: &Path, path: &Path) -> (String, Value) {
    let trace = dir.join("trace.json");
    let ran = Command::new(path)
        .current_dir(dir)
        .arg("--trace")
        .arg(&trace)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{ran:?}");
    (
        String::from_utf8(ran.stdout).unwrap(),
        serde_json::from_slice(&std::fs::read(&trace).unwrap()).unwrap(),
    )
}

#[test]
fn a_computed_term_is_an_int_in_both_engines() {
    runtime();
    let lines = ["true true false", "true true false", "-4"];
    for edition in EDITIONS {
        let dir = printing(edition);
        let ran = una(&dir, &["--json", "run", "."]);
        assert!(ran.status.success(), "{edition}: {ran:?}");
        let document: Value = serde_json::from_slice(&ran.stdout).unwrap();
        assert_eq!(document["output"], json!(lines), "{edition}");
        let built = una(&dir, &["build"]);
        assert!(built.status.success(), "{edition}: {built:?}");
        let (printed, traced) = native(&dir, &dir.join("target/una/case"));
        assert_eq!(printed.lines().collect::<Vec<_>>(), lines, "{edition}");
        assert_eq!(traced, document["trace"], "{edition}: trace of the engines");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_computed_term_is_not_an_argument_of_a_fixed_width_parameter() {
    for edition in EDITIONS {
        let dir = copy(&format!("units_clause_argument_{edition}"));
        let checked = una(&dir, &["--json", "check", "."]);
        assert_eq!(checked.status.code(), Some(1), "{edition}: {checked:?}");
        let document: Value = serde_json::from_slice(&checked.stdout).unwrap();
        let codes: Vec<&Value> = document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| &diagnostic["code"])
            .collect();
        assert_eq!(codes, vec!["U2001"; 11], "{edition}");
        // The help names only what works: a module constant, of 0.5 and later, for the two
        // literals that fit, and the parameter for the nine arguments of a predicate.
        let helps: Vec<String> = document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| diagnostic["repairs"][0]["description"].to_string())
            .collect();
        let count = |text: &str| helps.iter().filter(|help| help.contains(text)).count();
        assert_eq!(count("declare the parameter `Int of Cent`"), 9, "{helps:?}");
        let constants = if edition < "0_5" { 0 } else { 2 };
        assert_eq!(
            count("as in `const limit: U8 of Cent = 5`"),
            constants,
            "{helps:?}"
        );
        let built = una(&dir, &["build", "."]);
        assert_eq!(built.status.code(), Some(1), "{edition}: {built:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
