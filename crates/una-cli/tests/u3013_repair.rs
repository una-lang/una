//! The exact repair of U3013 (#2644, `spec/13 §3`): where a nested call cannot fail, runs every
//! time its statement does and nothing before it can have an effect, fail or fault, the first
//! repair's edit binds it with `const` (`let` up to edition 0.4) on a line of its own before
//! the statement. Applying the edits of `authority/u3013_hoist` gives, byte for byte, the
//! reference `runtime/u3013_hoist_fixed`, which the conformance suite runs and `native.rs`
//! runs in both engines; `una fix` gives the same text. Where a condition fails
//! (`authority/u3013_hoist_advice`), U3013 keeps its advice and carries no repair.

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

use pretty_assertions::assert_eq;
use serde_json::Value;

fn conformance(case: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance")
        .join(case)
}

fn una_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .env("NO_COLOR", "1")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// A fresh copy of the package `case` of the conformance suite: its manifest, lock and `src`.
fn copy_case(case: &str, name: &str) -> PathBuf {
    let from = conformance(case);
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("u3013_repair")
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    for file in ["ita.una", "ita.lock"] {
        std::fs::copy(from.join(file), root.join(file)).unwrap();
    }
    for entry in std::fs::read_dir(from.join("src")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), root.join("src").join(entry.file_name())).unwrap();
    }
    root
}

/// The diagnostics of `una --json check --tier 0` in `root`.
fn diagnostics(root: &Path) -> Vec<Value> {
    let output = una_in(root, &["--json", "check", "--tier", "0", "."]);
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    document["diagnostics"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn u3013(root: &Path) -> Vec<Value> {
    diagnostics(root)
        .into_iter()
        .filter(|d| d["code"] == "U3013")
        .collect()
}

/// The byte offset of a 1-based line and column of `text`, the column in characters.
fn offset(text: &str, position: &Value) -> usize {
    let line = position["line"].as_u64().unwrap() as usize;
    let col = position["col"].as_u64().unwrap() as usize;
    let start: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    let rest = &text[start..];
    start
        + rest
            .char_indices()
            .nth(col - 1)
            .map_or(rest.len(), |(i, _)| i)
}

/// `text` without its leading directive lines.
fn body(text: &str) -> String {
    text.split_inclusive('\n')
        .skip_while(|line| line.starts_with("-- "))
        .collect()
}

/// The distinct edits of the first repairs of `found`, as byte ranges of `text` and their
/// replacements, each checked to be exact: no escape, no widening, an edit present.
fn first_edits(found: &[Value], text: &str) -> Vec<(usize, usize, String)> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for diagnostic in found {
        let repair = &diagnostic["repairs"][0];
        let edit = &repair["edit"];
        assert!(edit.is_object(), "no edit: {diagnostic:#?}");
        assert_eq!(repair["escape_cost"], 0, "{diagnostic:#?}");
        assert!(repair.get("widens").is_none(), "{diagnostic:#?}");
        let description = repair["description"].as_str().unwrap();
        assert!(
            description.starts_with("bind ") && description.contains("`const"),
            "{description}"
        );
        let triple = (
            offset(text, &edit["start"]),
            offset(text, &edit["end"]),
            edit["replacement"].as_str().unwrap().to_owned(),
        );
        if !edits.contains(&triple) {
            edits.push(triple);
        }
    }
    edits
}

#[test]
fn the_exact_edits_give_the_reference_source_byte_for_byte() {
    let root = copy_case("authority/u3013_hoist", "edits");
    let path = root.join("src/hoist.una");
    let text = std::fs::read_to_string(&path).unwrap();
    let found = u3013(&root);
    assert_eq!(found.len(), 7, "{found:#?}");
    let mut edits = first_edits(&found, &text);
    // One edit per statement: the two calls of `var count` share theirs.
    assert_eq!(edits.len(), 6, "{edits:#?}");
    edits.sort();
    for pair in edits.windows(2) {
        assert!(pair[0].1 <= pair[1].0, "edits overlap: {pair:#?}");
    }
    let mut fixed = text.clone();
    for (start, end, replacement) in edits.iter().rev() {
        fixed.replace_range(*start..*end, replacement);
    }
    let reference =
        std::fs::read_to_string(conformance("runtime/u3013_hoist_fixed/src/hoist.una")).unwrap();
    assert_eq!(body(&fixed), body(&reference));
    // The fixed package reports nothing: no U3013 left, and no name bound twice (U1002).
    std::fs::write(&path, &fixed).unwrap();
    assert_eq!(diagnostics(&root), Vec::<Value>::new());
}

#[test]
fn una_fix_writes_the_reference_source() {
    let root = copy_case("authority/u3013_hoist", "fix");
    let output = una_in(&root, &["--json", "fix", "--tier", "0", "."]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let fixed = std::fs::read_to_string(root.join("src/hoist.una")).unwrap();
    let reference =
        std::fs::read_to_string(conformance("runtime/u3013_hoist_fixed/src/hoist.una")).unwrap();
    assert_eq!(body(&fixed), body(&reference));
}

#[test]
fn where_a_condition_fails_u3013_keeps_its_advice_and_no_edit() {
    let root = copy_case("authority/u3013_hoist_advice", "advice");
    let found = u3013(&root);
    assert_eq!(found.len(), 13, "{found:#?}");
    for diagnostic in &found {
        assert_eq!(
            diagnostic["repairs"],
            Value::Array(Vec::new()),
            "{diagnostic:#?}"
        );
    }
}

#[test]
fn up_to_edition_0_4_the_edit_binds_with_let() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("u3013_repair")
        .join("edition_0_1");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("una.toml"),
        "[package]\nname = \"c\"\nversion = \"0.1.0\"\nedition = \"0.1\"\n",
    )
    .unwrap();
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../verification.lock"),
        root.join("verification.lock"),
    )
    .unwrap();
    let source = "module m\n\ncapability Clock\n  op now() -> Int\n\npub later() -> Int\n  uses @clock: Clock[now]\n=\n  1 + @clock.now()\n";
    std::fs::write(root.join("src/m.una"), source).unwrap();
    let found = u3013(&root);
    assert_eq!(found.len(), 1, "{found:#?}");
    let repair = &found[0]["repairs"][0];
    assert_eq!(
        repair["description"],
        "bind the call's result with `let` first, on a line of its own before the statement, as `let now = ...`, and use `now` in its place"
    );
    let edit = &repair["edit"];
    let mut fixed = source.to_owned();
    fixed.replace_range(
        offset(source, &edit["start"])..offset(source, &edit["end"]),
        edit["replacement"].as_str().unwrap(),
    );
    assert_eq!(
        fixed,
        "module m\n\ncapability Clock\n  op now() -> Int\n\npub later() -> Int\n  uses @clock: Clock[now]\n=\n  let now = @clock.now()\n  1 + now\n"
    );
    std::fs::write(root.join("src/m.una"), &fixed).unwrap();
    assert_eq!(diagnostics(&root), Vec::<Value>::new());
}

