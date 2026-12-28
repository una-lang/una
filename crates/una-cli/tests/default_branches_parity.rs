//! ADR 0103 rule 5 and its amendment of 2026-12-20, item 1; `spec/03 §7`; `spec/17 §4`: the
//! value of a call with an `if error use` or `if none use` default flows into its target branch
//! by branch, whether the call has `edit` arguments or not. Each function of the generated
//! package is written in both forms, `_p` without `edit` and `_e` with it, over every choice of
//! the call's type, the default's and the target's, and the two get the same verdict, with each
//! error at the call or at the default alike. Two groups differ in place only, never in
//! verdict, each by the kind of its obligation: the top refinements ([`Kind::Top`]) and a known
//! list of function types ([`known`]).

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

/// The types compared with one another: the name in a function's name, and the type.
const GROUPS: [[(&str, &str); 3]; 4] = [
    [("pos", "Pos"), ("big", "Big"), ("int", "Int")],
    [
        ("lpos", "List[Pos]"),
        ("lbig", "List[Big]"),
        ("lint", "List[Int]"),
    ],
    [
        ("fpos", "fn(Pos) -> Int"),
        ("fbig", "fn(Big) -> Int"),
        ("fint", "fn(Int) -> Int"),
    ],
    [
        ("rpos", "fn(Int) -> Pos"),
        ("rbig", "fn(Int) -> Big"),
        ("rint", "fn(Int) -> Int"),
    ],
];

/// The options that a call which can also fail gives, for the two clauses on one call.
const OPTIONS: [(&str, &str); 2] = [("opos", "Option[List[Pos]]"), ("obig", "Option[List[Big]]")];

/// Kinds with a list and a function type in one value, whose obligations are at different places.
const MIXED: [(&str, &str); 3] = [
    ("mpos", "Two[List[Pos], fn(Int) -> Pos]"),
    ("mbig", "Two[List[Big], fn(Int) -> Big]"),
    ("mint", "Two[List[Int], fn(Int) -> Int]"),
];

/// The two forms: the suffix, the parameter, the assignment that uses it, the binding before
/// the call and the argument.
const FORMS: [[&str; 5]; 2] = [
    ["p", "", "", "", ""],
    [
        "e",
        "edit n: Int, ",
        "  n = 1\n",
        "  let edit n = 0\n",
        "edit n, ",
    ],
];

