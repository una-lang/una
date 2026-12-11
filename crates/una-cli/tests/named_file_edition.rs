//! A file named to `una fmt` or `una check` takes the edition of the package that holds it
//! (#1175): the nearest `ita.una` or `una.toml` above the file gives the edition, and nothing
//! else; a file with no manifest above it keeps edition 0.1 (ADR 0021).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/hermetic.rs"]
mod hermetic;
#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The module in its canonical form of edition 0.4: the long header wraps (ADR 0125).
const WRAPPED: &str = "module s\n\npub kind Pair[A, B]\n  left: A\n  right: B\n\npub tagged[T: Eq, U](first_value: T, second_value: T, tag: U) -> Pair[List[U],\n  Int\n] = Pair(left: if first_value == second_value then [tag] else [], right: 1)\n";

/// The part of the same declaration that editions 0.1 to 0.3 write on one line.
const JOINED_HEADER: &str = "-> Pair[List[U], Int] = Pair(";

/// A module in edition 0.1's own syntax whose long call is wrapped, which is not edition 0.1's
/// canonical form: edition 0.1 keeps a call on one line.
const WRAPPED_0_1: &str = "module s\n\npub add_three(first: Int, second: Int, third: Int) -> Int = first + second + third\n\npub total() -> Int = add_three(100000000000000000,\n  200000000000000000,\n  300000000000000000\n)\n";

/// The call of `WRAPPED_0_1` as edition 0.1 writes it, on one line.
const JOINED_CALL_0_1: &str =
    "add_three(100000000000000000, 200000000000000000, 300000000000000000)";

fn una(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una_with_runtime())
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env_remove("UNA_PROOF_KEY")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

/// A fresh directory in the system's temporary directory, outside the repository, so that no
/// manifest of the repository or its worktrees lies above it.
fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("una-named-file-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    root
}

fn codes(output: &Output) -> Vec<String> {
    let document: Value = serde_json::from_slice(&output.stdout).unwrap();
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["code"].as_str().unwrap().to_owned())
        .collect()
}

