//! The task switch rule for a generic function that is named and not called, or called without an
//! argument that shows its type arguments (`spec/27 §8` rule 5): they are known by the type that
//! the value flows into, and a call of the value does not show them.
//!
//! Each place is one small program, whose generic function hands its data to another one, where
//! they decide a loop. There is no recursion, so no depth floor. Each is checked three times:
//! - with `secret` data: every diagnostic is the U4002 of the rule, and there is at least one;
//! - with `internal` data: accepted, as a call is;
//! - with `secret` data that decide no check point: accepted.
//!
//! A new way to pass a function on without calling it needs a row here.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use una_check::{ModuleInput, PackageInput, check_names, check_types};
use una_diag::Diagnostic;
use una_project::parse_manifest;
use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

/// A place: its name, what it is, its declarations and the body of the started function.
struct Place {
    name: &'static str,
    what: &'static str,
    items: &'static str,
    body: &'static str,
}

/// What the data are, and whether they decide the loop.
#[derive(Clone, Copy, Debug)]
enum Variant {
    /// `secret` data decide it.
    Secret,
    /// `internal` data decide it.
    Internal,
    /// `secret` data are only passed to it.
    Carried,
}

/// The declarations that every place shares. `<X>` is the condition around the loop.
const SHARED: &str = r#"lo() -> secret Int = 5

step(i: Int) -> Int = if i > 5 then 0 else i + 1

spin[T: Ord](x: T, lo: T) -> Unit
=
  if <X>
    unit
  else
    for i in 0..<50
      const s = step(i)
      unit

mid[T: Ord](x: T, lo: T) -> Int
=
  spin(x, lo: lo)
  0

one1[T: Ord](x: T) -> Int
=
  spin(x, lo: x)
  0

stp[T: Ord](acc: Int, x: T) -> Int
=
  spin(x, lo: x)
  acc
"#;

const PLACES: &[Place] = &[
    Place {
        name: "direct",
        what: "called",
        items: r#""#,
        body: r#"  const r = mid(key, lo: lo())"#,
    },
    Place {
        name: "argument",
        what: "by name as an argument",
        items: r#"run_it(f: fn(secret Int, secret Int) -> Int, key: secret Int) -> Int = f(key, lo())"#,
        body: r#"  const r = run_it(mid, key: key)"#,
    },
    Place {
        name: "generic_receiver",
        what: "by name to a generic function",
        items: r#"apply[T](f: fn(T, T) -> Int, x: T, y: T) -> Int = f(x, y)"#,
        body: r#"  const r = apply(mid, x: key, y: lo())"#,
    },
    Place {
        name: "const",
        what: "bound with `const`",
        items: r#""#,
        body: r#"  const g: fn(secret Int, secret Int) -> Int = mid
  const r = g(key, lo())"#,
    },
    Place {
        name: "two_names",
        what: "through two names",
        items: r#"run_it(f: fn(secret Int, secret Int) -> Int, key: secret Int) -> Int = f(key, lo())"#,
        body: r#"  const g: fn(secret Int, secret Int) -> Int = mid
  const h = g
  const r = run_it(h, key: key)"#,
    },
    Place {
        name: "through_generic",
        what: "named in a generic function that a caller calls",
        items: r#"apply[T](f: fn(T, T) -> Int, x: T, y: T) -> Int = f(x, y)

passes[T: Ord](x: T, y: T) -> Int = apply(mid, x: x, y: y)"#,
        body: r#"  const r = passes(key, y: lo())"#,
    },
    Place {
        name: "field",
        what: "in a record field",
        items: r#"kind Held
  act: fn(secret Int, secret Int) -> Int
  id: Int

run_held(h: Held, key: secret Int) -> Int
=
  const f = h.act
  f(key, lo())"#,
        body: r#"  const r = run_held(Held(act: mid, id: 1), key: key)"#,
    },
    Place {
        name: "returned",
        what: "returned from a function",
        items: r#"pick() -> fn(secret Int, secret Int) -> Int = mid"#,
        body: r#"  const g = pick()
  const r = g(key, lo())"#,
    },
    Place {
        name: "handler",
        what: "in a handler's operation",
        items: r#"run_it(f: fn(secret Int, secret Int) -> Int, key: secret Int) -> Int = f(key, lo())

capability Duty
  op go(k: Int) -> Int

handler holds(x: secret Int, y: secret Int) for Duty
  op go(k) = run_it(mid, key: x)

serve(k: Int) -> Int
  uses @duty: Duty[go]
=
  @duty.go(k)"#,
        body: r#"  const r = serve(1) with @duty = holds(key, y: lo())"#,
    },
    Place {
        name: "map",
        what: "to `map`",
        items: r#""#,
        body: r#"  const r = [key].map(each: one1).len"#,
    },
    Place {
        name: "fold",
        what: "to `fold`",
        items: r#""#,
        body: r#"  const r = [key].fold(step: stp, initial: 0)"#,
    },
    Place {
        name: "made",
        what: "made by a call without arguments",
        items: r#"make[T: Ord]() -> fn(T, T) -> Int = fn(x, lo) -> mid(x, lo: lo)

run_it(f: fn(secret Int, secret Int) -> Int, key: secret Int) -> Int = f(key, lo())"#,
        body: r#"  const r = run_it(make(), key: key)"#,
    },
    Place {
        name: "made_public",
        what: "made by a call with only a `public` argument",
        items: r#"make[T: Ord](k: T) -> fn(T, T) -> Int = fn(x, lo) -> mid(x, lo: lo)

run_it(f: fn(secret Int, secret Int) -> Int, key: secret Int) -> Int = f(key, lo())"#,
        body: r#"  const r = run_it(make(1), key: key)"#,
    },
];

