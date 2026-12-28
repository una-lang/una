//! The body fingerprint (`spec/32 §3` rule 4 step 2, ADR 0127 rule 5) and the fingerprints of the
//! runs of `let`s that step 3 compares, from a module's Core IR.
//!
//! A fingerprint is the SHA-256 of a body in the `una.core/1` encoding, written by the same
//! encoder as `una core --json` in its fingerprint mode: every span removed, every clause's
//! source text removed, and every binder name replaced by its first-occurrence ordinal. A
//! binder is every name Core binds in a body: a `let` or a tuple's names, a loop's variable and
//! state, an `on stop`'s state, a `together for`'s variable, a lambda's parameters, an arm's
//! binds, a handled error, `with`'s capability reference and `checked`'s `it`; and the names the
//! header binds, which come first: the type parameters, the parameters and the capability
//! references of `uses`. Every use of such a name (a variable, a term's variable, the names a
//! `start` captures, an operation's capability reference) is written as the same ordinal.
//! Values, capability references and type parameters count their ordinals apart. A global name
//! (a function, a constructor, a kind, a predicate) is a path and keeps its name. The header, its
//! contract included, is outside the hash: a function renamed with a changed contract keeps its
//! fingerprint.
//!
//! The renaming is injective within each namespace, and a namespace is fixed by the position a
//! name is written in; what the fingerprint leaves out (spans, a clause's source text, the text
//! of an `exhaustive` goal, what inference adds to an `of` lambda) is derived from what it keeps.
//! So two bodies have one encoding only when one is the other with its local names renamed one
//! to one: an equal fingerprint never joins two bodies that compute different things. The
//! converse does not hold, which is the safe direction: a renaming that merges two shadowed names
//! into one, or splits one, changes the fingerprint (a `new` and a `removed`, which the guarantee
//! diff reports, never a hidden change).
//!
//! The symbols of a module are its functions `m.f`, its handlers' operations `m.h.op`, its
//! predicates `m.p`, and the lambdas of the source in each of them, `m.f#k`, numbered from 1 in
//! source order (the pre-order of the body, a lambda before the lambdas in its own body). A
//! lambda Core makes for a function used as a value (`Lambda.function`) is not a lambda of the
//! source and is not a symbol.
//!
//! The runs of a body (design D3 of #2569): for each chain of `let`s (a `let` whose body is the
//! next), every contiguous run of 1 to [`RUN_CAP`] of them, closed by the value of its last `let`.
//! Only functions and handlers' operations have runs; an extraction longer than the cap shows as a
//! `new` function and a changed body, which the diff reports. Cost, for a body whose encoding has
//! n bytes and whose chains hold L `let`s in all: O(n log b) for the body fingerprint, and
//! O(L · cap) runs of at most cap `let`s each, so O(L · cap² · s) for `let`s of encoded size at
//! most s: linear in L, since the cap is fixed.

use sha2::{Digest, Sha256};
use una_core::{Bound, Decl, Expr, LoopSource, Module, Rhs};

use super::identity::{Fingerprint, Symbol, SymbolKind};
use crate::core_json::{self, Seed};

/// The longest run of `let`s whose fingerprint step 3 compares (design D3 of #2569).
pub const RUN_CAP: usize = 32;

/// A fingerprint could not be computed: the encoder failed, which is an internal error.
#[derive(Debug)]
pub struct FingerprintError(serde_json::Error);

impl std::fmt::Display for FingerprintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "encoding a body for its fingerprint failed: {}", self.0)
    }
}

impl std::error::Error for FingerprintError {}

impl From<serde_json::Error> for FingerprintError {
    fn from(error: serde_json::Error) -> Self {
        FingerprintError(error)
    }
}

fn digest(text: &str) -> Fingerprint {
    Fingerprint(Sha256::digest(text.as_bytes()).into())
}

