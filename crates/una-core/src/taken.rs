//! Where a program's values go, by their places in the source: a branch's value is that of the
//! binder of the whole `if`, a binder's is that of the expression that reads it. The verifier may
//! prove what a value owes at any of these places (`spec/12 §3`), and the checker names one of
//! them, so a comparison of the two lists reads the way between them from Core IR.
//!
//! Only a value that becomes the value of the next place goes there. That two places are in one
//! function, or that both have an obligation of one kind, says nothing.

use std::collections::{BTreeMap, BTreeSet};

use una_syntax::Span;

use crate::{
    Atom, Bound, Ctor, DataVariant, Decl, Expectation, Expr, PRELUDE_MODULE, PreludeField, Program,
    Rhs, Source, prelude_variants,
};

/// What takes the values of an expression.
#[derive(Clone, Copy)]
enum Taker {
    /// The binder at this place, whose value each of them is.
    Binder(Span),
    /// The `do` line of a test in which no `expect` line reads `result`.
    Nothing,
    /// A function's result, a task's list or a loop's state: they are not followed.
    Other,
}

/// Where each value of a program goes ([`taken`]).
#[derive(Clone, Debug, Default)]
pub struct Taken {
    to: BTreeMap<Span, BTreeSet<Span>>,
    unread: BTreeSet<Span>,
    /// The values of the module constants, which do not overlap.
    constants: BTreeSet<Span>,
}

/// The variants of the kinds that a program declares, by module and name.
#[derive(Default)]
struct Variants<'p>(BTreeMap<(&'p str, &'p str), &'p [DataVariant]>);

impl<'p> Variants<'p> {
    fn new(program: &'p Program) -> Variants<'p> {
        let mut found = Variants::default();
        for module in &program.modules {
            for decl in &module.decls {
                if let Decl::Data { name, variants, .. } = decl {
                    found.0.insert((&module.path, name), variants);
                }
            }
        }
        found
    }

    /// Whether the field at `index` of what `ctor` builds has a type that holds a type parameter
    /// of the kind, so that the type of its value is part of the type of the whole.
    fn gives_type(&self, ctor: &Ctor, index: usize) -> bool {
        let kind = (ctor.kind.module.as_str(), ctor.kind.name.as_str());
        if let Some(variants) = self.0.get(&kind) {
            let field = variants.get(ctor.index).and_then(|v| v.fields.get(index));
            return field.is_some_and(|(_, ty)| ty.has_param());
        }
        kind.0 == PRELUDE_MODULE
            && prelude_variants(kind.1)
                .and_then(|variants| variants.get(ctor.index)?.1.get(index))
                .is_some_and(|(_, field)| matches!(field, PreludeField::Arg(_)))
    }
}

/// The temporaries of a declaration whose values the walk follows, by name.
#[derive(Default)]
struct Temporaries<'p> {
    /// The place of each that is bound to an expression with values of its own, or to a
    /// constructor or a list written in place.
    places: BTreeMap<&'p str, Span>,
    /// Those of the second sort.
    built: BTreeSet<&'p str>,
}

/// Where the values of `program` go. Each expression is visited once, with an explicit stack:
/// O(n log n) for a program of n expressions and arguments.
pub fn taken(program: &Program) -> Taken {
    let mut found = Taken::default();
    let kinds = &Variants::new(program);
    for module in &program.modules {
        let checks = module.constants.iter();
        found.constants.extend(checks.map(|check| check.span));
    }
    for module in &program.modules {
        for decl in &module.decls {
            match decl {
                Decl::Fun(fun) => found.body(&fun.body, Taker::Other, kinds),
                Decl::Handler { ops, .. } => {
                    for op in ops {
                        found.body(&op.body, Taker::Other, kinds);
                    }
                }
                Decl::Pred { body, .. } => found.body(body, Taker::Other, kinds),
                _ => {}
            }
        }
        for check in &module.constants {
            found.body(&check.body, Taker::Other, kinds);
        }
        for example in &module.examples {
            let mut read = false;
            for expectation in &example.expectations {
                if let Expectation::Holds { check, .. } = expectation {
                    read = true;
                    found.body(check, Taker::Other, kinds);
                }
            }
            let taker = if read { Taker::Other } else { Taker::Nothing };
            found.body(&example.body, taker, kinds);
        }
    }
    found
}

impl Taken {
    /// The places of the value at `value`: its own, then each one it goes to, each once.
    pub fn places(&self, value: Span) -> Vec<Span> {
        let mut places = vec![value];
        let mut seen = BTreeSet::from([value]);
        let mut next = 0;
        while let Some(place) = places.get(next).copied() {
            next += 1;
            for to in self.to.get(&place).into_iter().flatten() {
                if seen.insert(*to) {
                    places.push(*to);
                }
            }
        }
        places
    }

