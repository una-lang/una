//! The flows of values (ADR 0103 rules 3 and 4, ADR 0037 rule 2): every place where a value
//! enters another type goes through a function of this module, which reads both types.
//!
//! What a flow compares is decided here alone. The walks and the predicates on one type are
//! private to the module, so no caller can leave a flow out by looking at one side of it: a
//! refinement of the value's side counts too, at a contravariant or an invariant position.

use super::forms::{Arguments, Enters, Order, Top};
use super::*;

/// Whether a refinement is at some position of `ty`, its top included (ADR 0103).
fn has_refinements(ty: &Type) -> bool {
    match ty {
        Type::Base {
            base, refinements, ..
        } => !refinements.is_empty() || base.types().iter().any(has_refinements),
        Type::Fn { params, result, .. } => {
            params.iter().any(has_refinements) || has_refinements(result)
        }
    }
}

/// Whether a type holds a function type, at its top, in a type argument or in a component of
/// a tuple (ADR 0037, `spec/17 §4`).
fn contains_fn(ty: &Type) -> bool {
    match ty {
        Type::Fn { .. } => true,
        Type::Base { base, .. } => base.types().iter().any(contains_fn),
    }
}

/// Whether nothing below the top of either type can be compared: the fast path of every flow.
/// A value whose type is not known is never plain.
fn plain(source: &Type, target: &Type) -> bool {
    !not_known(source) && !has_refinements(source) && !has_refinements(target)
}

/// Whether `ty` is no type at all: that of a value which tier 1 gives none.
fn not_known(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Base {
            base: Base::Unknown,
            ..
        }
    )
}

/// Whether the values of a path that has none for tier 1 may differ from `ty` at a position a
/// flow compares: a refinement, a function type, whose parameters are contravariant, or a type
/// argument, where the values' own refinements may count (#2858). Such a path is refused. A
/// value whose type alone is not known has [`Walker::unseen_differs`].
fn may_differ(ty: &Type) -> bool {
    match ty {
        Type::Base {
            base, refinements, ..
        } => !refinements.is_empty() || !base.types().is_empty(),
        Type::Fn { .. } => true,
    }
}

/// Whether `ty` states a refinement at some position, for the places that assume of a value what
/// its type states: never a reason to leave a flow out, which compares two types.
pub(super) fn states_refinement(ty: &Type) -> bool {
    has_refinements(ty)
}

/// The three parts of a flow.
#[derive(Clone, Copy, Debug)]
enum Piece {
    /// Its function types, by [`Walker::fn_flow`].
    Functions,
    /// Its nested positions, by [`Walker::nested_flows`].
    Nested,
    /// The refinements at the top of the target.
    Top,
}

/// One value on its way into a target: the types it comes from, and what each part of its flow
/// has added so far.
struct Entering<'a> {
    value: &'a Tv,
    /// The type whose top refinements the value is known to have.
    held: &'a Type,
    target: &'a Type,
    top: Top,
    at: Span,
    who: Who,
    /// One flow for each type that a path gives the value ([`Walker::origins`]).
    flows: Vec<Flow>,
}

impl<'p, 'i> Walker<'p, 'i> {
    /// The arguments `values` of a form, each into what the form answers for it
    /// ([`Walker::rhs_flows`], [`Walker::edges`]): the only code that takes a value into a type
    /// that a form names. Each value goes through the three parts of a flow, its function types
    /// (ADR 0037 rule 2), its nested positions (ADR 0103 rule 4) and the refinements at the top
    /// of the target (`spec/12 §3`), whatever either type holds; `order` says only in what order
    /// the obligations are added. An answer missing or left over is recorded, and nothing is
    /// verified ([`Problem::Unanswered`]). Gives what is kept for each argument, none for one
    /// that enters no type. Linear in the size of the types.
    pub(super) fn enter(
        &mut self,
        arguments: &Arguments,
        order: Order,
        values: &[Tv],
        spans: &[Span],
        span: Span,
        ctx: &Ctx,
    ) -> Vec<Vec<Kept>> {
        let answers = match arguments {
            Arguments::All(_) => return vec![Vec::new(); values.len()],
            Arguments::Each(answers) => answers,
        };
        if answers.len() != values.len() {
            self.unanswered();
            return vec![Vec::new(); values.len()];
        }
        let mut entering: Vec<Option<Entering<'_>>> = Vec::with_capacity(values.len());
        for (index, (answer, value)) in answers.iter().zip(values).enumerate() {
            let at = spans.get(index).copied().unwrap_or(span);
            entering.push(match answer {
                Enters::Into { target, top } => Some(Entering {
                    value,
                    held: &value.ty,
                    target,
                    top: *top,
                    at,
                    who: self.who(value),
                    flows: self.origins(value).into_iter().map(Flow::new).collect(),
                }),
                Enters::Unknown => {
                    let what = self.text(at);
                    self.unchecked_flow(ctx, "", &what, &value.ty, at);
                    None
                }
                Enters::Stays(_) => None,
            });
        }
        let mut each = |walker: &mut Self, parts: &[Piece]| {
            for one in entering.iter_mut().flatten() {
                for part in parts {
                    walker.piece(one, *part, ctx);
                }
            }
        };
        match order {
            Order::PerArgument => {
                for one in entering.iter_mut().flatten() {
                    self.parts(one, ctx);
                }
            }
            Order::FunctionsFirst => {
                each(self, &[Piece::Functions]);
                each(self, &[Piece::Nested, Piece::Top]);
            }
            Order::FunctionsLast => {
                each(self, &[Piece::Nested, Piece::Top]);
                each(self, &[Piece::Functions]);
            }
            Order::TopsFirst => {
                each(self, &[Piece::Top]);
                each(self, &[Piece::Functions, Piece::Nested]);
            }
        }
        entering
            .into_iter()
            .map(|one| {
                one.map_or_else(Vec::new, |one| {
                    let target = one.target;
                    one.flows.into_iter().map(|flow| flow.end(target)).collect()
                })
            })
            .collect()
    }

