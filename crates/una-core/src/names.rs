//! The names an expression of Core IR reads, which the native backend and the interpreter use
//! to find the last use of a binding (#30, #201).

use std::collections::{BTreeMap, BTreeSet};

use crate::{Atom, Bound, Expr, LoopSource, Rhs, Source};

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
fn visit(expr: &Expr, read: &mut dyn FnMut(&str, Option<usize>)) {
    let atoms = |list: &[Atom], read: &mut dyn FnMut(&str, Option<usize>)| {
        for atom in list {
            if let Atom::Var(name) = atom {
                read(name, None);
            }
        }
    };
    match expr {
        Expr::Atom { atom, .. } => atoms(std::slice::from_ref(atom), read),
        Expr::Let { value, body, .. } => {
            match value.as_ref() {
                Bound::Rhs(rhs) => visit_rhs(rhs, read),
                Bound::Expr(inner) => visit(inner, read),
            }
            visit(body, read);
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
        Expr::Quiet { body, .. } => visit(body, read),
        Expr::LetTuple { value, body, .. } => {
            atoms(std::slice::from_ref(value), read);
            visit(body, read);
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
            visit(body, read);
        }
        Expr::Unreachable { .. } => {}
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

/// Every binder that `expr` introduces, in it and in the lambdas and predicates it makes. Core
/// binders are unique in a declaration, so a name `expr` binds is bound nowhere else: a read of
/// it in `expr` reads that binding.
pub fn binders<'e>(expr: &'e Expr, out: &mut BTreeSet<&'e str>) {
    let rhs_binders = |rhs: &'e Rhs, out: &mut BTreeSet<&'e str>| match rhs {
        Rhs::Lambda { params, body, .. } => {
            out.extend(params.iter().map(|(name, _)| name.as_str()));
            binders(body, out);
        }
        Rhs::Checked { it, predicate, .. } => {
            out.insert(it.as_str());
            binders(predicate, out);
        }
        _ => {}
    };
    match expr {
        Expr::Atom { .. } | Expr::Fail { .. } | Expr::Exit { .. } | Expr::Unreachable { .. } => {}
        Expr::Let {
            name, value, body, ..
        } => {
            out.insert(name.as_str());
            match value.as_ref() {
                Bound::Rhs(rhs) => rhs_binders(rhs, out),
                Bound::Expr(inner) => binders(inner, out),
            }
            binders(body, out);
        }
        Expr::LetTuple { names, body, .. } => {
            out.extend(names.iter().map(|(name, _)| name.as_str()));
            binders(body, out);
        }
        Expr::Loop {
            source,
            var,
            state,
            body,
            on_stop,
            ..
        } => {
            out.insert(var.0.as_str());
            out.extend(state.iter().map(|(name, _)| name.as_str()));
            if let LoopSource::Until { cond, .. } = source.as_ref() {
                binders(cond, out);
            }
            binders(body, out);
            if let Some(on_stop) = on_stop {
                out.extend(on_stop.state.iter().map(|(name, _)| name.as_str()));
                binders(&on_stop.body, out);
            }
        }
        Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => {
            tasks.iter().for_each(|task| binders(task, out));
        }
        Expr::TogetherFor { var, task, .. } => {
            out.insert(var.0.as_str());
            binders(task, out);
        }
        Expr::If {
            then, otherwise, ..
        } => {
            binders(then, out);
            binders(otherwise, out);
        }
        Expr::Case {
            arms, otherwise, ..
        } => {
            for arm in arms {
                out.extend(arm.binds.iter().flatten().map(String::as_str));
                binders(&arm.body, out);
            }
            if let Some(otherwise) = otherwise {
                binders(otherwise, out);
            }
        }
        Expr::Handle {
            body,
            error,
            handler,
        } => {
            out.insert(error.as_str());
            binders(body, out);
            binders(handler, out);
        }
        Expr::Attempt { body, .. } | Expr::Within { body, .. } | Expr::Tasks { body, .. } => {
            binders(body, out);
        }
        Expr::Start { task, .. } | Expr::Quiet { body: task, .. } => binders(task, out),
        Expr::With { cap, body, .. } => {
            out.insert(cap.as_str());
            binders(body, out);
        }
    }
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
