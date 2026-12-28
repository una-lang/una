//! The check that `unit` stands only where Core IR has the type `Unit` (`spec/09 §2`). Types are
//! checked before elaboration; the engines and the verifier then take the declared type of a
//! binder or of a result as the type of its value. A `unit` under another type would be read as a
//! value that nothing built, with facts that nothing proved.

use una_syntax::Span;

use crate::{Atom, Base, Bound, Expr, LoopSource, Rhs, Type};

/// The position, of the first found in no particular order, of a `unit` that is the value of a
/// binder, of a component of a tuple or of a body whose type is another one. Each body comes with
/// the type of its value, or `None` where its declaration has none written in Core IR; the values
/// bound in it are checked in either case. A type that inference left open is no other type.
/// O(n) time and memory, for bodies of size n.
pub fn stray_unit<'e>(
    bodies: impl IntoIterator<Item = (&'e Expr, Option<&'e Type>)>,
) -> Option<Span> {
    let mut pending: Vec<(&'e Expr, Option<&'e Type>)> = bodies.into_iter().collect();
    while let Some((expr, ty)) = pending.pop() {
        match expr {
            Expr::Atom { atom, span } => {
                if ty.is_some_and(|ty| strays(atom, ty)) {
                    return Some(*span);
                }
            }
            Expr::Let {
                ty: bound,
                value,
                body,
                span,
                ..
            } => {
                match value.as_ref() {
                    Bound::Expr(inner) => pending.push((inner, Some(bound))),
                    Bound::Rhs(rhs) => {
                        if rhs_strays(rhs, bound) {
                            return Some(*span);
                        }
                        match rhs {
                            Rhs::Lambda { body, .. } => pending.push((body, result_of(bound))),
                            Rhs::Checked { predicate, .. } => pending.push((predicate, None)),
                            _ => {}
                        }
                    }
                }
                pending.push((body, ty));
            }
            Expr::Loop {
                source,
                state,
                init,
                body,
                on_stop,
                span,
                ..
            } => {
                let mut start = state.iter().zip(init);
                if start.any(|((_, ty), atom)| strays(atom, ty)) {
                    return Some(*span);
                }
                pending.extend(condition(source).map(|cond| (cond, None)));
                pending.push((body, None));
                pending.extend(on_stop.iter().map(|on_stop| (&on_stop.body, None)));
            }
            Expr::Together { tasks, .. } => {
                let types = ty.and_then(components);
                for (index, task) in tasks.iter().enumerate() {
                    pending.push((task, types.and_then(|types| types.get(index))));
                }
            }
            Expr::TogetherFor { source, task, .. } => {
                pending.extend(condition(source).map(|cond| (cond, None)));
                pending.push((task, ty.and_then(element)));
            }
            Expr::FirstOf { tasks, .. } => pending.extend(tasks.iter().map(|task| (task, ty))),
            Expr::If {
                then, otherwise, ..
            } => pending.extend([(then.as_ref(), ty), (otherwise.as_ref(), ty)]),
            Expr::Case {
                arms, otherwise, ..
            } => {
                pending.extend(arms.iter().map(|arm| (&arm.body, ty)));
                pending.extend(otherwise.iter().map(|otherwise| (otherwise.as_ref(), ty)));
            }
            Expr::Handle { body, handler, .. } => {
                pending.extend([(body.as_ref(), ty), (handler.as_ref(), ty)]);
            }
            // The value of each is its body's.
            Expr::LetTuple { body, .. }
            | Expr::Tasks { body, .. }
            | Expr::Quiet { body, .. }
            | Expr::Within { body, .. }
            | Expr::With { body, .. } => pending.push((body, ty)),
            // The value of an `attempt` is a `Result`, and that of a `start` is `unit`.
            Expr::Attempt { body, .. } => pending.push((body, None)),
            Expr::Start { task, .. } => pending.push((task, None)),
            Expr::Exit { .. } | Expr::Fail { .. } | Expr::Unreachable { .. } => {}
        }
    }
    None
}

/// Whether `atom` is `unit` and `ty` is another type.
fn strays(atom: &Atom, ty: &Type) -> bool {
    matches!(atom, Atom::Unit)
        && !matches!(
            ty,
            Type::Base {
                base: Base::Unit | Base::Unknown,
                ..
            }
        )
}

/// Whether the value of `rhs`, or a component of it when it is a tuple, strays from `ty`.
fn rhs_strays(rhs: &Rhs, ty: &Type) -> bool {
    match rhs {
        Rhs::Atom(atom) => strays(atom, ty),
        Rhs::Tuple(atoms) => components(ty)
            .is_some_and(|types| atoms.iter().zip(types).any(|(atom, ty)| strays(atom, ty))),
        _ => false,
    }
}