    /// The three parts of one flow. What the value's own type does not carry is proved at the
    /// top before what is below it; a target whose every refinement is proved at the value, as
    /// a parameter's, has it last.
    fn parts(&mut self, one: &mut Entering<'_>, ctx: &Ctx) {
        let order = match one.top {
            Top::Missing => [Piece::Top, Piece::Functions, Piece::Nested],
            Top::Each | Top::Returned => [Piece::Functions, Piece::Nested, Piece::Top],
        };
        for part in order {
            self.piece(one, part, ctx);
        }
    }

    fn piece(&mut self, one: &mut Entering<'_>, part: Piece, ctx: &Ctx) {
        let (target, at) = (one.target, one.at);
        match part {
            Piece::Functions => {
                for flow in &mut one.flows {
                    flow.part(self, |walker, source| {
                        walker.fn_flow(source, target, &one.who, at, ctx);
                    });
                }
            }
            Piece::Nested => {
                let what = self.text(at);
                for flow in &mut one.flows {
                    flow.part(self, |walker, source| {
                        if !plain(source, target) {
                            walker.nested_flows(source, target, at, &what);
                        }
                    });
                }
            }
            Piece::Top => {
                let goals: Vec<Refinement> = match one.top {
                    Top::Each => refinements(target).to_vec(),
                    Top::Missing => una_core::flow::missing(one.held, target)
                        .into_iter()
                        .cloned()
                        .collect(),
                    Top::Returned => Vec::new(),
                };
                self.binder_refinements(&goals, one.value, at, ctx);
            }
        }
    }

    /// One value into what its place answers.
    pub(super) fn enter_one(&mut self, enters: Enters, value: &Tv, span: Span, ctx: &Ctx) {
        self.enter(
            &Arguments::Each(vec![enters]),
            Order::PerArgument,
            std::slice::from_ref(value),
            &[span],
            span,
            ctx,
        );
    }

    /// A binder of type `ty` that takes a value of the type `held` at its top and of the types
    /// `sources` below it, none when tier 1 does not know them: what `ty` states and they do
    /// not carry is proved of `value`, the binder, in a context that does not assume it yet.
    pub(super) fn taken(
        &mut self,
        held: Option<&Type>,
        sources: Vec<Kept>,
        enters: Enters,
        value: &Tv,
        span: Span,
        ctx: &Ctx,
    ) {
        let ty = &value.ty;
        let (target, top) = match &enters {
            Enters::Into { target, top } => (target, *top),
            Enters::Unknown | Enters::Stays(_) => {
                self.unchecked_flow(ctx, "", &self.text(span), ty, span);
                return;
            }
        };
        let Some(held) = held.filter(|_| !sources.is_empty()) else {
            self.binder_refinements(refinements(target), value, span, ctx);
            self.unknown_flow(target, span, span, ctx);
            return;
        };
        let mut one = Entering {
            value,
            held,
            target,
            top,
            at: span,
            who: self.who(value),
            flows: sources.into_iter().map(Flow::new).collect(),
        };
        self.parts(&mut one, ctx);
    }

    /// Records that a form and its answers disagree, a defect of the verifier.
    pub(super) fn unanswered(&self) {
        self.index
            .unanswered
            .borrow_mut()
            .insert(self.declaration.clone());
    }

    /// Checks that each answer of an expression was taken, and each value had one.
    pub(super) fn settle(&self, edges: &super::forms::Edges) {
        if !edges.settled() {
            self.unanswered();
        }
    }

    /// A value of type `source` flowing into `target`, whatever the two hold: the flows of its
    /// function types (ADR 0037 rule 2), then of its nested positions (ADR 0103 rule 4). Both
    /// types are read, since a contravariant or invariant position proves the value's side. The
    /// refinements at the top of `target` are the caller's. Constant for two plain types, else
    /// linear in their size.
    pub(super) fn value_flow(
        &mut self,
        source: &Type,
        target: &Type,
        who: &Who,
        span: Span,
        ctx: &Ctx,
    ) {
        self.fn_flow(source, target, who, span, ctx);
        if !plain(source, target) {
            let what = self.text(span);
            self.nested_flows(source, target, span, &what);
        }
    }

