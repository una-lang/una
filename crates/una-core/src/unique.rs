//! The check that a declaration binds each name of a value once (`spec/09 §1` rule 3), which the
//! passes over Core IR rely on: a read of a name is of the one binding it has, and code that runs
//! again binds anew every name it binds ([`crate::NameUses::bound_in`]).
//!
//! `_`, the binder of a statement's `unit`, is the one name bound more than once, and no code
//! reads it. The name that a `with` gives a capability is not one of a value.

use std::collections::HashSet;

use crate::{Bound, Expr, Rhs};

/// The binder of a value that nothing reads.
const UNREAD: &str = "_";

/// The first name, in no particular order, that breaks the rule in the code of one declaration:
/// a name of a value bound twice, by `params` and the binders in `bodies`, or a read of `_`.
/// `None` when the rule holds. O(n · (1 + k)) expected time, for `bodies` of size n in which at
/// most k lambdas, `checked` predicates and tasks are nested in each other: the walk of the reads
/// passes each read through one more call per nested capture. O(n) memory.
pub fn misbound<'e>(
    params: impl IntoIterator<Item = &'e str>,
    bodies: impl IntoIterator<Item = &'e Expr>,
) -> Option<&'e str> {
    let mut bound: HashSet<&'e str> = HashSet::new();
    let mut twice: Option<&'e str> = None;
    let mut bind = |name: &'e str| {
        if name != UNREAD && !bound.insert(name) {
            twice = twice.or(Some(name));
        }
    };
    params.into_iter().for_each(&mut bind);
    let mut pending: Vec<&'e Expr> = Vec::new();
    for body in bodies {
        let mut reads_unread = false;
        crate::names::visit(body, &mut |name, _| reads_unread |= name == UNREAD);
        if reads_unread {
            return Some(UNREAD);
        }
        pending.push(body);
    }
    while let Some(expr) = pending.pop() {
        binders(expr, &mut bind);
        crate::depth::children(expr, &mut |child| pending.push(child));
    }
    twice
}

