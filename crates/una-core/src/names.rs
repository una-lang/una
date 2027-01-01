//! The names an expression of Core IR reads: the native backend finds the last use of a binding
//! by them (#30, #201), and the interpreter what a lambda or a task captures. The interpreter
//! finds last uses by an index of them, [`crate::LastUse`] (#3507).

use std::collections::{BTreeMap, BTreeSet};

use crate::{Atom, Bound, Expr, LoopSource, Path, Rhs, Source, depth};

/// Every binder that `expr` reads, in it and in the lambdas it makes.
pub fn vars(expr: &Expr, out: &mut BTreeSet<String>) {
    visit(expr, &mut |name, _| {
        out.insert(name.to_owned());
    });
}

/// How many times `expr` reads each binder, in it and in the lambdas, predicates and tasks it
/// makes, added to `out`: a binder read once is read at one place only (ADR 0107 rule 6, #1497,
/// whose native backend binds a tuple's items directly where its one read unpacks it). Counted
/// by name, so the reads of two bindings of one name add up. O(size of `expr`).
pub fn read_counts(expr: &Expr, out: &mut BTreeMap<String, usize>) {
    visit(expr, &mut |name, _| {
        *out.entry(name.to_owned()).or_default() += 1;
    });
}

/// Every binder that `rhs` reads, in it and in the lambdas and predicates it makes.
pub fn rhs_vars(rhs: &Rhs, out: &mut BTreeSet<String>) {
    visit_rhs(rhs, &mut |name, _| {
        out.insert(name.to_owned());
    });
}

/// How an expression reads its binders, apart from field reads (#3065): the binders it reads
/// whole, and the fields it reads of each record binder, by position. A binder in neither is
/// not read at all. A read is a field read only as the record of `a.f` in code that runs in
/// place; anything a lambda, a `checked` predicate or a task captures is read whole, since the
/// capture holds the whole value (and `start` walks it for the reply rights it moves, `spec/31
/// §1` rule 3 item 2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldReads {
    /// The binders read whole.
    pub whole: BTreeSet<String>,
    /// The record binders read as `a.f`, with the position of `f`.
    pub fields: BTreeSet<(String, usize)>,
}

impl FieldReads {
    /// Whether the binder `name` is read whole, or its field at `index` is read.
    pub fn reads_field(&self, name: &str, index: usize) -> bool {
        self.whole.contains(name) || self.fields.contains(&(name.to_owned(), index))
    }
}

/// How `expr` reads its binders, in it and in the lambdas, predicates and tasks it makes: each
/// read is whole, but for the record of `a.f` outside a lambda, a predicate or a task, a read of
/// that field alone (#3065). O(size of `expr`).
pub fn field_reads(expr: &Expr, out: &mut FieldReads) {
    visit(expr, &mut |name, field| match field {
        Some(index) => {
            out.fields.insert((name.to_owned(), index));
        }
        None => {
            out.whole.insert(name.to_owned());
        }
    });
}

