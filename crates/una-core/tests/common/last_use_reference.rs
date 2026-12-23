//! The answers `una_core::LastUse` gives, held against the sets of names that they replace
//! (#3507): `una_core::vars` and `una_core::field_reads`, which walk an expression for the names
//! it reads, and [`binders`], for those it binds. The interpreter kept such a set for each
//! expression it asked about; the sets live on here as the reference.

use std::collections::{BTreeMap, BTreeSet};

use una_core::{Bound, Expr, FieldReads, LastUse, LoopSource, Rhs};

/// Every binder that `expr` introduces, in it and in the lambdas and predicates it makes.
fn binders<'e>(expr: &'e Expr, out: &mut BTreeSet<&'e str>) {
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

/// `root` and every expression in it, the bodies of its lambdas, predicates and tasks included.
pub fn expressions(root: &Expr) -> Vec<&Expr> {
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(expr) = pending.pop() {
        found.push(expr);
        match expr {
            Expr::Atom { .. }
            | Expr::Fail { .. }
            | Expr::Exit { .. }
            | Expr::Unreachable { .. } => {}
            Expr::Let { value, body, .. } => {
                pending.push(body);
                match value.as_ref() {
                    Bound::Expr(inner) => pending.push(inner),
                    Bound::Rhs(Rhs::Lambda { body, .. }) => pending.push(body),
                    Bound::Rhs(Rhs::Checked { predicate, .. }) => pending.push(predicate),
                    Bound::Rhs(_) => {}
                }
            }
            Expr::LetTuple { body, .. }
            | Expr::Attempt { body, .. }
            | Expr::Within { body, .. }
            | Expr::Tasks { body, .. }
            | Expr::Quiet { body, .. }
            | Expr::With { body, .. } => pending.push(body),
            Expr::Start { task, .. } => pending.push(task),
            Expr::TogetherFor { source, task, .. } => {
                pending.push(task);
                if let LoopSource::Until { cond, .. } = source.as_ref() {
                    pending.push(cond);
                }
            }
            Expr::Loop {
                source,
                body,
                on_stop,
                ..
            } => {
                pending.push(body);
                if let LoopSource::Until { cond, .. } = source.as_ref() {
                    pending.push(cond);
                }
                if let Some(on_stop) = on_stop {
                    pending.push(&on_stop.body);
                }
            }
            Expr::Together { tasks, .. } | Expr::FirstOf { tasks, .. } => pending.extend(tasks),
            Expr::If {
                then, otherwise, ..
            } => pending.extend([then.as_ref(), otherwise.as_ref()]),
            Expr::Case {
                arms, otherwise, ..
            } => {
                pending.extend(arms.iter().map(|arm| &arm.body));
                pending.extend(otherwise.as_deref());
            }
            Expr::Handle { body, handler, .. } => {
                pending.extend([body.as_ref(), handler.as_ref()]);
            }
        }
    }
    found
}

/// The names a loop binds anew at each iteration, as the interpreter collected them.
fn rebound(expr: &Expr) -> Option<(&Expr, BTreeSet<&str>)> {
    let Expr::Loop {
        source,
        var,
        state,
        body,
        ..
    } = expr
    else {
        return None;
    };
    let mut names = BTreeSet::from([var.0.as_str()]);
    names.extend(state.iter().map(|(name, _)| name.as_str()));
    binders(body, &mut names);
    if let LoopSource::Until { cond, .. } = source.as_ref() {
        binders(cond, &mut names);
    }
    Some((body.as_ref(), names))
}

/// Asks `index`, which has `root`, about every expression in it and every name that `root` reads
/// or binds, and one that it does not: whether the expression reads the name, reads each field
/// that any expression reads of it, or one more, and binds it, and for a loop whether an
/// iteration binds it anew. Each answer must be the one of the reference. Returns the number of
/// questions.
pub fn compare(root: &Expr, index: &LastUse<'_>) -> usize {
    let expressions = expressions(root);
    let mut names: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut every = BTreeSet::new();
    una_core::vars(root, &mut every);
    let mut bound = BTreeSet::new();
    binders(root, &mut bound);
    every.extend(bound.into_iter().map(str::to_owned));
    every.insert("%no binding".to_owned());
    for name in every {
        names.insert(name, BTreeSet::new());
    }
    for expr in &expressions {
        if let Expr::Let { value, .. } = expr
            && let Bound::Rhs(Rhs::Field {
                value: una_core::Atom::Var(name),
                index,
                ..
            }) = value.as_ref()
        {
            names.entry(name.clone()).or_default().insert(*index);
        }
    }
    for fields in names.values_mut() {
        let past = fields.last().map_or(0, |last| last + 1);
        fields.insert(past);
    }
    let mut questions = 0;
    for expr in expressions {
        assert!(index.has(expr), "an expression the index lacks: {expr:?}");
        let mut read = BTreeSet::new();
        una_core::vars(expr, &mut read);
        let mut by_field = FieldReads::default();
        una_core::field_reads(expr, &mut by_field);
        let mut bound = BTreeSet::new();
        binders(expr, &mut bound);
        let whole = index.stretch(expr, expr).unwrap();
        let turn = rebound(expr).map(|(body, names)| (index.stretch(expr, body).unwrap(), names));
        for (name, fields) in &names {
            let uses = index.of(name);
            assert_eq!(
                uses.read_in(expr),
                read.contains(name),
                "{name} in {expr:?}"
            );
            for &field in fields {
                assert_eq!(
                    uses.field_read_in(field, expr),
                    by_field.reads_field(name, field),
                    "{name}.{field} in {expr:?}"
                );
            }
            assert_eq!(
                uses.bound_in(whole),
                bound.contains(name.as_str()),
                "a binder {name} in {expr:?}"
            );
            questions += 2 + fields.len();
            if let Some((stretch, names)) = &turn {
                assert_eq!(
                    uses.bound_in(*stretch),
                    names.contains(name.as_str()),
                    "{name} bound anew by {expr:?}"
                );
                questions += 1;
            }
        }
    }
    questions
}
