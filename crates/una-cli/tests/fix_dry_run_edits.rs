//! The `edits` of `una fix --json` (`spec/13 §5`, #2625): positions in the original text of each
//! module, composed across every round and the format step, so that applying all the edits of a
//! file to the file as it was, in one pass from the last to the first, gives byte for byte the
//! text that `una fix` writes. The edits of `applied` keep their positions in the text of their
//! round, which, from the second round on, is not the original text: the cases below are those
//! where applying them to the original corrupted a line, as the edition 0.5 move of
//! una-by-example found (#2625). The property also holds over the conformance packages of
//! edition 0.4 moved to edition 0.5, and over the repository's examples.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

fn una_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("fix_dry_run_edits")
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    root
}

/// A package of edition 0.5 under the test's temporary directory, whose modules are `modules`,
/// each a path under `src/` and its text.
fn package(name: &str, modules: &[(&str, &str)]) -> PathBuf {
    let root = scratch(name);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ita.una"),
        format!("ita {name}\n  version 0.1.0\n  edition 0.5\n"),
    )
    .unwrap();
    for (path, text) in modules {
        std::fs::write(root.join("src").join(path), text).unwrap();
    }
    let lock = una_in(&root, &["ita", "lock", "."]);
    assert!(lock.status.success(), "{lock:?}");
    root
}

/// Every file under `dir`, by its path relative to `root`, with its bytes.
fn tree(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            tree(root, &path, out);
        } else {
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            out.insert(name, std::fs::read(&path).unwrap());
        }
    }
}

fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    tree(root, root, &mut out);
    out
}

/// The byte offset in `text` of the position `at` (`{"line","col"}`, 1-based, columns in
/// Unicode scalar values).
fn offset(text: &str, at: &Value) -> usize {
    let line = usize::try_from(at["line"].as_u64().unwrap()).unwrap();
    let col = usize::try_from(at["col"].as_u64().unwrap()).unwrap();
    let start: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    let rest = &text[start..];
    rest.char_indices()
        .map(|(index, _)| start + index)
        .chain(std::iter::once(text.len()))
        .nth(col - 1)
        .unwrap()
}

/// `files` with the `edits` of `document` applied to each file in one pass, from the last edit
/// to the first; an edit must not overlap or touch the next one.
fn apply(document: &Value, files: &BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    let mut by_file: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for edit in document["edits"].as_array().unwrap() {
        by_file
            .entry(edit["file"].as_str().unwrap())
            .or_default()
            .push(edit);
    }
    let mut out = files.clone();
    for (file, edits) in by_file {
        let original = String::from_utf8(files[file].clone()).unwrap();
        let mut text = original.clone();
        let mut previous_start = usize::MAX;
        for edit in edits.into_iter().rev() {
            let (start, end) = (
                offset(&original, &edit["start"]),
                offset(&original, &edit["end"]),
            );
            assert!(
                start <= end && end < previous_start,
                "{file}: edits out of order or touching: {edit}"
            );
            text.replace_range(start..end, edit["replacement"].as_str().unwrap());
            previous_start = start;
        }
        out.insert(file.to_owned(), text.into_bytes());
    }
    out
}

/// Checks the property on the package at `root`: `una fix --dry-run` writes nothing, and its
/// `edits`, applied to the files, give exactly the files that `una fix` then writes. Returns
/// the dry run's document.
fn reproduces(root: &Path, tier: &str) -> Result<Value, String> {
    let before = files(root);
    let output = una_in(root, &["--json", "fix", "--dry-run", "--tier", tier, "."]);
    let document: Value = serde_json::from_slice(&output.stdout).map_err(|error| {
        format!(
            "{}: {error}: {}",
            root.display(),
            String::from_utf8_lossy(&output.stderr)
        )
    })?;
    if files(root) != before {
        return Err(format!("{}: the dry run wrote a file", root.display()));
    }
    let expected = apply(&document, &before);
    una_in(root, &["fix", "--tier", tier, "."]);
    let written = files(root);
    for (file, bytes) in &written {
        if expected.get(file) != Some(bytes) {
            return Err(format!(
                "{}: {file}: the edits give\n{}\nuna fix wrote\n{}",
                root.display(),
                String::from_utf8_lossy(expected.get(file).map_or(&[][..], Vec::as_slice)),
                String::from_utf8_lossy(bytes)
            ));
        }
    }
    Ok(document)
}

