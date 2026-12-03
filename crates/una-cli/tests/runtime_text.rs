//! The lines that `una run` and a native executable write on a program's behalf are una's
//! rendering, not the program's output, and hold no raw hidden character in either engine
//! (#2638, lane S, `spec/13 §5`): the line of a started task that ended alone, which names the
//! file of its call (`spec/27 §7`), is written byte for byte alike by both engines, with the
//! file's control and format characters as `\u{…}`, once; the U6001 line of a failed `main`
//! quotes the failure, then escapes it once, in both engines; and the `--trace` file of both
//! engines writes every non-ASCII hidden character of a value as a `\u` escape and decodes to
//! the exact value. What the program prints is still written as it is.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/native_build.rs"]
mod native_build;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use native_build::una;
use serde_json::Value;

/// A module file name that sets the window title (an OSC ended by BEL) and holds the C1 CSI,
/// a right-to-left override and a zero-width space.
const FILE: &str = "m\u{1b}]0;T\u{7}\u{9b}\u{202e}\u{200b}.una";

/// [`FILE`] as una's human output names it.
const FILE_ESCAPED: &str = r"m\u{1b}]0;T\u{7}\u{9b}\u{202e}\u{200b}.una";

/// The hostile text of a value, as a text literal writes it: a CSI that clears the screen, the
/// C1 CSI, a right-to-left override, a line separator and U+FEFF.
const VALUE: &str = r"x\u{1b}[2J\u{9b}\u{202e}\u{2028}\u{feff}y";

/// [`VALUE`] decoded.
const VALUE_DECODED: &str = "x\u{1b}[2J\u{9b}\u{202e}\u{2028}\u{feff}y";

/// The characters of `text` that a terminal acts on or that reorder what it shows: every
/// control character but the line feed, every format character, and the line and paragraph
/// separators.
fn raw(text: &str) -> Vec<char> {
    text.chars()
        .filter(|&c| c != '\n' && una_diag::text::hidden(c))
        .collect()
}

/// A package of edition 0.5 in a fresh directory, with `program` in the file [`FILE`], built
/// natively: the directory and the executable.
fn built(name: &str, program: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("una-runtime-text-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("ita.una"),
        "ita t\n  version 0.1.0\n  edition 0.5\n",
    )
    .unwrap();
    std::fs::write(root.join(FILE), program).unwrap();
    let build = una(&root, &["build", FILE]);
    assert_eq!(build.status.code(), Some(0), "{build:?}");
    assert_eq!(
        raw(&String::from_utf8_lossy(&build.stdout)),
        [],
        "{build:?}"
    );
    let exe = root.join("target/una/m");
    assert!(exe.exists(), "{build:?}");
    (root, exe)
}

/// `una run` of [`FILE`] with the console granted, under virtual time, then `args`.
fn interpreted(root: &Path, args: &[&str]) -> Output {
    let mut all = vec![
        "--color",
        "never",
        "run",
        FILE,
        "--grant",
        "console",
        "--virtual-time",
    ];
    all.extend_from_slice(args);
    una(root, &all)
}

