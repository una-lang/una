//! Refined flows (ADR 0103 rule 4, ADR 0037 rule 2): where a value of one type flowing into
//! another compares refinements, and whether the flow is a `refinement` obligation. One rule
//! for the type checker's pending sites and the verifier's obligations, so the two agree site
//! for site (#615), over Core IR types.

use std::collections::BTreeMap;

use crate::ir::{Base, COLLECTIONS_MODULE, Coll, Decl, PRELUDE_MODULE, Program, Refinement, Type};

/// How a nested position compares in a flow (ADR 0103 rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variance {
    /// The target's refinements are proved of the value.
    Covariant,
    /// The value's refinements are proved of the target's.
    Contravariant,
    /// Both.
    Invariant,
}

impl Variance {
    /// The variance of a position of variance `inner` inside one of variance `self`.
    pub fn then(self, inner: Variance) -> Variance {
        match (self, inner) {
            (Variance::Invariant, _) | (_, Variance::Invariant) => Variance::Invariant,
            (Variance::Covariant, inner) => inner,
            (Variance::Contravariant, Variance::Covariant) => Variance::Contravariant,
            (Variance::Contravariant, Variance::Contravariant) => Variance::Covariant,
        }
    }

    /// The variance of a function's parameter inside a position of variance `self`.
    pub fn flipped(self) -> Variance {
        self.then(Variance::Contravariant)
    }

    /// The flows that a position of this variance proves, as (value, target): from the source to
    /// the target, the other way, or both.
    pub fn directions<T: Copy>(self, source: T, target: T) -> impl Iterator<Item = (T, T)> {
        let forth = (self != Variance::Contravariant).then_some((source, target));
        let back = (self != Variance::Covariant).then_some((target, source));
        forth.into_iter().chain(back)
    }
}

/// A pair of nested positions of a flow: its path (`element`, `arg 2`, as `spec/13 §5` writes
/// them), the source's type and the target's there, and its variance.
#[derive(Clone, Debug)]
pub struct Position {
    /// The path from the top, as `element.arg 2`.
    pub path: String,
    /// The type of the value at this position.
    pub from: Type,
    /// The type of the target at this position.
    pub to: Type,
    /// How the position compares.
    pub variance: Variance,
    /// Whether the two types there have the same form. When they do not, and one of them holds
    /// a refinement or a function type, nothing below can be compared, so the flow is an
    /// obligation that is refused ([`uncompared`]).
    pub same_form: bool,
}

/// The kinds of a program, for the variance of their type arguments.
pub struct Kinds<'p> {
    /// Which of each kind's type parameters are invariant.
    invariant: BTreeMap<(&'p str, &'p str), Vec<bool>>,
}

/// The name that Core gives a failure with no kind of its own, as a type parameter's.
const UNNAMED: &str = "?";

/// The type parameters found at an invariant position, or that any may be.
#[derive(Default)]
struct Found<'t> {
    params: Vec<&'t str>,
    any: bool,
}

