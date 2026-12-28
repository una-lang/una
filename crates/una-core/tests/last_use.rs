//! `una_core::LastUse` (#3507): its answers are those of the sets of names it replaces, for
//! every expression and every name of random Core IR in which names repeat, which elaboration
//! never writes; it grows as the code does, however deep its lambdas nest; and it allocates
//! nothing that its holder refuses.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/last_use_reference.rs"]
mod reference;

use std::cell::Cell;

use una_core::{
    Arm, Atom, Base, Bound, Clause, Ctor, ExitTag, Expr, Label, LastUse, LoopSource, NoRoom,
    OnStop, Path, Rhs, Source, Term, Type,
};
use una_syntax::Span;

fn span() -> Span {
    Span::new(una_syntax::SourceDb::new().add("m.una", b""), 0, 0)
}

fn ty() -> Type {
    Type::Base {
        base: Base::Unit,
        refinements: Vec::new(),
        label: Label::public(),
    }
}

fn var(name: &str) -> Atom {
    Atom::Var(name.to_owned())
}

fn atom(name: &str) -> Expr {
    Expr::Atom {
        atom: var(name),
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

fn field(record: &str, index: usize) -> Bound {
    Bound::Rhs(Rhs::Field {
        value: var(record),
        field: format!("f{index}"),
        index,
    })
}

fn tuple(names: &[&str]) -> Bound {
    Bound::Rhs(Rhs::Tuple(names.iter().map(|name| var(name)).collect()))
}

fn lambda(param: &str, body: Expr) -> Bound {
    Bound::Rhs(Rhs::Lambda {
        params: vec![(param.to_owned(), ty())],
        body: Box::new(body),
        function: None,
    })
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

fn index(body: &Expr) -> LastUse<'_> {
    let mut index = LastUse::default();
    index.add(body, &|_| true).unwrap();
    index
}

/// Random Core IR over three names, so that most binders hide or repeat another.
struct Random(u64);

impl Random {
    /// A number below `n`.
    fn below(&mut self, n: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        usize::try_from((z ^ (z >> 31)) % n as u64).unwrap()
    }

    fn name(&mut self) -> String {
        ["a", "b", "c"][self.below(3)].to_owned()
    }

    fn atom(&mut self) -> Atom {
        match self.below(4) {
            0 => Atom::Unit,
            _ => Atom::Var(self.name()),
        }
    }

    fn atoms(&mut self) -> Vec<Atom> {
        (0..self.below(3)).map(|_| self.atom()).collect()
    }

    fn binders(&mut self) -> Vec<(String, Type)> {
        (0..self.below(3)).map(|_| (self.name(), ty())).collect()
    }

    fn boxed(&mut self, depth: usize) -> Box<Expr> {
        Box::new(self.expr(depth))
    }

    fn some_boxed(&mut self, depth: usize) -> Option<Box<Expr>> {
        (self.below(2) == 0).then(|| self.boxed(depth))
    }

    fn source(&mut self, depth: usize) -> Box<LoopSource> {
        Box::new(match self.below(5) {
            0 => LoopSource::List(self.atom()),
            1 => LoopSource::Range {
                low: self.atom(),
                high: self.atom(),
                inclusive: false,
            },
            2 => LoopSource::Until {
                cond: self.boxed(depth),
                holds: None,
                measure: Box::new(Clause {
                    term: Term::Bool(true),
                    text: "true".to_owned(),
                    span: None,
                }),
                decreases: span(),
            },
            3 => LoopSource::Ever {
                within: Some((self.atom(), span())),
            },
            _ => LoopSource::Ever { within: None },
        })
    }

    fn rhs(&mut self, depth: usize) -> Rhs {
        match self.below(9) {
            0 => Rhs::Atom(self.atom()),
            1 => Rhs::Tuple(self.atoms()),
            2 => Rhs::List(self.atoms()),
            3 => Rhs::Construct {
                ctor: ctor(),
                args: self.atoms(),
                arg_spans: Vec::new(),
            },
            4 => Rhs::Apply {
                callee: self.atom(),
                args: self.atoms(),
                arg_spans: Vec::new(),
                span: span(),
            },
            5 | 6 => Rhs::Field {
                value: self.atom(),
                field: "f".to_owned(),
                index: self.below(3),
            },
            7 => Rhs::Checked {
                value: self.atom(),
                it: self.name(),
                predicate: self.boxed(depth),
                formula: Term::Bool(true),
                ctor: ctor(),
                args: self.atoms(),
                arg_spans: Vec::new(),
                span: span(),
            },
            _ => Rhs::Lambda {
                params: self.binders(),
                body: self.boxed(depth),
                function: None,
            },
        }
    }

    /// An expression at most `depth` deep.
    fn expr(&mut self, depth: usize) -> Expr {
        let span = span();
        let Some(depth) = depth.checked_sub(1) else {
            return Expr::Atom {
                atom: self.atom(),
                span,
            };
        };
        match self.below(24) {
            0 => Expr::Atom {
                atom: self.atom(),
                span,
            },
            1 => Expr::LetTuple {
                names: self.binders(),
                value: self.atom(),
                body: self.boxed(depth),
                span,
            },
            2 | 3 => Expr::Loop {
                source: self.source(depth),
                var: Box::new((self.name(), ty())),
                state: self.binders(),
                init: self.atoms(),
                body: self.boxed(depth),
                on_stop: (self.below(2) == 0).then(|| {
                    Box::new(OnStop {
                        state: self.binders(),
                        body: self.expr(depth),
                    })
                }),
                span,
            },
            4 => Expr::Exit {
                tag: ExitTag::Next,
                state: self.atoms(),
                span,
            },
            5 => Expr::Together {
                tasks: vec![self.expr(depth), self.expr(depth)],
                span,
            },
            // `for until` is a loop's alone.
            6 => Expr::TogetherFor {
                source: Box::new(LoopSource::List(self.atom())),
                var: Box::new((self.name(), ty())),
                task: self.boxed(depth),
                span,
            },
            7 => Expr::FirstOf {
                tasks: vec![self.expr(depth), self.expr(depth)],
                span,
            },
            8 => Expr::Tasks {
                bound: (self.below(2) == 0).then(|| (self.atom(), span)),
                body: self.boxed(depth),
                span,
            },
            9 => Expr::Start {
                task: self.boxed(depth),
                rights: self.binders().into_iter().map(|(name, _)| name).collect(),
                span,
            },
            10 => Expr::Quiet {
                body: self.boxed(depth),
                timing: false,
                span,
            },
            11 => Expr::If {
                cond: self.atom(),
                then: self.boxed(depth),
                otherwise: self.boxed(depth),
            },
            12 => Expr::Case {
                scrutinee: self.atom(),
                arms: (0..self.below(3))
                    .map(|_| Arm {
                        ctor: ctor(),
                        binds: vec![Some(self.name()), None],
                        body: self.expr(depth),
                    })
                    .collect(),
                otherwise: self.some_boxed(depth),
            },
            13 => Expr::Fail {
                ctor: ctor(),
                args: self.atoms(),
                arg_spans: Vec::new(),
                span,
            },
            14 => Expr::Handle {
                body: self.boxed(depth),
                error: self.name(),
                handler: self.boxed(depth),
            },
            15 => Expr::Attempt {
                body: self.boxed(depth),
                span,
            },
            16 => Expr::Within {
                deadline: self.atom(),
                deadline_span: span,
                body: self.boxed(depth),
                timeout: Box::new(ctor()),
                wrap: None,
                span,
            },
            17 => Expr::With {
                cap: self.name(),
                source: Source::Handler {
                    handler: ctor().kind,
                    args: self.atoms(),
                    arg_spans: Vec::new(),
                    given: false,
                    span,
                },
                body: self.boxed(depth),
            },
            _ => {
                let value = match self.below(3) {
                    0 => Bound::Expr(self.expr(depth)),
                    _ => Bound::Rhs(self.rhs(depth)),
                };
                bind(&self.name(), value, self.expr(depth))
            }
        }
    }
}

#[test]
fn random_bodies_with_repeated_names_get_the_answers_of_the_sets() {
    let mut questions = 0;
    let bodies: Vec<Expr> = (0..3_000).map(|seed| Random(seed).expr(6)).collect();
    for body in &bodies {
        questions += reference::compare(body, &index(body));
    }
    assert!(questions > 100_000, "only {questions} questions");
    // One index of many bodies, as a run has one of every function it calls.
    let mut all = LastUse::default();
    for body in &bodies {
        all.add(body, &|_| true).unwrap();
    }
    for body in &bodies {
        reference::compare(body, &all);
    }
}

#[test]
fn a_read_of_a_name_bound_again_counts_for_the_binding_it_hides() {
    // `let a = (let a = b in a) in c`: the read is of the inner `a`, and the answer is by name.
    let inner = bind("a", tuple(&["b"]), atom("a"));
    let body = bind("a", Bound::Expr(inner), atom("c"));
    let index = index(&body);
    assert!(index.of("a").read_in(&body));
    let Expr::Let { body: rest, .. } = &body else {
        panic!("a `let`");
    };
    assert!(!index.of("a").read_in(rest));
    assert!(index.of("c").read_in(rest));
    // Two branches bind and read one name; each has its own reads, and the whole has both.
    let branches = Expr::If {
        cond: var("b"),
        then: Box::new(bind("a", tuple(&[]), atom("a"))),
        otherwise: Box::new(bind("a", tuple(&[]), atom("c"))),
    };
    let index = self::index(&branches);
    let Expr::If {
        then, otherwise, ..
    } = &branches
    else {
        panic!("an `if`");
    };
    assert!(index.of("a").read_in(&branches));
    assert!(index.of("a").read_in(then));
    assert!(!index.of("a").read_in(otherwise));
    assert!(
        index
            .of("a")
            .bound_in(index.stretch(otherwise, otherwise).unwrap())
    );
}

#[test]
fn a_captured_field_is_read_whole_from_outside_and_by_itself_from_inside() {
    // `let g = λ(x). (let y = r.f1 in y) in g`.
    let body = bind(
        "g",
        lambda("x", bind("y", field("r", 1), atom("y"))),
        atom("g"),
    );
    let index = index(&body);
    let inside = reference::expressions(&body)
        .into_iter()
        .find(|expr| matches!(expr, Expr::Let { name, .. } if name == "y"))
        .unwrap();
    for (field, from_inside) in [(0, false), (1, true)] {
        assert!(index.of("r").field_read_in(field, &body));
        assert_eq!(index.of("r").field_read_in(field, inside), from_inside);
    }
}

#[test]
fn an_expression_the_index_lacks_reads_every_name() {
    let (known, unknown) = (atom("a"), atom("a"));
    let index = index(&known);
    assert!(index.has(&known) && !index.has(&unknown));
    assert!(index.of("b").read_in(&unknown) && index.of("b").field_read_in(0, &unknown));
    assert!(index.stretch(&known, &unknown).is_none());
}

/// A body of a given size.
type OfSize = fn(usize) -> Expr;

/// `n` records in a row, each made from a field of the one before.
fn records(n: usize) -> Expr {
    let mut body = atom(&format!("r{n}"));
    for i in (0..n).rev() {
        let (from, count, to) = (format!("r{i}"), format!("n{i}"), format!("r{}", i + 1));
        body = bind(&to, tuple(&["xs", &count]), body);
        body = bind(&count, field(&from, 1), body);
    }
    body
}

/// `n` lambdas, each in the one before, whose innermost reads `r` whole and by a field.
fn nested(n: usize) -> Expr {
    let mut body = bind("y", field("r", 0), bind("z", tuple(&["r"]), atom("y")));
    for i in 0..n {
        body = bind(&format!("g{i}"), lambda("x", body), atom(&format!("g{i}")));
    }
    body
}

#[test]
fn the_index_grows_as_the_code_does_in_a_long_body_and_in_a_deep_one() {
    // The names each question kept made this 100 times as much at ten times the size.
    let shapes: [(&str, OfSize); 2] = [("records", records), ("nested lambdas", nested)];
    for (shape, body) in shapes {
        let [small, large] = [200, 2_000].map(|n| {
            let body = body(n);
            let size = index(&body).size();
            // Its drop would recurse once per level.
            std::mem::forget(body);
            size
        });
        assert!(
            large > 0 && large <= 10 * small,
            "{shape}: {small}, {large}"
        );
    }
    // The answers hold in both shapes, at a size the reference can walk.
    for body in [records(60), nested(40)] {
        reference::compare(&body, &index(&body));
    }
}

#[test]
fn a_body_far_deeper_than_the_stack_is_indexed() {
    // A task's stack is small, and a long body nests one level per `let`.
    let body = records(50_000);
    std::thread::scope(|scope| {
        let added = std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn_scoped(scope, || index(&body).of("xs").read_in(&body))
            .unwrap();
        assert!(added.join().unwrap());
    });
    // Its drop would recurse once per level.
    std::mem::forget(body);
}

#[test]
fn nothing_is_allocated_that_the_holder_refuses() {
    let (known, body) = (atom("a"), records(500));
    let asked = Cell::new(0_usize);
    let mut whole = index(&known);
    whole
        .add(&body, &|bytes| {
            asked.set(asked.get() + bytes);
            true
        })
        .unwrap();
    let total = asked.get();
    assert!(total > 0);
    // Refused at the first request, half way and at the last one: no answer is lost to it.
    for limit in [0, total / 2, total - 1] {
        let asked = Cell::new(0_usize);
        let mut index = index(&known);
        let refused = index.add(&body, &|bytes| {
            asked.set(asked.get() + bytes);
            asked.get() <= limit
        });
        assert_eq!(refused, Err(NoRoom), "{limit}");
        assert!(!index.has(&body), "{limit}");
        assert!(index.of("no binding").read_in(&body), "{limit}");
        assert!(index.of("a").read_in(&known) && !index.of("b").read_in(&known));
    }
}

/// `loop { let t = (s); with s = <source> in unit }`.
fn installs_in_a_loop(source: Source) -> Expr {
    let with = Expr::With {
        cap: "s".to_owned(),
        source,
        body: Box::new(Expr::Atom {
            atom: Atom::Unit,
            span: span(),
        }),
    };
    Expr::Loop {
        source: Box::new(LoopSource::Ever { within: None }),
        var: Box::new(("i".to_owned(), ty())),
        state: Vec::new(),
        init: Vec::new(),
        body: Box::new(bind("t", tuple(&["s"]), with)),
        on_stop: None,
        span: span(),
    }
}

/// The name that a `with` gives a capability is not one of a value: a loop whose body binds the
/// capability `s` reads the value `s` of before the loop in every turn.
#[test]
fn a_with_binds_nothing_among_the_values() {
    let handler = |args: Vec<Atom>| Source::Handler {
        handler: ctor().kind,
        args,
        arg_spans: Vec::new(),
        given: false,
        span: span(),
    };
    for source in [
        handler(Vec::new()),
        handler(vec![var("s")]),
        Source::Rebind("s".to_owned()),
        Source::Rebind("other".to_owned()),
    ] {
        let looped = installs_in_a_loop(source);
        let body = match &looped {
            Expr::Loop { body, .. } => Some(body.as_ref()),
            _ => None,
        };
        let body = body.unwrap();
        let with = match body {
            Expr::Let { body, .. } => Some(body.as_ref()),
            _ => None,
        };
        let with = with.unwrap();
        let index = index(&looped);
        let turn = index.stretch(&looped, body).unwrap();
        assert!(index.of("s").read_in(body));
        assert!(!index.of("s").bound_in(turn), "{with:?}");
        // The binders of values in the same stretch count.
        assert!(index.of("i").bound_in(turn) && index.of("t").bound_in(turn));
        // An argument of the handler is a read of the value; the capability it names is not.
        let reads = matches!(
            with,
            Expr::With { source: Source::Handler { args, .. }, .. } if !args.is_empty()
        );
        assert_eq!(index.of("s").read_in(with), reads, "{with:?}");
    }
}