/// The fingerprint of `body`, whose header binds the names of `seed`.
fn body(expr: &Expr, seed: &Seed) -> Result<Fingerprint, FingerprintError> {
    Ok(digest(&core_json::body_text(expr, seed)?))
}

/// The symbols with a body of `module`, in declaration order, each lambda after the declaration
/// it is in: its functions, its handlers' operations, its predicates and their lambdas, each with
/// its body fingerprint and, for a function or a handler's operation, the fingerprints of its
/// runs of `let`s, sorted, one for each run.
///
/// # Errors
///
/// [`FingerprintError`] when the encoder fails, which is an internal error.
pub fn module_symbols(module: &Module) -> Result<Vec<Symbol>, FingerprintError> {
    let mut symbols = Vec::new();
    for decl in &module.decls {
        match decl {
            Decl::Fun(fun) => {
                let seed = Seed {
                    types: fun.type_params.iter().map(String::as_str).collect(),
                    values: fun.params.iter().map(|(name, _)| name.as_str()).collect(),
                    caps: fun.uses.iter().map(|u| u.cap.as_str()).collect(),
                };
                let name = format!("{}.{}", module.path, fun.name);
                declaration(&mut symbols, SymbolKind::Function, name, &fun.body, &seed)?;
            }
            Decl::Handler {
                name: handler,
                params,
                uses,
                ops,
                ..
            } => {
                for op in ops {
                    let mut values: Vec<&str> = params.iter().map(|(n, _)| n.as_str()).collect();
                    values.extend(op.params.iter().map(String::as_str));
                    let seed = Seed {
                        types: Vec::new(),
                        values,
                        caps: uses.iter().map(|u| u.cap.as_str()).collect(),
                    };
                    let name = format!("{}.{handler}.{}", module.path, op.name);
                    declaration(
                        &mut symbols,
                        SymbolKind::HandlerOperation,
                        name,
                        &op.body,
                        &seed,
                    )?;
                }
            }
            Decl::Pred {
                name, params, body, ..
            } => {
                let seed = Seed {
                    types: Vec::new(),
                    values: params.iter().map(|(n, _)| n.as_str()).collect(),
                    caps: Vec::new(),
                };
                let name = format!("{}.{name}", module.path);
                declaration(&mut symbols, SymbolKind::Predicate, name, body, &seed)?;
            }
            Decl::Alias { .. } | Decl::Data { .. } | Decl::Cap { .. } | Decl::Policy { .. } => {}
        }
    }
    Ok(symbols)
}