impl<'p> Kinds<'p> {
    /// The data declarations of `program`'s modules, with the least solution of ADR 0046 rule 1:
    /// a parameter is covariant unless a field holds it inside a function type or under an
    /// invariant parameter of another kind. Each round makes one more parameter invariant or is
    /// the last: O(p · s) for p parameters and fields of total size s.
    pub fn new(program: &'p Program) -> Kinds<'p> {
        let mut shapes = Vec::new();
        let mut kinds = Kinds {
            invariant: BTreeMap::new(),
        };
        for module in &program.modules {
            for decl in &module.decls {
                if let Decl::Data {
                    name,
                    params,
                    variants,
                    ..
                } = decl
                {
                    let key = (module.path.as_str(), name.as_str());
                    let fields: Vec<&Type> = variants
                        .iter()
                        .flat_map(|variant| variant.fields.iter().map(|(_, ty)| ty))
                        .collect();
                    kinds.invariant.insert(key, vec![false; params.len()]);
                    if !params.is_empty() {
                        shapes.push((key, params, fields));
                    }
                }
            }
        }
        loop {
            let mut changed = false;
            for (key, params, fields) in &shapes {
                let mut found = Found::default();
                for ty in fields {
                    kinds.invariant_params(ty, false, &mut found);
                }
                if let Some(slots) = kinds.invariant.get_mut(key) {
                    for (slot, param) in slots.iter_mut().zip(params.iter()) {
                        if !*slot && (found.any || found.params.contains(&param.as_str())) {
                            *slot = true;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                return kinds;
            }
        }
    }

    /// Adds to `found` the type parameters that `ty` holds at an invariant position, or anywhere
    /// when `ty` is itself at one (`inside`).
    fn invariant_params<'t>(&self, ty: &'t Type, inside: bool, found: &mut Found<'t>) {
        match ty {
            Type::Base {
                base: Base::Param(name),
                ..
            } => {
                if inside {
                    found.params.push(name);
                }
            }
            Type::Base { base, .. } => {
                for (index, inner) in base.types().iter().enumerate() {
                    let inside = inside || self.inner_variance(base, index) == Variance::Invariant;
                    self.invariant_params(inner, inside, found);
                }
            }
            Type::Fn {
                params,
                result,
                fails,
                ..
            } => {
                for param in params {
                    self.invariant_params(param, true, found);
                }
                self.invariant_params(result, true, found);
                // Core names no type parameter that a function type fails with, so it may be any.
                found.any |= fails.as_deref() == Some(UNNAMED);
            }
        }
    }

    /// The variance of argument `index` of the type `module.name` (ADR 0103 rule 4):
    /// the arguments of the prelude's kinds and of the collection types of `std.collections` are
    /// covariant, since each is a value that holds its arguments as data (ADR 0119 rule 1), and
    /// a user kind's are as [`Kinds::new`] finds them. A kind or an argument that is not known is
    /// invariant, which only adds obligations.
    pub fn arg_variance(&self, module: &str, name: &str, index: usize) -> Variance {
        if module == PRELUDE_MODULE || is_collection(module, name) {
            return Variance::Covariant;
        }
        let slot = self
            .invariant
            .get(&(module, name))
            .and_then(|slots| slots.get(index));
        match slot {
            Some(false) => Variance::Covariant,
            Some(true) | None => Variance::Invariant,
        }
    }

    /// The variance of the type `index` inside `base`: a kind's argument's, and covariant for a
    /// component of a tuple (`spec/17 §4`).
    fn inner_variance(&self, base: &Base, index: usize) -> Variance {
        match base {
            Base::Named { module, name, .. } => self.arg_variance(module, name, index),
            Base::Tuple(_)
            | Base::Int
            | Base::Fixed(_)
            | Base::F64
            | Base::Decimal(_)
            | Base::F32
            | Base::Bool
            | Base::Text
            | Base::Unit
            | Base::Hashed
            | Base::ReplyRight
            | Base::Param(_)
            | Base::Unknown => Variance::Covariant,
        }
    }

    /// The types inside `source` and `target`, position by position, each with its variance
    /// inside a position of variance `variance`; `None` for two different forms ([`Base::pairs`]).
    /// Every comparison of two types walks their arguments by this one.
    pub fn arguments<'t>(
        &self,
        source: &'t Base,
        target: &'t Base,
        variance: Variance,
    ) -> Option<Vec<(&'t Type, &'t Type, Variance)>> {
        crate::label_counters::flow_step();
        let (from, to) = source.pairs(target)?;
        Some(
            from.iter()
                .zip(to)
                .enumerate()
                .map(|(index, (from, to))| {
                    let inner = variance.then(self.inner_variance(source, index));
                    (from, to, inner)
                })
                .collect(),
        )
    }

    /// The pairs of nested positions of `source` and `target` that have the same shape, with
    /// their paths and variances. A position's own refinements are compared; the parameters
    /// and the result of a function type, and the components of a tuple, are not positions
    /// themselves (their own refinements are [`Kinds::fn_flow_pending`]'s, a binder's or a
    /// result's), only what is nested in them. Linear in the size of the types.
    pub fn nested_positions(
        &self,
        source: &Type,
        target: &Type,
        variance: Variance,
        path: &str,
        out: &mut Vec<Position>,
    ) {
        match (source, target) {
            (Type::Base { base: a, .. }, Type::Base { base: b, .. })
                if let Some(inside) = self.arguments(a, b, variance) =>
            {
                for (index, (from, to, inner)) in inside.into_iter().enumerate() {
                    // The path of the position, by the form that holds it.
                    let own = match a {
                        Base::Named { module, name, .. } => {
                            if module == PRELUDE_MODULE && name == "List" {
                                "element".to_owned()
                            } else {
                                format!("arg {}", index + 1)
                            }
                        }
                        // A tuple, as an `edit` call's results (`spec/17 §4`): each component
                        // covariant. A component's own refinements are its binder's, an `edit`
                        // rebind's or the result's, proved with their facts; only the positions
                        // nested in it compare here. The tuple is not in the source, so its
                        // positions are named as the component's own.
                        Base::Tuple(_) => {
                            self.nested_positions(from, to, inner, path, out);
                            continue;
                        }
                        // No type inside, so no position.
                        Base::Int
                        | Base::Fixed(_)
                        | Base::F64
                        | Base::Decimal(_)
                        | Base::F32
                        | Base::Bool
                        | Base::Text
                        | Base::Unit
                        | Base::Hashed
                        | Base::ReplyRight
                        | Base::Param(_)
                        | Base::Unknown => continue,
                    };
                    let here = if path.is_empty() {
                        own
                    } else {
                        format!("{path}.{own}")
                    };
                    out.push(Position {
                        path: here.clone(),
                        from: from.clone(),
                        to: to.clone(),
                        variance: inner,
                        same_form: true,
                    });
                    self.nested_positions(from, to, inner, &here, out);
                }
            }
            (
                Type::Fn {
                    params: from,
                    result: from_result,
                    ..
                },
                Type::Fn {
                    params: to,
                    result: to_result,
                    ..
                },
            ) if from.len() == to.len() => {
                for (index, (a, b)) in from.iter().zip(to).enumerate() {
                    let here = format!("{path}.param {}", index + 1);
                    self.nested_positions(
                        a,
                        b,
                        variance.flipped(),
                        here.trim_start_matches('.'),
                        out,
                    );
                }
                let here = format!("{path}.result");
                self.nested_positions(
                    from_result,
                    to_result,
                    variance,
                    here.trim_start_matches('.'),
                    out,
                );
            }
            // Two different forms: refused where a refinement or a function type is compared.
            (Type::Base { .. } | Type::Fn { .. }, Type::Base { .. } | Type::Fn { .. }) => {
                if uncompared(source, target) {
                    out.push(Position {
                        path: path.to_owned(),
                        from: source.clone(),
                        to: target.clone(),
                        variance,
                        same_form: false,
                    });
                }
            }
        }
    }

    /// Whether a value of type `source` flowing into `target` is a `refinement` obligation
    /// (`spec/12 §3`, ADR 0103 rule 4, ADR 0037 rule 2): `target` has refinements at its top;
    /// or at a nested position, by its variance, one side has a refinement the other does not
    /// carry; or, as a function type, a parameter of the value has a refinement the target's
    /// parameter does not carry, or the target's result one the value's result does not.
    pub fn pending(&self, source: &Type, target: &Type) -> bool {
        !refinements(target).is_empty()
            || self.fn_flow_pending(source, target)
            || self.nested_pending(source, target)
    }

    /// [`Kinds::pending`] for a branch of type `source` of a join of type `target` that nothing
    /// gives a type. That type states at its top only what every branch has, and nothing is
    /// proved there, so a refinement of it is pending only when `source` does not carry it.
    pub fn branch_pending(&self, source: &Type, target: &Type) -> bool {
        !missing(source, target).is_empty()
            || self.fn_flow_pending(source, target)
            || self.nested_pending(source, target)
    }

    /// [`Kinds::pending`] for an item of a list literal that is an `if` whose branches flow one by
    /// one: what `target` gives inside the item is theirs, and its top and its function types are
    /// the list's.
    pub fn outer_pending(&self, source: &Type, target: &Type) -> bool {
        !refinements(target).is_empty() || self.fn_flow_pending(source, target)
    }

    /// [`Self::pending`] for the positions inside the type alone: neither its top nor those of
    /// a function type. Linear in the size of the types.
    pub fn nested_pending(&self, source: &Type, target: &Type) -> bool {
        let mut positions = Vec::new();
        self.nested_positions(source, target, Variance::Covariant, "", &mut positions);
        positions.iter().any(|position| {
            if !position.same_form {
                return true;
            }
            position
                .variance
                .directions(&position.from, &position.to)
                .any(|(from, to)| !missing(from, to).is_empty())
        })
    }

    /// Whether a value of type `source` flowing into `target` has a refinement to prove at a
    /// parameter or the result of a function type (ADR 0037 rule 2): a refinement of a parameter
    /// of `source` that the same parameter of `target` does not carry, or one of `target`'s result
    /// that `source`'s result does not, through nested function types, type arguments by their
    /// variance (ADR 0103 rules 3 and 4, #2814) and the components of a tuple (`spec/17 §4`).
    /// Linear in the size of the types.
    pub fn fn_flow_pending(&self, source: &Type, target: &Type) -> bool {
        self.owed_at(source, target, Variance::Covariant) != Owed::default()
    }

    /// How many refinements a value of type `source` flowing into `target` has to prove at the
    /// parameters and results of its function types, one obligation of tier 1 each. Two types
    /// that no rule compares count for none here, though [`Self::fn_flow_pending`] is true of
    /// them. Linear in the size of the types.
    pub fn function_types_owed(&self, source: &Type, target: &Type) -> usize {
        self.owed_at(source, target, Variance::Covariant)
            .refinements
    }

    /// What the function types of `source` owe `target` at a position of variance `variance`.
    fn owed_at(&self, source: &Type, target: &Type, variance: Variance) -> Owed {
        let lacks = |from: &Type, to: &Type| {
            let goals = refinements(to).iter();
            goals
                .filter(|goal| !refinements(from).contains(goal))
                .count()
        };
        let position = |from: &Type, to: &Type, variance: Variance| {
            let own: usize = variance
                .directions(from, to)
                .map(|(from, to)| lacks(from, to))
                .sum();
            let mut owed = self.owed_at(from, to, variance);
            owed.refinements += own;
            owed
        };
        let mut owed = Owed::default();
        match (source, target) {
            (
                Type::Fn {
                    params: from,
                    result: from_result,
                    ..
                },
                Type::Fn {
                    params: to,
                    result: to_result,
                    ..
                },
            ) if from.len() == to.len() => {
                for (from, to) in from.iter().zip(to) {
                    owed.add(position(from, to, variance.flipped()));
                }
                owed.add(position(from_result, to_result, variance));
            }
            (Type::Base { base: a, .. }, Type::Base { base: b, .. })
                if let Some(inside) = self.arguments(a, b, variance) =>
            {
                for (from, to, inner) in inside {
                    owed.add(self.owed_at(from, to, inner));
                }
            }
            (Type::Base { .. } | Type::Fn { .. }, Type::Base { .. } | Type::Fn { .. }) => {
                owed.uncompared = uncompared(source, target);
            }
        }
        owed
    }
}

/// What the function types of a value owe the type that it flows into.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Owed {
    /// The refinements to prove.
    refinements: usize,
    /// Whether two of its types have no rule that compares them.
    uncompared: bool,
}

impl Owed {
    fn add(&mut self, other: Owed) {
        self.refinements += other.refinements;
        self.uncompared |= other.uncompared;
    }
}

/// Whether a flow between two types of different forms, which has no rule, must be refused: one
/// of them holds a refinement below its top, or a function type, that the other cannot be
/// compared with. A type that inference left open ([`Base::Unknown`]) is where no value is ever
/// built, so nothing flows. The top refinements of `target` are the flow site's own. Linear in
/// the size of the types.
pub fn uncompared(source: &Type, target: &Type) -> bool {
    let open = |ty: &Type| {
        matches!(
            ty,
            Type::Base {
                base: Base::Unknown,
                ..
            }
        )
    };
    let compares = |ty: &Type| match ty {
        Type::Fn { .. } => true,
        Type::Base { base, .. } => base.types().iter().any(compared),
    };
    !open(source) && !open(target) && (compares(source) || compares(target))
}

/// Whether a flow compares something of `ty`: a refinement or a function type at any position.
fn compared(ty: &Type) -> bool {
    match ty {
        Type::Fn { .. } => true,
        Type::Base {
            base, refinements, ..
        } => !refinements.is_empty() || base.types().iter().any(compared),
    }
}

/// The refinements of `to` that `from` does not carry, compared by their predicate.
pub fn missing<'t>(from: &Type, to: &'t Type) -> Vec<&'t Refinement> {
    refinements(to)
        .iter()
        .filter(|goal| {
            !refinements(from)
                .iter()
                .any(|held| held.clause.term == goal.clause.term)
        })
        .collect()
}