    /// Whether a value into `ty` whose own type tier 1 does not know may differ from `ty` at a
    /// position a flow compares: `ty` states a refinement, is a function type, or has a type
    /// argument at which [`Walker::argument_differs`]. A top that is a type parameter
    /// or an open type is accepted, which rests on a rule of the checker: `fails` names a sum
    /// kind and never a type parameter (`spec/06`), so no failure has either type. An open top
    /// is then the error of an `attempt` of a call that cannot fail, in editions `0.1` and `0.2`
    /// (`spec/06 §5`), whose values are never made. Were a failure of a type parameter's type
    /// accepted, its value could enter any type, and this rule could not tell.
    ///
    /// `ty` is the target after type arguments are put in, so a parameter that something else
    /// of a call fixes at a refined type is read as that type:
    ///
    /// - a call's parameter: `substitute(ty, contract.type_params, type_args)` in
    ///   [`Walker::rhs_flows`];
    /// - a field: `self.index.held_type(owner, ctor.index, index)`, at the arguments of the
    ///   owner's type, in [`Walker::field_targets`];
    /// - a result, a binder and the `Err` argument of an `attempt`'s target: the type itself,
    ///   which has the parameters of the enclosing function only;
    /// - an operation's, a handler's and a predicate's parameter, and a function value's: the
    ///   declared type, whose declaration has no type parameter of its own.
    ///
    /// Linear in the size of `ty`: the fields of a kind are not read,
    /// since [`una_core::flow::Kinds`] has their variances, so a recursive kind ends as any
    /// other.
    fn unseen_differs(&self, ty: &Type) -> bool {
        match ty {
            Type::Fn { .. } => true,
            Type::Base {
                base,
                refinements,
                label: _,
            } => {
                !refinements.is_empty()
                    || match base {
                        Base::Named { module, name, args } => {
                            args.iter().enumerate().any(|(index, arg)| {
                                self.index.flow_kinds.arg_variance(module, name, index)
                                    != Variance::Covariant
                                    || self.argument_differs(arg)
                            })
                        }
                        Base::Tuple(components) => {
                            components.iter().any(|ty| self.argument_differs(ty))
                        }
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
                        | Base::Unknown => false,
                    }
            }
        }
    }

    /// [`Walker::unseen_differs`] of a type argument: one that is a type parameter, or that Core
    /// leaves open, says nothing of what it stands for, so it may differ.
    fn argument_differs(&self, ty: &Type) -> bool {
        matches!(
            ty,
            Type::Base {
                base: Base::Param(_) | Base::Unknown,
                ..
            }
        ) || self.unseen_differs(ty)
    }

    /// A value whose own type tier 1 does not know, at `shown`, into `ty`: refused at `span`
    /// when the two may differ below the top, never taken as a type without refinements. The top
    /// refinements of `ty` are its binder's, which proves each one of an unknown value.
    pub(super) fn unknown_flow(&mut self, ty: &Type, shown: Span, span: Span, ctx: &Ctx) {
        if self.unseen_differs(&without_top(ty.clone())) {
            let what = self.text(shown);
            self.unchecked_flow(ctx, "", &what, ty, span);
        }
    }

    /// The values of the normal return paths `leaves` flowing into `target`, a declared result
    /// or a binder: their nested positions (ADR 0103 rule 4), and when `target` holds a
    /// function type, its flows (ADR 0037 rule 2), at each returned expression, or at `at`,
    /// the expression a binder is bound to. With `joined`, the bound expression is a join whose
    /// function-type flows sit at each completing branch, from edition `0.3` (ADR 0103,
    /// amendment of 2026-12-20, item 1). The top refinements of `target` are the caller's.
    /// Gives, for each path, the types its value has after these flows ([`Flow::end`]).
    pub(super) fn returned_functions(
        &mut self,
        entry: &Ctx,
        leaves: &[Leaf],
        target: &Type,
        at: Option<Span>,
        joined: bool,
    ) -> Vec<Vec<Kept>> {
        let mut flows: Vec<Vec<Flow>> = Vec::new();
        // Each path at its own value, as a function's returns are, a bound expression's too.
        // A path with no value is never skipped (#2858).
        for leaf in leaves {
            let Some(value) = &leaf.value else {
                self.valueless_flows(entry, leaf, target, at, false);
                flows.push(Vec::new());
                continue;
            };
            let what = self.text(leaf.span);
            let mut own = Vec::new();
            for origin in self.origins(value) {
                let mut flow = Flow::new(origin);
                flow.part(self, |walker, source| {
                    walker.nested_flows(source, target, leaf.span, &what);
                });
                own.push(flow);
            }
            flows.push(own);
        }
        for (leaf, own) in leaves.iter().zip(&mut flows) {
            let Some(value) = &leaf.value else {
                continue;
            };
            let mut ctx = entry.clone();
            ctx.hyps = leaf.hyps.clone();
            let who = self.who(value);
            // ADR 0103, amendment of 2026-12-20, item 1: at a join, "the value's span" of
            // `spec/12 §3` is the completing branch's, from edition `0.3`; editions `0.1`
            // and `0.2` keep the bound expression's.
            let site = if joined {
                leaf.span
            } else {
                at.unwrap_or(leaf.span)
            };
            for flow in own {
                flow.part(self, |walker, source| {
                    walker.fn_flow(source, target, &who, site, &ctx);
                });
            }
        }
        flows
            .into_iter()
            .map(|own| own.into_iter().map(|flow| flow.end(target)).collect())
            .collect()
    }