/// Each applied edit of `document`: its round, code and `line:col`.
fn applied(document: &Value) -> Vec<(u64, String, String)> {
    document["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| {
            (
                edit["round"].as_u64().unwrap(),
                edit["code"].as_str().unwrap().to_owned(),
                format!("{}:{}", edit["start"]["line"], edit["start"]["col"]),
            )
        })
        .collect()
}

/// Each edit of `document`: its `line:col` start and replacement.
fn edits(document: &Value) -> Vec<(String, String)> {
    document["edits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| {
            (
                format!("{}:{}", edit["start"]["line"], edit["start"]["col"]),
                edit["replacement"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn row(round: u64, code: &str, at: &str) -> (u64, String, String) {
    (round, code.to_owned(), at.to_owned())
}

/// una-by-example 18-tools/steps/04-habits as it was in edition 0.4, moved to edition 0.5: the
/// first round renames `_total` and writes the `if` with blocks, three lines more, so the
/// U7007 rewrite of `let`, which waits until the module parses, is at line 17 of the text of
/// round 2 and at line 15 of the module as written.
const HABITS: &str = "module receipt

--- The total of a line in cents.
line_cents(units: Int, unit_cents: Int) -> Int = units * unit_cents

--- A label for a line: \"bulk\" from 10 units on.
size_label(units: Int) -> Text
=
  if units >= 10 then \"bulk\"
  else \"single\"

pub main() -> Unit
  uses @console: Console[print]
=
  let _total = line_cents(2, unit_cents: 1990)
  @console.print(\"{size_label(2)} {_total}\")
";

#[test]
fn a_rename_then_the_rewrite_of_let_apply_to_the_text_as_written() {
    let root = package("habits", &[("receipt.una", HABITS)]);
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["rounds"], 2);
    assert_eq!(
        applied(&document),
        [
            row(1, "U0101", "9:1"),
            row(1, "U0001", "15:7"),
            row(2, "U7007", "17:3"),
        ]
    );
    // In the text as written, `let` is at 15:3, and each `_total` is its own edit.
    let found = edits(&document);
    assert!(
        found.contains(&("15:3".to_owned(), "const".to_owned())),
        "{found:?}"
    );
    assert!(
        found.contains(&("15:7".to_owned(), "total2".to_owned())),
        "{found:?}"
    );
    assert!(
        found.contains(&("16:36".to_owned(), "total2".to_owned())),
        "{found:?}"
    );
    assert_eq!(found.len(), 4, "{found:?}");
}

/// Three rounds: the rename of a parameter overlaps the rewrite of the `if` that uses it, which
/// waits a round; the rewrite of `let` waits until the module parses, a round more.
const THREE_ROUNDS: &str = "module three

--- A label for a count: \"bulk\" from 10 on.
size(_units: Int) -> Text
=
  if _units >= 10 then \"bulk\"
  else \"single\"

pub label(count: Int) -> Text
=
  let n = count * 2
  size(n)
";

#[test]
fn edits_of_three_rounds_compose_and_overlapping_ones_join() {
    let root = package("three", &[("three.una", THREE_ROUNDS)]);
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["rounds"], 3);
    assert_eq!(
        applied(&document),
        [
            row(1, "U0001", "4:6"),
            row(2, "U0101", "6:1"),
            row(3, "U7007", "13:3"),
        ]
    );
    // The rename and the `if` overlap, so they are one edit of the text as written; the rewrite
    // of `let` lands on line 11, where `let n` is, and not on line 13.
    assert_eq!(
        edits(&document),
        [
            (
                "4:6".to_owned(),
                "units: Int) -> Text\n=\n  if units >= 10\n    \"bulk\"\n  else\n   ".to_owned()
            ),
            ("11:3".to_owned(), "const".to_owned()),
        ]
    );
}

/// The format step composes too, and positions count Unicode scalar values: a module whose
/// layout `una fmt` changes, with text before an edit on its line that is not ASCII.
const FORMAT_AND_TEXT: &str = "module wide

pub greet(name: Text) -> Text
=
  let _greeting = \"olá, ação\"
  let   suffix = \"ç\"
  \"ação {name} {_greeting}{suffix}\"
";

#[test]
fn edits_include_the_format_step_and_count_scalar_values() {
    let root = package("wide", &[("wide.una", FORMAT_AND_TEXT)]);
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["formatted"], serde_json::json!(["src/wide.una"]));
    let found = edits(&document);
    assert!(
        found.contains(&("7:17".to_owned(), "greeting".to_owned())),
        "{found:?}"
    );
}

/// A package whose only diagnostic is U7001: no repair is applied, and the format step's change
/// is the whole of what `una fix` writes, so the dry run lists it, in `edits` and as a
/// `formatted` line (#2625).
const LAYOUT_ONLY: &str = "module layout

pub double(x: Int) -> Int
=
  const y =   x + x
  y
";

#[test]
fn a_package_whose_only_diagnostic_is_u7001_has_its_format_edit_listed() {
    let root = package("layout", &[("layout.una", LAYOUT_ONLY)]);
    let check = una_in(&root, &["--json", "check", "--tier", "0", "."]);
    let checked: Value = serde_json::from_slice(&check.stdout).unwrap();
    let codes: Vec<&str> = checked["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["U7001"]);
    let human = una_in(&root, &["fix", "--dry-run", "--tier", "0", "."]);
    assert_eq!(
        String::from_utf8(human.stdout).unwrap(),
        "formatted src/layout.una\n"
    );
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["applied"], serde_json::json!([]));
    assert_eq!(document["formatted"], serde_json::json!(["src/layout.una"]));
    assert_eq!(edits(&document), [("5:13".to_owned(), String::new())]);
    // What `una fix` wrote checks clean.
    let after = una_in(&root, &["check", "--tier", "0", "."]);
    assert!(after.status.success(), "{after:?}");
}

/// A module with `\r\n` line ends (`core.autocrlf` on Windows): `una fix` writes it whole with
/// `\n` line ends, so its one edit replaces the whole file with exactly those bytes, both when
/// the rounds change it and when only its line ends change (#2625).
#[test]
fn a_file_with_crlf_line_ends_gets_one_edit_of_the_bytes_una_fix_writes() {
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let root = package("crlf_edits", &[("receipt.una", &crlf(HABITS))]);
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["rounds"], 2);
    let found = edits(&document);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "1:1");
    assert!(!found[0].1.contains('\r'), "{found:?}");

    let clean = "module clean\n\npub double(x: Int) -> Int = x + x\n";
    let root = package("crlf_only", &[("clean.una", &crlf(clean))]);
    // #2666: it parses, so the format step writes it, and its `formatted` line lists it.
    let human = una_in(&root, &["fix", "--dry-run", "--tier", "0", "."]);
    assert_eq!(
        String::from_utf8(human.stdout).unwrap(),
        "formatted src/clean.una\n"
    );
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["applied"], serde_json::json!([]));
    assert_eq!(edits(&document), [("1:1".to_owned(), clean.to_owned())]);
    assert_eq!(
        std::fs::read_to_string(root.join("src/clean.una")).unwrap(),
        clean
    );
}