/// The refinements at the top of `ty`.
pub fn refinements(ty: &Type) -> &[Refinement] {
    match ty {
        Type::Base { refinements, .. } => refinements,
        Type::Fn { .. } => &[],
    }
}

/// Whether `module.name` is a collection type of `std.collections` (ADR 0119), which no
/// declaration of Core describes.
fn is_collection(module: &str, name: &str) -> bool {
    module == COLLECTIONS_MODULE && Coll::from_name(name).is_some()
}

/// `expr` without the `quiet` around it, which changes only the trace.
fn unquieted(mut expr: &crate::Expr) -> &crate::Expr {
    while let crate::Expr::Quiet { body, .. } = expr {
        expr = body;
    }
    expr
}

/// The element type of each `together for` that a `let` binds, by the span of the `together
/// for`: the first type argument of the binder's type, which tier 1 flows each task's value
/// into (ADR 0103 rule 3, and the note of its amendment of 2026-12-20 on rules 3 and 5 for
/// editions `0.3` to `0.5`). A `together for` that no `let` binds has none. One visit per
/// node of the program, with an explicit stack.
pub fn together_elements(program: &Program) -> BTreeMap<una_syntax::Span, Type> {
    let mut stack: Vec<&crate::Expr> = Vec::new();
    for module in &program.modules {
        for decl in &module.decls {
            match decl {
                Decl::Fun(fun) => stack.push(&fun.body),
                Decl::Handler { ops, .. } => stack.extend(ops.iter().map(|op| &op.body)),
                Decl::Pred { body, .. } => stack.push(body),
                _ => {}
            }
        }
        stack.extend(module.examples.iter().map(|example| &example.body));
        stack.extend(module.constants.iter().map(|check| &check.body));
    }
    let mut elements = BTreeMap::new();
    while let Some(expr) = stack.pop() {
        if let crate::Expr::Let { ty, value, .. } = expr
            && let crate::Bound::Expr(inner) = value.as_ref()
            && let crate::Expr::TogetherFor { span, .. } = unquieted(inner)
            && let Type::Base {
                base: Base::Named { args, .. },
                ..
            } = ty
            && let Some(element) = args.first()
        {
            elements.insert(*span, element.clone());
        }
        crate::depth::children(expr, &mut |child| stack.push(child));
    }
    elements
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Clause, Label, Term};

    fn plain(base: Base) -> Type {
        Type::Base {
            base,
            refinements: Vec::new(),
            label: Label::public(),
        }
    }

    fn int() -> Type {
        plain(Base::Int)
    }

    /// An `Int` refined by a kind named `name`.
    fn refined(name: &str) -> Type {
        Type::Base {
            base: Base::Int,
            refinements: vec![Refinement {
                name: name.to_owned(),
                clause: Clause {
                    term: Term::Var(name.to_owned()),
                    text: name.to_owned(),
                    span: None,
                },
            }],
            label: Label::public(),
        }
    }

    fn list(element: Type) -> Type {
        plain(Base::Named {
            module: PRELUDE_MODULE.to_owned(),
            name: "List".to_owned(),
            args: vec![element],
        })
    }

    fn tuple(types: Vec<Type>) -> Type {
        plain(Base::Tuple(types))
    }

    fn function(param: Type, result: Type) -> Type {
        Type::Fn {
            params: vec![param],
            result: Box::new(result),
            uses: Vec::new(),
            fails: None,
            label: Label::public(),
        }
    }

    fn pending(source: &Type, target: &Type) -> bool {
        let program = Program::default();
        Kinds::new(&program).pending(source, target)
    }

    #[test]
    fn each_refinement_of_a_function_type_is_counted_once() {
        let program = Program::default();
        let kinds = Kinds::new(&program);
        let (pos, big) = (refined("Pos"), refined("Big"));
        let narrow = function(pos.clone(), int());
        assert_eq!(kinds.function_types_owed(&narrow, &narrow), 0);
        assert_eq!(
            kinds.function_types_owed(&function(int(), int()), &narrow),
            0
        );
        // The parameter's and the result's are two, and those inside a list are counted too.
        let asked = function(big, pos.clone());
        assert_eq!(kinds.function_types_owed(&narrow, &asked), 2);
        assert_eq!(kinds.function_types_owed(&list(narrow), &list(asked)), 2);
        // A refinement that no function type holds is none of these.
        assert_eq!(
            kinds.function_types_owed(&list(int()), &list(pos.clone())),
            0
        );
        assert!(kinds.pending(&list(int()), &list(pos)));
    }

    #[test]
    fn a_branch_owes_only_what_it_lacks_of_an_ungiven_join() {
        let program = Program::default();
        let kinds = Kinds::new(&program);
        let (pos, big) = (refined("Pos"), refined("Big"));
        assert!(!kinds.branch_pending(&pos, &pos));
        assert!(!kinds.branch_pending(&pos, &int()));
        // A join that states what a branch lacks, at its top or inside it, is still pending.
        assert!(kinds.branch_pending(&big, &pos));
        assert!(kinds.branch_pending(&int(), &pos));
        assert!(kinds.branch_pending(&list(int()), &list(pos.clone())));
        assert!(!kinds.branch_pending(&list(pos.clone()), &list(pos)));
    }

    #[test]
    fn a_list_in_a_tuple_compares_its_elements() {
        let from = tuple(vec![int(), list(int())]);
        let to = tuple(vec![int(), list(refined("Pos"))]);
        assert!(pending(&from, &to));
        assert!(!pending(&to, &to));
        // Dropping a refinement is never an obligation.
        assert!(!pending(&to, &from));
    }

    #[test]
    fn a_function_in_a_tuple_compares_its_parameters_and_result() {
        let at = |ty: Type| tuple(vec![int(), ty]);
        let any = function(int(), int());
        let needs = function(refined("Pos"), int());
        let gives = function(int(), refined("Pos"));
        let program = Program::default();
        let kinds = Kinds::new(&program);
        assert!(kinds.fn_flow_pending(&at(needs.clone()), &at(any.clone())));
        assert!(!kinds.fn_flow_pending(&at(any.clone()), &at(needs)));
        assert!(kinds.fn_flow_pending(&at(any.clone()), &at(gives.clone())));
        assert!(!kinds.fn_flow_pending(&at(gives), &at(any)));
    }

    fn param(name: &str) -> Type {
        plain(Base::Param(name.to_owned()))
    }

    fn kind(name: &str, args: Vec<Type>) -> Type {
        plain(Base::Named {
            module: "m".to_owned(),
            name: name.to_owned(),
            args,
        })
    }

    /// A program of the module `m` with these kinds: a name, its parameters and its fields.
    fn program(kinds: &[(&str, &[&str], Vec<Type>)]) -> Program {
        let decls = kinds
            .iter()
            .map(|(name, params, fields)| Decl::Data {
                name: (*name).to_owned(),
                params: params.iter().map(|param| (*param).to_owned()).collect(),
                variants: vec![crate::DataVariant {
                    name: (*name).to_owned(),
                    fields: fields
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| (format!("f{index}"), ty.clone()))
                        .collect(),
                }],
                record: true,
            })
            .collect();
        Program {
            modules: vec![crate::Module {
                path: "m".to_owned(),
                decls,
                ..crate::Module::default()
            }],
            ..Program::default()
        }
    }

    #[test]
    fn a_parameter_takes_the_least_variance_that_its_kinds_allow() {
        let taken = |name: &str| function(param(name), int());
        let program = program(&[
            ("Box", &["T"], vec![param("T")]),
            ("Sink", &["T"], vec![taken("T")]),
            ("Give", &["T"], vec![function(int(), param("T"))]),
            ("Wrap", &["T"], vec![kind("Box", vec![param("T")])]),
            ("Deep", &["T"], vec![kind("Sink", vec![param("T")])]),
            (
                "Tree",
                &["T"],
                vec![param("T"), list(kind("Tree", vec![param("T")]))],
            ),
            // Mutually recursive, with one function type between the two.
            ("Ping", &["T"], vec![kind("Pong", vec![param("T")])]),
            (
                "Pong",
                &["T"],
                vec![taken("T"), kind("Ping", vec![param("T")])],
            ),
            // Mutually recursive, with none.
            (
                "Left",
                &["T"],
                vec![param("T"), kind("Right", vec![param("T")])],
            ),
            ("Right", &["T"], vec![kind("Left", vec![param("T")])]),
            // The parameters change places, so the function type reaches both.
            (
                "Swap",
                &["A", "B"],
                vec![taken("A"), kind("Swap", vec![param("B"), param("A")])],
            ),
            (
                "Turn",
                &["A", "B"],
                vec![param("A"), kind("Turn", vec![param("B"), param("A")])],
            ),
            // As data and inside a function type.
            ("Both", &["T"], vec![param("T"), taken("T")]),
            // An argument of a kind that is not known.
            ("Far", &["T"], vec![kind("Missing", vec![param("T")])]),
        ]);
        let kinds = Kinds::new(&program);
        let invariant =
            |name: &str, index: usize| kinds.arg_variance("m", name, index) == Variance::Invariant;
        for name in ["Box", "Wrap", "Tree", "Left", "Right"] {
            assert!(!invariant(name, 0), "{name}");
        }
        assert!(!invariant("Turn", 0) && !invariant("Turn", 1));
        for name in ["Sink", "Give", "Deep", "Ping", "Pong", "Both", "Far"] {
            assert!(invariant(name, 0), "{name}");
        }
        assert!(invariant("Swap", 0) && invariant("Swap", 1));
        // A kind or an argument that is not known.
        assert!(invariant("Missing", 0) && invariant("Box", 1));
    }

    #[test]
    fn every_collection_holds_its_arguments_as_data() {
        // ADR 0119 rule 1. No declaration describes these types, so nothing can derive it: a new
        // one is placed here by its rules.
        let program = Program::default();
        let kinds = Kinds::new(&program);
        for coll in Coll::ALL {
            let variance = match coll {
                Coll::Stack
                | Coll::Queue
                | Coll::Set
                | Coll::HashMap
                | Coll::HashSet
                | Coll::PriorityQueue
                | Coll::BitSet => Variance::Covariant,
            };
            for index in 0..coll.arity() {
                let found = kinds.arg_variance(COLLECTIONS_MODULE, coll.as_str(), index);
                assert_eq!(found, variance, "{}/{index}", coll.as_str());
            }
        }
    }

    #[test]
    fn a_function_type_compares_by_the_variance_of_its_argument() {
        let program = program(&[
            ("Box", &["T"], vec![param("T")]),
            ("Sink", &["T"], vec![function(param("T"), int())]),
        ]);
        let kinds = Kinds::new(&program);
        let any = function(int(), int());
        let gives = function(int(), refined("Pos"));
        let at = |name: &str, ty: &Type| kind(name, vec![ty.clone()]);
        assert!(!kinds.fn_flow_pending(&at("Box", &gives), &at("Box", &any)));
        assert!(kinds.fn_flow_pending(&at("Box", &any), &at("Box", &gives)));
        assert!(kinds.fn_flow_pending(&at("Sink", &gives), &at("Sink", &any)));
        assert!(kinds.fn_flow_pending(&at("Sink", &any), &at("Sink", &gives)));
        assert!(!kinds.fn_flow_pending(&at("Sink", &gives), &at("Sink", &gives)));
    }

    #[test]
    fn a_function_type_that_fails_with_an_unnamed_kind_makes_every_parameter_invariant() {
        // Core gives a failure at a type parameter no name, so it may be any of them. The
        // checker refuses such a field, so only a unit test reaches the rule.
        let fails = |kind: Option<&str>| Type::Fn {
            params: vec![int()],
            result: Box::new(int()),
            uses: Vec::new(),
            fails: kind.map(str::to_owned),
            label: Label::public(),
        };
        let program = program(&[
            ("May", &["E", "T"], vec![param("T"), fails(Some(UNNAMED))]),
            ("Named", &["T"], vec![param("T"), fails(Some("m.Boom"))]),
            ("Never", &["T"], vec![param("T"), fails(None)]),
        ]);
        let kinds = Kinds::new(&program);
        let variance = |name: &str, index| kinds.arg_variance("m", name, index);
        assert_eq!(variance("May", 0), Variance::Invariant);
        assert_eq!(variance("May", 1), Variance::Invariant);
        assert_eq!(variance("Named", 0), Variance::Covariant);
        assert_eq!(variance("Never", 0), Variance::Covariant);
    }

    #[test]
    fn a_nested_refinement_compares_by_the_variance_of_its_argument() {
        let taken = |name: &str| function(param(name), int());
        let program = program(&[
            ("Box", &["T"], vec![param("T")]),
            ("Wrap", &["T"], vec![kind("Box", vec![param("T")])]),
            ("Left", &["T"], vec![kind("Right", vec![param("T")])]),
            (
                "Right",
                &["T"],
                vec![param("T"), kind("Left", vec![param("T")])],
            ),
            (
                "Swap",
                &["A", "B"],
                vec![taken("A"), kind("Swap", vec![param("B"), param("A")])],
            ),
            ("Split", &["A", "B"], vec![param("A"), taken("B")]),
            ("Both", &["T"], vec![param("T"), taken("T")]),
            ("Deep", &["T"], vec![kind("Both", vec![param("T")])]),
        ]);
        let kinds = Kinds::new(&program);
        let pos = || refined("Pos");
        // Dropping a refinement is free at a covariant argument, and adding one never is.
        for name in ["Box", "Wrap", "Left", "Right"] {
            let (held, bare) = (kind(name, vec![pos()]), kind(name, vec![int()]));
            assert!(!kinds.nested_pending(&held, &bare), "{name}");
            assert!(kinds.nested_pending(&bare, &held), "{name}");
            assert!(!kinds.nested_pending(&list(held), &list(bare)), "{name}");
        }
        // At an invariant argument neither is.
        for name in ["Both", "Deep"] {
            let (held, bare) = (kind(name, vec![pos()]), kind(name, vec![int()]));
            assert!(kinds.nested_pending(&held, &bare), "{name}");
            assert!(kinds.nested_pending(&bare, &held), "{name}");
            assert!(kinds.nested_pending(&list(held), &list(bare)), "{name}");
        }
        // Each of two parameters by its own: the first of `Split` is data, the second is not,
        // and `Swap` reaches its function type with both.
        let two = |name: &str, a: Type, b: Type| kind(name, vec![a, b]);
        let bare = |name: &str| two(name, int(), int());
        assert!(!kinds.nested_pending(&two("Split", pos(), int()), &bare("Split")));
        assert!(kinds.nested_pending(&two("Split", int(), pos()), &bare("Split")));
        assert!(kinds.nested_pending(&two("Swap", pos(), int()), &bare("Swap")));
        assert!(kinds.nested_pending(&two("Swap", int(), pos()), &bare("Swap")));
    }

    #[test]
    fn two_forms_are_refused_only_where_something_is_compared() {
        let strict = list(refined("Pos"));
        assert!(uncompared(&int(), &strict));
        assert!(uncompared(&strict, &tuple(vec![int()])));
        assert!(uncompared(&int(), &function(int(), int())));
        assert!(!uncompared(&int(), &list(int())));
        // A type that inference left open holds no value.
        assert!(!uncompared(&plain(Base::Unknown), &strict));
    }
}