    /// Whether the value at `value` is that of a `do` line that no `expect` line reads, so that
    /// no type is asked of it.
    pub fn is_unread(&self, value: Span) -> bool {
        self.unread.contains(&value)
    }

    fn goes(&mut self, from: Span, to: Span) {
        if from != to {
            self.to.entry(from).or_default().insert(to);
        }
    }

    fn value(&mut self, at: Span, taker: Taker) {
        match taker {
            Taker::Binder(to) => self.goes(at, to),
            Taker::Nothing => {
                self.unread.insert(at);
            }
            Taker::Other => {}
        }
    }

    /// The values of one declaration, whose binders have names of their own.
    fn body(&mut self, body: &Expr, taker: Taker, kinds: &Variants<'_>) {
        let mut temporaries = Temporaries::default();
        let mut stack: Vec<(&Expr, Taker)> = vec![(body, taker)];
        while let Some((expr, taker)) = stack.pop() {
            match expr {
                Expr::Atom { span, .. } => self.value(*span, taker),
                Expr::Let {
                    name,
                    value,
                    body,
                    span,
                    ..
                } => {
                    match value.as_ref() {
                        Bound::Expr(inner) => {
                            let mut inner = inner;
                            while let Expr::Quiet { body, .. } = inner {
                                inner = body;
                            }
                            // The tuple of a `together` block has each task's value.
                            if let Expr::Together { tasks, .. } = inner {
                                let binder = Taker::Binder(*span);
                                stack.extend(tasks.iter().map(|task| (task, binder)));
                            } else {
                                stack.push((inner, Taker::Binder(*span)));
                            }
                            if name.starts_with('%') {
                                temporaries.places.insert(name, *span);
                            }
                        }
                        Bound::Rhs(rhs) => {
                            self.reads(rhs, *span, &temporaries, kinds);
                            if name.starts_with('%')
                                && matches!(rhs, Rhs::Construct { .. } | Rhs::List(_))
                            {
                                temporaries.places.insert(name, *span);
                                temporaries.built.insert(name);
                            }
                            match rhs {
                                Rhs::Lambda { body, .. } => stack.push((body, Taker::Other)),
                                Rhs::Checked { predicate, .. } => {
                                    stack.push((predicate, Taker::Other));
                                }
                                _ => {}
                            }
                        }
                    }
                    stack.push((body, taker));
                }
                Expr::LetTuple { body, .. }
                | Expr::Tasks { body, .. }
                | Expr::Quiet { body, .. }
                | Expr::Within { body, .. } => stack.push((body, taker)),
                Expr::With { source, body, .. } => {
                    if let Source::Handler {
                        args, arg_spans, ..
                    } = source
                    {
                        self.arguments(args, arg_spans, &temporaries);
                    }
                    stack.push((body, taker));
                }
                Expr::If {
                    then, otherwise, ..
                } => {
                    stack.push((then, taker));
                    stack.push((otherwise, taker));
                }
                Expr::Case {
                    arms, otherwise, ..
                } => {
                    stack.extend(arms.iter().map(|arm| (&arm.body, taker)));
                    stack.extend(otherwise.as_deref().map(|body| (body, taker)));
                }
                Expr::Handle { body, handler, .. } => {
                    stack.push((body, taker));
                    stack.push((handler, taker));
                }
                // The value of a race is that of one of its tasks, whose type takes each of
                // them, as that of an `if` takes its branches'.
                Expr::FirstOf { tasks, span } => {
                    self.value(*span, taker);
                    let race = Taker::Binder(*span);
                    stack.extend(tasks.iter().map(|task| (task, race)));
                }
                // What is inside makes this value and is not it: a list of the tasks' values,
                // the state of a loop, or the `Ok` of an `attempt`. Tier 1 proves what those
                // values owe at their own places.
                Expr::Loop { span, .. }
                | Expr::Together { span, .. }
                | Expr::TogetherFor { span, .. }
                | Expr::Start { span, .. }
                | Expr::Attempt { span, .. } => {
                    self.value(*span, taker);
                    crate::depth::children(expr, &mut |inner| stack.push((inner, Taker::Other)));
                }
                Expr::Fail {
                    args, arg_spans, ..
                } => self.arguments(args, arg_spans, &temporaries),
                Expr::Exit { .. } | Expr::Unreachable { .. } => {}
            }
        }
    }