/// Calls `bind` with each name of a value that `expr` itself binds, those of the expressions
/// nested in it left out.
fn binders<'e>(expr: &'e Expr, bind: &mut dyn FnMut(&'e str)) {
    match expr {
        Expr::Let { name, value, .. } => {
            bind(name);
            match value.as_ref() {
                Bound::Rhs(Rhs::Lambda { params, .. }) => {
                    params.iter().for_each(|(name, _)| bind(name));
                }
                Bound::Rhs(Rhs::Checked { it, .. }) => bind(it),
                Bound::Rhs(_) | Bound::Expr(_) => {}
            }
        }
        Expr::LetTuple { names, .. } => names.iter().for_each(|(name, _)| bind(name)),
        Expr::Loop {
            var,
            state,
            on_stop,
            ..
        } => {
            bind(&var.0);
            state.iter().for_each(|(name, _)| bind(name));
            if let Some(on_stop) = on_stop {
                on_stop.state.iter().for_each(|(name, _)| bind(name));
            }
        }
        Expr::TogetherFor { var, .. } => bind(&var.0),
        Expr::Case { arms, .. } => {
            let binds = arms.iter().flat_map(|arm| arm.binds.iter().flatten());
            binds.for_each(|name| bind(name));
        }
        Expr::Handle { error, .. } => bind(error),
        // A capability is not a value (`spec/11 §2`, `H` and `ρ`).
        Expr::With { .. }
        | Expr::Atom { .. }
        | Expr::Exit { .. }
        | Expr::Fail { .. }
        | Expr::Unreachable { .. }
        | Expr::If { .. }
        | Expr::Together { .. }
        | Expr::FirstOf { .. }
        | Expr::Tasks { .. }
        | Expr::Start { .. }
        | Expr::Quiet { .. }
        | Expr::Attempt { .. }
        | Expr::Within { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Arm, Atom, Base, Ctor, ExitTag, Label, LoopSource, OnStop, Path, Source, Term, Type,
    };

    fn span() -> una_syntax::Span {
        una_syntax::Span::new(una_syntax::SourceDb::new().add("m.una", b""), 0, 0)
    }

    fn ty() -> Type {
        Type::Base {
            base: Base::Unit,
            refinements: Vec::new(),
            label: Label::public(),
        }
    }

    fn read(name: &str) -> Expr {
        Expr::Atom {
            atom: Atom::Var(name.to_owned()),
            span: span(),
        }
    }

    fn bind(name: &str, value: Bound, body: Expr) -> Expr {
        Expr::Let {
            name: name.to_owned(),
            ty: ty(),
            value: Box::new(value),
            body: Box::new(body),
            span: span(),
            written: false,
        }
    }

    fn unit() -> Bound {
        Bound::Rhs(Rhs::Atom(Atom::Unit))
    }

    fn lambda(param: &str, body: Expr) -> Bound {
        Bound::Rhs(Rhs::Lambda {
            params: vec![(param.to_owned(), ty())],
            body: Box::new(body),
            function: None,
        })
    }

    fn choose(then: Expr, otherwise: Expr) -> Expr {
        Expr::If {
            cond: Atom::Bool(true),
            then: Box::new(then),
            otherwise: Box::new(otherwise),
        }
    }

    /// A long block is a chain of `let`s as deep as it is long: the check walks it on a stack that
    /// one frame for each statement would overflow. The chain is left allocated, since the drop of
    /// the tree recurses once per level.
    #[test]
    fn a_long_chain_is_checked_on_a_small_stack() {
        let walk = || {
            let mut body = read("x");
            for i in 0..50_000 {
                body = bind(&format!("n{i}"), unit(), body);
            }
            let body = std::mem::ManuallyDrop::new(body);
            assert_eq!(misbound(["x"], [&*body]), None);
        };
        let thread = std::thread::Builder::new().stack_size(512 * 1024);
        thread.spawn(walk).unwrap().join().unwrap();
    }

    #[test]
    fn a_name_bound_once_is_accepted() {
        let body = bind("a", lambda("b", read("b")), bind("c", unit(), read("a")));
        assert_eq!(misbound(["x"], [&body]), None);
    }

    #[test]
    fn a_name_bound_twice_is_found_wherever_the_binders_stand() {
        // Of a parameter, one after the other, in a lambda, in two branches, in two bodies.
        let once = || bind("a", unit(), read("a"));
        assert_eq!(misbound(["a"], [&once()]), Some("a"));
        assert_eq!(misbound([], [&bind("a", unit(), once())]), Some("a"));
        let inner = bind("f", lambda("a", read("a")), once());
        assert_eq!(misbound([], [&inner]), Some("a"));
        assert_eq!(misbound([], [&choose(once(), once())]), Some("a"));
        assert_eq!(misbound([], [&once(), &once()]), Some("a"));
        let nested = bind("b", Bound::Expr(once()), once());
        assert_eq!(misbound([], [&nested]), Some("a"));
    }

    fn ctor() -> Ctor {
        Ctor {
            kind: Path {
                module: "m".to_owned(),
                name: "K".to_owned(),
            },
            name: "C".to_owned(),
            index: 0,
        }
    }

    fn stop() -> Expr {
        Expr::Exit {
            tag: ExitTag::Stop,
            state: Vec::new(),
            span: span(),
        }
    }

    /// A loop with a variable, a state and an `on stop` state of these names.
    fn repeat(var: &str, state: &str, on_stop: &str) -> Expr {
        Expr::Loop {
            source: Box::new(LoopSource::Ever { within: None }),
            var: Box::new((var.to_owned(), ty())),
            state: vec![(state.to_owned(), ty())],
            init: vec![Atom::Unit],
            body: Box::new(stop()),
            on_stop: Some(Box::new(OnStop {
                state: vec![(on_stop.to_owned(), ty())],
                body: read(on_stop),
            })),
            span: span(),
        }
    }

    /// Each place of an expression that binds a value, but for the `let`, with `name` there.
    fn places(name: &str) -> Vec<(&'static str, Expr)> {
        let checked = Rhs::Checked {
            value: Atom::Unit,
            it: name.to_owned(),
            predicate: Box::new(read(name)),
            formula: Term::Bool(true),
            ctor: ctor(),
            args: Vec::new(),
            arg_spans: Vec::new(),
            span: span(),
        };
        let tuple = |names: [&str; 2]| Expr::LetTuple {
            names: names.map(|name| (name.to_owned(), ty())).to_vec(),
            value: Atom::Unit,
            body: Box::new(read(name)),
            span: span(),
        };
        let arm = |binds: Vec<Option<String>>| Arm {
            ctor: ctor(),
            binds,
            body: read("x"),
        };
        let arms = |list: Vec<Arm>| Expr::Case {
            scrutinee: Atom::Var("x".to_owned()),
            arms: list,
            otherwise: None,
        };
        let named = || Some(name.to_owned());
        vec![
            ("lambda", bind("f", lambda(name, read(name)), read("f"))),
            ("checked", bind("f", Bound::Rhs(checked), read("f"))),
            ("first of a tuple", tuple([name, "t"])),
            ("second of a tuple", tuple(["t", name])),
            ("loop variable", repeat(name, "s", "p")),
            ("loop state", repeat("i", name, "p")),
            ("`on stop` state", repeat("i", "s", name)),
            (
                "together for",
                Expr::TogetherFor {
                    source: Box::new(LoopSource::List(Atom::Var("x".to_owned()))),
                    var: Box::new((name.to_owned(), ty())),
                    task: Box::new(read(name)),
                    span: span(),
                },
            ),
            ("case", arms(vec![arm(vec![None, named()])])),
            (
                "second arm",
                arms(vec![arm(vec![Some("t".to_owned())]), arm(vec![named()])]),
            ),
            (
                "handle",
                Expr::Handle {
                    body: Box::new(read("x")),
                    error: name.to_owned(),
                    handler: Box::new(read(name)),
                },
            ),
        ]
    }

    #[test]
    fn each_construct_that_binds_a_value_is_checked() {
        // Accepted with a name of its own, refused with the name of a value around it.
        for (place, inner) in places("b") {
            let body = bind("a", unit(), inner);
            assert_eq!(misbound(["x"], [&body]), None, "{place}");
        }
        for (place, inner) in places("a") {
            let body = bind("a", unit(), inner);
            assert_eq!(misbound(["x"], [&body]), Some("a"), "{place}");
        }
    }

    #[test]
    fn a_binder_nested_in_any_construct_is_found() {
        // `a` around the construct and again in an expression that it holds: every branch, body,
        // predicate and task is walked.
        let once = || Box::new(bind("a", unit(), read("a")));
        let again = |inner: Expr| bind("a", unit(), inner);
        let ever = || Box::new(LoopSource::Ever { within: None });
        let looped = |body: Box<Expr>, end: Box<Expr>| Expr::Loop {
            source: ever(),
            var: Box::new(("i".to_owned(), ty())),
            state: Vec::new(),
            init: Vec::new(),
            body,
            on_stop: Some(Box::new(OnStop {
                state: Vec::new(),
                body: *end,
            })),
            span: span(),
        };
        let handled = |body: Box<Expr>, handler: Box<Expr>| Expr::Handle {
            body,
            error: "e".to_owned(),
            handler,
        };
        for (place, inner) in [
            ("loop body", looped(once(), Box::new(read("i")))),
            ("`on stop`", looped(Box::new(stop()), once())),
            ("handled body", handled(once(), Box::new(read("e")))),
            ("handler", handled(Box::new(read("x")), once())),
            (
                "together for",
                Expr::TogetherFor {
                    source: ever(),
                    var: Box::new(("i".to_owned(), ty())),
                    task: once(),
                    span: span(),
                },
            ),
            (
                "first of",
                Expr::FirstOf {
                    tasks: vec![read("x"), *once()],
                    span: span(),
                },
            ),
            (
                "otherwise",
                Expr::Case {
                    scrutinee: Atom::Var("x".to_owned()),
                    arms: Vec::new(),
                    otherwise: Some(once()),
                },
            ),
        ] {
            assert_eq!(misbound(["x"], [&inner]), None, "{place}, once");
            assert_eq!(misbound(["x"], [&again(inner)]), Some("a"), "{place}");
        }
    }

    #[test]
    fn the_unread_binder_repeats_and_is_never_read() {
        let twice = |end: Expr| bind("_", unit(), bind("_", unit(), end));
        assert_eq!(misbound([], [&twice(read("a"))]), None);
        assert_eq!(misbound([], [&twice(read("_"))]), Some("_"));
        let captured = bind("f", lambda("a", read("_")), read("a"));
        assert_eq!(misbound([], [&captured]), Some("_"));
    }

    #[test]
    fn a_capability_may_have_the_name_of_a_value() {
        let with = |body: Expr| Expr::With {
            cap: "a".to_owned(),
            source: Source::Rebind("a".to_owned()),
            body: Box::new(body),
        };
        let body = bind("a", unit(), with(with(read("a"))));
        assert_eq!(misbound([], [&body]), None);
    }
}