/// Adds the symbol of one declaration's body, then the symbols of its lambdas.
fn declaration(
    symbols: &mut Vec<Symbol>,
    kind: SymbolKind,
    name: String,
    expr: &Expr,
    seed: &Seed,
) -> Result<(), FingerprintError> {
    let fingerprint = body(expr, seed)?;
    let found = walk(expr);
    let let_runs = if matches!(kind, SymbolKind::Function | SymbolKind::HandlerOperation) {
        runs(&found.chains)?
    } else {
        Vec::new()
    };
    let lambdas = found
        .lambdas
        .iter()
        .enumerate()
        .map(
            |(i, (params, lambda_body))| -> Result<Symbol, FingerprintError> {
                let seed = Seed {
                    types: Vec::new(),
                    values: params.clone(),
                    caps: Vec::new(),
                };
                Ok(Symbol {
                    kind: SymbolKind::Lambda,
                    name: format!("{name}#{}", i + 1),
                    fingerprint: body(lambda_body, &seed)?,
                    runs: Vec::new(),
                })
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    symbols.push(Symbol {
        kind,
        name,
        fingerprint,
        runs: let_runs,
    });
    symbols.extend(lambdas);
    Ok(())
}

/// The fingerprints of every run of 1 to [`RUN_CAP`] `let`s of `chains`, sorted. Two runs that
/// are one but for their names give the same fingerprint twice: with one of them moved out, the
/// other must not hide that it went.
fn runs(chains: &[Vec<&Expr>]) -> Result<Vec<Fingerprint>, FingerprintError> {
    let mut runs = Vec::new();
    for chain in chains {
        for end in 0..chain.len() {
            for start in end.saturating_sub(RUN_CAP - 1)..=end {
                if let Some(run) = chain.get(start..=end) {
                    runs.push(digest(&core_json::run_text(run)?));
                }
            }
        }
    }
    runs.sort_unstable();
    Ok(runs)
}

/// What a walk of a body finds, in source order.
struct Walk<'e> {
    /// Each maximal chain of `let`s: a `let`, then its body while that is a `let`.
    chains: Vec<Vec<&'e Expr>>,
    /// Each lambda of the source: its parameters' names and its body.
    lambdas: Vec<(Vec<&'e str>, &'e Expr)>,
}

/// An item of the walk's stack.
enum Item<'e> {
    Expr(&'e Expr),
    /// A lambda of the source, numbered when it is popped, so in pre-order.
    Lambda(Vec<&'e str>, &'e Expr),
}

/// Walks `root` in pre-order (the order of the source, each node before its children, children
/// in the order of their fields) with an explicit stack, so a long chain of `let`s takes no
/// recursion (#2339). O(n) in the number of nodes.
fn walk(root: &Expr) -> Walk<'_> {
    let mut found = Walk {
        chains: Vec::new(),
        lambdas: Vec::new(),
    };
    let mut stack = vec![Item::Expr(root)];
    while let Some(item) = stack.pop() {
        let expr = match item {
            Item::Expr(expr) => expr,
            Item::Lambda(params, body) => {
                found.lambdas.push((params, body));
                stack.push(Item::Expr(body));
                continue;
            }
        };
        // The children, in source order; pushed reversed so the first is popped first.
        let mut children: Vec<Item<'_>> = Vec::new();
        if let Expr::Let { .. } = expr {
            let mut chain = Vec::new();
            let mut inner = expr;
            while let Expr::Let { value, body, .. } = inner {
                chain.push(inner);
                bound_children(value, &mut children);
                inner = body;
            }
            found.chains.push(chain);
            children.push(Item::Expr(inner));
        } else {
            expr_children(expr, &mut children);
        }
        stack.extend(children.into_iter().rev());
    }
    found
}

/// The expressions a `let`'s value holds: a nested expression, a lambda of the source, the
/// predicate of a `checked`.
fn bound_children<'e>(value: &'e Bound, children: &mut Vec<Item<'e>>) {
    match value {
        Bound::Expr(expr) => children.push(Item::Expr(expr)),
        Bound::Rhs(Rhs::Lambda {
            params,
            body,
            function: None,
        }) => children.push(Item::Lambda(
            params.iter().map(|(name, _)| name.as_str()).collect(),
            body,
        )),
        // A function used as a value: its body calls the function, it is not source.
        Bound::Rhs(Rhs::Lambda {
            body,
            function: Some(_),
            ..
        }) => children.push(Item::Expr(body)),
        Bound::Rhs(Rhs::Checked { predicate, .. }) => children.push(Item::Expr(predicate)),
        Bound::Rhs(
            Rhs::Atom(_)
            | Rhs::Tuple(_)
            | Rhs::Prim { .. }
            | Rhs::Call { .. }
            | Rhs::Apply { .. }
            | Rhs::Op { .. }
            | Rhs::Construct { .. }
            | Rhs::Field { .. }
            | Rhs::List(_)
            | Rhs::Declassify { .. },
        ) => {}
    }
}

fn loop_source_children<'e>(source: &'e LoopSource, children: &mut Vec<Item<'e>>) {
    match source {
        LoopSource::Until { cond, .. } => children.push(Item::Expr(cond)),
        LoopSource::List(_) | LoopSource::Range { .. } | LoopSource::Ever { .. } => {}
    }
}

