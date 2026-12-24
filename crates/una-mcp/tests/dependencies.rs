//! ADR 0150 rule 3.1: `una-mcp` adds no dependency. It depends on `una-diag` and `serde_json`,
//! and the rest of its tree is what those two already need.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::process::Command;

/// The names that `cargo tree -p <package> -e normal` lists down to `depth`, `package` included.
fn tree(package: &str, depth: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO"))
        .args(["tree", "--offline", "--locked", "-e", "normal"])
        .args(["--prefix", "none", "--format", "{p}"])
        .args(["--depth", depth, "-p", package])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_crate_depends_on_una_diag_and_serde_json_only() {
    let direct: Vec<String> = tree("una-mcp", "1").into_iter().collect();
    assert_eq!(direct, ["serde_json", "una-diag", "una-mcp"]);
    let mut allowed = tree("una-diag", "99");
    allowed.extend(tree("serde_json", "99"));
    allowed.insert("una-mcp".to_owned());
    let own = tree("una-mcp", "99");
    let others: Vec<&String> = own.difference(&allowed).collect();
    assert!(others.is_empty(), "{others:?}");
}
