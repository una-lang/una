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
    &["migrate", "--dry-run"],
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
        &["`encoding` must be \"una-smt-1\" or \"una-smt-2\", not \"una-smt-1{}\""],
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

/// The lock of edition 0.3 that `una migrate` carries into `ita.lock`.
const LOCK: &str = "encoding_version = \"una-smt-1\"\nsolver = \"z3\"\nsolver_version = \"5.1.0\"\nlogic = \"QF_UFLIA\"\nstep_budget = 5000000\nrandom_seed = 0\n";

/// `una migrate` refuses a `una.toml` with an unknown key: the refusal names it escaped, for
/// people and under `--json` (a usage error, on stderr, `spec/13 §5`), and writes nothing.
#[test]
fn the_refusal_of_una_migrate_is_escaped() {
    let root = scratch("migrate-refusal");
    std::fs::write(
        root.join("src/main.una"),
        "module main\n\npub main() -> Unit = unit\n",
    )
    .unwrap();
    write(&root, "verification.lock", LOCK);
    write(
        &root,
        "una.toml",
        &format!(
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\"{HOSTILE_TOML}\" = 1\n\n[run]\nentry = \"main\"\n"
        ),
    );
    let package = root.to_str().unwrap();
    for args in [
        &["migrate", "--dry-run"][..],
        &["--json", "migrate", "--dry-run"],
        &["migrate"],
    ] {
        let stderr = human(&root, args, package);
        // Escaped once: `una migrate`'s refusal is cut where it is made (#2627) and escaped at
        // the sink, and escaping twice is escaping once.
        assert!(
            stderr.contains(&format!("unknown key `{ESCAPED}`")) && !stderr.contains(r"\u{5c}"),
            "{args:?}: {stderr}"
        );
    }
    assert!(!root.join("ita.una").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

/// `una migrate` carries `una.toml`'s comments into `ita.una` exactly, and prints them, and
/// those it does not carry, escaped: TOML admits C1 controls, U+202E and U+2028 in a comment.
/// The `--json` document carries them exactly.
#[test]
fn una_migrate_prints_comments_escaped_and_writes_them_exactly() {
    let root = scratch("migrate-comments");
    std::fs::write(
        root.join("src/main.una"),
        "module main\n\npub main() -> Unit = unit\n",
    )
    .unwrap();
    write(&root, "verification.lock", LOCK);
    // A carried comment may hold the C1 CSI, which `ita.una` admits; a direction override,
    // which `ita.una` refuses (#2627), goes in the comment that is not carried.
    let comment = "\u{9b}2J x";
    let trailing = "\u{9b}2J \u{202e} x";
    let toml = format!(
        "# top {comment}\n[package]\n# above name {comment}\nname = \"a\"  # trailing {trailing}\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n[run]\n# entry {comment}\nentry = \"main\"\n"
    );
    write(&root, "una.toml", &toml);
    let package = root.to_str().unwrap();
    let escaped = r"\u{9b}2J x";
    let trailing_escaped = r"\u{9b}2J \u{202e} x";

    let output = una(
        &root,
        &["--color", "never", "migrate", "--dry-run", package],
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(raw(&stdout), [], "{stdout:?}");
    assert!(
        stdout.contains(&format!("-- top {escaped}"))
            && stdout.contains(&format!(
                "not carried: una.toml:4: # trailing {trailing_escaped}"
            )),
        "{stdout}"
    );

    let output = una(&root, &["--json", "migrate", "--dry-run", package]);
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    let ita_una = document["ita_una"].as_str().unwrap();
    assert!(ita_una.contains(&format!("-- top {comment}")), "{ita_una}");
    let not_carried = document["comments_not_carried"].to_string();
    assert!(
        not_carried.contains(&format!("# trailing {trailing}")),
        "{not_carried}"
    );

    let output = una(&root, &["--color", "never", "migrate", package]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert_eq!(raw(&stdout), [], "{stdout:?}");
    let written = std::fs::read_to_string(root.join("ita.una")).unwrap();
    assert!(written.contains(&format!("-- top {comment}")), "{written}");
    std::fs::remove_dir_all(&root).unwrap();
}

/// A comment of `una.toml` that holds a direction override, which `ita.una` refuses, no longer
/// refuses the migration (#2636): it is not carried, the note names its line, escaped, the
/// `ita.una` written parses and holds no U+202E, and a clean comment is still carried.
#[test]
fn una_migrate_leaves_out_a_comment_ita_una_cannot_hold() {
    let root = scratch("migrate-bidi-comment");
    std::fs::write(
        root.join("src/main.una"),
        "module main\n\npub main() -> Unit = unit\n",
    )
    .unwrap();
    write(&root, "verification.lock", LOCK);
    write(
        &root,
        "una.toml",
        "[package]\n# clean note\n# evil \u{202e}gnp.exe\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
    );
    let package = root.to_str().unwrap();
    // The `--json` document lists it too, with its line, as written (#2731 review).
    let output = una(&root, &["--json", "migrate", "--dry-run", package]);
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        document["comments_not_carried"],
        serde_json::json!([{"line": 3, "text": "# evil \u{202e}gnp.exe"}])
    );
    let output = una(&root, &["--color", "never", "migrate", package]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stdout}{stderr}");
    assert_eq!(raw(&stdout), [], "{stdout:?}");
    assert!(
        stdout.contains(r"not carried: una.toml:3: # evil \u{202e}gnp.exe"),
        "{stdout}"
    );
    let written = std::fs::read_to_string(root.join("ita.una")).unwrap();
    assert!(written.contains("-- clean note\n"), "{written}");
    assert!(
        !written.contains('\u{202e}') && !written.contains("evil"),
        "{written}"
    );
    let (_, errors) = una_project::ita::parse_ita_manifest(&written);
    assert!(errors.is_empty(), "{errors:?}");
    let output = una(&root, &["--color", "never", "check", package]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// The escaping changes hidden characters only (#2603): the six characters `\u{1b}` of a key
/// are printed as written, as an escaped ESC is, which human output does not tell apart (it is
/// not reversible); the `--json` document does.
#[test]
fn a_written_escape_in_a_key_is_printed_as_written() {
    let root = scratch("written-escape");
    write(
        &root,
        "una.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\"\\\\u{1b}\" = 1\n",
    );
    let stderr = human(&root, &["check"], root.to_str().unwrap());
    assert!(
        stderr.contains(r"unknown key `\u{1b}` in [package]"),
        "{stderr}"
    );
    let messages = json_messages(&root, root.to_str().unwrap());
    assert!(
        messages.contains(&"unknown key `\\u{1b}` in [package]".to_owned()),
        "{messages:?}"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// The toolchain's own text is printed as written (#2603, review 2): the lexer's advice and
/// its escape errors name `\u{…}`, and a repair shows the text `una fix` writes, escapes and
/// all; only hidden characters are escaped.
#[test]
fn the_toolchains_own_text_is_never_escaped() {
    let root = scratch("own-text");
    write(&root, "ita.una", "ita t\n  version 0.1.0\n  edition 0.5\n");
    std::fs::remove_file(root.join("loose.una")).unwrap();
    std::fs::write(
        root.join("src/main.una"),
        "module main\n\npub g() -> Text = \"x\u{202e}y\"\n\npub h() -> Text = \"\\u1F600\"\n",
    )
    .unwrap();
    let stderr = human(&root, &["check"], root.to_str().unwrap());
    assert!(
        stderr.contains(
            "bidirectional control character U+202E is not allowed; text literals can write it as `\\u{202E}`"
        ) && stderr.contains("`\\u` escape needs braces, as in `\\u{1F600}`"),
        "{stderr}"
    );
    std::fs::write(
        root.join("src/main.una"),
        "module main\n\npub f(x: Int) -> Text\n=\n  \"a\\u{1b}b\"\n",
    )
    .unwrap();
    for args in [&["check"][..], &["fmt", "--check"]] {
        let stderr = human(&root, args, root.to_str().unwrap());
        assert!(
            stderr.contains(r#"to "pub f(x: Int) -> Text = \"a\\u{1b}b\"\n""#),
            "{args:?}: {stderr}"
        );
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// `una migrate` reads `una.toml` as the file on disk (#2737): a byte order mark at its start,
/// or an ill-formed UTF-8 sequence in a comment or in a string value, refuses the migration with
/// U7002 at it, and nothing is written or removed. Decoded, the sequence would be a U+FFFD
/// written into `ita.una` as a real character, a silent change of the value. The same
/// manifest without them migrates.
#[test]
fn una_migrate_refuses_a_una_toml_with_a_byte_order_mark_or_invalid_utf8() {
    let head = b"[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n[run]\nentry = \"main\"\n";
    let cases: [(&str, Vec<u8>, &str); 3] = [
        (
            "bom",
            [b"\xef\xbb\xbf", &head[..]].concat(),
            "una.toml:1:1: byte order mark at the start of una.toml (U7002)",
        ),
        (
            "comment",
            [&head[..], b"# \xff\n"].concat(),
            "una.toml:8:3: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
        (
            "string",
            [&head[..], b"grants = [\"files:d\xff/:read\"]\n"].concat(),
            "una.toml:8:19: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
    ];
    for (name, manifest, listed) in cases {
        let root = scratch(&format!("migrate-encoding-{name}"));
        std::fs::write(
            root.join("src/main.una"),
            "module main\n\npub main() -> Unit = unit\n",
        )
        .unwrap();
        write(&root, "verification.lock", LOCK);
        std::fs::write(root.join("una.toml"), &manifest).unwrap();
        let package = root.to_str().unwrap();
        for args in [
            &["--color", "never", "migrate", package][..],
            &["--color", "never", "migrate", "--dry-run", package],
            &["--json", "migrate", package],
        ] {
            let output = una(&root, args);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{name} {args:?}: {stderr}");
            assert!(
                stderr.contains(&format!("error: {listed}")),
                "{name} {args:?}: {stderr}"
            );
            assert!(!root.join("ita.una").exists(), "{name} {args:?}");
            assert!(!root.join("ita.lock").exists(), "{name} {args:?}");
            assert_eq!(std::fs::read(root.join("una.toml")).unwrap(), manifest);
            assert!(root.join("verification.lock").exists(), "{name} {args:?}");
        }
        // The control: the same manifest without them migrates.
        std::fs::write(root.join("una.toml"), head).unwrap();
        let output = una(&root, &["--color", "never", "migrate", package]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(root.join("ita.una").exists(), "{name}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// `una migrate` reads `verification.lock` as the file on disk too (#2743): a byte order mark
/// at its start, or an ill-formed UTF-8 sequence in a value or in a comment, refuses the
/// migration with U7004 at it, and nothing is written or removed. Decoded, the sequence in
/// `solver_version` would be a U+FFFD pinned in `ita.lock` as the solver's version, a silent
/// change of the value. `una check` reports the same U7004 at the same place. The same lock
/// without them migrates.
#[test]
fn una_migrate_refuses_a_verification_lock_with_a_byte_order_mark_or_invalid_utf8() {
    let manifest = b"[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n[run]\nentry = \"main\"\n";
    let (before, after) = LOCK.split_once("5.1.0\"").unwrap();
    let cases: [(&str, Vec<u8>, &str); 4] = [
        (
            "bom",
            [b"\xef\xbb\xbf", LOCK.as_bytes()].concat(),
            "verification.lock:1:1: byte order mark at the start of verification.lock (U7004)",
        ),
        (
            "solver_version",
            [before.as_bytes(), b"5.1.0\xff\"", after.as_bytes()].concat(),
            "verification.lock:3:24: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
        (
            "comment",
            [LOCK.as_bytes(), b"# \xff\n"].concat(),
            "verification.lock:7:3: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
        (
            "cut off at the end",
            [LOCK.as_bytes(), b"# \xe2\x82"].concat(),
            "verification.lock:7:3: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
    ];
    for (name, lock, listed) in cases {
        let root = scratch(&format!("migrate-lock-encoding-{name}"));
        std::fs::write(
            root.join("src/main.una"),
            "module main\n\npub main() -> Unit = unit\n",
        )
        .unwrap();
        std::fs::write(root.join("una.toml"), manifest).unwrap();
        std::fs::write(root.join("verification.lock"), &lock).unwrap();
        let package = root.to_str().unwrap();
        for args in [
            &["--color", "never", "migrate", package][..],
            &["--color", "never", "migrate", "--dry-run", package],
            &["--json", "migrate", package],
        ] {
            let output = una(&root, args);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{name} {args:?}: {stderr}");
            assert!(
                stderr.contains(&format!("error: {listed}")),
                "{name} {args:?}: {stderr}"
            );
            assert!(!stdout.contains('\u{fffd}'), "{name} {args:?}: {stdout}");
            assert!(!root.join("ita.una").exists(), "{name} {args:?}");
            assert!(!root.join("ita.lock").exists(), "{name} {args:?}");
            assert_eq!(std::fs::read(root.join("una.toml")).unwrap(), manifest);
            assert_eq!(std::fs::read(root.join("verification.lock")).unwrap(), lock);
        }
        // `una check` reads the lock in the same way: the same U7004, message and place.
        let (place, message) = listed.split_once(": ").unwrap();
        let mut at = place.split(':').skip(1).map(|n| n.parse::<u64>().unwrap());
        let (line, col) = (at.next().unwrap(), at.next().unwrap());
        let output = una(&root, &["--json", "check", "--tier", "0", package]);
        assert_eq!(output.status.code(), Some(1), "{name}");
        let document: Value = serde_json::from_slice(&output.stdout).unwrap();
        let diagnostic = &document["diagnostics"][0];
        assert_eq!(diagnostic["code"], "U7004", "{name}: {document}");
        assert_eq!(
            format!("{} (U7004)", diagnostic["message"].as_str().unwrap()),
            message,
            "{name}"
        );
        assert_eq!(diagnostic["primary"]["file"], "verification.lock", "{name}");
        assert_eq!(diagnostic["primary"]["start"]["line"], line, "{name}");
        assert_eq!(diagnostic["primary"]["start"]["col"], col, "{name}");
        // The control: the same package with the lock as written migrates.
        write(&root, "verification.lock", LOCK);
        let output = una(&root, &["--color", "never", "migrate", package]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let pinned = std::fs::read_to_string(root.join("ita.lock")).unwrap();
        assert!(pinned.contains("version \"5.1.0\""), "{name}: {pinned}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