    /// The state that each path of a loop's body, or of its `on stop`, ends with, into the
    /// tuple of the state's types that the loop answers for it.
    pub(super) fn returned_state(
        &mut self,
        entry: &Ctx,
        leaves: &[Leaf],
        enters: &Enters,
        span: Span,
    ) {
        let Enters::Into {
            target:
                Type::Base {
                    base: Base::Tuple(types),
                    ..
                },
            top,
        } = enters
        else {
            self.unanswered();
            return;
        };
        for leaf in leaves {
            let mut ctx = entry.clone();
            ctx.hyps = leaf.hyps.clone();
            ctx.divisions = leaf.divisions.clone();
            for (index, ty) in types.iter().enumerate() {
                let component = leaf
                    .value
                    .as_ref()
                    .and_then(|tuple| Some((tuple, projection(tuple, index)?)));
                match component {
                    Some((tuple, component)) => {
                        let sources = self.component_kept(tuple, index, &[]);
                        let enters = Enters::Into {
                            target: ty.clone(),
                            top: *top,
                        };
                        let held = component.ty.clone();
                        self.taken(Some(&held), sources, enters, &component, leaf.span, &ctx);
                    }
                    None => self.unknown_flow(ty, leaf.span, span, &ctx),
                }
            }
        }
    }

    /// Brings the variable of a loop or of a `together for` into scope: an element of `source`,
    /// with the refinements of its type as hypotheses, each of which the source's own element
    /// type carries or is proved here. Each field of the source says what it is.
    pub(super) fn bind_element(
        &mut self,
        ctx: &mut Ctx,
        source: &LoopSource,
        (name, ty): &(Name, Type),
        enters: Enters,
        span: Span,
    ) {
        let held = match source {
            LoopSource::List(list) => match self.atom(list, ctx).ty {
                Type::Base {
                    base: Base::Named { args, .. },
                    ..
                } => args.first().cloned(),
                Type::Base { .. } | Type::Fn { .. } => None,
            },
            // A number of a range, between two numbers, holds no refinement.
            LoopSource::Range {
                low: _,
                high: _,
                inclusive: _,
            }
            // A loop with no end binds `unit`: its condition and its measure are the walk's,
            // and its deadline is a number.
            | LoopSource::Until {
                cond: _,
                holds: _,
                measure: _,
                decreases: _,
            }
            | LoopSource::Ever { within: _ } => Some(unrefined(ty)),
        };
        self.bind_from(ctx, held, name, ty, enters, span);
    }

    /// Brings `name` of type `ty` into scope, for a value of the type `held`: what `ty` states
    /// and `held` does not carry is proved before it is assumed.
    pub(super) fn bind_from(
        &mut self,
        ctx: &mut Ctx,
        held: Option<Type>,
        name: &str,
        ty: &Type,
        enters: Enters,
        span: Span,
    ) {
        let mut at = ctx.clone();
        std::rc::Rc::make_mut(&mut at.types).insert(name.to_owned(), ty.clone());
        let x = own(&at, name);
        let sources = held.iter().cloned().map(Kept::origin).collect();
        self.taken(held.as_ref(), sources, enters, &x, span, &at);
        self.bind(ctx, name, ty);
    }

    /// The values of `leaf`, a path with no value, flowing into `target` (`spec/12 §3`, #2858):
    /// an `attempt`'s through the `Ok` position ([`Walker::attempt_flows`]), a loop's at the
    /// types of its state; a `together for` or `first of` whose own rule checked them gives
    /// none. Any other is refused when `target` holds a refinement, a function type's
    /// included. With `top`, the top refinements of `target` are this flow's, which a path
    /// with no value cannot state; without it they are the caller's, over the path's facts.
    pub(super) fn valueless_flows(
        &mut self,
        entry: &Ctx,
        leaf: &Leaf,
        target: &Type,
        at: Option<Span>,
        top: bool,
    ) {
        if let Cover::Checked = leaf.cover {
            return;
        }
        let mut ctx = entry.clone();
        ctx.hyps = leaf.hyps.clone();
        ctx.divisions = leaf.divisions.clone();
        let what = self.text(leaf.span);
        if top && !refinements(target).is_empty() {
            self.unchecked_flow(&ctx, "", &what, target, leaf.span);
        }
        match &leaf.cover {
            Cover::Attempt => self.attempt_flows(&ctx, leaf, target, at, "", &what),
            Cover::Typed(ty) => {
                let who = Who {
                    name: what.clone(),
                    params: Vec::new(),
                };
                self.nested_flows(ty, target, leaf.span, &what);
                self.fn_flow(ty, target, &who, at.unwrap_or(leaf.span), &ctx);
            }
            Cover::Checked => {}
            Cover::Value | Cover::Unchecked => {
                if may_differ(target) {
                    self.unchecked_flow(&ctx, "", &what, target, leaf.span);
                }
            }
        }
    }

