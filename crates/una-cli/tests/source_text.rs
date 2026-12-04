//! Text of a package's source never reaches a terminal raw in una's own rendering (#2633, lane
//! S): a test's name, an expectation's line, a value that `una test` shows, a text literal that
//! `una core`, `una obligations`, `una contract` or `una trace` prints, holding a C0 or C1 control, DEL, a
//! direction mark, override or isolate, a line or paragraph separator, a zero-width character,
//! U+FEFF or a tag character, is written as `\u{…}`, once. Every `--json` document writes the
//! non-ASCII ones as `\u` escapes and decodes to the exact text. The program's own output, what
//! `main` prints with `@console.print`, is the program's and is written as it is
//! (`spec/13 §5`).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The hostile text, decoded: a CSI that clears the screen, DEL, the C1 CSI and next line, a
/// right-to-left override and isolate, the line and paragraph separators, a zero-width space,
/// a right-to-left mark, U+FEFF and a tag character (above U+FFFF).
const HOSTILE: &str =
    "\u{1b}[2J\u{7f}\u{9b}\u{85}\u{202e}\u{2067}\u{2028}\u{2029}\u{200b}\u{200f}\u{feff}\u{e0041}";

/// [`HOSTILE`] as a text literal writes it, and as una's human output writes it.
const ESCAPED: &str =
    r"\u{1b}[2J\u{7f}\u{9b}\u{85}\u{202e}\u{2067}\u{2028}\u{2029}\u{200b}\u{200f}\u{feff}\u{e0041}";

/// Characters that a source file may hold raw in a text literal: the C1 CSI, a zero-width
/// space and U+FEFF.
const RAW: &str = "\u{9b}\u{200b}\u{feff}";

fn una(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// A package of edition 0.5 whose names, literals and values hold [`HOSTILE`], in a fresh
/// directory outside the repository.
fn package(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("una-source-text-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("ita.una"),
        "ita t\n  version 0.1.0\n  edition 0.5\n\nrun\n  entry main\n  grants\n    console\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.una"),
        format!(
            "module main\n\n\
             requirement R_1\n  text \"Req {ESCAPED} {RAW} raw\"\n  source policy \"Pol {ESCAPED} {RAW}\"\n  owner team\n  status active\n\n\
             --- A text with every class of hidden character {RAW}.\n\
             pub hostile() -> Text\n  ensures result != \"{ESCAPED}\"\n  derived from R_1\n=\n  \"x{ESCAPED}y\"\n\n\
             pub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(hostile())\n\n\
             test \"passes {ESCAPED}\"\n  do hostile()\n  expect result == \"x{ESCAPED}y\"\n\n\
             test \"fails {ESCAPED}\"\n  do hostile()\n  expect result == \"{RAW}\"\n"
        ),
    )
    .unwrap();
    let locked = una(&root, &["ita", "lock"]);
    assert!(locked.status.success(), "{locked:?}");
    root
}

/// The characters of `text` that a terminal acts on or that reorder what it shows: every
/// control character but the line feed, every format character, and the line and paragraph
/// separators.
fn raw(text: &str) -> Vec<char> {
    text.chars()
        .filter(|&c| c != '\n' && una_diag::text::hidden(c))
        .collect()
}

/// Runs `args` on the package for people, with no colors; asserts that neither output holds a
/// raw hidden character, and returns stdout.
fn human(root: &Path, args: &[&str]) -> String {
    let mut all = vec!["--color", "never"];
    all.extend_from_slice(args);
    let output = una(root, &all);
    let stderr = String::from_utf8(output.stderr).unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(raw(&stderr), [], "{all:?} wrote raw to stderr: {stderr:?}");
    assert_eq!(raw(&stdout), [], "{all:?} wrote raw to stdout: {stdout:?}");
    stdout
}

/// Runs `args` with `--json`; asserts that stdout is one document with no raw hidden character
/// and returns it decoded.
fn json(root: &Path, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let output = una(root, &all);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(raw(&stdout), [], "{all:?} wrote raw to stdout: {stdout:?}");
    serde_json::from_str(&stdout).unwrap_or_else(|error| panic!("{all:?}: {error}: {stdout}"))
}

/// Every string of `value`, keys included.
fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
        Value::Object(fields) => {
            for (key, item) in fields {
                out.push(key.clone());
                strings(item, out);
            }
        }
        _ => {}
    }
}

fn holds(value: &Value, text: &str) -> bool {
    let mut all = Vec::new();
    strings(value, &mut all);
    all.iter().any(|string| string.contains(text))
}

