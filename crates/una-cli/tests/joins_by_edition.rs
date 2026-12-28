//! ADR 0103 rule 6 and its amendment of 2026-12-08: a join of two functions that is part of a
//! value set into a field flows branch by branch from edition `0.3`. Edition `0.2` keeps its
//! stability promise (`spec/13 §7`): the join flows as a whole, at its own type, so it is
//! refused where that type gives less than the field asks, though each branch gives enough.
//! Edition `0.1` has no `edit`. The joins at the other places are the cases
//! `verification/join_whole_functions_*`; here the refused one is checked in edition `0.3` too,
//! which accepts it.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use una_cli::Tier;
use una_diag::Code;

/// The module. A function `whole_*` is refused in edition `0.2` only, `wrong_*` in both
/// editions, and `right_*` in neither.
const SOURCE: &str = "module joins

pub kind Pos = Int where it > 0

pub kind Ten = Int where it > 9

pub kind Fix
  run: fn(Pos) -> Pos

pub kind Box[T]
  item: T

same(p: Pos) -> Pos = p

low(p: Pos) -> Ten = if p > 9 then p else 10

zero(p: Pos) -> Int = p - p

pub whole_box(k: Int, g: Box[fn(Pos) -> Pos]) -> Int
=
  let edit b: Box[Box[fn(Pos) -> Pos]] = Box(item: g)
  b.item = Box(item: if k > 0 then same else low)
  100 / b.item.item(10)

pub whole_list(k: Int, g: List[fn(Pos) -> Pos]) -> List[fn(Pos) -> Pos]
=
  let edit b: Box[List[fn(Pos) -> Pos]] = Box(item: g)
  b.item = [if k > 0 then same else low]
  b.item

pub whole_option(k: Int, g: Option[fn(Pos) -> Pos]) -> Option[fn(Pos) -> Pos]
=
  let edit b: Box[Option[fn(Pos) -> Pos]] = Box(item: g)
  b.item = Some(if k > 0 then same else low)
  b.item

pub wrong_box(k: Int, g: Box[fn(Pos) -> Pos]) -> Int
=
  let edit b: Box[Box[fn(Pos) -> Pos]] = Box(item: g)
  b.item = Box(item: if k > 0 then same else zero)
  100 / b.item.item(10)

pub right_box(k: Int, g: Box[fn(Pos) -> Pos]) -> Int
=
  let edit b: Box[Box[fn(Pos) -> Pos]] = Box(item: g)
  b.item = Box(item: if k > 0 then low else low)
  100 / b.item.item(10)

pub right_field(k: Int, a: Fix) -> Fix
=
  let edit f = a
  f.run = if k > 0 then same else low
  f
";

/// The case of the joins that editions `0.1` and `0.2` refuse, with its lock file.
fn case() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/verification/join_whole_functions_refuted_0_2")
}

/// The functions of the module `source` that `una check` refuses in `edition`, each with the
/// text at the place of its error. `name` names the package's directory.
fn refused(name: &str, source: &str, edition: &str) -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("joins-by-edition")
        .join(format!("{name}-{edition}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("una.toml"),
        format!("[package]\nname = \"joins\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n"),
    )
    .unwrap();
    std::fs::copy(
        case().join("verification.lock"),
        dir.join("verification.lock"),
    )
    .unwrap();
    std::fs::write(dir.join("src/joins.una"), source).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let found = una_cli::check(&dir, Tier::One)
        .unwrap()
        .diagnostics
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, Code::U5001, "{edition}: {diagnostic:?}");
            let start = diagnostic.primary.start;
            let (line, column) = (start.line as usize - 1, start.col as usize - 1);
            let owner = lines[..=line]
                .iter()
                .rev()
                .find_map(|text| text.strip_prefix("pub ")?.split_once('('))
                .unwrap();
            (owner.0.to_owned(), lines[line][column..].to_owned())
        })
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();
    found
}

#[test]
fn a_join_in_a_value_set_into_a_field_flows_as_its_edition_says() {
    let whole = |function: &str, text: &str| (function.to_owned(), text.to_owned());
    assert_eq!(
        refused("fields", SOURCE, "0.2"),
        [
            whole("whole_box", "if k > 0 then same else low)"),
            whole("whole_list", "[if k > 0 then same else low]"),
            whole("whole_option", "if k > 0 then same else low)"),
            whole("wrong_box", "if k > 0 then same else zero)"),
        ]
    );
    let later: Vec<String> = refused("fields", SOURCE, "0.3")
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(later, ["wrong_box"]);
}

#[test]
fn the_joins_refused_as_a_whole_are_accepted_by_branch_from_0_3() {
    let source = std::fs::read_to_string(case().join("src/joins.una")).unwrap();
    let expected = source.matches("-- expect: error U5001").count();
    assert_eq!(refused("case", &source, "0.2").len(), expected);
    let later = refused("case", &source, "0.3");
    assert!(later.is_empty(), "{later:?}");
}