    /// The values of an `attempt` flowing into `target` (`spec/06 §5`, `spec/12 §3`, #2858).
    /// Each normal return of the attempted call is an `Ok` value, so it flows into the `Ok`
    /// position of `target`, `arg 1`: its nested positions by [`Walker::nested_flows`], the top
    /// refinements of the position under the facts of its return path, among them the callee's
    /// `ensures` and the refinements of its declared result, and a function value by
    /// [`Walker::fn_flow`] (ADR 0037 rule 2), at `at` or at the `attempt`. A failure carries
    /// no value of the callee's, so a refinement at the `Err` position is refused, as is a
    /// target that is not a `Result`. `path` is the position of `target` in the flow's type.
    fn attempt_flows(
        &mut self,
        ctx: &Ctx,
        leaf: &Leaf,
        target: &Type,
        at: Option<Span>,
        path: &str,
        what: &str,
    ) {
        let (ok, err) = match target {
            Type::Base {
                base: Base::Named { module, name, args },
                ..
            } if name == "Result" && self.index.prelude_kind(module, name) => {
                match args.as_slice() {
                    [ok, err] => (ok, err),
                    _ => {
                        self.unchecked_flow(ctx, path, what, target, leaf.span);
                        return;
                    }
                }
            }
            _ => {
                if may_differ(target) {
                    self.unchecked_flow(ctx, path, what, target, leaf.span);
                }
                return;
            }
        };
        // The failure's type is the callee's `fails`, the same as `err` but for refinements,
        // which tier 1 does not follow.
        if self.unseen_differs(err) {
            self.unchecked_flow(ctx, &position(path, "arg 2"), what, err, leaf.span);
        }
        let ok_path = position(path, "arg 1");
        for returned in &leaf.returns {
            let mut path_ctx = ctx.clone();
            path_ctx.hyps = returned.hyps.clone();
            path_ctx.divisions = returned.divisions.clone();
            let Some(value) = &returned.value else {
                // A returned `attempt`: its values one position deeper, with no value to
                // state the top refinements of `ok` of. Any other is unchecked.
                if let Cover::Attempt = returned.cover {
                    if !refinements(ok).is_empty() {
                        self.unchecked_flow(&path_ctx, &ok_path, what, ok, leaf.span);
                    }
                    self.attempt_flows(&path_ctx, returned, ok, at, &ok_path, what);
                } else {
                    self.unchecked_flow(&path_ctx, &ok_path, what, ok, leaf.span);
                }
                continue;
            };
            let sources = self.sources(value);
            for source in &sources {
                self.nested_flows_at(source, ok, &ok_path, leaf.span, what);
            }
            let shown_binder: String = ok_path
                .chars()
                .map(|c| if c == ' ' || c == '.' { '_' } else { c })
                .collect();
            for refinement in refinements(ok) {
                let shown = instantiate(&refinement.clause, &shown_binder);
                // The value is the callee's: the repair is in its type or its contract.
                let repair = format!(
                    "give the function called by `{what}` a result type with the refinement `{}`, or an `ensures` clause that implies it",
                    refinement.name
                );
                self.flow_obligation(
                    &path_ctx,
                    refinement,
                    value,
                    format!("{ok_path} of {what}: {shown}"),
                    leaf.span,
                    repair,
                );
            }
            let who = self.who(value);
            for source in &sources {
                self.fn_flow(source, ok, &who, at.unwrap_or(leaf.span), &path_ctx);
            }
        }
    }

    /// The type of a call of a generic function at its type arguments without their
    /// refinements, when only that one flows into `ty` with nothing to prove of its function
    /// types. ADR 0103 rule 5 gives the result that type when a parameter is at a contravariant
    /// position of it, as in `make[T](x: T) -> fn(T) -> Bool`.
    ///
    /// The call is then one at those arguments, so its values must flow into the parameters at
    /// them too. Each is proved to flow into its parameter at the call's own type arguments, in
    /// any case, and from there nothing may be left to prove: `None` otherwise, as for
    /// `same[T](x: T) -> T` of an `fn(Pos) -> Int`, which is no function of every `Int`.
    ///
    /// `None` leaves the call at its own type arguments, and the caller compares the whole of
    /// that result with `ty`, so it loses no obligation. Linear in the size of the types.
    pub(super) fn at_base(&self, rhs: &Rhs, ty: &Type) -> Option<Type> {
        let Rhs::Call {
            function,
            type_args,
            ..
        } = rhs
        else {
            return None;
        };
        let key = (function.module.as_str(), function.name.as_str());
        let contract = self.index.contracts.get(&key)?;
        if contract.type_params.is_empty() {
            return None;
        }
        let base: Vec<Type> = type_args.iter().map(unrefined).collect();
        let own = |ty: &Type| substitute(ty, contract.type_params, type_args);
        let at_base = |ty: &Type| substitute(ty, contract.type_params, &base);
        let kinds = &self.index.flow_kinds;
        let made = at_base(contract.result);
        if !kinds.fn_flow_pending(&own(contract.result), ty) || kinds.fn_flow_pending(&made, ty) {
            return None;
        }
        let differs = contract.params.iter().any(|(_, param)| {
            let (from, to) = (own(param), at_base(param));
            kinds.fn_flow_pending(&from, &to) || kinds.nested_pending(&from, &to)
        });
        (!differs).then_some(made)
    }