    /// The temporaries that `rhs`, bound at `at`, reads: each argument at its place, and the
    /// items of a list, which tier 1 proves at the list. A constructor or a list written in a
    /// field that holds a type parameter, as `Some(f)` in `Box(item: Some(f))`, is built at its
    /// own type, which is then part of the type of the whole: what its function types owe is
    /// proved where the whole flows (`spec/12 §3`, ADR 0037 rule 2). In a field of another type,
    /// it owes that at its own place.
    fn reads(&mut self, rhs: &Rhs, at: Span, temporaries: &Temporaries<'_>, kinds: &Variants<'_>) {
        if let Rhs::Construct { ctor, args, .. } = rhs {
            for (index, arg) in args.iter().enumerate() {
                if matches!(arg, Atom::Var(name) if temporaries.built.contains(name.as_str()))
                    && kinds.gives_type(ctor, index)
                {
                    self.read(arg, at, temporaries);
                }
            }
        }
        match rhs {
            Rhs::Prim {
                args, arg_spans, ..
            }
            | Rhs::Call {
                args, arg_spans, ..
            }
            | Rhs::Apply {
                args, arg_spans, ..
            }
            | Rhs::Op {
                args, arg_spans, ..
            }
            | Rhs::Construct {
                args, arg_spans, ..
            }
            | Rhs::Checked {
                args, arg_spans, ..
            } => self.arguments(args, arg_spans, temporaries),
            Rhs::List(items) => {
                for item in items {
                    self.read(item, at, temporaries);
                }
            }
            Rhs::Atom(_)
            | Rhs::Tuple(_)
            | Rhs::Field { .. }
            | Rhs::Lambda { .. }
            | Rhs::Declassify { .. } => {}
        }
    }

    /// The value of a module constant that `at` is in. A reference to the constant elaborates it
    /// again, and what it owes there says nothing of what the constant owes its own type.
    fn constant_at(&self, at: Span) -> Option<Span> {
        let last = Span::new(at.file, at.start, usize::MAX);
        let value = self.constants.range(..=last).next_back()?;
        (value.file == at.file && at.end <= value.end).then_some(*value)
    }

    fn arguments(&mut self, args: &[Atom], spans: &[Span], temporaries: &Temporaries<'_>) {
        for (arg, span) in args.iter().zip(spans) {
            self.read(arg, *span, temporaries);
        }
    }

