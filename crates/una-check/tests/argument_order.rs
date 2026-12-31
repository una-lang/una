//! The verdict on a call with a function value does not depend on the order its arguments are
//! written in: the callee runs the function under the label that all of them decide (`spec/07
//! §3` rule 4, `§7` rule 9). Each call is checked with its arguments in every order, and in the
//! positional and method forms, in every edition that has it, with a labeled input, which is
//! refused at the function, and with the same input unlabeled, which is accepted.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeSet;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::{Edition, parse_manifest};
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const EDITIONS: &[&str] = &["0.2", "0.3", "0.4", "0.5", "0.6"];

/// Each diagnostic of `source`, a module of a package of `edition`: its code, the source text
/// it is at and its message.
fn check(edition: &str, source: &str) -> BTreeSet<(String, String, String)> {
    // `const` and `var` are the words of editions 0.5 and later.
    let source = if edition < "0.5" {
        source
            .replace("const ", "let ")
            .replace("var ", "let edit ")
    } else {
        source.to_owned()
    };
    let trusted = if source.starts_with("trusted module") {
        "\n[trusted]\nmodules = [\"m\"]\n"
    } else {
        ""
    };
    let manifest_text =
        format!("[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"{edition}\"\n{trusted}");
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", manifest_text.as_bytes());
    let settings = parse_manifest(&manifest_text).0;
    let keywords = match settings.edition {
        Edition::V0_1 => KeywordSet::V0_1,
        Edition::V0_2 => KeywordSet::V0_2,
        Edition::V0_3 => KeywordSet::V0_3,
        Edition::V0_4 => KeywordSet::V0_4,
        Edition::V0_5 | Edition::V0_6 => KeywordSet::V0_5,
    };
    let id = db.add("src/m.una", source.as_bytes());
    let lexed = lex_in(db.file(id), id, &mut interner, keywords);
    let parsed = parse(&lexed, id, &interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "syntax errors: {:?} {:?} in\n{source}",
        lexed.errors,
        parsed.errors
    );
    let input = PackageInput {
        sources: &db,
        interner: &interner,
        single: false,
        modules: vec![ModuleInput {
            id,
            tree: &parsed.file,
            broken: false,
        }],
        manifest: Some(manifest),
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    let lines: Vec<&str> = source.lines().collect();
    check_names(&input)
        .into_iter()
        .chain(check_types(&input).diagnostics)
        .map(|d| {
            let (start, end) = (d.primary.start, d.primary.end);
            let line = lines[start.line as usize - 1];
            let to = if end.line == start.line {
                end.col as usize - 1
            } else {
                line.len()
            };
            (
                d.code.to_string(),
                line[start.col as usize - 1..to].to_owned(),
                d.message,
            )
        })
        .collect()
}

/// Every order of `items`.
fn orders(items: &[String]) -> Vec<Vec<String>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut all = Vec::new();
    for (index, first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(index);
        for mut order in orders(&rest) {
            order.insert(0, first.clone());
            all.push(order);
        }
    }
    all
}

/// The functions each program declares; `LABEL` is the label under test.
const DECLARED: &str = r#"module m

IMPORTS
kind Oops = Bad | Worse

say(n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("n")
  n

bad(n: Int) -> Int
  fails Oops
=
  if n > 100 then fail Bad else n

asks(n: Int) -> Bool
  uses @console: Console[print]
=
  @console.print("n")
  true

doubts(n: Int) -> Bool
  fails Oops
=
  if n > 100 then fail Bad else true

adds(a: Int, n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("n")
  a + n

breaks(a: Int, n: Int) -> Int
  fails Oops
=
  if n > 100 then fail Bad else a + n

meets(n: LABEL Int) -> Bool
  uses @console: Console[print]
=
  @console.print("n")
  true

counts(n: LABEL Int) -> Int
  uses @console: Console[print]
=
  @console.print("n")
  1

finds[T](keep: fn(T) -> Bool, xs: List[T], extra: Int) -> Option[T]
  uses of keep
=
  const r = first_where(INNER)
  r

tries[T](keep: fn(T) -> Bool, xs: List[T]) -> Option[T]
  fails of keep
=
  const r = first_where(INNER)
    if error pass
  r

matches[T: Eq](each: fn(T) -> Int, xs: List[T], pivot: T) -> Unit
  uses of each
=
  const ys = xs.filter(keep: fn(x) -> x == pivot)
  const r = map(PASSED)
  unit

after[T](keep: fn(T) -> Bool, each: fn(Int) -> Int, xs: List[T]) -> Option[T]
  uses of keep
  uses of each
=
  const n = each(1)
  const r = first_where(INNER)
  r

"#;

/// A call whose argument `callback` is a function value with effects or failures.
struct Call {
    since: &'static str,
    callee: &'static str,
    /// Its arguments, `name: value`, in the order of the parameters.
    args: &'static [&'static str],
    /// The values for the parameter `FN` stands for in `args`: each form of the function.
    callbacks: &'static [&'static str],
    /// The clause that handles the failure, when there is one.
    handled: &'static str,
}