fn text_of(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_file_named_inside_an_edition_0_4_package_is_canonical_in_that_edition() {
    let root = scratch("named-file-0-4");
    std::fs::write(
        root.join("ita.una"),
        "ita s\n  version 0.1.0\n  edition 0.4\n",
    )
    .unwrap();
    let file = root.join("src/s.una");
    std::fs::write(&file, WRAPPED).unwrap();
    let file_arg = file.to_str().unwrap();

    let check = una(&root, &["fmt", "--check", "--json", file_arg]);
    assert_eq!(check.status.code(), Some(0), "{}", codes(&check).join(","));
    assert!(!codes(&check).contains(&"U7001".to_owned()));
    let checked = una(&root, &["check", "--json", file_arg]);
    assert!(
        !codes(&checked).contains(&"U7001".to_owned()),
        "{:?}",
        codes(&checked)
    );
    // The relative spelling reads the same manifest.
    let relative = una(&root, &["fmt", "--check", "src/s.una"]);
    assert_eq!(relative.status.code(), Some(0));

    let fmt = una(&root, &["fmt", file_arg]);
    assert_eq!(fmt.status.code(), Some(0));
    assert_eq!(text_of(&file), WRAPPED, "una fmt left the file unchanged");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_file_named_inside_an_edition_0_3_package_still_uses_edition_0_3() {
    let root = scratch("named-file-0-3");
    std::fs::write(
        root.join("una.toml"),
        "[package]\nname = \"s\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
    )
    .unwrap();
    let file = root.join("src/s.una");
    std::fs::write(&file, WRAPPED).unwrap();
    let file_arg = file.to_str().unwrap();

    // Edition 0.3 never wraps, so the wrapped layout is not canonical there.
    let check = una(&root, &["fmt", "--check", "--json", file_arg]);
    assert_eq!(check.status.code(), Some(1));
    assert_eq!(codes(&check), ["U7001"]);
    let fmt = una(&root, &["fmt", file_arg]);
    assert_eq!(fmt.status.code(), Some(0));
    assert!(text_of(&file).contains(JOINED_HEADER), "{}", text_of(&file));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_loose_file_with_no_manifest_above_it_stays_in_edition_0_1() {
    let root = scratch("named-file-loose");
    let file = root.join("s.una");
    std::fs::write(&file, WRAPPED_0_1).unwrap();
    // This test is about the absence of a manifest, which no test can create: it says so when
    // one lies above the temporary directory rather than fail on its edition (#1560).
    let above = hermetic::manifest_above(&file);
    assert!(
        above.is_none(),
        "{} lies above the temporary directory, so no file there is without a manifest above it; remove it or set TMPDIR elsewhere",
        above.unwrap_or_default().display()
    );
    let file_arg = file.to_str().unwrap();

    let check = una(&root, &["fmt", "--check", "--json", file_arg]);
    assert_eq!(check.status.code(), Some(1));
    assert_eq!(codes(&check), ["U7001"]);
    let fmt = una(&root, &["fmt", file_arg]);
    assert_eq!(fmt.status.code(), Some(0));
    assert!(
        text_of(&file).contains(JOINED_CALL_0_1),
        "{}",
        text_of(&file)
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// The manifests that do not read without errors (#2535), each with its file name and the
/// code and message of its first error.
const INVALID_MANIFESTS: [(&str, &str, &str, &str); 3] = [
    (
        "ita.una",
        "ita s\n  version 0.1.0\n  edition 0.4\n  )\n",
        "U7008",
        "4:3: unmatched `)`",
    ),
    (
        "ita.una",
        "ita s\n  version 0.1.0\n",
        "U7008",
        "1:1: the head has no `edition` line",
    ),
    (
        "una.toml",
        "this is [not toml\n",
        "U7002",
        "1:6: invalid TOML: key with no value, expected `=`",
    ),
];

/// A module that no edition writes in canonical form.
const UNFORMATTED: &str = "module s\n\npub f()   ->   Int = 1\n";

/// What `una fmt` makes of [`UNFORMATTED`] in every edition.
const FORMATTED: &str = "module s\n\npub f() -> Int = 1\n";

/// An `ita.una` with an error, or with no `edition` line, or a `una.toml` that is not TOML,
/// chooses no edition for a loose file below it, and the default edition is not assumed either
/// (#2535): every command that loads the file refuses it, as a usage error naming the
/// manifest and its own diagnostics, and none writes it. The same file below a valid manifest
/// takes its edition.
#[test]
fn a_loose_file_below_a_manifest_with_errors_is_refused_and_never_written() {
    for (index, (name, manifest, code, first)) in INVALID_MANIFESTS.iter().enumerate() {
        let root = scratch(&format!("invalid-manifest-{index}"));
        std::fs::write(root.join(name), manifest).unwrap();
        let file = root.join("src/s.una");
        std::fs::write(&file, WRAPPED).unwrap();
        let file_arg = file.to_str().unwrap();
        for args in [
            &["check", file_arg][..],
            &["check", "--json", file_arg],
            &["fmt", "--check", file_arg],
            &["fmt", file_arg],
            &["fix", file_arg],
            &["test", file_arg],
            &["run", file_arg],
            &["core", file_arg],
        ] {
            let output = una(&root, args);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{args:?} {name}: {stderr}");
            assert!(
                stderr.contains(&format!("{}`", root.join(name).display()))
                    && stderr.contains("it is a manifest with errors")
                    && stderr.contains("the default edition is not assumed")
                    && stderr.contains(&format!("{first} ({code})")),
                "{args:?} {name}: {stderr}"
            );
            assert_eq!(text_of(&file), WRAPPED, "{args:?} wrote the file");
        }
        // The control: below a valid manifest of edition 0.4 the same file is canonical.
        std::fs::remove_file(root.join(name)).unwrap();
        std::fs::write(
            root.join("ita.una"),
            "ita s\n  version 0.1.0\n  edition 0.4\n",
        )
        .unwrap();
        let check = una(&root, &["fmt", "--check", "--json", file_arg]);
        assert_eq!(check.status.code(), Some(0), "{}", codes(&check).join(","));
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// A package whose own manifest has errors has them reported by `una fmt` and `una fix`,
/// which take no edition from it and write no module (#2535). A valid manifest whose package
/// has no lock still formats: only the manifest's own errors stop the rewrite.
#[test]
fn a_package_whose_manifest_has_errors_is_neither_formatted_nor_fixed() {
    for (index, (name, manifest, code, _)) in INVALID_MANIFESTS.iter().enumerate() {
        let root = scratch(&format!("invalid-package-{index}"));
        std::fs::write(root.join(name), manifest).unwrap();
        let file = root.join("src/s.una");
        std::fs::write(&file, UNFORMATTED).unwrap();
        let dir = root.to_str().unwrap();

        let check = una(&root, &["fmt", "--check", "--json", dir]);
        assert_eq!(check.status.code(), Some(1), "{name}");
        assert!(
            codes(&check).iter().all(|found| found == code) && !codes(&check).is_empty(),
            "{name}: {:?}",
            codes(&check)
        );
        let fmt = una(&root, &["fmt", "--json", dir]);
        assert_eq!(fmt.status.code(), Some(1), "{name}");
        assert!(codes(&fmt).contains(&(*code).to_owned()), "{name}");
        assert_eq!(text_of(&file), UNFORMATTED, "una fmt wrote the module");

        let fix = una(&root, &["fix", "--json", dir]);
        assert_eq!(fix.status.code(), Some(1), "{name}");
        let document: Value = serde_json::from_slice(&fix.stdout).unwrap();
        assert_eq!(document["schema"], "una.fix/1");
        assert_eq!(document["rounds"], 0);
        assert_eq!(document["applied"], Value::Array(Vec::new()));
        assert_eq!(document["formatted"], Value::Array(Vec::new()));
        let fixed: Vec<&str> = document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| diagnostic["code"].as_str().unwrap())
            .collect();
        assert!(
            !fixed.is_empty() && fixed.iter().all(|found| found == code),
            "{name}: {fixed:?}"
        );
        let fix = una(&root, &["fix", dir]);
        assert_eq!(fix.status.code(), Some(1), "{name}");
        assert_eq!(text_of(&file), UNFORMATTED, "una fix wrote the module");

        // The control: with a valid manifest, and still no lock, the module is formatted.
        std::fs::remove_file(root.join(name)).unwrap();
        std::fs::write(
            root.join("ita.una"),
            "ita s\n  version 0.1.0\n  edition 0.4\n",
        )
        .unwrap();
        let fmt = una(&root, &["fmt", dir]);
        assert_eq!(fmt.status.code(), Some(0), "{name}");
        assert_eq!(text_of(&file), FORMATTED);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// A valid `una.toml` of edition 0.3.
const TOML_0_3: &[u8] = b"[package]\nname = \"s\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n";

/// A `una.toml` is a TOML document, which is valid UTF-8, and it holds no byte order mark, as
/// `ita.una` holds none (`spec/13 §7`, `spec/30 §1` rule 1, #2604): an ill-formed UTF-8
/// sequence, in a comment or in a string, or a byte order mark at its start, is U7002 where it
/// is. A loose file below such a manifest is refused, as below any manifest with errors
/// (#2535), and a package with it reports U7002; the same manifest without them gives its
/// edition.
#[test]
fn a_una_toml_with_invalid_utf8_or_a_byte_order_mark_is_invalid_in_both_modes() {
    let in_comment = [TOML_0_3, b"# \xff\n"].concat();
    let in_string =
        b"[package]\nname = \"s\xff\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n".to_vec();
    let with_bom = [b"\xef\xbb\xbf", TOML_0_3].concat();
    let cases: [(&str, &[u8], &str); 3] = [
        (
            "comment",
            &in_comment,
            "5:3: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
        (
            "string",
            &in_string,
            "2:10: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
        (
            "bom",
            &with_bom,
            "1:1: byte order mark at the start of una.toml (U7002)",
        ),
    ];
    for (name, manifest, listed) in cases {
        let root = scratch(&format!("toml-encoding-{name}"));
        std::fs::write(root.join("una.toml"), manifest).unwrap();
        let file = root.join("src/s.una");
        std::fs::write(&file, FORMATTED).unwrap();
        let file_arg = file.to_str().unwrap();
        // Loose-file mode: the manifest chooses no edition, and none is assumed.
        for args in [&["check", file_arg][..], &["fmt", "--check", file_arg]] {
            let output = una(&root, args);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{args:?} {name}: {stderr}");
            assert!(
                stderr.contains(&format!("{}`", root.join("una.toml").display()))
                    && stderr.contains("it is a manifest with errors")
                    && stderr.contains(listed),
                "{args:?} {name}: {stderr}"
            );
        }
        // Package mode: U7002 at the sequence or the mark.
        let check = una(&root, &["check", "--json", root.to_str().unwrap()]);
        assert_eq!(check.status.code(), Some(1), "{name}");
        let found = codes(&check);
        assert!(found.contains(&"U7002".to_owned()), "{name}: {found:?}");
        let fmt = una(&root, &["fmt", "--check", "--json", root.to_str().unwrap()]);
        assert_eq!(fmt.status.code(), Some(1), "{name}");
        assert_eq!(codes(&fmt), ["U7002"], "{name}");
        // The control: the same manifest without them gives its edition, in both modes.
        std::fs::write(root.join("una.toml"), TOML_0_3).unwrap();
        let output = una(&root, &["check", file_arg]);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let check = una(&root, &["check", "--json", root.to_str().unwrap()]);
        assert!(
            !codes(&check).contains(&"U7002".to_owned()),
            "{name}: {:?}",
            codes(&check)
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// A program that only edition 0.5 accepts (`const`, `spec/01 §5`), and whose `main` needs the
/// console.
const HELLO_0_5: &str = "module hello\n\npub main() -> Unit\n  uses @console: Console[print]\n=\n  const greeting = \"Hello, Una\"\n  @console.print(greeting)\n";

/// A loose file takes only the edition from the manifest above it (`spec/30 §1` rule 4, #2506):
/// below an `ita.una` of edition 0.5 that grants `console`, the file is read in edition 0.5,
/// but `una run` of it gets no grant from that manifest, so `main`'s `uses` is U3012 until a
/// `--grant` flag gives it. The control: below an `ita.una` of edition 0.4, `const` is no
/// keyword and the same file is refused (U0101).
#[test]
fn a_loose_file_takes_the_edition_and_no_grant_from_the_manifest_above_it() {
    let root = scratch("named-file-0-5-grants");
    std::fs::write(
        root.join("ita.una"),
        "ita s\n  version 0.1.0\n  edition 0.5\n\nrun\n  grants\n    console\n",
    )
    .unwrap();
    let file = root.join("src/hello.una");
    std::fs::write(&file, HELLO_0_5).unwrap();
    let file_arg = file.to_str().unwrap();

    // Must fail: the manifest's `console` grant does not reach the loose file.
    let ungranted = una(&root, &["--json", "run", file_arg]);
    assert_eq!(ungranted.status.code(), Some(1));
    assert_eq!(codes(&ungranted), ["U3012"]);

    // The accepted twin: the flag grants it, and edition 0.5's `const` is read.
    let granted = una(&root, &["run", file_arg, "--grant", "console"]);
    assert_eq!(
        granted.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&granted.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&granted.stdout), "Hello, Una\n");

    // The control: in edition 0.4 the same file does not parse.
    std::fs::write(
        root.join("ita.una"),
        "ita s\n  version 0.1.0\n  edition 0.4\n\nrun\n  grants\n    console\n",
    )
    .unwrap();
    let earlier = una(&root, &["check", "--json", file_arg]);
    assert_eq!(earlier.status.code(), Some(1));
    assert!(
        codes(&earlier).contains(&"U0101".to_owned()),
        "{:?}",
        codes(&earlier)
    );
    std::fs::remove_dir_all(&root).unwrap();
}
