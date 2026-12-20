//! `scripts/changelog-assemble.sh` (#744): a pull request adds one changelog fragment,
//! `changelog.d/<issue>-<slug>.md`, and never edits `## Unreleased`; the release assembles the
//! fragments in a fixed order, under the heading that their `editions:` and `kind:` fields name
//! (ADR 0144 G9, #2888). The repository's own fragments are checked here on every run.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn assemble(args: &[&str], dir: &Path) -> Output {
    Command::new("sh")
        .arg(root().join("scripts/changelog-assemble.sh"))
        .args(args)
        .arg(dir)
        .output()
        .unwrap()
}

/// A failing case: its name, the CHANGELOG.md text and the fragments, as (file, text).
type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

const CHANGELOG: &str = "# Changelog\n\nIntro.\n\n## Unreleased\n\n## v0.3.1\n\n- one\n";

/// A scratch repository root holding CHANGELOG.md and the fragments `files`, written in the
/// order given.
fn scratch(name: &str, changelog: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("changelog.d")).unwrap();
    std::fs::write(dir.join("CHANGELOG.md"), changelog).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join("changelog.d").join(file), text).unwrap();
    }
    dir
}

#[test]
fn the_repository_s_fragments_are_in_shape_and_unreleased_is_empty() {
    let output = assemble(&["--check"], &root());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn fragments_are_assembled_by_issue_number_then_name_and_removed() {
    let fragments = [
        (
            "100-last.md",
            "- **Last** (#100). d\neditions: none\nkind: none\n",
        ),
        (
            "9-b-second.md",
            "- **Second** (#9, `spec/01`). b\neditions: none\nkind: none\n",
        ),
        (
            "10-third.md",
            "- **Third** (#10). c\neditions: none\nkind: none\n",
        ),
        (
            "9-a-first.md",
            "- **First** (#9). a\neditions: none\nkind: none\n",
        ),
    ];
    let expected = "# Changelog\n\nIntro.\n\n## Unreleased\n\n### Other changes\n\n- **First** (#9). a\n- **Second** (#9, `spec/01`). b\n- **Third** (#10). c\n- **Last** (#100). d\n\n## v0.3.1\n\n- one\n";
    let one = scratch("changelog-one", CHANGELOG, &fragments);
    let output = assemble(&[], &one);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(one.join("CHANGELOG.md")).unwrap(),
        expected
    );
    assert_eq!(
        std::fs::read_dir(one.join("changelog.d")).unwrap().count(),
        0
    );
    // The same fragments written in another order give the same bytes.
    let mut reversed = fragments;
    reversed.reverse();
    let two = scratch("changelog-two", CHANGELOG, &reversed);
    assert!(assemble(&[], &two).status.success());
    assert_eq!(
        std::fs::read_to_string(two.join("CHANGELOG.md")).unwrap(),
        expected
    );
    let _ = std::fs::remove_dir_all(&one);
    let _ = std::fs::remove_dir_all(&two);
}

/// ADR 0144 G9: the release's assembly places each fragment under the heading its fields name,
/// once under each edition it names; editions `0.1` and `0.2` share the stable heading; a
/// fragment with `editions: none` goes under "Other changes"; a heading with no bullet is not
/// written, and the fields themselves never reach `CHANGELOG.md`.
#[test]
fn fragments_are_assembled_under_the_headings_their_fields_name() {
    let fragments = [
        (
            "9-a.md",
            "- **A** (#9). a\neditions: 0.4, 0.5\nkind: stricter\n",
        ),
        ("10-b.md", "- **B** (#10). b\neditions: none\nkind: none\n"),
        (
            "3-c.md",
            "- **C** (#3). c\neditions: 0.2, 0.5\nkind: security fix, stricter\n",
        ),
        (
            "4-d.md",
            "- **D** (#4). d\neditions: 0.3\nkind: report or Core export\n",
        ),
    ];
    let dir = scratch("changelog-fields", CHANGELOG, &fragments);
    let output = assemble(&[], &dir);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(),
        "# Changelog\n\nIntro.\n\n## Unreleased\n\n\
         ### Stable editions `0.1` and `0.2`: changes that may need edits\n\n- **C** (#3). c\n\n\
         ### Edition `0.3` preview: changes that may need edits\n\n- **D** (#4). d\n\n\
         ### Edition `0.4` preview: changes that may need edits\n\n- **A** (#9). a\n\n\
         ### Edition `0.5` preview: changes that may need edits\n\n- **C** (#3). c\n- **A** (#9). a\n\n\
         ### Other changes\n\n- **B** (#10). b\n\n## v0.3.1\n\n- one\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_fragment_out_of_shape_or_an_edited_unreleased_section_fails() {
    let cases: [Case<'_>; 14] = [
        (
            "four lines",
            CHANGELOG,
            &[(
                "5-x.md",
                "- **X** (#5). a\n- **Y** (#5). b\neditions: none\nkind: none\n",
            )],
        ),
        (
            "not a bullet",
            CHANGELOG,
            &[("5-x.md", "Just text (#5).\neditions: none\nkind: none\n")],
        ),
        (
            "another issue",
            CHANGELOG,
            &[("5-x.md", "- **X** (#6). a\neditions: none\nkind: none\n")],
        ),
        (
            "no newline",
            CHANGELOG,
            &[("5-x.md", "- **X** (#5). a\neditions: none\nkind: none")],
        ),
        (
            "a bad name",
            CHANGELOG,
            &[("x-5.md", "- **X** (#5). a\neditions: none\nkind: none\n")],
        ),
        (
            "an edited section",
            "# Changelog\n\n## Unreleased\n\n- **Direct** (#7). a\n\n## v0.3.1\n\n- one\n",
            &[],
        ),
        // ADR 0144 G9: the two fields, each in shape.
        ("no fields", CHANGELOG, &[("5-x.md", "- **X** (#5). a\n")]),
        (
            "no kind",
            CHANGELOG,
            &[("5-x.md", "- **X** (#5). a\neditions: 0.4\n")],
        ),
        (
            "the fields swapped",
            CHANGELOG,
            &[("5-x.md", "- **X** (#5). a\nkind: none\neditions: none\n")],
        ),
        (
            "an edition with kind: none",
            CHANGELOG,
            &[("5-x.md", "- **X** (#5). a\neditions: 0.4\nkind: none\n")],
        ),
        (
            "a kind with editions: none",
            CHANGELOG,
            &[(
                "5-x.md",
                "- **X** (#5). a\neditions: none\nkind: stricter\n",
            )],
        ),
        (
            "an unknown kind",
            CHANGELOG,
            &[("5-x.md", "- **X** (#5). a\neditions: 0.4\nkind: strict\n")],
        ),
        (
            "editions out of order",
            CHANGELOG,
            &[(
                "5-x.md",
                "- **X** (#5). a\neditions: 0.5, 0.4\nkind: stricter\n",
            )],
        ),
        (
            "an edition out of shape",
            CHANGELOG,
            &[(
                "5-x.md",
                "- **X** (#5). a\neditions: 0.4,0.5\nkind: stricter\n",
            )],
        ),
    ];
    for (case, changelog, files) in cases {
        let dir = scratch("changelog-bad", changelog, files);
        let before = std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap();
        let output = assemble(&[], &dir);
        assert_eq!(output.status.code(), Some(1), "{case}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("changelog: FAIL"),
            "{case}"
        );
        // Nothing is changed when a check fails.
        assert_eq!(
            std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap(),
            before,
            "{case}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