/// The package: the callees, then one function per shape, call, default, target and form.
fn source() -> String {
    let mut out = "module parity\n\npub kind Pos = Int where it > 0\n\npub kind Big = Int where it > 10\n\npub kind Boom = | Bang\n\npub kind Two[A, B]\n  first: A\n  second: B\n".to_owned();
    for [s, param, set, _, _] in FORMS {
        for (name, ty) in GROUPS.iter().flatten().chain(&OPTIONS).chain(&MIXED) {
            write!(out, "\npub err_{name}_{s}({param}c: Bool, v: {ty}) -> {ty}\n  fails Boom\n=\n{set}  if c\n    fail Bang\n  v\n").unwrap();
        }
        for (name, ty) in GROUPS.iter().flatten().chain(&MIXED) {
            write!(out, "\npub non_{name}_{s}({param}c: Bool, v: {ty}) -> Option[{ty}]\n=\n{set}  if c\n    None\n  else\n    Some(v)\n").unwrap();
        }
    }
    for group in GROUPS {
        for (callee, clause) in [("err", "error"), ("non", "none")] {
            for (v, value) in group {
                for (d, default) in group {
                    for [s, _, _, before, arg] in FORMS {
                        let call = format!("{callee}_{v}_{s}({arg}c, v)");
                        let used = format!("if {clause} use d");
                        let params = format!("c: Bool, v: {value}, d: {default}");
                        write!(out, "\npub free_{callee}_{v}_{d}_{s}({params}) -> Int\n=\n{before}  let r = {call}\n    {used}\n  1\n").unwrap();
                        for (t, target) in group {
                            write!(out, "\npub ownjoin_{callee}_{v}_{d}_{t}_{s}({params}, o: {target}) -> {target}\n=\n{before}  let r = {call}\n    if {clause} use if c then o else d\n  r\n").unwrap();
                            write!(out, "\npub nest_{callee}_{v}_{d}_{t}_{s}({params}, o: {target}) -> Int\n=\n{before}  let r: {target} = {call}\n    if {clause} use if c then o else (if c then d else o)\n  1\n").unwrap();
                            let name = format!("{callee}_{v}_{d}_{t}_{s}");
                            // An annotated binder, one whose default is itself a join, a binder
                            // that is then returned, a place, a returned call, and a branch of
                            // another join.
                            write!(out, "\npub join_{name}({params}, o: {target}) -> Int\n=\n{before}  let r: {target} = {call}\n    if {clause} use if c then o else d\n  1\n").unwrap();
                            write!(out, "\npub bound_{name}({params}) -> Int\n=\n{before}  let r: {target} = {call}\n    {used}\n  1\n").unwrap();
                            write!(out, "\npub later_{name}({params}) -> {target}\n=\n{before}  let r = {call}\n    {used}\n  r\n").unwrap();
                            write!(out, "\npub place_{name}({params}, o: {target}) -> Int\n=\n{before}  let edit r: {target} = o\n  r = {call}\n    {used}\n  1\n").unwrap();
                            write!(out, "\npub given_{name}({params}, o: {target}) -> {target}\n=\n{before}  {call}\n    {used}\n").unwrap();
                            write!(out, "\npub branch_{name}({params}, o: {target}) -> {target}\n=\n{before}  if c\n    {call}\n      {used}\n  else\n    o\n").unwrap();
                        }
                    }
                }
            }
        }
    }
    // A default that is a join in a join, each with its own condition, so every path is reachable.
    for group in GROUPS.into_iter().chain([MIXED]) {
        for (callee, clause) in [("err", "error"), ("non", "none")] {
            for (v, value) in group {
                for (d, default) in group {
                    for (t, target) in group {
                        for [s, _, _, before, arg] in FORMS {
                            write!(out, "\npub two_{callee}_{v}_{d}_{t}_{s}(c: Bool, b: Bool, v: {value}, d: {default}, o: {target}) -> Int\n=\n{before}  let r: {target} = {callee}_{v}_{s}({arg}c, v)\n    if {clause} use if b then o else (if c then d else o)\n  1\n").unwrap();
                        }
                    }
                }
            }
        }
    }
    for (v, value) in OPTIONS {
        for (d, default) in GROUPS[1] {
            for (t, target) in GROUPS[1] {
                for [s, _, _, before, arg] in FORMS {
                    write!(out, "\npub both_{v}_{d}_{t}_{s}(c: Bool, v: {value}, d: {default}) -> Int\n=\n{before}  let r: {target} = err_{v}_{s}({arg}c, v)\n    if error use None\n    if none use d\n  1\n").unwrap();
                }
            }
        }
    }
    out
}

/// What an obligation is about, read from the goal in its message (`spec/12 §3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A refinement at the top of the type. Its place is not compared. ADR 0103, amendment of
    /// 2026-12-08, item 3: "At the top, a join's type and its obligation are as today (rule
    /// 6)." Amendment of 2026-12-20, item 1: "What the amendment of 2026-12-08 leaves as today
    /// stays (its item 3): the top of the type".
    Top,
    /// A parameter or the result of a function type.
    Function,
    /// Another nested position, as an element of a list.
    Nested,
}

/// The triples of call, default and given type for which an obligation of a function type is at
/// the whole statement with an `edit` argument, and at the default or the call without one, for a
/// call that is itself returned and for one that is a branch of another join.
/// This breaks ADR 0103, amendment of 2026-12-20, item 1: "No obligation for a given nested
/// position (item 2) is at the join's span." The verdict is the same. main has the same fault;
/// #3499. The list is exact: a pair more or a pair fewer fails the test.
fn known(position: &str) -> &'static [[&'static str; 3]] {
    match position {
        "given" | "branch" => &KNOWN,
        _ => &[],
    }
}

/// [`known`]'s triples, the same for the two positions.
const KNOWN: [[&str; 3]; 18] = [
    ["fbig", "fbig", "fint"],
    ["fbig", "fbig", "fpos"],
    ["fbig", "fpos", "fint"],
    ["fint", "fbig", "fint"],
    ["fint", "fbig", "fpos"],
    ["fint", "fpos", "fint"],
    ["fpos", "fbig", "fint"],
    ["fpos", "fbig", "fpos"],
    ["fpos", "fpos", "fint"],
    ["rbig", "rint", "rbig"],
    ["rbig", "rint", "rpos"],
    ["rbig", "rpos", "rbig"],
    ["rint", "rint", "rbig"],
    ["rint", "rint", "rpos"],
    ["rint", "rpos", "rbig"],
    ["rpos", "rint", "rbig"],
    ["rpos", "rint", "rpos"],
    ["rpos", "rpos", "rbig"],
];

