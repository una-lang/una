//! ADR 0020, amendment of 2026-12-04 (#2658), end to end: in editions 0.3 to 0.5 a constructor
//! out of order is U7001 whatever comments its line holds, and whatever package its kind comes
//! from; the message names the order; `una fix` applies the U7001 edit, after which the package
//! checks clean and a second `una fix` changes nothing; `una fmt` writes the same text. Editions
//! 0.1 and 0.2 keep rule 6 as it was.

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

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The kinds every module below declares.
const KINDS: &str = "module m\n\npub kind Point\n  x: Int\n  y: Int\n\npub kind Shape = Dot(at: Point, size: Int) | Blank\n\n";

/// Each placement of item 3: the declaration as written, and as `una fix` and `una fmt` write
/// it.
const PLACEMENTS: [(&str, &str, &str); 9] = [
    (
        "inline",
        "pub p() -> Point = Point(y: 2, -- a comment\n  x: 1)\n",
        "pub p() -> Point = Point(\n  x: 1,\n  y: 2 -- a comment\n  )\n",
    ),
    (
        "after-opener",
        "pub p() -> Point = Point( -- c\n  y: 2,\n  x: 1)\n",
        "pub p() -> Point = Point( -- c\n  x: 1,\n  y: 2)\n",
    ),
    (
        "lines-between",
        "pub p() -> Point = Point(\n  -- the ordinate\n  y: 2,\n  -- the abscissa\n  x: 1)\n",
        "pub p() -> Point = Point(\n  -- the abscissa\n  x: 1,\n  -- the ordinate\n  y: 2)\n",
    ),
    (
        "before-closer",
        "pub p() -> Point = Point(y: 2,\n  x: 1\n  -- c\n  )\n",
        "pub p() -> Point = Point(\n  x: 1,\n  y: 2\n  -- c\n  )\n",
    ),
    (
        "before-comma",
        "pub p() -> Point = Point(y: 2 -- c\n  , x: 1)\n",
        "pub p() -> Point = Point(\n  x: 1,\n  y: 2 -- c\n  )\n",
    ),
    (
        "inside-argument",
        "pub p() -> Point = Point(y: 1 +\n  -- c\n  1, x: 1)\n",
        "pub p() -> Point = Point(\n  x: 1,\n  y: 1 +\n  -- c\n  1)\n",
    ),
    (
        "trailing-one-line",
        "pub p() -> Point = Point(y: 2, x: 1) -- c\n",
        "pub p() -> Point = Point(x: 1, y: 2) -- c\n",
    ),
    (
        "elsewhere",
        "pub ps() -> List[Point] = [ -- c\n  Point(y: 2, x: 1)]\n",
        "pub ps() -> List[Point] = [ -- c\n  Point(x: 1, y: 2)]\n",
    ),
    (
        "nested",
        "pub s() -> Shape = Dot(size: 1, -- size\n  at: Point(y: 2, -- inner\n  x: 1))\n",
        "pub s() -> Shape = Dot(\n  at: Point(\n  x: 1,\n  y: 2 -- inner\n  ),\n  size: 1 -- size\n  )\n",
    ),
];

/// A fresh package `name` of `edition` whose module `src/m.una` is `module`, with its manifest
/// and lock.
fn package(name: &str, edition: &str, module: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("constructor-order")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    if edition == "0.2" || edition == "0.3" {
        std::fs::write(
            dir.join("una.toml"),
            format!("[package]\nname = \"case\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n"),
        )
        .unwrap();
        std::fs::copy(
            root().join("tests/conformance/fmt/gives_canonical/verification.lock"),
            dir.join("verification.lock"),
        )
        .unwrap();
    } else {
        std::fs::write(
            dir.join("ita.una"),
            format!("ita case\n  version 0.1.0\n  edition {edition}\n"),
        )
        .unwrap();
        std::fs::copy(
            root().join("tests/conformance/types/module_constant_too_large/ita.lock"),
            dir.join("ita.lock"),
        )
        .unwrap();
    }
    std::fs::write(dir.join("src/m.una"), module).unwrap();
    dir
}

/// Runs `una` in `dir` with `args`.
fn una(dir: &Path, args: &[&str]) -> Output {
    Command::new(pinned_una::una())
        .args(args)
        .env("HOME", env!("CARGO_TARGET_TMPDIR"))
        .env("NO_COLOR", "1")
        .env_remove("UNA_PROOF_KEY")
        .current_dir(dir)
        .output()
        .unwrap()
}

fn module(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("src/m.una")).unwrap()
}

/// The messages of the U7001 diagnostics of `una check --tier 0 --json` in `dir`.
fn u7001(dir: &Path) -> Vec<String> {
    let output = una(dir, &["check", "--tier", "0", "--json", "."]);
    let document: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|diagnostic| diagnostic["code"] == "U7001")
        .map(|diagnostic| diagnostic["message"].as_str().unwrap().to_owned())
        .collect()
}

