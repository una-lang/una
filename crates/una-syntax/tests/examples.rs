//! Every example under `examples/` lexes and parses without diagnostics, and its syntax tree
//! matches the reviewed snapshot (M1 acceptance, approved M1 plan §4).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use una_syntax::{Interner, KeywordSet, SourceDb, dump, lex_in, parse};

fn examples_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// Every `.una` file under `examples/` but the `ita.una` manifests (ADR 0122), sorted, with its
/// path relative to `examples/`.
fn example_files() -> Vec<(String, PathBuf)> {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "una")
                && !path.ends_with("ita.una")
            {
                files.push(path);
            }
        }
    }
    let root = examples_root();
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            (relative, path)
        })
        .collect()
}

/// The keywords of the edition of the example package that holds `name`, a path relative to
/// `examples/`: the edition its `ita.una`, or before edition 0.4 its `una.toml`, declares
/// (`spec/13 §7`). A package with neither manifest fails the test.
fn keywords(name: &str) -> KeywordSet {
    let package = name.split('/').next().unwrap_or("");
    let dir = examples_root().join(package);
    let ita = fs::read_to_string(dir.join("ita.una")).ok();
    let toml = fs::read_to_string(dir.join("una.toml")).ok();
    let edition = declared_edition(ita.as_deref(), toml.as_deref());
    assert!(
        edition.is_some(),
        "{package}: no manifest declares its edition"
    );
    keyword_set(&edition.unwrap(), package)
}

/// The keyword set of a declared edition, `0.1` to `0.5`; any other edition fails the test, so
/// an example of a new edition is never read with an older edition's keywords.
fn keyword_set(edition: &str, package: &str) -> KeywordSet {
    match edition {
        "0.1" => KeywordSet::V0_1,
        "0.2" => KeywordSet::V0_2,
        "0.3" => KeywordSet::V0_3,
        "0.4" => KeywordSet::V0_4,
        "0.5" => KeywordSet::V0_5,
        other => {
            let known = false;
            assert!(
                known,
                "{package}: edition {other} has no keyword set in this test"
            );
            KeywordSet::V0_1
        }
    }
}

/// The edition that a manifest declares: the `edition` line of `ita.una` (from edition 0.4,
/// ADR 0122), or `edition = "..."` of `una.toml`; a `una.toml` without one is edition 0.1.
fn declared_edition(ita: Option<&str>, toml: Option<&str>) -> Option<String> {
    if let Some(ita) = ita {
        let edition = ita
            .lines()
            .find_map(|line| line.strip_prefix("  edition "))
            .expect("an `ita.una` declares its edition");
        return Some(edition.trim().to_owned());
    }
    let toml = toml?;
    Some(
        toml.lines()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "edition").then(|| value.trim().trim_matches('"').to_owned())
            })
            .unwrap_or_else(|| "0.1".to_owned()),
    )
}

#[test]
fn every_example_parses_without_diagnostics() {
    let files = example_files();
    assert!(files.len() >= 6, "expected the hello and events examples");
    for (name, path) in files {
        let mut db = SourceDb::new();
        let id = db.add(name.clone(), &fs::read(&path).unwrap());
        let mut interner = Interner::new();
        let lexed = lex_in(db.file(id), id, &mut interner, keywords(&name));
        let parsed = parse(&lexed, id, &interner);
        assert!(lexed.errors.is_empty(), "{name}: {:?}", lexed.errors);
        assert!(parsed.errors.is_empty(), "{name}: {:?}", parsed.errors);
        assert!(parsed.file.module.is_some(), "{name}: no module header");
    }
}

#[test]
fn example_syntax_trees_match_their_snapshots() {
    for (name, path) in example_files() {
        let mut db = SourceDb::new();
        let id = db.add(name.clone(), &fs::read(&path).unwrap());
        let mut interner = Interner::new();
        let lexed = lex_in(db.file(id), id, &mut interner, keywords(&name));
        let parsed = parse(&lexed, id, &interner);
        let snapshot = name.trim_end_matches(".una").replace('/', "__");
        insta::assert_snapshot!(snapshot, dump(&parsed.file, &interner, db.file(id).text()));
    }
}