    /// A value of type `source` flowing into `target` at its nested positions (ADR 0103 rule
    /// 4): at each refined position of `target` that `source` reaches, one `refinement`
    /// obligation per refinement that the same position of `source` does not carry, over a
    /// fresh binder that holds the refinements of `source` there. Covariant positions prove
    /// the target's refinements, contravariant ones the source's, invariant ones both. The
    /// obligations are closed: a kind's refinement speaks only of `it`, so no hypothesis of the
    /// path context is needed, and the same pair of refinements gives the same query wherever
    /// it is compared. The top position is its caller's, and the parameters
    /// and result of a function type are [`Walker::fn_flow`]'s. Linear in the size of the
    /// types.
    fn nested_flows(&mut self, source: &Type, target: &Type, span: Span, what: &str) {
        self.nested_flows_at(source, target, "", span, &format!("`{what}`"));
    }

    /// [`Walker::nested_flows`] of a value at the position `path` of the flow's type, as the
    /// `Ok` value of an `attempt` (#2858). `subject` names the value as the goal shows it.
    fn nested_flows_at(
        &mut self,
        source: &Type,
        target: &Type,
        path: &str,
        span: Span,
        subject: &str,
    ) {
        // A value without a type, as `error` in the clause of a failure, says nothing of what
        // it holds: refused where the target may differ from it below the top.
        if not_known(source) {
            if self.unseen_differs(&without_top(target.clone())) {
                self.unchecked_flow(&Ctx::default(), path, subject, target, span);
            }
            return;
        }
        let mut found = Vec::new();
        self.index.flow_kinds.nested_positions(
            source,
            target,
            Variance::Covariant,
            path,
            &mut found,
        );
        for position in found {
            // Two different forms, whose positions cannot be compared: refused, never skipped.
            if !position.same_form {
                let what = format!(
                    "{}{subject}",
                    if position.path.is_empty() {
                        String::new()
                    } else {
                        format!("{} of ", position.path)
                    }
                );
                self.unchecked_flow(&Ctx::default(), "", &what, &position.to, span);
                continue;
            }
            for (from, to) in position.variance.directions(&position.from, &position.to) {
                // At a contravariant or invariant position the value's own refinement is a goal.
                let own = std::ptr::eq(to, &position.from);
                self.nested_obligations((from, to), own, &position.path, span, subject);
            }
        }
    }

    /// The obligations of one nested position: each refinement of `to` that `from` does not
    /// carry, as the same formula, holds of a fresh binder that holds those of `from`. With
    /// `own`, `to` is the value's side, and the type it flows into lacks the refinement.
    fn nested_obligations(
        &mut self,
        (from, to): (&Type, &Type),
        own: bool,
        path: &str,
        span: Span,
        subject: &str,
    ) {
        let missing: Vec<Refinement> = una_core::flow::missing(from, to)
            .into_iter()
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let shown_binder: String = path
            .chars()
            .map(|c| if c == ' ' || c == '.' { '_' } else { c })
            .collect();
        let mut closed = Ctx::default();
        let binder = self.fresh_binder(&shown_binder);
        let value = self.flow_binder(&mut closed, &binder, from);
        for goal in &missing {
            let shown = instantiate(&goal.clause, &shown_binder);
            // The repair does not quote the value: its text may name an escape, as
            // `checked(…)` does, which an unmarked repair must never propose.
            let repair = if own {
                format!(
                    "give the {path} of the type this value flows into the refinement `{}`, or build this value without it",
                    goal.name
                )
            } else {
                format!(
                    "build this value at the refined type, or give its {path} the refinement `{}`",
                    goal.name
                )
            };
            self.flow_obligation(
                &closed,
                goal,
                &value,
                format!("{path} of {subject}: {shown}"),
                span,
                repair,
            );
        }
    }

    /// A value of type `source` flowing into `target` (ADR 0037 rule 2, S-Fun): for function
    /// types, one `refinement` obligation per refinement of a parameter of `source` that the
    /// same parameter of `target` does not carry (contravariant), and per refinement of the
    /// result of `target` that the result of `source` does not carry (covariant), at `span`,
    /// under the path context `ctx`. Function types nested in parameters, results and type
    /// arguments are compared the same way. The binders are fresh (rule 9).
    /// D-153: one obligation per refinement the target position lacks, as for
    /// any flow, and a refinement is carried when the same refined kind or range is.
    /// D-154: a position nested in a parameter or result is named after it
    /// (`parameter arg1 of parameter g of takes_fn`), and a value that is neither a named
    /// function nor a lambda by its source text.
    fn fn_flow(&mut self, source: &Type, target: &Type, who: &Who, span: Span, ctx: &Ctx) {
        if contains_fn(source) || contains_fn(target) {
            let before = self.obligations.len();
            self.fn_flow_at(source, target, Variance::Covariant, who, span, ctx);
            for obligation in self.obligations.iter_mut().skip(before) {
                obligation.site.function_type = true;
            }
        }
    }