/// Where an error is: whether its line is a `use` default's, and the column. None for a top
/// refinement, whose place is not compared.
type Place = Option<(bool, usize)>;

/// The functions of `source` with an error, by the line of each one's place in `output`: the
/// kind of the obligation, whether that line is a `use` default's, and the column. A top
/// refinement has no place.
fn refused(source: &str, output: &str) -> BTreeSet<(String, Kind, Place)> {
    let mut owners = vec![String::new()];
    for line in source.lines() {
        let owner = match line.strip_prefix("pub ").and_then(|l| l.split_once('(')) {
            Some((name, _)) if !name.contains(' ') => name.to_owned(),
            _ => owners.last().unwrap().clone(),
        };
        owners.push(owner);
    }
    let lines: Vec<&str> = output.lines().collect();
    let mut refused = BTreeSet::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.contains("Error:") {
            continue;
        }
        assert!(line.starts_with("[U5001]"), "unexpected error: {line}");
        let place = lines[index + 1].split("parity.una:").nth(1).unwrap();
        let mut place = place.split(':').map(str::trim);
        let line: usize = place.next().unwrap().parse().unwrap();
        let column = place.next().unwrap().split(' ').next().unwrap();
        let text = source.lines().nth(line - 1).unwrap();
        let default = text.trim_start().starts_with("if ") && text.contains(" use ");
        let goal = lines[index].split_once("refinement `").unwrap().1;
        let kind = if !goal.contains(" of ") {
            Kind::Top
        } else if goal.starts_with("result of ") || goal.starts_with("parameter ") {
            Kind::Function
        } else {
            Kind::Nested
        };
        let place = (kind != Kind::Top).then(|| (default, column.parse().unwrap()));
        refused.insert((owners[line].clone(), kind, place));
    }
    refused
}

#[test]
fn a_default_gets_the_same_verdict_with_and_without_edit() {
    let dir = std::env::temp_dir().join(format!("una-edit-default-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let case = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/verification/call_flows_defaults");
    for file in ["una.toml", "verification.lock"] {
        std::fs::copy(case.join(file), dir.join(file)).unwrap();
    }
    let source = source();
    std::fs::write(dir.join("src/parity.una"), &source).unwrap();
    let output = Command::new(pinned_una::una())
        .arg("check")
        .arg(&dir)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let refused = refused(&source, &text);
    let mut pairs = 0;
    let mut accepted = 0;
    let mut differ = Vec::new();
    let mut listed = 0;
    for name in source
        .lines()
        .filter_map(|line| line.strip_prefix("pub ")?.split_once("_e(").map(|(n, _)| n))
    {
        let [plain, edit] = ["p", "e"].map(|form| {
            let function = format!("{name}_{form}");
            let places = refused.iter().filter(|(owner, _, _)| *owner == function);
            let places: Vec<_> = places.map(|(_, kind, at)| (*kind, *at)).collect();
            places
        });
        pairs += 1;
        accepted += usize::from(plain.is_empty());
        let parts: Vec<&str> = name.split('_').collect();
        let function = |places: &[(Kind, _)]| {
            !places.is_empty() && places.iter().all(|(kind, _)| *kind == Kind::Function)
        };
        let is_known =
            parts.len() == 5 && known(parts[0]).iter().any(|types| types[..] == parts[2..]);
        if is_known && plain != edit && function(&plain) && function(&edit) {
            listed += 1;
        } else if is_known || plain != edit {
            differ.push(format!(
                "{name}: refused, at the default or not and by column, without `edit` {plain:?}, with it {edit:?}"
            ));
        }
    }
    // Neither verdict is every pair's, so an equal verdict says something.
    assert!(pairs > 1000, "{pairs} pairs");
    assert!(
        accepted > 100 && accepted < pairs - 100,
        "{accepted} accepted"
    );
    // Each triple at two positions, for `if error use` and for `if none use`.
    assert_eq!(listed, 4 * KNOWN.len());
    assert!(
        differ.is_empty(),
        "{} of {pairs} differ:\n{}",
        differ.len(),
        differ.join("\n")
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