#[test]
fn una_test_escapes_names_expectations_and_values_once() {
    let root = package("test");
    let stdout = human(&root, &["test"]);
    assert!(
        stdout.contains(&format!("test main \"passes {ESCAPED}\" ... ok")),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("test main \"fails {ESCAPED}\" ... FAILED")),
        "{stdout}"
    );
    // The expectation's line, as the source writes it, raw characters escaped.
    assert!(
        stdout.contains(r#"expect result == "\u{9b}\u{200b}\u{feff}""#),
        "{stdout}"
    );
    // The value, quoted with the escapes of `spec/01 §6`, then escaped once: a valid literal.
    assert!(stdout.contains(&format!("\"x{ESCAPED}y\"")), "{stdout}");
    assert!(!stdout.contains(r"\u{5c}"), "escaped twice: {stdout}");

    let document = json(&root, &["test"]);
    assert!(holds(&document, &format!("passes {HOSTILE}")), "{document}");
    assert!(holds(&document, &format!("fails {HOSTILE}")), "{document}");
    assert!(holds(&document, RAW), "{document}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn una_core_obligations_and_contract_escape_text_literals() {
    let root = package("core");
    let core = human(&root, &["core"]);
    assert!(core.contains(&format!("\"x{ESCAPED}y\"")), "{core}");
    assert!(!core.contains(r"\u{5c}"), "escaped twice: {core}");
    let document = json(&root, &["core"]);
    assert!(holds(&document, &format!("x{HOSTILE}y")), "{document}");

    human(&root, &["obligations"]);
    json(&root, &["obligations"]);
    let contract = human(&root, &["contract", "main.hostile"]);
    // The doc comment holds raw characters; the `ensures` line writes escapes, shown as written.
    assert!(
        contract.contains(r"character \u{9b}\u{200b}\u{feff}.") && contract.contains(ESCAPED),
        "{contract}"
    );
    let document = json(&root, &["contract", "main.hostile"]);
    assert!(
        holds(&document, &format!("character {RAW}.")) && holds(&document, ESCAPED),
        "{document}"
    );

    for args in [&["check"][..], &["report"], &["fix", "--dry-run"]] {
        human(&root, args);
        json(&root, args);
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// `una trace` names a requirement whose text and source hold hidden characters, escaped once
/// for people; `--json` carries the text and the source's document exactly, and `source` as the
/// declaration writes it (#2638).
#[test]
fn una_trace_escapes_a_requirements_text_and_source_once() {
    let root = package("trace");
    let stdout = human(&root, &["trace", "R_1"]);
    // Quoted as a literal, then escaped once: the raw characters become `\u{…}`.
    assert!(
        stdout.contains(&format!(
            "  text \"Req {ESCAPED} \\u{{9b}}\\u{{200b}}\\u{{feff}} raw\"\n"
        )),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!(
            "  source policy \"Pol {ESCAPED} \\u{{9b}}\\u{{200b}}\\u{{feff}}\"\n"
        )),
        "{stdout}"
    );
    assert!(stdout.contains("main.hostile\n"), "{stdout}");
    assert!(
        stdout.contains(&format!("ensures result != \"{ESCAPED}\"")),
        "{stdout}"
    );
    assert!(!stdout.contains(r"\u{5c}"), "escaped twice: {stdout}");

    let document = json(&root, &["trace", "R_1"]);
    let requirement = &document["requirement"];
    assert_eq!(
        requirement["text"],
        format!("Req {HOSTILE} {RAW} raw"),
        "{document}"
    );
    assert_eq!(
        requirement["document"],
        format!("Pol {HOSTILE} {RAW}"),
        "{document}"
    );
    // `source` is the rendering: the kind and the document as a text literal.
    let source = requirement["source"].as_str().unwrap();
    assert!(source.starts_with("policy \"Pol \\u{1b}[2J"), "{source:?}");
    assert_eq!(
        document["functions"][0]["function"], "main.hostile",
        "{document}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// The program's own output is the program's: `una run` writes what `main` prints as it is, and
/// its `--json` document carries it exactly.
#[test]
fn a_programs_own_output_is_written_as_it_is() {
    let root = package("run");
    let output = una(&root, &["--color", "never", "run"]);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("x{HOSTILE}y\n")
    );
    let document = json(&root, &["run"]);
    assert!(holds(&document, &format!("x{HOSTILE}y")), "{document}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn json_escapes_every_non_ascii_hidden_character_and_decodes_exactly() {
    let text = format!("a{HOSTILE}\u{e9}\u{1f600}b");
    let document = una_diag::json_text(&serde_json::json!({ "k": text })).unwrap();
    assert!(raw(&document).is_empty(), "{document}");
    assert!(
        document.contains(r"\u009b\u0085\u202e\u2067\u2028\u2029\u200b\u200f\ufeff\udb40\udc41"),
        "{document}"
    );
    // Visible characters stay as they are.
    assert!(document.contains("\u{e9}\u{1f600}b"), "{document}");
    let decoded: Value = serde_json::from_str(&document).unwrap();
    assert_eq!(decoded["k"], text);
    let pretty = una_diag::json_text_pretty(&serde_json::json!({ "k": text })).unwrap();
    let decoded: Value = serde_json::from_str(&pretty).unwrap();
    assert_eq!(decoded["k"], text);
    assert!(raw(&pretty).is_empty(), "{pretty}");
}
