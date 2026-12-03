//! The text of a package's files never reaches a terminal raw (#2603, lane S): a key or a value
//! of `una.toml`, `verification.lock`, `ita.una` or `ita.lock` that decodes to ESC, BEL, NUL,
//! a CSI or OSC sequence, a C1 control or a direction override is written as `\u{…}` in every
//! human message, in a package and for a loose file below the manifest, and is shown as U+FFFD
//! in an excerpt; the `--json` document carries the decoded text exactly, escaped once by
//! JSON. A manifest without such characters reads as it did.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The hostile text, decoded: an OSC that sets the window title ended by BEL, a CSI that clears
/// the screen, NUL, the C1 CSI, a right-to-left override, the C1 next line, DEL and a carriage
/// return.
const HOSTILE: &str = "\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\u{7f}\r";

/// [`HOSTILE`] as a TOML basic string writes it.
const HOSTILE_TOML: &str = r"\u001b]0;T\u0007\u001b[2J\u0000\u009b\u202e\u0085\u007f\r";

/// [`HOSTILE`] as a text of `ita.una` and `ita.lock` writes it, but the carriage return,
/// which a text of a project file does not escape.
const HOSTILE_ITA: &str = r"\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\u{7f}";

/// [`HOSTILE`] as a human message writes it.
const ESCAPED: &str = r"\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\u{7f}\u{d}";

/// [`HOSTILE_ITA`] decoded, and as a human message writes it.
const HOSTILE_ITA_DECODED: &str = "\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\u{7f}";
const ESCAPED_ITA: &str = r"\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\u{7f}";

fn una(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// A fresh directory outside the repository, so that no manifest of the checkout lies above it.
fn scratch(name: &str) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("una-manifest-text-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.una"), "module main\n").unwrap();
    std::fs::write(root.join("loose.una"), "module loose\n").unwrap();
    root
}

fn write(root: &Path, name: &str, text: &str) {
    std::fs::write(root.join(name), text).unwrap();
}

/// The characters of `text` that a terminal acts on or that reorder what it shows: every
/// control character but the line feed, every format character, and the line and paragraph
/// separators.
fn raw(text: &str) -> Vec<char> {
    text.chars()
        .filter(|&c| c != '\n' && una_diag::text::hidden(c))
        .collect()
}

/// Runs `args` on `target` for people, with no colors, and asserts that neither output holds a
/// raw hidden character; returns stderr.
fn human(root: &Path, args: &[&str], target: &str) -> String {
    let mut all = vec!["--color", "never"];
    all.extend_from_slice(args);
    all.push(target);
    let output = una(root, &all);
    let stderr = String::from_utf8(output.stderr).unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(raw(&stderr), [], "{all:?} wrote raw to stderr: {stderr:?}");
    assert_eq!(raw(&stdout), [], "{all:?} wrote raw to stdout: {stdout:?}");
    stderr
}

/// The messages of `una check --json` on `target`, which must be one valid document.
fn json_messages(root: &Path, target: &str) -> Vec<String> {
    let output = una(root, &["check", "--json", target]);
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["message"].as_str().unwrap().to_owned())
        .collect()
}

/// The commands that load a package or a loose file and report its manifest's diagnostics.
const COMMANDS: &[&[&str]] = &[
    &["check"],
    &["fmt", "--check"],
    &["core"],
    &["report"],
    &["obligations"],
    &["fix", "--dry-run"],
    &["test"],
    &["run"],
    &["ita", "tree"],
    &["ita", "lock", "--check"],
];

/// Asserts that every command on the package at `root`, and on its loose file when `loose`,
/// writes no raw hidden character, and that `check` names each of `expected` (as `{}` is filled
/// with the escaped text) for people in the package, and for the loose file when `loose`. The
/// refusal of a loose file lists the manifest's own errors only, so `expected` names those.
fn no_raw_text(root: &Path, loose: bool, escaped: &str, expected: &[&str]) {
    let package = root.to_str().unwrap();
    let file = root.join("loose.una");
    let file = file.to_str().unwrap();
    for args in COMMANDS {
        human(root, args, package);
        if loose {
            human(root, args, file);
        }
    }
    let mut targets = vec![package];
    if loose {
        targets.push(file);
    }
    for target in targets {
        let stderr = human(root, &["check"], target);
        for message in expected {
            let message = message.replace("{}", escaped);
            assert!(
                stderr.contains(&message),
                "{target}: `{message}` not in {stderr}"
            );
        }
    }
}