/// Calls `read` with each binder `expr` reads, in it and in the lambdas, predicates and tasks it
/// makes, and with the position of the field when the read is the record of `a.f` in code that
/// runs in place: a read inside a lambda, a `checked` predicate or a task ([`captured`]) is whole.
///
/// A block of `n` statements is a chain of `n` expressions, each the last part of the one before
/// ([`crate::depth`]), so the chain is walked in a loop: the stack grows with the nesting that the
/// source writes, not with the length of a block.
pub(crate) fn visit(mut expr: &Expr, read: &mut dyn FnMut(&str, Option<usize>)) {
    let atoms = |list: &[Atom], read: &mut dyn FnMut(&str, Option<usize>)| {
        for atom in list {
            if let Atom::Var(name) = atom {
                read(name, None);
            }
        }
    };
    loop {
        match expr {
            Expr::Atom { atom, .. } => atoms(std::slice::from_ref(atom), read),
            Expr::Let { value, body, .. } => {
                match value.as_ref() {
                    Bound::Rhs(rhs) => visit_rhs(rhs, read),
                    Bound::Expr(inner) => visit(inner, read),
                }
                expr = body;
                continue;
            }
            Expr::If {
                cond,
                then,
                otherwise,
            } => {
                atoms(std::slice::from_ref(cond), read);
                visit(then, read);
                visit(otherwise, read);
            }
            Expr::Case {
                scrutinee,
                arms,
                otherwise,
            } => {
                atoms(std::slice::from_ref(scrutinee), read);
                for arm in arms {
                    visit(&arm.body, read);
                }
                if let Some(otherwise) = otherwise {
                    visit(otherwise, read);
                }
            }
            Expr::Fail { args, .. } => atoms(args, read),
            Expr::Exit { state, .. } => atoms(state, read),
            Expr::Handle { body, handler, .. } => {
                visit(body, read);
                visit(handler, read);
            }
            Expr::Attempt { body, .. } => visit(body, read),
            Expr::Within { deadline, body, .. } => {
                atoms(std::slice::from_ref(deadline), read);
                visit(body, read);
            }
            Expr::Tasks { bound, body, .. } => {
                if let Some((bound, _)) = bound {
                    atoms(std::slice::from_ref(bound), read);
                }
                visit(body, read);
            }
            // A task captures what it reads, whole (`spec/27 §7`), and `start` walks the captures for
            // the reply rights it moves (`spec/31 §1` rule 3 item 2): a field read there is a whole
            // read (#3065).
            Expr::Start { task, rights, .. } => {
                for name in rights {
                    read(name, None);
                }
                captured(task, read);
            }
            Expr::Quiet { body, .. } => {
                expr = body;
                continue;
            }
            Expr::LetTuple { value, body, .. } => {
                atoms(std::slice::from_ref(value), read);
                expr = body;
                continue;
            }
            Expr::Loop {
                source,
                init,
                body,
                on_stop,
                ..
            } => {
                match source.as_ref() {
                    LoopSource::List(list) => atoms(std::slice::from_ref(list), read),
                    LoopSource::Range { low, high, .. } => {
                        atoms(std::slice::from_ref(low), read);
                        atoms(std::slice::from_ref(high), read);
                    }
                    LoopSource::Until { cond, .. } => visit(cond, read),
                    LoopSource::Ever { within } => {
                        if let Some((deadline, _)) = within {
                            atoms(std::slice::from_ref(deadline), read);
                        }
                    }
                }
                atoms(init, read);
                visit(body, read);
                if let Some(on_stop) = on_stop {
                    visit(&on_stop.body, read);
                }
            }
            Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => {
                for task in tasks {
                    captured(task, read);
                }
            }
            Expr::TogetherFor { source, task, .. } => {
                match source.as_ref() {
                    LoopSource::List(list) => atoms(std::slice::from_ref(list), read),
                    LoopSource::Range { low, high, .. } => {
                        atoms(std::slice::from_ref(low), read);
                        atoms(std::slice::from_ref(high), read);
                    }
                    LoopSource::Until { cond, .. } => visit(cond, read),
                    LoopSource::Ever { within } => {
                        if let Some((deadline, _)) = within {
                            atoms(std::slice::from_ref(deadline), read);
                        }
                    }
                }
                captured(task, read);
            }
            Expr::With { source, body, .. } => {
                if let Source::Handler { args, .. } = source {
                    atoms(args, read);
                }
                expr = body;
                continue;
            }
            Expr::Unreachable { .. } => {}
        }
        return;
    }
}

/// [`visit`] of a right-hand side.
fn visit_rhs(rhs: &Rhs, read: &mut dyn FnMut(&str, Option<usize>)) {
    let add = |atom: &Atom, read: &mut dyn FnMut(&str, Option<usize>)| {
        if let Atom::Var(name) = atom {
            read(name, None);
        }
    };
    match rhs {
        Rhs::Atom(atom) => add(atom, read),
        Rhs::Prim { args, .. }
        | Rhs::Call { args, .. }
        | Rhs::Op { args, .. }
        | Rhs::Construct { args, .. }
        | Rhs::List(args)
        | Rhs::Tuple(args) => args.iter().for_each(|arg| add(arg, read)),
        Rhs::Apply { callee, args, .. } => {
            add(callee, read);
            args.iter().for_each(|arg| add(arg, read));
        }
        Rhs::Field { value, index, .. } => {
            if let Atom::Var(name) = value {
                read(name, Some(*index));
            }
        }
        Rhs::Declassify { arg, .. } => add(arg, read),
        Rhs::Checked {
            value,
            args,
            predicate,
            ..
        } => {
            add(value, read);
            args.iter().for_each(|arg| add(arg, read));
            captured(predicate, read);
        }
        Rhs::Lambda { body, .. } => captured(body, read),
    }
}

/// [`visit`] of the body of a lambda, a `checked` predicate or a task, which captures what it
/// reads: every read there, a field read too, is a read of the whole binder (#3065).
fn captured(expr: &Expr, read: &mut dyn FnMut(&str, Option<usize>)) {
    visit(expr, &mut |name, _| read(name, None));
}

/// The capabilities that `takes` gives the declaration `path`; none when it is absent.
fn taken<'t, 'e>(
    takes: &'t BTreeMap<(&str, &str), BTreeSet<&'e str>>,
    path: &'t Path,
) -> impl Iterator<Item = &'e str> {
    takes
        .get(&(path.module.as_str(), path.name.as_str()))
        .into_iter()
        .flatten()
        .copied()
}