/// Review 7 of #2644: a `[` in a text literal or a comment frees no later name, so the hoisted
/// calls never take the name of the module constant `noted2` and shadow it. The fixed source
/// checks clean and prints what the program means, `Report[112` (`noted(3) * noted(4) + 100`),
/// never `Report[15`.
#[test]
fn a_bracket_in_a_text_or_a_comment_frees_no_later_name() {
    for (name, opener) in [
        ("text", "const banner: Text = \"Report[\"\n"),
        (
            "comment",
            "-- see List[\nconst banner: Text = \"Report[\"\n",
        ),
    ] {
        let root = copy_case("runtime/u3013_hoist_fixed", &format!("bracket_{name}"));
        let path = root.join("src/hoist.una");
        let source = format!(
            "module hoist\n\n--- Prints `value` and gives it back.\nnoted(value: Int) -> Int\n  uses @console: Console\n=\n  @console.print(\"noted {{value}}\")\n  value\n\n{opener}\nconst noted2: Int = 100\n\npub main() -> Unit\n  uses @console: Console\n=\n  var count = noted(3) * noted(4) + noted2\n  @console.print(\"{{banner}}{{count}}\")\n"
        );
        std::fs::write(&path, &source).unwrap();
        let found = u3013(&root);
        assert_eq!(found.len(), 2, "{name}: {found:#?}");
        let edits = first_edits(&found, &source);
        assert_eq!(edits.len(), 1, "{name}: {edits:#?}");
        let mut fixed = source.clone();
        for (start, end, replacement) in edits.iter().rev() {
            fixed.replace_range(*start..*end, replacement);
        }
        assert!(
            fixed.contains("  const noted3 = noted(3)\n  const noted4 = noted(4)\n  var count = noted3 * noted4 + noted2\n"),
            "{name}: {fixed}"
        );
        std::fs::write(&path, &fixed).unwrap();
        assert_eq!(diagnostics(&root), Vec::<Value>::new(), "{name}");
        let output = una_in(&root, &["run", "."]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("Report[112"), "{name}: {output:?}");
    }
}