/// The sub-expressions of an expression other than a `let`, in the order of its fields.
fn expr_children<'e>(expr: &'e Expr, children: &mut Vec<Item<'e>>) {
    match expr {
        Expr::Atom { .. }
        | Expr::Fail { .. }
        | Expr::Exit { .. }
        | Expr::Unreachable { .. }
        | Expr::Let { .. } => {}
        Expr::LetTuple { body, .. }
        | Expr::Tasks { body, .. }
        | Expr::Quiet { body, .. }
        | Expr::Attempt { body, .. }
        | Expr::Within { body, .. }
        | Expr::With { body, .. } => children.push(Item::Expr(body)),
        Expr::Start { task, .. } => children.push(Item::Expr(task)),
        Expr::Loop {
            source,
            body,
            on_stop,
            ..
        } => {
            loop_source_children(source, children);
            children.push(Item::Expr(body));
            if let Some(on_stop) = on_stop {
                children.push(Item::Expr(&on_stop.body));
            }
        }
        Expr::TogetherFor { source, task, .. } => {
            loop_source_children(source, children);
            children.push(Item::Expr(task));
        }
        Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => {
            children.extend(tasks.iter().map(Item::Expr));
        }
        Expr::If {
            then, otherwise, ..
        } => {
            children.push(Item::Expr(then));
            children.push(Item::Expr(otherwise));
        }
        Expr::Case {
            arms, otherwise, ..
        } => {
            children.extend(arms.iter().map(|arm| Item::Expr(&arm.body)));
            if let Some(otherwise) = otherwise {
                children.push(Item::Expr(otherwise));
            }
        }
        Expr::Handle { body, handler, .. } => {
            children.push(Item::Expr(body));
            children.push(Item::Expr(handler));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic
    )]

    use una_core::{Decl, Module};

    use super::{RUN_CAP, module_symbols, walk};
    use crate::core_json::{self, Seed};
    use crate::snapshot::identity::{Fingerprint, MatchKind, Symbol, SymbolKind, match_symbols};

    const MANIFEST: &str = "ita fingerprints\n  version 0.1.0\n  edition 0.5\n";

    /// The lock of a package with no dependency, as `una ita lock` writes it: a package of
    /// `ita.una` without one is U7009, and `load_files` reads no lock.
    const LOCK: &str = "-- Written by `una ita`; do not edit.\nlock 1\n\nsolver\n  encoding \"una-smt-1\"\n  name \"z3\"\n  version \"5.1.0\"\n  logic \"QF_UFLIA\"\n  steps 5000000\n  seed 0\n";

    /// The Core IR of the module `m` of a package whose only module is `source`, checked clean.
    fn module(source: &str) -> Module {
        let files = vec![
            ("ita.una".to_owned(), MANIFEST.to_owned()),
            ("src/m.una".to_owned(), source.to_owned()),
        ];
        let mut package = crate::package::load_files(&files).unwrap();
        package.lock = Some(package.sources.add("ita.lock", LOCK.as_bytes()));
        let analysis = crate::analyze(&package, None);
        let errors: Vec<String> = analysis
            .diagnostics
            .iter()
            .filter(|d| d.severity == una_diag::Severity::Error)
            .map(|d| format!("{}: {}", d.code.as_str(), d.message))
            .collect();
        assert!(errors.is_empty(), "{errors:?}\n{source}");
        analysis
            .program
            .modules
            .into_iter()
            .find(|m| m.path == "m")
            .expect("module m")
    }

    fn symbols(source: &str) -> Vec<Symbol> {
        module_symbols(&module(source)).unwrap()
    }

    fn symbol<'s>(symbols: &'s [Symbol], name: &str) -> &'s Symbol {
        symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no symbol {name} in {symbols:?}"))
    }

    fn fingerprint(source: &str, name: &str) -> Fingerprint {
        symbol(&symbols(source), name).fingerprint
    }

    const SUM: &str = "module m

pub f(a: Int, b: Int) -> Int
=
  const s = a + b
  const d = s * 2
  d - a