/// The condition of a `for until`, an expression of its own.
fn condition(source: &LoopSource) -> Option<&Expr> {
    match source {
        LoopSource::Until { cond, .. } => Some(cond),
        _ => None,
    }
}

/// The component types of a tuple.
fn components(ty: &Type) -> Option<&[Type]> {
    match ty {
        Type::Base {
            base: Base::Tuple(types),
            ..
        } => Some(types),
        _ => None,
    }
}

/// The element type of a list.
fn element(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Base {
            base: Base::Named { module, name, args },
            ..
        } if module == crate::PRELUDE_MODULE && name == "List" => args.first(),
        _ => None,
    }
}

/// The result type of a function type.
fn result_of(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Fn { result, .. } => Some(result),
        Type::Base { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Label;

    fn span() -> Span {
        Span::new(una_syntax::SourceDb::new().add("m.una", b""), 0, 0)
    }

    fn plain(base: Base) -> Type {
        Type::Base {
            base,
            refinements: Vec::new(),
            label: Label::public(),
        }
    }

    fn unit() -> Expr {
        atom(Atom::Unit)
    }

    fn atom(atom: Atom) -> Expr {
        Expr::Atom { atom, span: span() }
    }

    fn bind(ty: Type, value: Bound) -> Expr {
        Expr::Let {
            name: "a".to_owned(),
            ty,
            value: Box::new(value),
            body: Box::new(atom(Atom::Var("a".to_owned()))),
            span: span(),
            written: false,
        }
    }

    fn found(expr: &Expr, ty: Option<&Type>) -> bool {
        stray_unit([(expr, ty)]).is_some()
    }

    #[test]
    fn a_unit_result_has_the_type_unit() {
        let (int, no_value) = (plain(Base::Int), plain(Base::Unit));
        assert!(found(&unit(), Some(&int)));
        assert!(!found(&unit(), Some(&no_value)));
        assert!(!found(&unit(), Some(&plain(Base::Unknown))));
        assert!(!found(&unit(), None));
        assert!(!found(&atom(Atom::Bool(true)), Some(&int)));
        let branch = Expr::If {
            cond: Atom::Bool(true),
            then: Box::new(atom(Atom::Int("1".to_owned()))),
            otherwise: Box::new(unit()),
        };
        assert!(found(&branch, Some(&int)));
        assert!(!found(&branch, None));
    }

    #[test]
    fn a_bound_unit_has_the_type_unit() {
        let rhs = |atom| Bound::Rhs(Rhs::Atom(atom));
        assert!(found(&bind(plain(Base::Int), rhs(Atom::Unit)), None));
        assert!(!found(&bind(plain(Base::Unit), rhs(Atom::Unit)), None));
        assert!(found(&bind(plain(Base::Int), Bound::Expr(unit())), None));
        // `(params..., result)`: the tuple of a function with an `edit` parameter.
        let pair = plain(Base::Tuple(vec![plain(Base::Unit), plain(Base::Int)]));
        let tuple = |atoms| Bound::Rhs(Rhs::Tuple(atoms));
        let one = Atom::Int("1".to_owned());
        assert!(found(
            &bind(pair.clone(), tuple(vec![Atom::Unit, Atom::Unit])),
            None
        ));
        assert!(!found(&bind(pair, tuple(vec![Atom::Unit, one])), None));
    }

    #[test]
    fn a_task_and_a_lambda_give_the_type_around_them() {
        let list = |element| {
            plain(Base::Named {
                module: crate::PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![element],
            })
        };
        let each = Expr::TogetherFor {
            source: Box::new(LoopSource::Ever { within: None }),
            var: Box::new(("i".to_owned(), plain(Base::Int))),
            task: Box::new(unit()),
            span: span(),
        };
        assert!(found(&each, Some(&list(plain(Base::Int)))));
        assert!(!found(&each, Some(&list(plain(Base::Unit)))));
        let function = |result| Type::Fn {
            params: Vec::new(),
            result: Box::new(result),
            uses: Vec::new(),
            fails: None,
            label: Label::public(),
        };
        let lambda = || {
            Bound::Rhs(Rhs::Lambda {
                params: Vec::new(),
                body: Box::new(unit()),
                function: None,
            })
        };
        assert!(found(&bind(function(plain(Base::Int)), lambda()), None));
        assert!(!found(&bind(function(plain(Base::Unit)), lambda()), None));
    }
}