/// The program of `place` for `variant`.
fn program(place: &Place, variant: Variant) -> String {
    let condition = match variant {
        Variant::Secret | Variant::Internal => "x < lo",
        Variant::Carried => "1 > 2",
    };
    let text = format!(
        "module m\n\n{SHARED}\n{}\n\nworker(key: secret Int) -> Unit\n=\n{}\n  unit\n\npub main() -> Unit\n=\n  const key: secret Int = 90\n  tasks\n    start worker(key)\n",
        place.items, place.body
    )
    .replace("<X>", condition);
    match variant {
        Variant::Internal => text.replace("secret", "internal"),
        Variant::Secret | Variant::Carried => text,
    }
}

/// The diagnostics of the checker for `text`, a module of a package of edition 0.5.
fn check(text: &str) -> Vec<Diagnostic> {
    let manifest = "[package]\nname = \"t\"\nversion = \"0.1.0\"\nedition = \"0.5\"\n";
    let mut db = SourceDb::new();
    let mut interner = Interner::new();
    let manifest_id = db.add("una.toml", manifest.as_bytes());
    let settings = parse_manifest(manifest).0;
    let id = db.add("src/m.una", text.as_bytes());
    let lexed = lex_in(db.file(id), id, &mut interner, KeywordSet::V0_5);
    let parsed = parse(&lexed, id, &interner);
    assert!(
        lexed.errors.is_empty() && parsed.errors.is_empty(),
        "syntax errors: {:?}\n{text}",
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
        manifest: Some(manifest_id),
        settings: &settings,
        run: None,
        earlier_errors: false,
        locks: &[],
    };
    let mut all = check_names(&input);
    all.extend(check_types(&input).diagnostics);
    all
}

/// The places whose program for `variant` does not give what `expected` accepts, with what each
/// gives.
fn others(variant: Variant, expected: impl Fn(&[Diagnostic]) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for place in PLACES {
        let found = check(&program(place, variant));
        if !expected(&found) {
            let found: Vec<String> = found
                .iter()
                .map(|d| format!("{}: {}", d.code.as_str(), d.message))
                .collect();
            out.push(format!("{} ({}): {found:?}", place.name, place.what));
        }
    }
    out
}

#[test]
fn a_loop_that_secret_data_decide_is_refused_however_the_function_is_passed_on() {
    let others = others(Variant::Secret, |found| {
        !found.is_empty()
            && found.iter().all(|d| {
                d.code.as_str() == "U4002" && d.message.contains("in a program that starts tasks")
            })
    });
    assert!(others.is_empty(), "{}", others.join("\n"));
}

#[test]
fn a_loop_that_internal_data_decide_is_accepted_however_the_function_is_passed_on() {
    let others = others(Variant::Internal, |found| found.is_empty());
    assert!(others.is_empty(), "{}", others.join("\n"));
}

#[test]
fn secret_data_that_decide_no_check_point_are_accepted_however_the_function_is_passed_on() {
    let others = others(Variant::Carried, |found| found.is_empty());
    assert!(others.is_empty(), "{}", others.join("\n"));
}
