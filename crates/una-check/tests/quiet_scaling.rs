//! Scaling of the closure that marks calls `quiet` (S-39, S-42, #1515, `spec/26 §6` rule 4,
//! review L4 of #1551): `close_quiet` closes the functions that can append an event of their
//! own over the reversed call edges with one worklist, each function entered once, so it is
//! linear in the call edges, and each call under a raised program counter is then judged by one
//! set lookup. A chain of `n` functions down to one operation, each of them called under a
//! `secret` branch, would take quadratic time with a search of the callee's calls per quiet
//! call. Timed, since the closure has no counter, by the shared helper of
//! `una-cli/tests/common/timing.rs` (#1197), over a span of 8 times the size against a bound of
//! 24 times, which separates linear (about 8 times) from quadratic (about 64 times) on a shared
//! machine. The marks are counted too: every one of the `n` calls under a branch, and no other
//! call, is `quiet` in Core, so the test also fails on a closure that stops short of the chain.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::time::{Duration, Instant};

#[path = "../../una-cli/tests/common/timing.rs"]
mod timing;

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

const MANIFEST: &str = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n";

/// A module of `n` functions `f<i>`, each calling `f<i+1>` at a `public` program counter, the
/// last one performing an operation of a capability that accepts `secret`, and `n` functions
/// `g<i>`, each calling `f<i>` under a `secret` branch.
fn app(n: usize) -> String {
    let mut text = String::from(
        "module app\n\ncapability Sink\n  op put(x: Int) -> Unit\n    accepts secret\n",
    );
    for i in 0..n {
        let body = if i + 1 == n {
            "@sink.put(k)".to_owned()
        } else {
            format!("f{}(k)", i + 1)
        };
        text.push_str(&format!(
            "\nf{i}(k: Int) -> Unit\n  uses @sink: Sink[put]\n=\n  {body}\n"
        ));
    }
    for i in 0..n {
        text.push_str(&format!(
            "\npub g{i}(s: secret Int) -> Unit\n  uses @sink: Sink[put]\n=\n  if s > 0\n    f{i}(1)\n  else\n    unit\n"
        ));
    }
    text
}

/// The codes of the package of size `n`, the number of `quiet` marks in its Core, and the time
/// its type check took.
fn checked(n: usize) -> (Vec<String>, usize, Duration) {
    checked_text(MANIFEST, &app(n))
}

/// As [`checked`], for the module `app` of the source `text`.
fn checked_text(manifest_text: &str, text: &str) -> (Vec<String>, usize, Duration) {
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest = db.add("una.toml", manifest_text.as_bytes());
    let settings = parse_manifest(manifest_text).0;
    let id = db.add("src/app.una", text.as_bytes());
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_3);
    let parsed = parse(&lexed, id, &interner);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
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
    assert!(check_names(&input).is_empty());
    let started = Instant::now();
    let check = check_types(&input);
    let took = started.elapsed();
    let marks = check
        .program
        .modules
        .iter()
        .map(|module| {
            una_core::print_module(module)
                .lines()
                .filter(|line| line.trim() == "quiet")
                .count()
        })
        .sum();
    (
        check
            .diagnostics
            .iter()
            .map(|d| format!("{} {}", d.code.as_str(), d.message))
            .collect(),
        marks,
        took,
    )
}

/// The package is accepted and marks exactly the `n` calls under a branch `quiet` at every
/// size; 8 times the size takes less than 24 times as long, by the shared helper of
/// `una-cli/tests/common/timing.rs`.
#[test]
fn marking_calls_quiet_through_a_chain_scales_linearly() {
    let sizes = [250, 2_000];
    for &n in &[3, sizes[0]] {
        let (codes, marks, _) = checked(n);
        assert_eq!(codes, Vec::<String>::new(), "a chain of {n} functions");
        assert_eq!(marks, n, "a chain of {n} functions: the quiet calls");
    }
    timing::assert_growth(
        "marking calls quiet",
        &sizes,
        0.0,
        timing::FLOOR,
        24.0,
        |n| {
            let (codes, marks, took) = checked(n);
            assert_eq!(codes, Vec::<String>::new(), "a chain of {n} functions");
            assert_eq!(marks, n, "a chain of {n} functions: the quiet calls");
            took.as_secs_f64()
        },
    );
}