    /// [`Walker::fn_flow`] at a position of variance `variance`: each refinement is proved in
    /// every direction that the variance has (ADR 0103 rule 4). Linear in the size of the types.
    fn fn_flow_at(
        &mut self,
        source: &Type,
        target: &Type,
        variance: Variance,
        who: &Who,
        span: Span,
        ctx: &Ctx,
    ) {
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
                let names: Vec<String> = (0..from.len())
                    .map(|index| {
                        who.params
                            .get(index)
                            .cloned()
                            .unwrap_or_else(|| format!("arg{}", index + 1))
                    })
                    .collect();
                // One flow of a function into another for each direction, with its own binders.
                let own = (source, from, from_result);
                let given = (target, to, to_result);
                let mut flows = Vec::new();
                for (own, given) in variance.directions(own, given) {
                    let binders: Vec<Name> = names.iter().map(|n| self.fresh_binder(n)).collect();
                    flows.push((own, given, binders));
                }
                // Parameters: the hypotheses are the target's, the goals the source's.
                for (index, name) in names.iter().enumerate() {
                    let position = format!("parameter {name} of {}", who.name);
                    for ((_, from, _), (target, to, _), binders) in &flows {
                        let (Some(a), Some(b), Some(binder)) =
                            (from.get(index), to.get(index), binders.get(index))
                        else {
                            continue;
                        };
                        let mut at = ctx.clone();
                        let value = self.flow_binder(&mut at, binder, b);
                        for goal in refinements(a) {
                            if refinements(b).contains(goal) {
                                continue;
                            }
                            let shown = instantiate(&goal.clause, name);
                            let repair = format!(
                                "strengthen parameter {} of `{}` to a refined kind that implies `{shown}`",
                                index + 1,
                                show_type(target)
                            );
                            self.flow_obligation(
                                &at,
                                goal,
                                &value,
                                format!("{position}: {shown}"),
                                span,
                                repair,
                            );
                        }
                    }
                    let nested = Who {
                        name: position,
                        params: Vec::new(),
                    };
                    if let (Some(a), Some(b)) = (from.get(index), to.get(index)) {
                        self.fn_flow_at(a, b, variance.flipped(), &nested, span, ctx);
                    }
                }
                // The result: the hypotheses are the target's parameters and the source's
                // result, the goals the target's result.
                let position = format!("result of {}", who.name);
                for ((source, _, from_result), (_, to, to_result), binders) in &flows {
                    let mut at = ctx.clone();
                    for (binder, b) in binders.iter().zip(to.iter()) {
                        self.flow_binder(&mut at, binder, b);
                    }
                    let result_binder = self.fresh_binder("result");
                    let value = self.flow_binder(&mut at, &result_binder, from_result);
                    for goal in refinements(to_result) {
                        if refinements(from_result).contains(goal) {
                            continue;
                        }
                        let shown = instantiate(&goal.clause, "result");
                        // D-151: rule 6 names the expected type's position for a
                        // parameter; for the result, the position to strengthen is the value's.
                        let repair = format!(
                            "strengthen the result of `{}` to a refined kind that implies `{shown}`",
                            show_type(source)
                        );
                        self.flow_obligation(
                            &at,
                            goal,
                            &value,
                            format!("{position}: {shown}"),
                            span,
                            repair,
                        );
                    }
                }
                let nested = Who {
                    name: position,
                    params: Vec::new(),
                };
                self.fn_flow_at(from_result, to_result, variance, &nested, span, ctx);
            }
            // The same position of a type argument, by its variance, or of a tuple's component
            // (`spec/17 §4`).
            (Type::Base { base: from, .. }, Type::Base { base: to, .. })
                if let Some(inside) = self.index.flow_kinds.arguments(from, to, variance) =>
            {
                for (a, b, inner) in inside {
                    self.fn_flow_at(a, b, inner, who, span, ctx);
                }
            }
            // Two different forms: never skipped where a function type is compared.
            (Type::Base { .. } | Type::Fn { .. }, Type::Base { .. } | Type::Fn { .. }) => {
                if una_core::flow::uncompared(source, target) {
                    self.unchecked_flow(ctx, "", &who.name, target, span);
                }
            }
        }
    }

    /// A value that no rule of tier 1 checks flowing into `target`, which holds a refinement,
    /// a function type or a type argument (#2858): outside the encoding, so unknown by
    /// construction (U5002), never proven and never skipped. No query is sent, and its one
    /// repair is a binder at a type tier 1 checks.
    pub(super) fn unchecked_flow(
        &mut self,
        ctx: &Ctx,
        path: &str,
        what: &str,
        target: &Type,
        span: Span,
    ) {
        let at = if path.is_empty() {
            what.to_owned()
        } else {
            format!("{path} of {what}")
        };
        let shown = show_type(target);
        let text = format!("the values of {at} have the type {shown}");
        let mut place = self.place(ObligationKind::Refinement, None);
        place.unknown = Some(format!(
            "tier 1 cannot follow the values of this expression into `{shown}`"
        ));
        place.flow = Some(format!(
            "bind the value with an annotated `const` first, at its own type, and let that binder flow into `{shown}`"
        ));
        self.push(
            ObligationKind::Refinement,
            text,
            span,
            None,
            Vec::new(),
            self.shown_hypotheses(&ctx.hyps),
            vec![F::Bool(false)],
            ctx,
            place,
            vec![ctx.divisions.to_vec()],
        );
    }

    /// Brings the fresh binder `binder` of type `ty` into `ctx`, with its refinements as
    /// hypotheses, and returns its value.
    fn flow_binder(&mut self, ctx: &mut Ctx, binder: &str, ty: &Type) -> Tv {
        std::rc::Rc::make_mut(&mut ctx.types).insert(binder.to_owned(), ty.clone());
        let value = own(ctx, binder);
        self.assume_refinements(ctx, &value);
        value
    }

    /// One obligation of a function-type flow: `goal` holds of `value` under `ctx`, with the
    /// repair of ADR 0037 rule 6 only.
    fn flow_obligation(
        &mut self,
        ctx: &Ctx,
        goal: &Refinement,
        value: &Tv,
        text: String,
        span: Span,
        repair: String,
    ) {
        let env = Env {
            vars: &|_| None,
            it: Some(value.clone()),
            result: None,
        };
        let formula = self.term(&goal.clause.term, &env).map(|g| g.f);
        let mut assertions: Vec<F> = ctx.hyps.iter().map(|h| h.f.clone()).collect();
        let mut place = self.place(ObligationKind::Refinement, formula.as_ref());
        place.parameter = None;
        place.over_parameters = false;
        place.ground = false;
        place.flow = Some(repair);
        assertions.push(F::not(formula.unwrap_or(F::Bool(false))));
        let hypotheses = self.shown_hypotheses(&ctx.hyps);
        let related = goal.clause.span.map(|span| (span, clause_role(goal)));
        self.push(
            ObligationKind::Refinement,
            text,
            span,
            related,
            Vec::new(),
            hypotheses,
            assertions,
            ctx,
            place,
            vec![ctx.divisions.to_vec()],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines of `source` that use `name` in code, outside its tests.
    fn uses<'s>(source: &'s str, name: &str) -> Vec<&'s str> {
        let code = source
            .split("#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or(source);
        code.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//") && !line.starts_with("use "))
            .filter(|line| line.contains(name))
            .collect()
    }

    #[test]
    fn every_position_of_a_type_is_walked() {
        let base = |base: Base, refined: bool| Type::Base {
            base,
            refinements: if refined {
                vec![Refinement {
                    name: "Pos".to_owned(),
                    clause: una_core::Clause {
                        term: Term::Bool(true),
                        text: "true".to_owned(),
                        span: None,
                    },
                }]
            } else {
                Vec::new()
            },
            label: una_core::Label::public(),
        };
        let int = || base(Base::Int, false);
        let pos = || base(Base::Int, true);
        let list = |of: Type| {
            base(
                Base::Named {
                    module: una_core::PRELUDE_MODULE.to_owned(),
                    name: "List".to_owned(),
                    args: vec![of],
                },
                false,
            )
        };
        let tuple = |types: Vec<Type>| base(Base::Tuple(types), false);
        let takes = |param: Type| Type::Fn {
            params: vec![param],
            result: Box::new(int()),
            uses: Vec::new(),
            fails: None,
            label: una_core::Label::public(),
        };
        // A refinement and a function type count at any depth of a tuple.
        assert!(has_refinements(&tuple(vec![int(), list(pos())])));
        assert!(!has_refinements(&tuple(vec![int(), list(int())])));
        assert!(contains_fn(&tuple(vec![int(), list(takes(int()))])));
        assert!(!contains_fn(&tuple(vec![int(), list(int())])));
    }

    #[test]
    fn one_type_is_read_only_to_assume_what_it_states() {
        // A flow compares two types, so no caller asks one of them whether to walk it. The
        // places below read one type for another reason: they assume of a value what its type
        // states. A new place is added here with its reason, or uses a flow of this module.
        let parent = include_str!("../generate.rs");
        let assumed = [
            // The refinements of a record's field become facts about the field.
            "if !states_refinement(&field.ty) || field.f.sort() != sort(&field.ty) {",
            // ADR 0103 rule 6: a generic call's result carries those of its type arguments.
            "if !contract.type_params.is_empty() && states_refinement(&result) {",
            // ADR 0103 rule 6: an element read from a dense value carries those of the
            // receiver's element type, once: a result whose own type states them has them.
            "if !states_refinement(&x.ty)",
            "&& states_refinement(element)",
        ];
        assert_eq!(uses(parent, "states_refinement("), assumed);
        // The facts on access of ADR 0103 rule 6, which assume what the arguments state.
        assert_eq!(
            uses(parent, "any(states_refinement)"),
            ["if depth == 0 || !args.iter().any(states_refinement) {"]
        );
        for name in [
            "fn has_refinements",
            "fn contains_fn",
            "fn may_differ",
            "fn stored_at",
        ] {
            assert_eq!(uses(parent, name), Vec::<&str>::new(), "{name}");
        }
    }
}