const LIST: &str = "  const xs: LABEL List[Int] = if d > 1 then [1, 2, 3] else [1]\n";
const ELEMENTS: &str = "  const xs: List[LABEL Int] = [d, 2]\n";
const MAP: &str = "  var m: Map[LABEL Int, Int] = empty_map()\n";
const HASH_MAP: &str = "  var m: HashMap[LABEL Int, Int] = empty_hash_map()\n";

const ON_A_LIST: &[Call] = &[
    Call {
        since: "0.2",
        callee: "map",
        args: &["xs: xs", "each: FN"],
        callbacks: &["say", "(say)", "fn(n) -> say(n)", "(fn(n) -> say(n))"],
        handled: "",
    },
    Call {
        since: "0.2",
        callee: "map",
        args: &["xs: xs", "each: FN"],
        callbacks: &[
            "bad",
            "fn(n) -> if n > 100 then fail Bad else n",
            "(fn(n) -> if n > 100 then fail Bad else n)",
        ],
        handled: "\n    if error use []",
    },
    Call {
        since: "0.2",
        callee: "filter",
        args: &["xs: xs", "keep: FN"],
        callbacks: &["asks", "fn(n) -> asks(n)", "(fn(n) -> asks(n))"],
        handled: "",
    },
    Call {
        since: "0.2",
        callee: "filter",
        args: &["xs: xs", "keep: FN"],
        callbacks: &["doubts", "fn(n) -> if n > 100 then fail Bad else true"],
        handled: "\n    if error use []",
    },
    Call {
        since: "0.2",
        callee: "first_where",
        args: &["xs: xs", "keep: FN"],
        callbacks: &["asks", "fn(n) -> asks(n)", "(fn(n) -> asks(n))"],
        handled: "",
    },
    Call {
        since: "0.2",
        callee: "first_where",
        args: &["xs: xs", "keep: FN"],
        callbacks: &["doubts", "fn(n) -> if n > 100 then fail Bad else true"],
        handled: "\n    if error use None",
    },
    Call {
        since: "0.2",
        callee: "fold",
        args: &["xs: xs", "initial: 0", "step: FN"],
        callbacks: &["adds", "fn(a, n) -> adds(a, n: n)"],
        handled: "",
    },
    Call {
        since: "0.2",
        callee: "fold",
        args: &["xs: xs", "initial: 0", "step: FN"],
        callbacks: &["breaks", "fn(a, n) -> if n > 100 then fail Bad else a + n"],
        handled: "\n    if error use 0",
    },
];

/// The functions of the package, whose body passes its parameter on, in either order.
const OF_THE_PACKAGE: &[Call] = &[
    Call {
        since: "0.2",
        callee: "finds",
        args: &["keep: FN", "xs: xs", "extra: 1"],
        callbacks: &["meets", "fn(n) -> meets(n)", "(fn(n) -> meets(n))"],
        handled: "",
    },
    Call {
        since: "0.2",
        callee: "tries",
        args: &["keep: FN", "xs: xs"],
        callbacks: &["fn(n) -> if 1 > 2 then fail Bad else true"],
        handled: "\n    if error use None",
    },
    Call {
        since: "0.2",
        callee: "matches",
        args: &["each: FN", "xs: xs", "pivot: d"],
        callbacks: &["counts", "fn(n) -> counts(n)", "(fn(n) -> counts(n))"],
        handled: "",
    },
    Call {
        since: "0.2",
        callee: "after",
        args: &["keep: FN", "each: say", "xs: xs"],
        callbacks: &["meets", "fn(n) -> meets(n)"],
        handled: "",
    },
];