/// The capabilities `expr` reads, by the name of their binding: those of its operations, those a
/// declaration that it calls or installs takes, and those that `with` binds again. `takes` gives
/// the capabilities of each declaration, by module and name; one that is absent takes none.
///
/// `None` when `expr` makes a lambda or a task, which keeps every capability in scope where it is
/// made (E-Lam, `spec/11 §4`). A name that `expr` itself binds by `with` counts as read too, so
/// the answer may hold more than `expr` reads from outside, never less. O(size of `expr`) set
/// operations, with no recursion on the native stack.
pub fn capabilities_read<'e>(
    expr: &'e Expr,
    takes: &BTreeMap<(&str, &str), BTreeSet<&'e str>>,
) -> Option<BTreeSet<&'e str>> {
    let mut read = BTreeSet::new();
    let mut pending = vec![expr];
    while let Some(expr) = pending.pop() {
        match expr {
            Expr::Together { .. }
            | Expr::TogetherFor { .. }
            | Expr::FirstOf { .. }
            | Expr::Start { .. } => return None,
            Expr::Let { value, .. } => match value.as_ref() {
                Bound::Rhs(Rhs::Lambda { .. }) => return None,
                Bound::Rhs(Rhs::Op { cap, .. }) => {
                    read.insert(cap.as_str());
                }
                Bound::Rhs(Rhs::Call { function, .. }) => read.extend(taken(takes, function)),
                Bound::Rhs(Rhs::Declassify { via, .. }) => read.extend(taken(takes, via)),
                Bound::Rhs(
                    Rhs::Atom(_)
                    | Rhs::Tuple(_)
                    | Rhs::Prim { .. }
                    | Rhs::Apply { .. }
                    | Rhs::Construct { .. }
                    | Rhs::Field { .. }
                    | Rhs::List(_)
                    | Rhs::Checked { .. },
                )
                | Bound::Expr(_) => {}
            },
            Expr::With { source, .. } => match source {
                Source::Rebind(name) => {
                    read.insert(name.as_str());
                }
                Source::Handler { handler, .. } => read.extend(taken(takes, handler)),
            },
            Expr::Atom { .. }
            | Expr::LetTuple { .. }
            | Expr::Loop { .. }
            | Expr::Exit { .. }
            | Expr::Tasks { .. }
            | Expr::Quiet { .. }
            | Expr::If { .. }
            | Expr::Case { .. }
            | Expr::Fail { .. }
            | Expr::Handle { .. }
            | Expr::Attempt { .. }
            | Expr::Within { .. }
            | Expr::Unreachable { .. } => {}
        }
        depth::children(expr, &mut |child| pending.push(child));
    }
    Some(read)
}