/// The executable with the console granted, under virtual time, then `args`.
fn native(root: &Path, exe: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .args(["--grant", "console", "--virtual-time"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap()
}

/// The line of `stderr` that starts with `prefix`, asserting that stderr holds no raw hidden
/// character.
fn line_of(stderr: &[u8], prefix: &str) -> String {
    let stderr = String::from_utf8(stderr.to_vec()).unwrap();
    assert_eq!(raw(&stderr), [], "raw on stderr: {stderr:?}");
    stderr
        .lines()
        .find(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line {prefix:?} in {stderr:?}"))
        .to_owned()
}

#[test]
fn a_started_task_that_ends_alone_names_its_file_escaped_in_both_engines() {
    let program = "module m\n\ndeep(n: Int) -> Int = if n == 0 then 0 else deep(n - 1) + 1\n\ndive(n: Int) -> Unit\n  uses @console: Console[print]\n=\n  const d = deep(n)\n  @console.print(\"dove {d}\")\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  tasks\n    start dive(100000)\n    start dive(3)\n  @console.print(\"dives done\")\n";
    let (root, exe) = built("alone", program);
    let expected = format!(
        "[U6003] Error: the started task s1.1 ended alone: this call exceeds the maximum call depth of 1000 at {FILE_ESCAPED}:3:45"
    );
    let run = interpreted(&root, &[]);
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "dove 3\ndives done\n");
    let interpreter_line = line_of(&run.stderr, "[U6003]");
    assert_eq!(interpreter_line, expected);
    let executable = native(&root, &exe, &[]);
    assert_eq!(executable.status.code(), Some(0), "{executable:?}");
    assert_eq!(
        String::from_utf8_lossy(&executable.stdout),
        "dove 3\ndives done\n"
    );
    // Parity: the same bytes from both engines.
    assert_eq!(line_of(&executable.stderr, "[U6003]"), interpreter_line);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_failure_of_main_is_quoted_then_escaped_once_in_both_engines() {
    let program = format!(
        "module m\n\npub kind Stop = | Halt(reason: Text)\n\npub main() -> Unit\n  fails Stop\n=\n  fail Halt(reason: \"{VALUE}\")\n"
    );
    let (root, exe) = built("failed", &program);
    // The value reads as a text literal of the failure, escaped once.
    let expected = format!("[U6001] Error: `main` failed with `Halt(reason: \"{VALUE}\")`");
    let run = interpreted(&root, &[]);
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    let interpreter_line = line_of(&run.stderr, "[U6001]");
    assert_eq!(interpreter_line, expected);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(stderr.contains(FILE_ESCAPED), "{stderr}");
    assert!(!stderr.contains(r"\u{5c}"), "escaped twice: {stderr}");
    let executable = native(&root, &exe, &[]);
    assert_eq!(executable.status.code(), Some(1), "{executable:?}");
    assert_eq!(line_of(&executable.stderr, "[U6001]"), interpreter_line);
    let at = line_of(&executable.stderr, "  at ");
    assert_eq!(at, format!("  at {FILE_ESCAPED}:5:5"));
    // `--json` carries the failure exactly.
    let document = una(
        &root,
        &[
            "--json",
            "run",
            FILE,
            "--grant",
            "console",
            "--virtual-time",
        ],
    );
    let stdout = String::from_utf8(document.stdout).unwrap();
    assert_eq!(raw(&stdout), [], "{stdout}");
    let document: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(document["status"], "failed", "{document}");
    let message = document["diagnostics"][0]["message"].as_str().unwrap();
    // Exactly the quoted value: `spec/11 §5` escapes ESC and the override, and keeps the C1
    // CSI, the separator and U+FEFF as characters.
    let quoted = "x\\u{1b}[2J\u{9b}\\u{202e}\u{2028}\u{feff}y";
    assert!(message.contains(quoted), "{message:?}");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_trace_file_of_both_engines_escapes_hidden_characters_and_decodes_exactly() {
    let program = format!(
        "module m\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  @console.print(\"{VALUE}\")\n"
    );
    let (root, exe) = built("trace", &program);
    let mut files = Vec::new();
    for (engine, output, file) in [
        (
            "interpreter",
            interpreted(&root, &["--trace", "i.json"]),
            "i.json",
        ),
        (
            "native",
            native(&root, &exe, &["--trace", "n.json"]),
            "n.json",
        ),
    ] {
        assert_eq!(output.status.code(), Some(0), "{engine}: {output:?}");
        // The program's own output is written as it is.
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{VALUE_DECODED}\n"),
            "{engine}"
        );
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        assert_eq!(raw(&text), [], "{engine}: {text}");
        assert!(
            text.contains(r"[2J\u009b") && text.contains(r"\u2028\ufeffy"),
            "{engine}: {text}"
        );
        let trace: Value = serde_json::from_str(&text).unwrap();
        let args = trace[0]["args"].to_string();
        let decoded: Value = serde_json::from_str(&args).unwrap();
        let shown = decoded
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned();
        // The value in its Una form, as `spec/11 §5` quotes it, decoded exactly: the C1 CSI,
        // the separator and U+FEFF are characters of it.
        assert!(
            shown.contains("\u{9b}") && shown.contains("\u{2028}") && shown.contains("\u{feff}"),
            "{engine}: {shown:?}"
        );
        files.push(text);
    }
    // Parity: the same bytes from both engines.
    assert_eq!(files[0], files[1]);
    std::fs::remove_dir_all(&root).unwrap();
}