/// `una.toml`: a key, a table name and values with the hostile text, in a package and for a
/// loose file below it; JSON keeps each decoded text exactly.
#[test]
fn una_toml_keys_and_values_are_escaped_for_people_and_exact_in_json() {
    let root = scratch("una-toml");
    write(
        &root,
        "una.toml",
        &format!(
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\"{HOSTILE_TOML}\" = \"{HOSTILE_TOML}\"\n\n[run]\nentry = \"m{HOSTILE_TOML}\"\n\n[\"{HOSTILE_TOML}\"]\nx = 1\n"
        ),
    );
    no_raw_text(
        &root,
        true,
        ESCAPED,
        &[
            "unknown key `{}` in [package]",
            "`m{}` is not a module path",
            "unknown table [{}] in una.toml",
        ],
    );
    let messages = json_messages(&root, root.to_str().unwrap());
    for expected in [
        format!("unknown key `{HOSTILE}` in [package]"),
        format!("`m{HOSTILE}` is not a module path"),
        format!("unknown table [{HOSTILE}] in una.toml"),
    ] {
        assert!(
            messages.contains(&expected),
            "{expected:?} not in {messages:?}"
        );
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// `una.toml`: an edition string with the hostile text.
#[test]
fn a_una_toml_edition_is_escaped_for_people_and_exact_in_json() {
    let root = scratch("una-toml-edition");
    write(
        &root,
        "una.toml",
        &format!("[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3{HOSTILE_TOML}\"\n"),
    );
    no_raw_text(&root, true, ESCAPED, &["edition `0.3{}` is not supported"]);
    let messages = json_messages(&root, root.to_str().unwrap());
    let expected = format!("edition `0.3{HOSTILE}` is not supported");
    assert!(
        messages
            .iter()
            .any(|message| message.starts_with(&expected)),
        "{messages:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// `verification.lock`: a key and a value with the hostile text.
#[test]
fn verification_lock_keys_and_values_are_escaped() {
    let root = scratch("verification-lock");
    write(
        &root,
        "una.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
    );
    write(
        &root,
        "verification.lock",
        &format!("solver = \"z3{HOSTILE_TOML}\"\n\"{HOSTILE_TOML}\" = \"{HOSTILE_TOML}\"\n"),
    );
    no_raw_text(&root, false, ESCAPED, &[]);
    std::fs::remove_dir_all(&root).unwrap();
}

/// `ita.una`: texts of a source, a path need, a grant and the edition with the hostile text,
/// and a name and an edition line with raw control characters, which the lexer reports and
/// the excerpt shows as U+FFFD.
#[test]
fn ita_una_texts_names_and_editions_are_escaped_for_people_and_exact_in_json() {
    let root = scratch("ita-una");
    write(
        &root,
        "ita.una",
        &format!(
            "ita case\n  version 0.1.0\n  edition 0.4\n\nneeds\n  util from path \"deps/{HOSTILE_ITA}\"\n\nrun\n  grants\n    serve \"http://{HOSTILE_ITA}127.0.0.1:8080\"\n"
        ),
    );
    no_raw_text(&root, true, ESCAPED_ITA, &[]);
    let stderr = human(&root, &["check"], root.to_str().unwrap());
    let expected = format!("the path dependency `deps/{ESCAPED_ITA}` cannot be loaded");
    assert!(stderr.contains(&expected), "{stderr}");
    let messages = json_messages(&root, root.to_str().unwrap());
    let expected = format!("the path dependency `deps/{HOSTILE_ITA_DECODED}` cannot be loaded");
    assert!(
        messages
            .iter()
            .any(|message| message.starts_with(&expected)),
        "{messages:?}"
    );

    write(
        &root,
        "ita.una",
        &format!("ita case\n  version 0.1.0\n  edition \"0.4{HOSTILE_ITA}\"\n"),
    );
    no_raw_text(
        &root,
        true,
        ESCAPED_ITA,
        &["expected a version after `edition`"],
    );

    write(
        &root,
        "ita.una",
        &format!("ita ca{HOSTILE}se\n  version 0.1.0\n  edition 0.4{HOSTILE}\n"),
    );
    no_raw_text(&root, true, ESCAPED_ITA, &[]);
    let stderr = human(&root, &["check"], root.to_str().unwrap());
    assert!(stderr.contains("\u{fffd}"), "{stderr}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// `ita.lock`: the solver's texts, a path and a digest with the hostile text.
#[test]
fn ita_lock_texts_are_escaped_for_people_and_exact_in_json() {
    let root = scratch("ita-lock");
    write(
        &root,
        "ita.una",
        "ita case\n  version 0.1.0\n  edition 0.4\n\nneeds\n  util from path \"deps/util\"\n    may Console[print]\n    accept name\n",
    );
    std::fs::create_dir_all(root.join("deps/util/src")).unwrap();
    write(
        &root,
        "deps/util/ita.una",
        "ita util\n  version 0.1.0\n  edition 0.4\n",
    );
    write(&root, "deps/util/src/util.una", "module util\n");
    write(
        &root,
        "ita.lock",
        &format!(
            "lock 1\n\nsolver\n  encoding \"una-smt-1{HOSTILE_ITA}\"\n  name \"z3{HOSTILE_ITA}\"\n  version \"5.1.0\"\n  logic \"QF_UFLIA\"\n  steps 5000000\n  seed 0\n\npackage util 0.1.0\n  from path \"deps/{HOSTILE_ITA}\"\n  digest \"sha256:{HOSTILE_ITA}\"\n"
        ),
    );
    no_raw_text(
        &root,
        false,
        ESCAPED_ITA,
        &["`encoding` must be \"una-smt-1\", not \"una-smt-1{}\""],
    );
    human(&root, &["ita", "verify"], root.to_str().unwrap());
    let messages = json_messages(&root, root.to_str().unwrap());
    let expected = format!("`name` must be \"z3\", not \"z3{HOSTILE_ITA_DECODED}\"");
    assert!(messages.contains(&expected), "{messages:?}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// Source and manifest bytes that are themselves control characters: a module file whose name
/// holds them, and a `una.toml` comment that does, are named escaped and shown as U+FFFD.
#[test]
fn raw_control_characters_in_file_names_and_files_are_never_written_raw() {
    let root = scratch("raw-bytes");
    write(
        &root,
        "una.toml",
        &format!("[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n# {HOSTILE}\n"),
    );
    no_raw_text(&root, true, ESCAPED, &["invalid TOML"]);
    write(
        &root,
        "una.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
    );
    write(
        &root,
        "src/b\u{1b}]0;T\u{7}\u{202e}.una",
        "module b\nbad(\n",
    );
    let stderr = human(&root, &["check"], root.to_str().unwrap());
    assert!(
        stderr.contains(r"`src/b\u{1b}]0;T\u{7}\u{202e}.una` cannot hold a module"),
        "{stderr}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// A manifest whose text has no hidden character reads as it did: its messages are unchanged
/// for people and in JSON.
#[test]
fn a_plain_manifest_reads_as_it_did() {
    let root = scratch("plain");
    write(
        &root,
        "una.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\"caf\u{e9} key\" = 1\n",
    );
    let stderr = human(&root, &["check"], root.to_str().unwrap());
    assert!(
        stderr.contains("[U7002] Error: unknown key `caf\u{e9} key` in [package]")
            && stderr.contains("5 │ \"caf\u{e9} key\" = 1"),
        "{stderr}"
    );
    let loose = human(&root, &["check"], root.join("loose.una").to_str().unwrap());
    assert!(
        loose.contains("5:1: unknown key `caf\u{e9} key` in [package] (U7002)"),
        "{loose}"
    );
    let messages = json_messages(&root, root.to_str().unwrap());
    assert!(
        messages.contains(&"unknown key `caf\u{e9} key` in [package]".to_owned()),
        "{messages:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}