";

    #[test]
    fn renamed_binders_keep_the_fingerprint() {
        let renamed = "module m

pub f(x: Int, y: Int) -> Int
=
  const total = x + y
  const twice = total * 2
  twice - x
";
        assert_eq!(fingerprint(SUM, "m.f"), fingerprint(renamed, "m.f"));
    }

    #[test]
    fn a_changed_contract_keeps_the_fingerprint() {
        // ADR 0127 rule 5: the header, its contract included, is outside the hash.
        let contracted = "module m

pub f(a: Int, b: Int) -> Int
  requires a >= 0
  requires b >= 0
=
  const s = a + b
  const d = s * 2
  d - a
";
        assert_eq!(fingerprint(SUM, "m.f"), fingerprint(contracted, "m.f"));
    }

    #[test]
    fn a_changed_body_changes_the_fingerprint() {
        let changed = SUM.replace("d - a", "d + a");
        assert_ne!(fingerprint(SUM, "m.f"), fingerprint(&changed, "m.f"));
        // The order of the parameters is the body's: `a` and `b` swapped in the body is
        // another function.
        let swapped = SUM.replace("d - a", "d - b");
        assert_ne!(fingerprint(SUM, "m.f"), fingerprint(&swapped, "m.f"));
    }

    #[test]
    fn a_function_moved_within_its_module_keeps_its_fingerprint() {
        // Core numbers its temporaries (`%t<n>`) as it lowers: with `g` before `f`, the
        // temporaries of `f` may be numbered after those of `g`.
        let inc = "pub inc(a: Int) -> Int = a + 1\n";
        let f = "pub f(a: Int) -> Int = inc(inc(a)) * inc(a)\n";
        let g = "pub g(a: Int) -> Int = inc(inc(inc(a))) + inc(a)\n";
        let first = format!("module m\n\n{inc}\n{g}\n{f}");
        let second = format!("module m\n\n{inc}\n{f}\n{g}");
        let (first, second) = (symbols(&first), symbols(&second));
        for name in ["m.inc", "m.f", "m.g"] {
            assert_eq!(
                symbol(&first, name).fingerprint,
                symbol(&second, name).fingerprint,
                "{name}"
            );
            assert_eq!(
                symbol(&first, name).runs,
                symbol(&second, name).runs,
                "{name}"
            );
        }
        assert_ne!(
            symbol(&first, "m.f").fingerprint,
            symbol(&first, "m.g").fingerprint
        );
    }

    #[test]
    fn lambdas_are_named_by_their_ordinal_in_source_order() {
        let source = "module m

pub f(xs: List[Int]) -> List[Int]
=
  const positive = xs.filter(keep: fn(x) -> x > 0)
  positive.filter(keep: fn(x) -> x < 10)
";
        let found = symbols(source);
        let names: Vec<(&str, SymbolKind)> =
            found.iter().map(|s| (s.name.as_str(), s.kind)).collect();
        assert_eq!(
            names,
            vec![
                ("m.f", SymbolKind::Function),
                ("m.f#1", SymbolKind::Lambda),
                ("m.f#2", SymbolKind::Lambda),
            ]
        );
        assert_ne!(
            symbol(&found, "m.f#1").fingerprint,
            symbol(&found, "m.f#2").fingerprint
        );
        assert!(symbol(&found, "m.f#1").runs.is_empty());
        // A lambda's parameter renamed keeps its fingerprint and its enclosing function's.
        let renamed = symbols(&source.replace("fn(x) -> x > 0", "fn(n) -> n > 0"));
        for name in ["m.f", "m.f#1", "m.f#2"] {
            assert_eq!(
                symbol(&found, name).fingerprint,
                symbol(&renamed, name).fingerprint,
                "{name}"
            );
        }
    }

    #[test]
    fn an_extracted_function_is_matched_to_the_function_it_came_from() {
        let baseline = "module m

pub f(a: Int) -> Int
=
  const s = a + 1
  const d = s * 2
  d - a
";
        let current = "module m

pub g(a: Int) -> Int
=
  const s = a + 1
  const d = s * 2
  d

pub f(a: Int) -> Int
=
  const d = g(a)
  d - a
";
        let (baseline, current) = (symbols(baseline), symbols(current));
        let g = symbol(&current, "m.g");
        assert!(
            symbol(&baseline, "m.f").runs.contains(&g.fingerprint),
            "the body of g is a run of the old f"
        );
        let matches = match_symbols(&baseline, &current).unwrap();
        let of_g = matches
            .iter()
            .find(|m| m.current.map(|c| current[c].name.as_str()) == Some("m.g"))
            .unwrap();
        let from = baseline.iter().position(|s| s.name == "m.f").unwrap();
        assert_eq!(of_g.kind, MatchKind::ExtractedFrom { from });
        assert!(of_g.kind.is_heuristic());
    }

    #[test]
    fn a_function_renamed_with_renamed_binders_matches_as_renamed() {
        let renamed = "module m

pub sum_twice(x: Int, y: Int) -> Int
  requires x >= 0
=
  const total = x + y
  const twice = total * 2
  twice - x
";
        let (baseline, current) = (symbols(SUM), symbols(renamed));
        let matches = match_symbols(&baseline, &current).unwrap();
        assert_eq!(matches.len(), 1, "{matches:?}");
        assert_eq!(matches[0].kind, MatchKind::Renamed);
    }

    #[test]
    fn the_fingerprint_text_has_no_span_no_clause_text_and_no_written_name() {
        let source = "module m

pub f(alpha: Int) -> List[Int]
=
  const beta = alpha + 1
  [beta, alpha].filter(keep: fn(gamma) -> gamma > beta)
";
        let module = module(source);
        let Some(Decl::Fun(fun)) = module.decls.first() else {
            panic!("f is the first declaration");
        };
        let seed = Seed {
            types: Vec::new(),
            values: fun.params.iter().map(|(n, _)| n.as_str()).collect(),
            caps: Vec::new(),
        };
        let text = core_json::body_text(&fun.body, &seed).unwrap();
        for absent in ["\"span\"", "\"text\"", "alpha", "beta", "gamma", "\"file\""] {
            assert!(!text.contains(absent), "{absent} in {text}");
        }
        assert!(text.contains("\"v0\""), "{text}");
        // Two encodings of one body are the same bytes.
        assert_eq!(text, core_json::body_text(&fun.body, &seed).unwrap());
    }

    #[test]
    fn the_symbols_of_a_module_are_the_same_on_every_run() {
        let source = "module m

pub f(xs: List[Int]) -> List[Int] = xs.filter(keep: fn(x) -> x > 0)

pub g(a: Int) -> Int
=
  const s = a + 1
  s * s
";
        assert_eq!(symbols(source), symbols(source));
    }

    #[test]
    fn the_runs_of_a_long_chain_are_bounded_by_the_cap() {
        // L `let`s give at most L * RUN_CAP runs, not L * (L + 1) / 2: the work is linear in L.
        let length = 300;
        let mut source = String::from("module m\n\npub f(a: Int) -> Int\n=\n  const x0 = a + 1\n");
        for i in 1..length {
            source.push_str(&format!("  const x{i} = x{} + {i}\n", i - 1));
        }
        source.push_str(&format!("  x{}\n", length - 1));
        let module = module(&source);
        let Some(Decl::Fun(fun)) = module.decls.first() else {
            panic!("f is the first declaration");
        };
        let lets: usize = walk(&fun.body).chains.iter().map(Vec::len).sum();
        assert!(lets >= length, "{lets} lets");
        let found = module_symbols(&module).unwrap();
        let runs = &symbol(&found, "m.f").runs;
        assert!(runs.len() <= lets * RUN_CAP, "{} runs", runs.len());
        assert!(runs.len() >= length, "{} runs", runs.len());
        assert!(runs.windows(2).all(|w| w[0] <= w[1]), "sorted");
    }
}