/// #2666: a module with `\r\n` line ends that does not parse has no canonical form, so no
/// `formatted` line names it, but `una fix` still writes it with `\n` line ends (`spec/13 §5`):
/// the human output lists it on a `normalized` line, as the dry run's `edits` hold it.
#[test]
fn a_file_with_crlf_line_ends_that_does_not_parse_is_listed_as_normalized() {
    let broken = "module broken\n\npub half(x: Int) -> Int\n=\n  const y = x / 2\n  y + )\n";
    let root = package(
        "crlf_unparsed",
        &[("broken.una", &broken.replace('\n', "\r\n"))],
    );
    let human = una_in(&root, &["fix", "--dry-run", "--tier", "0", "."]);
    assert_eq!(
        String::from_utf8(human.stdout).unwrap(),
        "normalized src/broken.una: \\r\\n line ends written as \\n\n"
    );
    let document = reproduces(&root, "0").unwrap();
    assert_eq!(document["applied"], serde_json::json!([]));
    assert_eq!(document["formatted"], serde_json::json!([]));
    assert_eq!(edits(&document), [("1:1".to_owned(), broken.to_owned())]);
    assert_eq!(
        std::fs::read_to_string(root.join("src/broken.una")).unwrap(),
        broken
    );
}

/// The repository's conformance packages, of edition 0.4 then moved to edition 0.5 as a
/// package moves (`spec/13 §7`), and its examples as they are; the property test gives every
/// fourth of them `\r\n` line ends.
fn corpus() -> Vec<(PathBuf, bool)> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    let mut walk = vec![repo.join("tests/conformance"), repo.join("examples")];
    while let Some(dir) = walk.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
        entries.sort();
        for path in entries {
            if !path.is_dir() {
                continue;
            }
            let ita = path.join("ita.una");
            let examples = path.starts_with(repo.join("examples"));
            if ita.is_file() || path.join("una.toml").is_file() {
                let edition_0_4 = std::fs::read_to_string(&ita)
                    .is_ok_and(|text| text.lines().any(|line| line == "  edition 0.4"));
                if examples || edition_0_4 {
                    found.push((path, edition_0_4));
                }
            } else {
                walk.push(path);
            }
        }
    }
    found.sort();
    found
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Rewrites every module under `dir` (each `.una` file but `ita.una`) with `\r\n` line ends.
fn to_crlf(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            to_crlf(&path);
        } else if path.extension().is_some_and(|e| e == "una")
            && path.file_name().is_some_and(|n| n != "ita.una")
        {
            let text = std::fs::read(&path).unwrap();
            if let Ok(text) = String::from_utf8(text) {
                std::fs::write(&path, text.replace("\r\n", "\n").replace('\n', "\r\n")).unwrap();
            }
        }
    }
}