    fn read(&mut self, atom: &Atom, at: Span, temporaries: &Temporaries<'_>) {
        if let Atom::Var(name) = atom
            && let Some(bound) = temporaries.places.get(name.as_str())
            && self.constant_at(*bound) == self.constant_at(at)
        {
            self.goes(*bound, at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Base, Example, Label, Module, Path, Type};

    fn at(place: usize) -> Span {
        Span::new(
            una_syntax::SourceDb::new().add("m.una", b""),
            place,
            place + 1,
        )
    }

    fn int() -> Type {
        Type::Base {
            base: Base::Int,
            refinements: Vec::new(),
            label: Label::public(),
        }
    }

    fn var(name: &str) -> Atom {
        Atom::Var(name.to_owned())
    }

    fn value(place: usize) -> Expr {
        Expr::Atom {
            atom: Atom::Unit,
            span: at(place),
        }
    }

    fn either(then: Expr, otherwise: Expr) -> Expr {
        Expr::If {
            cond: Atom::Bool(true),
            then: Box::new(then),
            otherwise: Box::new(otherwise),
        }
    }

    fn bind(name: &str, bound: Bound, place: usize, body: Expr) -> Expr {
        Expr::Let {
            name: name.to_owned(),
            ty: int(),
            value: Box::new(bound),
            body: Box::new(body),
            span: at(place),
            written: false,
        }
    }

    fn call(arg: &str, place: usize) -> Bound {
        Bound::Rhs(Rhs::Call {
            function: Path {
                module: "m".to_owned(),
                name: "f".to_owned(),
            },
            type_args: Vec::new(),
            args: vec![var(arg)],
            arg_spans: vec![at(place)],
            span: at(90),
        })
    }

    /// The program whose one test has the `do` line `body` and these expectations.
    fn program(body: Expr, expectations: Vec<Expectation>) -> Program {
        let example = Example {
            name: "t".to_owned(),
            body,
            result: int(),
            expectations,
            stop_after: None,
        };
        Program {
            modules: vec![Module {
                path: "m".to_owned(),
                examples: vec![example],
                ..Module::default()
            }],
            ..Program::default()
        }
    }

    fn places(body: Expr, from: usize) -> Vec<usize> {
        let found = taken(&program(body, Vec::new()));
        let places = found.places(at(from)).into_iter();
        places.map(|place| place.start).collect()
    }

    #[test]
    fn a_branch_goes_to_the_binder_of_the_whole_and_no_further() {
        let body = || {
            let inner = bind("%t0", Bound::Expr(either(value(1), value(2))), 3, value(4));
            let first = either(inner, value(5));
            let second = bind("s", Bound::Expr(value(7)), 8, value(9));
            bind("r", Bound::Expr(first), 6, second)
        };
        // A branch of the inner join is the value of its binder, whose own reader is unknown.
        assert_eq!(places(body(), 1), [1, 3]);
        assert_eq!(places(body(), 4), [4, 6]);
        assert_eq!(places(body(), 5), [5, 6]);
        // Another binder of the same declaration, and the result, are other values.
        assert_eq!(places(body(), 7), [7, 8]);
        assert_eq!(places(body(), 9), [9]);
        assert_eq!(places(body(), 40), [40]);
    }

    #[test]
    fn a_default_goes_through_the_handled_expression() {
        let handled = Expr::Handle {
            body: Box::new(value(1)),
            error: "e".to_owned(),
            handler: Box::new(value(2)),
        };
        // The default is at the call's temporary, then at the whole `if`.
        let branch = bind("%t0", Bound::Expr(handled), 1, value(1));
        let body = bind("r", Bound::Expr(either(branch, value(3))), 4, value(5));
        assert_eq!(places(body, 2), [2, 1, 4]);
    }

    #[test]
    fn a_temporary_goes_to_the_argument_that_reads_it() {
        let read = bind("%t1", call("%t0", 5), 6, value(7));
        let body = bind("%t0", Bound::Expr(either(value(1), value(2))), 3, read);
        assert_eq!(places(body, 1), [1, 3, 5]);
        // The binder of the source is a value of its own type, wherever it is read.
        let read = bind("%t1", call("k", 5), 6, value(7));
        let body = bind("k", Bound::Expr(either(value(1), value(2))), 3, read);
        assert_eq!(places(body, 1), [1, 3]);
        // The items of a list have the place of the list.
        let list = bind("%t1", Bound::Rhs(Rhs::List(vec![var("%t0")])), 6, value(7));
        let body = bind("%t0", Bound::Expr(either(value(1), value(2))), 3, list);
        assert_eq!(places(body, 2), [2, 3, 6]);
    }

    #[test]
    fn a_constructor_in_a_field_of_a_type_parameter_goes_to_the_whole() {
        let some = |arg: &str, place: usize| {
            Bound::Rhs(Rhs::Construct {
                ctor: Ctor {
                    kind: Path {
                        module: PRELUDE_MODULE.to_owned(),
                        name: "Option".to_owned(),
                    },
                    name: "Some".to_owned(),
                    index: 0,
                },
                args: vec![var(arg)],
                arg_spans: vec![at(place)],
            })
        };
        let whole = |first: Bound| {
            let outer = bind("%t1", some("%t0", 2), 3, value(4));
            bind("%t0", first, 1, outer)
        };
        assert_eq!(places(whole(some("f", 5)), 1), [1, 2, 3]);
        assert_eq!(
            places(whole(Bound::Rhs(Rhs::List(Vec::new()))), 1),
            [1, 2, 3]
        );
        // The value of a call has a type of its own, and owes at the argument.
        assert_eq!(places(whole(call("f", 5)), 1), [1]);
        assert_eq!(places(whole(call("f", 5)), 2), [2]);
    }

    #[test]
    fn a_task_of_a_race_goes_to_the_race() {
        let first = || Expr::FirstOf {
            tasks: vec![value(1), value(5)],
            span: at(2),
        };
        let body = || bind("r", Bound::Expr(first()), 3, value(4));
        assert_eq!(places(body(), 1), [1, 2, 3]);
        assert_eq!(places(body(), 5), [5, 2, 3]);
        // A race inside what makes another value goes no further than the race.
        let attempt = Expr::Attempt {
            body: Box::new(first()),
            span: at(6),
        };
        let body = bind("r", Bound::Expr(attempt), 3, value(4));
        assert_eq!(places(body, 1), [1, 2]);
    }

    #[test]
    fn what_makes_another_value_is_not_followed() {
        let attempt = Expr::Attempt {
            body: Box::new(value(1)),
            span: at(2),
        };
        let body = || bind("r", Bound::Expr(attempt.clone()), 3, value(4));
        assert_eq!(places(body(), 1), [1]);
        assert_eq!(places(body(), 2), [2, 3]);
        // A `together` block binds the tasks' values themselves.
        let both = Expr::Together {
            tasks: vec![value(1), value(5)],
            span: at(2),
        };
        assert_eq!(
            places(bind("%t0", Bound::Expr(both), 3, value(4)), 5),
            [5, 3]
        );
    }

    #[test]
    fn a_do_line_is_read_by_an_expect_line_alone() {
        let line = || either(value(1), value(2));
        let performed = Expectation::Fails {
            variant: "Bad".to_owned(),
            text: String::new(),
            line: 1,
        };
        let found = taken(&program(line(), vec![performed]));
        assert!(found.is_unread(at(1)) && found.is_unread(at(2)));
        assert!(!found.is_unread(at(3)));
        let holds = Expectation::Holds {
            result: "result".to_owned(),
            check: value(3),
            text: String::new(),
            line: 1,
        };
        assert!(!taken(&program(line(), vec![holds])).is_unread(at(1)));
    }
}