/// `una fix` repairs the package in `dir` into `expected`, which then checks clean, is left
/// alone by a second `una fix`, and is what `una fmt` writes too.
fn assert_repaired(dir: &Path, expected: &str, what: &str) {
    let written = module(dir);
    let fix = una(dir, &["fix", "--tier", "0", "."]);
    assert_eq!(fix.status.code(), Some(0), "{what}: {fix:?}");
    assert_eq!(module(dir), expected, "{what}");
    let check = una(dir, &["check", "--tier", "0", "."]);
    assert_eq!(check.status.code(), Some(0), "{what}: {check:?}");
    let again = una(dir, &["fix", "--tier", "0", "."]);
    assert_eq!(again.status.code(), Some(0), "{what}: {again:?}");
    assert_eq!(module(dir), expected, "{what}: a second una fix changed it");
    std::fs::write(dir.join("src/m.una"), written).unwrap();
    let fmt = una(dir, &["fmt", "."]);
    assert_eq!(fmt.status.code(), Some(0), "{what}: {fmt:?}");
    assert_eq!(module(dir), expected, "{what}: una fmt");
    let fmt = una(dir, &["fmt", "--check", "."]);
    assert_eq!(fmt.status.code(), Some(0), "{what}: {fmt:?}");
}

#[test]
fn a_comment_never_exempts_a_constructor_in_editions_0_3_to_0_5() {
    for edition in ["0.3", "0.4", "0.5"] {
        for (name, source, canonical) in PLACEMENTS {
            let what = format!("{edition} {name}");
            let dir = package(
                &format!("{name}-{edition}"),
                edition,
                &format!("{KINDS}{source}"),
            );
            let messages = u7001(&dir);
            let order = if name == "nested" {
                "the arguments of `Dot` are not in the order of its fields: `at`, `size`"
            } else {
                "the arguments of `Point` are not in the order of its fields: `x`, `y`"
            };
            assert!(
                !messages.is_empty() && messages.iter().all(|message| message == order),
                "{what}: {messages:?}"
            );
            assert_repaired(&dir, &format!("{KINDS}{canonical}"), &what);
        }
    }
}

#[test]
fn edition_0_2_keeps_a_constructor_with_a_comment_as_it_is() {
    // Item 7: the stable editions do not change what they accept or reject.
    for (name, source, _) in PLACEMENTS {
        if name == "trailing-one-line" {
            continue;
        }
        let text = format!("{KINDS}{source}");
        let dir = package(&format!("{name}-0.2"), "0.2", &text);
        assert_eq!(u7001(&dir), Vec::<String>::new(), "0.2 {name}");
        let fmt = una(&dir, &["fmt", "."]);
        assert_eq!(fmt.status.code(), Some(0), "0.2 {name}: {fmt:?}");
        assert_eq!(module(&dir), text, "0.2 {name}");
    }
    // A kind of the prelude stays unordered there.
    let header = "module m\n\npub h() -> Header = Header(value: \"v\", name: \"n\")\n";
    let dir = package("prelude-0.2", "0.2", header);
    assert_eq!(u7001(&dir), Vec::<String>::new());
}

#[test]
fn kinds_from_outside_the_package_are_ordered_in_editions_0_3_to_0_5() {
    // Item 4: the prelude and `std.host`.
    for edition in ["0.3", "0.4", "0.5"] {
        let dir = package(
            &format!("prelude-{edition}"),
            edition,
            "module m\n\npub h() -> Header = Header(value: \"v\", name: \"n\")\n",
        );
        assert_eq!(
            u7001(&dir),
            ["the arguments of `Header` are not in the order of its fields: `name`, `value`"],
            "{edition}"
        );
        assert_repaired(
            &dir,
            "module m\n\npub h() -> Header = Header(name: \"n\", value: \"v\")\n",
            edition,
        );
    }
    for edition in ["0.4", "0.5"] {
        let dir = package(
            &format!("host-{edition}"),
            edition,
            "module m\n\nimport std.host (Reply)\n\npub r() -> Reply = Reply(body: \"b\", headers: [], status: 200)\n",
        );
        assert_eq!(
            u7001(&dir),
            [
                "the arguments of `Reply` are not in the order of its fields: `status`, `headers`, `body`"
            ],
            "{edition}"
        );
        assert_repaired(
            &dir,
            "module m\n\nimport std.host (Reply)\n\npub r() -> Reply = Reply(status: 200, headers: [], body: \"b\")\n",
            edition,
        );
    }
}

#[test]
fn a_kind_of_a_dependency_is_ordered_by_check_fmt_and_fix_alike() {
    // Item 4: the field order comes from the package graph that `una check` loads, so `una fmt`
    // and `una fix` agree with it.
    let dir = package(
        "dependency",
        "0.5",
        "module m\n\nimport shapes.point (Point)\n\npub p() -> Point = Point(y: 0, x: 0)\n",
    );
    std::fs::write(
        dir.join("ita.una"),
        "ita case\n  version 0.1.0\n  edition 0.5\n\nneeds\n  shapes from path \"deps/shapes\"\n    accept name\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("deps/shapes/src")).unwrap();
    std::fs::write(
        dir.join("deps/shapes/ita.una"),
        "ita shapes\n  version 0.1.0\n  edition 0.5\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("deps/shapes/src/point.una"),
        "module point\n\npub kind Point\n  x: Int\n  y: Int\n",
    )
    .unwrap();
    let lock = una(&dir, &["ita", "lock", "."]);
    assert_eq!(lock.status.code(), Some(0), "{lock:?}");
    assert_eq!(
        u7001(&dir),
        ["the arguments of `Point` are not in the order of its fields: `x`, `y`"]
    );
    assert_repaired(
        &dir,
        "module m\n\nimport shapes.point (Point)\n\npub p() -> Point = Point(x: 0, y: 0)\n",
        "dependency",
    );
}