#[test]
fn edits_reproduce_una_fix_over_the_repository_s_packages() {
    let corpus = corpus();
    assert!(corpus.len() > 100, "{} packages", corpus.len());
    let work = scratch("corpus");
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (changed, failures) = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let (mut changed, mut failures) = (0, Vec::new());
                    loop {
                        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((package, move_to_0_5)) = corpus.get(index) else {
                            break;
                        };
                        let copy = work.join(index.to_string());
                        copy_dir(package, &copy);
                        if *move_to_0_5 {
                            let ita = copy.join("ita.una");
                            let text = std::fs::read_to_string(&ita).unwrap();
                            std::fs::write(
                                &ita,
                                text.replace("  edition 0.4\n", "  edition 0.5\n"),
                            )
                            .unwrap();
                            una_in(&copy, &["ita", "lock", "."]);
                        }
                        // Every fourth package with `\r\n` line ends in its modules.
                        if index.is_multiple_of(4) {
                            to_crlf(&copy);
                        }
                        match reproduces(&copy, "0") {
                            Ok(document) => {
                                if !document["edits"].as_array().unwrap().is_empty() {
                                    changed += 1;
                                }
                            }
                            Err(error) => {
                                failures.push(format!("{}: {error}", package.display()));
                            }
                        }
                        let _ = std::fs::remove_dir_all(&copy);
                    }
                    (changed, failures)
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .fold((0, Vec::new()), |(c, mut f), (c2, f2)| {
                f.extend(f2);
                (c + c2, f)
            })
    });
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    // Most of these packages have a `let` to rewrite, so the property is exercised.
    assert!(changed > 100, "{changed} packages changed");
}