const ON_A_MAP: &[Call] = &[
    Call {
        since: "0.5",
        callee: "edit m.update",
        args: &["key: d", "initial: 0", "change: FN"],
        callbacks: &["say", "fn(n) -> say(n)", "(fn(n) -> say(n))"],
        handled: "",
    },
    Call {
        since: "0.5",
        callee: "edit m.update",
        args: &["key: d", "initial: 0", "change: FN"],
        callbacks: &["bad", "fn(n) -> if n > 100 then fail Bad else n"],
        handled: "\n    if error use unit",
    },
];

/// The call, with its arguments in each order and in the positional and method forms.
fn written(call: &Call, callback: &str) -> Vec<String> {
    let args: Vec<String> = call
        .args
        .iter()
        .map(|a| a.replace("FN", callback))
        .collect();
    let mut calls: Vec<String> = orders(&args)
        .iter()
        .map(|args| format!("{}({})", call.callee, args.join(", ")))
        .collect();
    if call.args[0] == "xs: xs" {
        let rest = args[1..].join(", ");
        calls.push(format!("{}(xs, {rest})", call.callee));
        calls.push(format!("xs.{}({rest})", call.callee));
    }
    calls
}

/// Checks every written form of `calls`, over `input`, in each edition: one verdict for all,
/// refused at the function with `secret` data and accepted with unlabeled data. `inner` is how
/// the functions of the package call `first_where`.
fn one_verdict(calls: &[Call], input: &str, result: &str, inner: &[&str]) {
    let imports = if input == HASH_MAP {
        "import std.collections (HashMap, empty_hash_map)\n"
    } else {
        ""
    };
    for edition in EDITIONS {
        for call in calls.iter().filter(|call| *edition >= call.since) {
            for callback in call.callbacks {
                for label in ["secret ", ""] {
                    let mut first: Option<(String, BTreeSet<_>)> = None;
                    for inner in inner {
                        for form in written(call, callback) {
                            let source = format!(
                                "{DECLARED}body(d: LABEL Int) -> Unit\n  uses @console: Console[print]\n=\n{input}  {result}{form}{}\n  unit\n",
                                call.handled
                            )
                            .replace("INNER", inner)
                            .replace(
                                "PASSED",
                                &inner.replace("keep: keep", "each: each").replace("xs", "ys").replace("ys: ys", "xs: ys"),
                            )
                            .replace("IMPORTS\n", imports)
                            .replace("LABEL ", label);
                            let found = check(edition, &source);
                            let place = format!("{edition} `{form}`, first_where({inner})");
                            if label.is_empty() {
                                assert!(found.is_empty(), "{place}: {found:?}");
                            } else {
                                assert!(!found.is_empty(), "{place}: accepted");
                                for (code, at, message) in &found {
                                    assert!(
                                        (code == "U4002" || code == "U4003")
                                            && callback.contains(at.as_str()),
                                        "{place}: {code} at `{at}`: {message}"
                                    );
                                }
                            }
                            match &first {
                                None => first = Some((place, found)),
                                Some((other, expected)) => {
                                    assert_eq!(&found, expected, "{place} against {other}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

const ORDERS: &[&str] = &["xs, keep: keep", "xs: xs, keep: keep", "keep: keep, xs: xs"];

#[test]
fn a_list_function_has_one_verdict_in_every_argument_order() {
    one_verdict(ON_A_LIST, LIST, "const r = ", &ORDERS[..1]);
}

#[test]
fn a_map_update_has_one_verdict_in_every_argument_order() {
    one_verdict(ON_A_MAP, MAP, "", &ORDERS[..1]);
    one_verdict(ON_A_MAP, HASH_MAP, "", &ORDERS[..1]);
}

#[test]
fn a_function_with_of_clauses_has_one_verdict_in_every_argument_order() {
    one_verdict(OF_THE_PACKAGE, ELEMENTS, "const r = ", ORDERS);
}

/// A parameter that an `of` clause names, passed on to a function that runs it under a labeled
/// list, in every order.
#[test]
fn a_parameter_passed_on_has_one_verdict_in_every_argument_order() {
    for edition in EDITIONS {
        for label in ["secret ", ""] {
            let mut first = None;
            for args in ["xs, each: each", "xs: xs, each: each", "each: each, xs: xs"] {
                let source = format!(
                    "module m\n\npasses(each: fn(Int) -> Int, xs: LABEL List[Int]) -> Unit\n  uses of each\n=\n  const r = map({args})\n  unit\n"
                )
                .replace("LABEL ", label);
                let found = check(edition, &source);
                if label.is_empty() {
                    assert!(found.is_empty(), "{edition} map({args}): {found:?}");
                } else {
                    let at: Vec<_> = found
                        .iter()
                        .map(|(code, at, _)| (code.as_str(), at.as_str()))
                        .collect();
                    assert_eq!(at, [("U4002", "each")], "{edition} map({args})");
                }
                assert_eq!(first.get_or_insert_with(|| found.clone()), &found);
            }
        }
    }
}

/// A function value that has a label of its own runs under it, over an unlabeled list too.
#[test]
fn a_labeled_function_has_one_verdict_in_every_argument_order() {
    for edition in EDITIONS {
        for label in ["secret ", ""] {
            let mut first = None;
            for args in ["xs, each: f", "xs: xs, each: f", "each: f, xs: xs"] {
                let source = format!(
                    "module m\n\nruns(f: LABEL fn(Int) -> Int uses @console: Console[print], xs: List[Int]) -> Unit\n  uses @console: Console[print]\n=\n  const r = map({args})\n  unit\n"
                )
                .replace("LABEL ", label);
                let found = check(edition, &source);
                if label.is_empty() {
                    assert!(found.is_empty(), "{edition} map({args}): {found:?}");
                } else {
                    let at: Vec<_> = found
                        .iter()
                        .map(|(code, at, _)| (code.as_str(), at.as_str()))
                        .collect();
                    assert_eq!(
                        at,
                        [("U4001", "f"), ("U4002", "f")],
                        "{edition} map({args})"
                    );
                }
                assert_eq!(first.get_or_insert_with(|| found.clone()), &found);
            }
        }
    }
}

/// `first_where` stops at the first element its predicate accepts, so the predicate's effects
/// run under the label of its result too, over an unlabeled list and in every order.
#[test]
fn a_predicate_with_a_labeled_result_has_one_verdict_in_every_argument_order() {
    for edition in EDITIONS {
        for keep in ["tells", "fn(n) -> tells(n)", "(fn(n) -> tells(n))"] {
            for label in ["secret ", ""] {
                let mut first = None;
                for args in ["xs, keep: KEEP", "xs: xs, keep: KEEP", "keep: KEEP, xs: xs"] {
                    let args = args.replace("KEEP", keep);
                    let source = format!(
                        "module m\n\ntells(n: Int) -> LABEL Bool\n  uses @console: Console[print]\n=\n  @console.print(\"{{n}}\")\n  n > 1\n\nruns(xs: List[Int]) -> Unit\n  uses @console: Console[print]\n=\n  const r = first_where({args})\n  unit\n"
                    )
                    .replace("LABEL ", label);
                    let found = check(edition, &source);
                    if label.is_empty() {
                        assert!(found.is_empty(), "{edition} first_where({args}): {found:?}");
                    } else {
                        let codes: Vec<_> =
                            found.iter().map(|(code, _, _)| code.as_str()).collect();
                        assert_eq!(codes, ["U4002"], "{edition} first_where({args}): {found:?}");
                    }
                    assert_eq!(first.get_or_insert_with(|| found.clone()), &found);
                }
            }
        }
    }
}

/// The functions the programs below declare: `using` takes a function without effects and may
/// call it under the label of `d`, and `wraps` returns one.
const PARTS: &str = r#"module m

kind Oops = Bad | Worse

say(n: Int) -> Int
  uses @console: Console[print]
=
  @console.print("n")
  n

pure(n: Int) -> Int = n

using(f: fn(Int) -> Int, d: LABEL Int) -> Int
=
  const n: LABEL Int = if d > 1 then f(1) else 0
  1

wraps(f: fn(Int) -> Int, d: LABEL Int) -> fn(Int) -> Int
=
  const n: LABEL Int = if d > 1 then f(1) else 0
  fn(k) -> k

"#;

/// A lambda or a parameter that is only a part of the argument is not what the callee runs: it
/// is checked as anywhere else, with the same verdict in every order and for every label.
#[test]
fn a_part_of_an_argument_is_not_the_argument() {
    let parts = [
        "PART.wraps(d)",
        "if 1 > 2 then pure else PART.wraps(d)",
        "if PART.using(d) == 1 then pure else pure",
        "if not (PART.using(d) == 1) then pure else pure",
        "if [PART.using(d)].len == 1 then pure else pure",
        "if \"{PART.using(1)}\".len == 1 then pure else pure",
        "(if PART.using(d) in 0..5 then pure else pure)",
    ];
    let givens = [
        ("(fn(n: Int) -> say(n))", "uses", "U3003"),
        (
            "(fn(n: Int) -> if n > 0 then fail Bad else n)",
            "fails",
            "U3009",
        ),
        ("each", "uses", "U3006"),
        ("each", "fails", "U3006"),
    ];
    for edition in EDITIONS {
        for part in parts {
            for (given, clause, expected) in givens {
                for label in ["secret ", ""] {
                    let mut first = None;
                    for args in [
                        "[1, 2], each: ARG",
                        "xs: [1, 2], each: ARG",
                        "each: ARG, xs: [1, 2]",
                    ] {
                        let args = args.replace("ARG", &part.replace("PART", given));
                        let header = match (given, clause) {
                            ("each", clause) => format!("  {clause} of each\n"),
                            (_, "uses") => "  uses @console: Console[print]\n".to_owned(),
                            _ => "  fails Oops\n".to_owned(),
                        };
                        let source = format!(
                            "{PARTS}runs(each: fn(Int) -> Int, d: LABEL Int) -> Unit\n{header}=\n  const r = map({args})\n  unit\n"
                        )
                        .replace("LABEL ", label);
                        let found = check(edition, &source);
                        assert!(
                            found.iter().any(|(code, _, _)| code == expected),
                            "{edition} map({args}): {found:?}"
                        );
                        assert_eq!(
                            first.get_or_insert_with(|| found.clone()),
                            &found,
                            "{edition} map({args})"
                        );
                    }
                }
            }
        }
    }
}

/// A function value that a call gives is the argument's value, so the callee runs it: its
/// effects are allowed by the `of` clause, and run under the label of the list.
#[test]
fn a_function_a_call_gives_runs_as_the_argument() {
    for edition in EDITIONS {
        for label in ["secret ", ""] {
            for args in ["xs, each: gives(1)", "each: gives(1), xs: xs"] {
                let source = format!(
                    "{PARTS}gives(n: Int) -> fn(Int) -> Int uses @console: Console[print] = say\n\nruns(xs: LABEL List[Int]) -> Unit\n  uses @console: Console[print]\n=\n  const r = map({args})\n  unit\n"
                )
                .replace("LABEL ", label);
                let found = check(edition, &source);
                let at: Vec<_> = found
                    .iter()
                    .map(|(code, at, _)| (code.as_str(), at.as_str()))
                    .collect();
                // `gives` itself is refused: a function with effects is only an argument.
                let expected: &[_] = if label.is_empty() {
                    &[("U3006", "say")]
                } else {
                    &[("U3006", "say"), ("U4002", "gives(1)")]
                };
                assert_eq!(at, expected, "{edition} map({args}): {found:?}");
            }
        }
    }
}

/// `first_where` runs a parameter passed on up to the first element it accepts, so the label of
/// its result counts, as for a lambda and a function value, in every order.
#[test]
fn a_passed_on_predicate_with_a_labeled_result_has_one_verdict() {
    for edition in EDITIONS {
        for clause in ["uses", "fails"] {
            for (generic, element) in [("", "Int"), ("[T]", "T")] {
                for label in ["secret ", ""] {
                    let mut first = None;
                    for args in [
                        "xs, keep: f",
                        "xs: xs, keep: f",
                        "keep: f, xs: xs",
                        "keep: (f), xs: xs",
                    ] {
                        let handled = if clause == "fails" {
                            "\n    if error pass"
                        } else {
                            ""
                        };
                        let source = format!(
                            "module m\n\nfinds{generic}(f: fn({element}) -> LABEL Bool, xs: List[{element}]) -> Unit\n  {clause} of f\n=\n  const r = first_where({args}){handled}\n  unit\n"
                        )
                        .replace("LABEL ", label);
                        let found = check(edition, &source);
                        if label.is_empty() {
                            assert!(found.is_empty(), "{edition} first_where({args}): {found:?}");
                        } else {
                            let at: Vec<_> = found
                                .iter()
                                .map(|(code, at, _)| (code.as_str(), at.as_str()))
                                .collect();
                            assert_eq!(at, [("U4002", "f")], "{edition} first_where({args})");
                        }
                        assert_eq!(first.get_or_insert_with(|| found.clone()), &found);
                    }
                }
            }
        }
    }
}

/// A parameter passed on in a branch runs under the branch's condition, also when another
/// argument is checked after it.
#[test]
fn a_parameter_in_a_branch_has_one_verdict_in_every_argument_order() {
    for edition in EDITIONS {
        for label in ["secret ", ""] {
            let mut first = None;
            for args in ["xs, each: ARG", "xs: xs, each: ARG", "each: ARG, xs: xs"] {
                let args = args.replace("ARG", "if d > 1 then each else pure");
                let source = format!(
                    "module m\n\npure(n: Int) -> Int = n\n\nruns(each: fn(Int) -> Int, xs: List[Int], d: LABEL Int) -> Unit\n  uses of each\n=\n  const r = map({args})\n  unit\n"
                )
                .replace("LABEL ", label);
                let found = check(edition, &source);
                if label.is_empty() {
                    assert!(found.is_empty(), "{edition} map({args}): {found:?}");
                } else {
                    assert!(
                        found
                            .iter()
                            .any(|(code, at, _)| code == "U4002" && at == "each"),
                        "{edition} map({args}): {found:?}"
                    );
                }
                assert_eq!(first.get_or_insert_with(|| found.clone()), &found);
            }
        }
    }
}

/// A lambda in only one branch of an `if` is checked last too, so its parameter takes its type
/// from the list and its effects run under the list's label, in every order.
#[test]
fn a_lambda_in_one_branch_has_one_verdict_in_every_argument_order() {
    for edition in EDITIONS {
        for label in ["secret ", ""] {
            for branches in ["fn(n) -> say(n) else pure", "pure else fn(n) -> say(n)"] {
                for args in ["xs, each: ARG", "xs: xs, each: ARG", "each: ARG, xs: xs"] {
                    let args = args.replace("ARG", &format!("if 1 > 2 then {branches}"));
                    let source = format!(
                        "{PARTS}runs(xs: LABEL List[Int]) -> Unit\n  uses @console: Console[print]\n=\n  const r = map({args})\n  unit\n"
                    )
                    .replace("LABEL ", label);
                    let found = check(edition, &source);
                    let at: Vec<_> = found
                        .iter()
                        .map(|(code, at, _)| (code.as_str(), at.as_str()))
                        .collect();
                    let expected: &[_] = if label.is_empty() {
                        &[]
                    } else {
                        &[("U4002", "say(n)")]
                    };
                    assert_eq!(at, expected, "{edition} map({args}): {found:?}");
                }
            }
        }
    }
}

/// A lambda whose list, or whose key, is a lambda too, which is refused for its type: what
/// decides the label it runs under is never known, so it is checked as a lambda without
/// effects, and no label is reported.
#[test]
fn an_ill_typed_call_reports_no_label() {
    for edition in EDITIONS {
        for (body, since, expected) in [
            (
                "map(each: (fn(n: Int) -> n), xs: fn(k: Int) -> k)",
                "0.2",
                &["U2001"][..],
            ),
            (
                "map(each: (fn(n: Int) -> say(n)), xs: fn(k: Int) -> k)",
                "0.2",
                &["U2001", "U3003"],
            ),
            (
                "edit m.update(change: (fn(n: Int) -> say(n)), key: fn(k: Int) -> k, initial: 0)",
                "0.5",
                &["U2001", "U3003"],
            ),
        ] {
            if *edition < since {
                continue;
            }
            let call = if body.starts_with("edit") {
                format!("  var m: Map[Int, Int] = empty_map()\n  {body}\n")
            } else {
                format!("  const r = {body}\n")
            };
            let source = format!(
                "{PARTS}runs() -> Unit\n  uses @console: Console[print]\n=\n{call}  unit\n"
            )
            .replace("LABEL ", "");
            let codes: BTreeSet<String> = check(edition, &source)
                .into_iter()
                .map(|(code, _, _)| code)
                .collect();
            let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
            assert_eq!(codes, expected, "{edition} {body}");
        }
    }
}

/// Whether a map has the key decides whether `update` calls its function, so a labeled key
/// counts wherever it is written, for a map with no label too.
#[test]
fn a_labeled_key_has_one_verdict_in_every_argument_order() {
    for edition in ["0.5", "0.6"] {
        for change in ["adds", "fn(n) -> adds(n)", "(fn(n) -> adds(n))"] {
            for label in ["secret ", ""] {
                let mut first = None;
                for args in [
                    "key: k, initial: 0, change: CHANGE",
                    "key: k, change: CHANGE, initial: 0",
                    "initial: 0, change: CHANGE, key: k",
                    "change: CHANGE, key: k, initial: 0",
                    "change: CHANGE, initial: 0, key: k",
                ] {
                    let args = args.replace("CHANGE", change);
                    let source = format!(
                        "module m\n\nadds(n: Int) -> Int\n  uses @console: Console[print]\n=\n  @console.print(\"{{n}}\")\n  n + 1\n\nruns(k: LABEL Int) -> Unit\n  uses @console: Console[print]\n=\n  var m: Map[Int, Int] = empty_map()\n  edit m.set(key: 1, value: 5)\n  edit m.update({args})\n  unit\n"
                    )
                    .replace("LABEL ", label);
                    let found = check(edition, &source);
                    if label.is_empty() {
                        assert!(found.is_empty(), "{edition} update({args}): {found:?}");
                    } else {
                        let codes: Vec<_> =
                            found.iter().map(|(code, _, _)| code.as_str()).collect();
                        assert_eq!(
                            codes,
                            ["U4001", "U4002"],
                            "{edition} update({args}): {found:?}"
                        );
                    }
                    assert_eq!(first.get_or_insert_with(|| found.clone()), &found);
                }
            }
        }
    }
}

/// A lambda in parentheses or in a branch is checked after the other arguments, and still
/// against the bindings taken where it is written: a `take` written after it does not count as
/// before it (`spec/17 §3` rules 3 and 4).
#[test]
fn a_take_after_a_lambda_in_parentheses_is_judged_as_written() {
    for edition in EDITIONS {
        for (args, code) in [
            ("f: fn(n) -> n + ys.len, ys: take ys", "U2017"),
            ("f: (fn(n) -> n + ys.len), ys: take ys", "U2018"),
            (
                "f: if 1 > 2 then fn(n) -> n else fn(n) -> n + ys.len, ys: take ys",
                "U2018",
            ),
            ("ys: take ys, f: (fn(n) -> n + ys.len)", "U2017"),
        ] {
            let source = format!(
                "module m\n\nruns(f: fn(Int) -> Int, take ys: List[Int]) -> Int\n  uses of f\n=\n  const n = f(ys.len)\n  n\n\nbody() -> Int\n=\n  const ys = [1, 2]\n  const r = runs({args})\n  r\n"
            );
            let codes: Vec<String> = check(edition, &source)
                .into_iter()
                .map(|(code, _, _)| code)
                .collect();
            // From edition 0.6 a `take` with an earlier use in its call is U2018.
            let expected: &[&str] = if code == "U2018" && *edition < "0.6" {
                &[]
            } else {
                &[code]
            };
            assert_eq!(codes, expected, "{edition} runs({args})");
        }
    }
}

/// The editions that check the rules of a lambda's body again with its final program counter.
const SETTLED: &[&str] = &["0.2", "0.3", "0.4", "0.5", "0.6"];

/// What the programs below declare: `pick` and `hold` tell `f` whether `a` is above what `g`
/// gives.
const RULES: &str = r#"trusted module m

kind Bad = Odd | Even

pub policy opened
  from secret Int
  to Int
  via open_it
  purpose "release one number"
  owner privacy

open_it(n: secret Int) -> Int = n

pub policy lowered
  from secret Int
  to internal Int
  via lower_it
  purpose "lower one number"
  owner privacy

lower_it(n: secret Int) -> internal Int = n

pub policy tried
  from secret Int
  to Int
  via try_it
  purpose "release one number or fail"
  owner privacy

try_it(n: secret Int) -> Int
  fails Bad
=
  if n == 5 then fail Odd else n

risky(n: Int) -> Int
  fails Bad
=
  if n == 5 then fail Odd else n

once(f: fn(Int) -> Int) -> Int
  fails Bad
  fails of f
=
  const r = f(1)
    if error pass
  r

pick[T: Ord, U](a: T, f: fn(Bool) -> U, g: fn() -> T) -> U
  uses of f
=
  const b = g()
  f(a > b)

hold[T: Ord](a: T, f: fn(Bool) -> Result[Int, Bad], g: fn() -> T) -> Int
  uses of f
=
  const b = g()
  const r = f(a > b)
  1

"#;

/// Each rule of the program counter that can stand in a lambda's body gives the same errors, word
/// for word, whether the argument that decides the program counter is written before the lambda or
/// after it, and none when that argument is unlabeled.
#[test]
fn a_rule_in_a_lambda_has_one_verdict_in_every_argument_order() {
    let bodies = [
        ("pick", "opened(s)", 1),
        ("pick", "s.opened()", 1),
        ("pick", "lowered(s)", 1),
        ("pick", "if x then opened(s) else 0", 1),
        ("pick", "[1].map(each: fn(y) -> opened(s)).len", 1),
        ("pick", "pick(1, f: fn(y) -> opened(s), g: fn() -> 2)", 1),
        ("hold", "attempt risky(1)", 1),
        ("hold", "attempt h(1)", 1),
        ("hold", "attempt p(1)", 1),
        // A policy that can fail answers to two rules.
        ("hold", "attempt tried(s)", 2),
        (
            "hold",
            "attempt once(fn(y) -> if y > 1 then fail Odd else y)",
            2,
        ),
    ];
    for edition in SETTLED {
        for (callee, body, errors) in bodies {
            for label in ["secret ", ""] {
                let mut first = None;
                for lambda in [format!("fn(x) -> {body}"), format!("(fn(x) -> {body})")] {
                    for given in ["fn() -> d", "(fn() -> d)"] {
                        let args = ["a: 0".into(), format!("f: {lambda}"), format!("g: {given}")];
                        for order in orders(&args) {
                            let call = format!("{callee}({})", order.join(", "));
                            let source = format!(
                                "{RULES}runs(d: {label}Int, s: secret Int, h: fn(Int) -> Int fails Bad, p: fn(Int) -> Int) -> Int\n  fails Bad\n  fails of p\n=\n  const r = {call}\n  const n = p(1)\n    if error pass\n  n\n"
                            );
                            let mut found = check(edition, &source);
                            if label.is_empty() {
                                assert!(found.is_empty(), "{edition} `{call}`: {found:?}");
                            } else {
                                // The label of a policy's failure is one more error (U4001)
                                // where the program counter is known before the call.
                                found.retain(|(code, _, _)| code != "U4001");
                                assert_eq!(found.len(), errors, "{edition} `{call}`: {found:?}");
                                assert!(
                                    found.iter().all(|(code, _, _)| code == "U4002"),
                                    "{edition} `{call}`: {found:?}"
                                );
                            }
                            assert_eq!(
                                first.get_or_insert_with(|| found.clone()),
                                &found,
                                "{edition} `{call}`"
                            );
                        }
                    }
                }
            }
        }
    }
}
