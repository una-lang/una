//! ADR 0103 rule 4 and ADR 0046 rule 1; `spec/17 §5` rule 2: a value whose kind has a refined
//! argument compares by the argument's variance, and an `edit` argument compares both ways,
//! since its final value flows back into the caller's place. For each kind and each choice of
//! the two types, one function passes an `edit` argument and one returns the value.
//!
//! The `edit` forms at an invariant argument aren't in the conformance case
//! `nested_argument_variance`: the suite refuses a repeated diagnostic (#932), and these are
//! reported twice, once for each direction. This test compares the set of places instead.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

#[path = "common/pinned_una.rs"]
mod pinned_una;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

/// The kinds of the package, for both editions.
const KINDS: &str = "pub kind Pos = Int where it > 0

pub kind Box[T]
  item: T

pub kind Wrap[T]
  inner: Box[T]

pub kind Tree[T] = Leaf(item: T) | Node(kids: List[Tree[T]])

pub kind Left[T] = LeftEnd(item: T) | LeftOn(next: Right[T])

pub kind Right[T] = RightEnd | RightOn(next: Left[T])

pub kind Turn[A, B] = TurnEnd(item: A) | TurnOn(rest: Turn[B, A])

pub kind Sink[T]
  take_it: fn(T) -> Int

pub kind Give[T]
  make_it: fn(Int) -> T

pub kind Deep[T]
  inner: Sink[T]

pub kind Both[T]
  item: T
  need: fn(T) -> Int

pub kind Ping[T] = PingEnd | PingOn(next: Pong[T])

pub kind Pong[T] = PongEnd(need: fn(T) -> Int) | PongOn(next: Ping[T])

pub kind Swap[A, B] = SwapEnd(need: fn(A) -> Int) | SwapOn(rest: Swap[B, A])

pub kind Split[A, B]
  item: A
  need: fn(B) -> Int

pub kind Keep[A, B]
  inner: Split[A, B]

pub kind Need[T] = fn(T) -> Int

pub kind Asks[T]
  need: Need[T]

pub kind Hold[T]
  inner: Asks[T]

pub kind Named[T] = Hold[T]

pub kind Outer[T]
  inner: Named[T]
";

/// The kinds that hold a collection of `std.collections`, which edition 0.3 doesn't have.
const COLLECTIONS: &str = "
pub kind Line[T]
  items: Queue[Asks[T]]

pub kind Row[T]
  items: Queue[Box[T]]
";

/// Each compared argument: the type with `_` at the argument, and whether the argument is in a
/// function type, so invariant.
const ARGUMENTS: [(&str, bool); 24] = [
    ("Box[_]", false),
    ("Wrap[_]", false),
    ("Tree[_]", false),
    ("Left[_]", false),
    ("Right[_]", false),
    ("Turn[_, Int]", false),
    ("Turn[Int, _]", false),
    ("Split[_, Int]", false),
    ("Keep[_, Int]", false),
    ("Sink[_]", true),
    ("Give[_]", true),
    ("Deep[_]", true),
    ("Both[_]", true),
    ("Ping[_]", true),
    ("Pong[_]", true),
    ("Swap[_, Int]", true),
    ("Swap[Int, _]", true),
    ("Split[Int, _]", true),
    ("Keep[Int, _]", true),
    ("Asks[_]", true),
    ("Hold[_]", true),
    ("Named[_]", true),
    ("Outer[_]", true),
    ("Line[_]", true),
];

/// A place in the source: the line and the column, from 1.
type Place = (u64, u64);

/// The package, and the places that the rule refuses: from the text and the variance alone.
fn package(collections: bool) -> (String, BTreeSet<Place>) {
    let mut source = String::from("module variance\n\n");
    if collections {
        source.push_str("import std.collections (Queue)\n\n");
    }
    source.push_str(KINDS);
    let mut arguments: Vec<_> = ARGUMENTS.to_vec();
    if collections {
        source.push_str(COLLECTIONS);
        arguments.push(("Row[_]", false));
    } else {
        arguments.retain(|(ty, _)| !ty.starts_with("Line"));
    }
    let mut refused = BTreeSet::new();
    for (index, (ty, invariant)) in arguments.into_iter().enumerate() {
        for (from, to) in [
            ("Pos", "Int"),
            ("Int", "Pos"),
            ("Pos", "Pos"),
            ("Int", "Int"),
        ] {
            let (held, given) = (ty.replace('_', from), ty.replace('_', to));
            let name = format!("{index}_{from}_{to}").to_lowercase();
            write!(
                source,
                "\nput_{name}(edit w: {given}, y: {given}) -> Unit\n=\n  w = y\n\
                 \nedit_{name}(edit p: {held}, y: {given}) -> Unit\n=\n  put_{name}("
            )
            .unwrap();
            // An `edit` argument compares both ways at every variance.
            let place = end(&source, "edit ".len());
            if from != to {
                refused.insert(place);
            }
            write!(source, "edit p, y)\n\ngive_{name}(x: {held}) -> {given} = ").unwrap();
            // A value compares one way where the argument is data.
            let place = end(&source, 0);
            if to == "Pos" && from == "Int" || invariant && from != to {
                refused.insert(place);
            }
            source.push_str("x\n");
        }
    }
    (source, refused)
}

/// The place `after` columns past the end of `source`.
fn end(source: &str, after: usize) -> Place {
    let line = source.matches('\n').count() + 1;
    let column = source.rsplit('\n').next().unwrap().len() + after + 1;
    (line as u64, column as u64)
}

/// Checks the package with the files of `case`, and compares the places of its errors.
fn compare(case: &str, files: [&str; 2], collections: bool) {
    let dir = std::env::temp_dir().join(format!("una-{case}-variance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let case = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/verification")
        .join(case);
    for file in files {
        std::fs::copy(case.join(file), dir.join(file)).unwrap();
    }
    let (source, expected) = package(collections);
    std::fs::write(dir.join("src/variance.una"), &source).unwrap();
    let output = Command::new(pinned_una::una())
        .args(["check", "--json"])
        .arg(&dir)
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut found = BTreeSet::new();
    for diagnostic in report["diagnostics"].as_array().unwrap() {
        assert_eq!(diagnostic["code"], "U5001", "{diagnostic}");
        let start = &diagnostic["primary"]["start"];
        let place = (start["line"].as_u64(), start["col"].as_u64());
        found.insert((place.0.unwrap(), place.1.unwrap()));
    }
    let lines: Vec<&str> = source.lines().collect();
    let show = |places: BTreeSet<Place>| {
        let line = |(line, column): Place| {
            let owner = lines[..line as usize]
                .iter()
                .rev()
                .find(|text| text.contains(") -> "));
            format!("{line}:{column} {}", owner.unwrap())
        };
        places.into_iter().map(line).collect::<Vec<_>>().join("\n")
    };
    let accepted = show(&expected - &found);
    let extra = show(&found - &expected);
    assert!(
        accepted.is_empty() && extra.is_empty(),
        "accepted against the rule:\n{accepted}\nrefused against the rule:\n{extra}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_edit_argument_compares_both_ways_and_a_value_by_the_variance() {
    compare("fn_argument_variance_0_5", ["ita.una", "ita.lock"], true);
}

#[test]
fn an_edit_argument_compares_both_ways_and_a_value_by_the_variance_in_edition_0_3() {
    compare(
        "fn_argument_variance",
        ["una.toml", "verification.lock"],
        false,
    );
}