/// What the lambdas in [`lambdas`] multiply.
#[derive(Clone, Copy, Debug)]
enum Many {
    /// `n` calls, each with a lambda that calls a policy.
    Bodies,
    /// One lambda with `n` calls of the policy.
    Rules,
    /// 40 calls whose lambdas nest `n` deep, the innermost one calling the policy.
    Nested,
    /// 40 predicates over a list whose elements have a type `n` deep.
    Wide,
}

impl Many {
    /// How many calls of the policy a program of size `n` has.
    fn calls(self, n: usize) -> usize {
        match self {
            Self::Bodies | Self::Rules => n,
            Self::Nested | Self::Wide => 40,
        }
    }
}

/// A module whose lambdas, given for `of` parameters, call a policy under a program counter that
/// a later argument, or the lambda's own result, decides from `n`, labeled `label`.
fn lambdas(many: Many, n: usize, label: &str) -> String {
    let mut text = format!(
        "trusted module app\n\npub policy opened\n  from secret Int\n  to Int\n  via open_it\n  purpose \"release one number\"\n  owner privacy\n\nopen_it(n: secret Int) -> Int = n\n\npick[T: Ord](a: T, f: fn(Bool) -> Int, g: fn() -> T) -> Int\n  uses of f\n=\n  let b = g()\n  f(a > b)\n\npub run(s: secret Int, n: {label}Int) -> Int\n=\n"
    );
    let lines: Vec<String> = match many {
        Many::Bodies => vec!["pick(0, f: fn(x) -> opened(s), g: fn() -> n)".to_owned(); n],
        Many::Rules => vec![format!(
            "pick(0, f: fn(x) -> [{}].len, g: fn() -> n)",
            vec!["opened(s)"; n].join(", ")
        )],
        Many::Nested => {
            let mut call = "opened(s)".to_owned();
            for level in 0..n {
                let given = if level + 1 == n { "n" } else { "1" };
                call = format!("pick(0, f: fn(x{level}) -> {call}, g: fn() -> {given})");
            }
            vec![call; 40]
        }
        Many::Wide => {
            text.push_str(&format!(
                "  let v = [{}1{}]\n",
                "[".repeat(n),
                "]".repeat(n)
            ));
            vec!["v.first_where(keep: fn(x) -> opened(s) + x.len > n)".to_owned(); 40]
        }
    };
    for (index, line) in lines.iter().enumerate() {
        text.push_str(&format!("  let r{index} = {line}\n"));
    }
    text.push_str("  1\n");
    text
}

/// The rules that hold in the body of a lambda given for an `of` parameter are checked again
/// with the final program counter of the body (`spec/07 §7` rule 9), in time linear in the
/// lambdas, in the rules of one lambda, in how deep the lambdas nest and in the size of the
/// types that decide it: 8 times each takes less than 24 times as long. Each call of the policy
/// is refused once when the program counter ends above its `to`.
#[test]
fn settling_the_program_counter_of_lambda_bodies_scales_linearly() {
    // Deep nesting recurses deeply in the parser and the checker: a large stack, as `una` itself
    // runs them on.
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(settling_scales_linearly)
        .unwrap()
        .join()
        .unwrap();
}

/// The body of the test above, on its large stack.
fn settling_scales_linearly() {
    let manifest = format!("{MANIFEST}\n[trusted]\nmodules = [\"app\"]\n");
    for (many, sizes) in [
        (Many::Bodies, [100, 800]),
        (Many::Rules, [250, 2_000]),
        (Many::Nested, [3, 24]),
        (Many::Wide, [8, 64]),
    ] {
        let (codes, _, _) = checked_text(&manifest, &lambdas(many, sizes[0], "secret "));
        assert_eq!(codes.len(), many.calls(sizes[0]), "{many:?}: {codes:?}");
        assert!(
            codes
                .iter()
                .all(|code| code.starts_with("U4002 policy `opened`")),
            "{many:?}: {codes:?}"
        );
        timing::assert_growth(
            "settling the program counter of lambda bodies",
            &sizes,
            0.0,
            timing::FLOOR,
            24.0,
            |n| {
                let (codes, _, took) = checked_text(&manifest, &lambdas(many, n, ""));
                assert_eq!(codes, Vec::<String>::new(), "{many:?} of size {n}");
                took.as_secs_f64()
            },
        );
    }
}