/// Whether `program` has a `tasks` statement in a function or a handler's operation (`spec/27
/// §7`): a run of it runs its root task as a coroutine, so that its started tasks take turns
/// with it (ADR 0117 rule 11). O(size of the program), with no recursion on the native stack.
pub fn has_tasks(program: &crate::Program) -> bool {
    let mut pending: Vec<&Expr> = Vec::new();
    for module in &program.modules {
        for decl in &module.decls {
            match decl {
                crate::Decl::Fun(fun) => pending.push(&fun.body),
                crate::Decl::Handler { ops, .. } => pending.extend(ops.iter().map(|op| &op.body)),
                _ => {}
            }
        }
    }
    /// The expression a right-hand side holds: a lambda's body, a `checked` predicate.
    fn rhs(rhs: &Rhs) -> Option<&Expr> {
        match rhs {
            Rhs::Lambda { body, .. } => Some(body),
            Rhs::Checked { predicate, .. } => Some(predicate),
            _ => None,
        }
    }
    while let Some(expr) = pending.pop() {
        match expr {
            Expr::Tasks { .. } => return true,
            Expr::Atom { .. }
            | Expr::Fail { .. }
            | Expr::Exit { .. }
            | Expr::Unreachable { .. } => {}
            Expr::Let { value, body, .. } => {
                match value.as_ref() {
                    Bound::Rhs(inner) => pending.extend(rhs(inner)),
                    Bound::Expr(inner) => pending.push(inner),
                }
                pending.push(body);
            }
            Expr::LetTuple { body, .. }
            | Expr::Attempt { body, .. }
            | Expr::Within { body, .. }
            | Expr::With { body, .. } => pending.push(body),
            Expr::Start { task, .. }
            | Expr::TogetherFor { task, .. }
            | Expr::Quiet { body: task, .. } => pending.push(task),
            Expr::Loop {
                source,
                body,
                on_stop,
                ..
            } => {
                if let LoopSource::Until { cond, .. } = source.as_ref() {
                    pending.push(cond);
                }
                pending.push(body);
                if let Some(on_stop) = on_stop {
                    pending.push(&on_stop.body);
                }
            }
            Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => pending.extend(tasks),
            Expr::If {
                then, otherwise, ..
            } => {
                pending.push(then);
                pending.push(otherwise);
            }
            Expr::Case {
                arms, otherwise, ..
            } => {
                pending.extend(arms.iter().map(|arm| &arm.body));
                pending.extend(otherwise.as_deref());
            }
            Expr::Handle { body, handler, .. } => {
                pending.push(body);
                pending.push(handler);
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use una_syntax::Span;

    use super::*;
    use crate::{Base, Label, Type};

    fn span() -> Span {
        Span::new(una_syntax::SourceDb::new().add("m.una", b""), 0, 0)
    }

    fn path(name: &str) -> Path {
        Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        }
    }

    fn unit() -> Expr {
        Expr::Atom {
            atom: Atom::Unit,
            span: span(),
        }
    }

    /// `let x: Unit = rhs in body`.
    fn bind(rhs: Rhs, body: Expr) -> Expr {
        Expr::Let {
            name: "x".to_owned(),
            ty: Type::Base {
                base: Base::Unit,
                refinements: Vec::new(),
                label: Label::public(),
            },
            value: Box::new(Bound::Rhs(rhs)),
            body: Box::new(body),
            span: span(),
            written: false,
        }
    }

    /// `m.name()`.
    fn call(name: &str) -> Rhs {
        Rhs::Call {
            function: path(name),
            type_args: Vec::new(),
            args: Vec::new(),
            arg_spans: Vec::new(),
            span: span(),
        }
    }

    /// `@cap.write()`.
    fn op(cap: &str) -> Rhs {
        Rhs::Op {
            cap: cap.to_owned(),
            capability: "Log".to_owned(),
            capability_path: path("Log"),
            op: "write".to_owned(),
            args: Vec::new(),
            arg_spans: Vec::new(),
            labels: Vec::new(),
            outcome: Label::public(),
            span: span(),
        }
    }

    /// `with @cap = source` around `body`.
    fn with(cap: &str, source: Source, body: Expr) -> Expr {
        Expr::With {
            cap: cap.to_owned(),
            source,
            body: Box::new(body),
        }
    }

    /// Each way a body reads a capability is found, wherever it is nested, and a body that makes
    /// a lambda or a task reads every one in scope.
    #[test]
    fn capabilities_read_finds_each_read_and_every_closure() {
        let takes = BTreeMap::from([
            (("m", "logs"), BTreeSet::from(["log"])),
            (("m", "prefixed"), BTreeSet::from(["console"])),
        ]);
        let read = |expr: &Expr| {
            capabilities_read(expr, &takes)
                .map(|names| names.into_iter().map(str::to_owned).collect::<Vec<_>>())
        };
        let some = |names: &[&str]| Some(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>());

        assert_eq!(read(&unit()), some(&[]));
        assert_eq!(read(&bind(call("pure"), unit())), some(&[]));
        assert_eq!(read(&bind(op("clock"), unit())), some(&["clock"]));
        assert_eq!(read(&bind(call("logs"), unit())), some(&["log"]));
        // A policy takes the capabilities of its `via` function (`spec/07 §5` rule 1).
        let declassify = Rhs::Declassify {
            policy: path("policy"),
            via: path("logs"),
            arg: Atom::Unit,
            arg_span: span(),
            span: span(),
        };
        assert_eq!(read(&bind(declassify, unit())), some(&["log"]));
        assert_eq!(
            read(&with("k", Source::Rebind("journal".to_owned()), unit())),
            some(&["journal"])
        );
        let installed = Source::Handler {
            handler: path("prefixed"),
            args: Vec::new(),
            arg_spans: Vec::new(),
            given: false,
            span: span(),
        };
        assert_eq!(read(&with("k", installed, unit())), some(&["console"]));
        let nested = Expr::If {
            cond: Atom::Unit,
            then: Box::new(bind(op("clock"), unit())),
            otherwise: Box::new(Expr::Attempt {
                body: Box::new(bind(call("logs"), unit())),
                span: span(),
            }),
        };
        assert_eq!(read(&nested), some(&["clock", "log"]));

        let lambda = Rhs::Lambda {
            params: Vec::new(),
            body: Box::new(unit()),
            function: None,
        };
        assert_eq!(read(&bind(op("clock"), bind(lambda, unit()))), None);
        let started = Expr::Tasks {
            bound: None,
            body: Box::new(Expr::Start {
                task: Box::new(unit()),
                rights: Vec::new(),
                span: span(),
            }),
            span: span(),
        };
        assert_eq!(read(&started), None);
        let together = Expr::Together {
            tasks: vec![unit(), unit()],
            span: span(),
        };
        assert_eq!(read(&together), None);
    }
}
