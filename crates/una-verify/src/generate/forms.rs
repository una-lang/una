//! What enters a type, for every form of Core (ADR 0103 rule 3, ADR 0037 rule 2).
//!
//! Each form of a right-hand side answers once for each of its arguments, and once for the
//! value it makes ([`Walker::rhs_flows`]); each expression answers for each value that it gives
//! a type ([`Walker::edges`]). The matches have no catch-all and name every field, so a new
//! form, a new operation or a new field does not compile until it has its answer. An argument
//! that enters no type says why ([`Why`]), and a type that is not found is [`Enters::Unknown`],
//! which a flow refuses: neither is ever left out in silence.

use super::*;

/// What an argument of a form does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Enters {
    /// It enters `target`, whose top refinements are proved as `top` says.
    Into { target: Type, top: Top },
    /// It enters a type that was not found: refused.
    Unknown,
    /// It enters no type.
    Stays(Why),
}

/// Where the refinements at the top of a target are proved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Top {
    /// Here, each one, whatever the value's own type states (`spec/12 §3`).
    Each,
    /// Here, each one that the value's own type does not carry.
    Missing,
    /// Over the return paths of the declaration, by its caller.
    Returned,
}

/// Why an argument enters no type, or a value has nothing to compare below its top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// The collection that is read or updated: what the operation makes has its type.
    Receiver,
    /// A key or an item that is looked up or removed, and never kept.
    LookedUp,
    /// The other collection, of which nothing is kept: it says which items of the receiver are.
    Filters,
    /// It is compared, and the answer is a `Bool`.
    Compared,
    /// The record that is read: the field has the type its kind gives it.
    Read,
    /// Numbers, texts and truth values, whose types have no position below their top.
    Plain,
    /// Its value is that of the enclosing expression, whose own flow takes it.
    Enclosing,
    /// Its value is `unit`, or is given to nothing.
    Unused,
    /// A failure, whose kind is named without type arguments (`spec/06 §1`).
    Failure,
    /// Another rule takes it: the value of a `let` by [`Walker::rhs_flows`] or by the paths of
    /// its expression, and that of an `attempt` where it flows, by [`Cover::Attempt`].
    Elsewhere,
    /// No `let` binds it, so no type is given to it here: what it flows into next refuses it.
    Unbound,
}

/// What a right-hand side makes, before it is bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Made {
    /// A value of this type.
    At(Type),
    /// A value at the binder's type that holds no refinement and no function type.
    Bare(Why),
    /// A value built at the binder's type: its arguments are its flows.
    Built,
    /// A value whose type is not known: its flow is refused, never left out.
    Unknown,
}

/// The answers of a form for its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Arguments {
    /// One answer for each argument, in order.
    Each(Vec<Enters>),
    /// Every argument, however many, for one reason: only an operator whose arguments can be
    /// kept by nothing, since what it makes has no type argument.
    All(Why),
}

/// The order of the obligations of the arguments of a form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    /// Each argument's function types, then its refinements.
    PerArgument,
    /// The function types of every argument, then the refinements: a list's.
    FunctionsFirst,
    /// The refinements of every argument, then the function types: a generic kind's fields.
    FunctionsLast,
    /// The top refinements of every argument, then what is below them: a tuple's items.
    TopsFirst,
}

/// The flows of a right-hand side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RhsFlows {
    /// What each argument enters.
    pub(super) arguments: Arguments,
    /// In what order.
    pub(super) order: Order,
    /// What it makes, which flows into its binder.
    pub(super) makes: Made,
    /// For a lambda of the source, the type that the returns of its body enter.
    pub(super) returns: Option<Type>,
}

impl RhsFlows {
    fn new(arguments: Vec<Enters>, makes: Made) -> Self {
        RhsFlows {
            arguments: Arguments::Each(arguments),
            order: Order::PerArgument,
            makes,
            returns: None,
        }
    }
}

/// A part of an expression whose value is given a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// The element that a loop or a `together for` binds.
    Element,
    /// The state that `on stop` binds, of this number.
    Stopped(usize),
    /// The value of this number: an initial state, a component, a failure's field or a
    /// handler's argument.
    Value(usize),
    /// The values that the body returns.
    Body,
    /// The values that `on stop` returns.
    OnStop,
    /// The values that the task of this number returns.
    Task(usize),
}

/// The flows of an expression, each taken once by the walk when it reaches that part.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Edges {
    edges: Vec<(Part, Enters)>,
    /// Why the expression gives no value a type, for one with no edge.
    none: Option<Why>,
    missed: bool,
}

impl Edges {
    fn new(edges: Vec<(Part, Enters)>) -> Self {
        Edges {
            edges,
            none: None,
            missed: false,
        }
    }

    /// The flows of an expression that gives no value a type, for the reason `why`.
    fn none(why: Why) -> Self {
        Edges {
            edges: Vec::new(),
            none: Some(why),
            missed: false,
        }
    }

    /// The answer for `part`. With none, the walk and [`Walker::edges`] disagree: the value is
    /// refused, and [`Edges::settled`] says so.
    pub(super) fn take(&mut self, part: Part) -> Enters {
        match self.edges.iter().position(|(own, _)| *own == part) {
            Some(index) => self.edges.remove(index).1,
            None => {
                self.missed = true;
                Enters::Unknown
            }
        }
    }

    /// The answers for the values from 0 on, in order.
    pub(super) fn values(&mut self) -> Vec<Enters> {
        let count = self
            .edges
            .iter()
            .filter(|(part, _)| matches!(part, Part::Value(_)))
            .count();
        (0..count)
            .map(|index| self.take(Part::Value(index)))
            .collect()
    }

    /// Whether each answer was taken, and each part had one.
    pub(super) fn settled(&self) -> bool {
        self.edges.is_empty() && !self.missed
    }
}

/// `target` with each of its refinements proved at the value.
fn into(target: Option<Type>) -> Enters {
    target.map_or(Enters::Unknown, |target| Enters::Into {
        target,
        top: Top::Each,
    })
}

/// `target` with each refinement that the value's type does not carry proved at the value.
fn into_missing(target: Type) -> Enters {
    Enters::Into {
        target,
        top: Top::Missing,
    }
}

/// The `N` type arguments of `ty` when it is the kind that `of` accepts, by module and name.
fn positions<const N: usize>(
    ty: Option<&Type>,
    of: impl Fn(&str, &str) -> bool,
) -> Option<[Type; N]> {
    match ty {
        Some(Type::Base {
            base: Base::Named { module, name, args },
            ..
        }) if of(module, name) => <[Type; N]>::try_from(args.clone()).ok(),
        Some(Type::Base { .. } | Type::Fn { .. }) | None => None,
    }
}

/// `ty` when it is a tuple of `count` components.
fn components(ty: &Type, count: usize) -> Option<&[Type]> {
    match ty {
        Type::Base {
            base: Base::Tuple(types),
            ..
        } if types.len() == count => Some(types),
        Type::Base { .. } | Type::Fn { .. } => None,
    }
}

/// The type arguments and the receiver's own type that the operations of one collection read.
struct Receiver<const N: usize> {
    /// Its type, without the refinement of the whole, which an update does not keep.
    ty: Option<Type>,
    args: Option<[Type; N]>,
    label: una_core::Label,
}

impl<const N: usize> Receiver<N> {
    fn new(ty: Option<Type>, binder: &Type, of: impl Fn(&str, &str) -> bool) -> Self {
        let args = positions::<N>(ty.as_ref(), of);
        Receiver {
            ty: args.as_ref().and(ty).map(without_top),
            args,
            label: type_label(binder).clone(),
        }
    }

    /// The type argument at `index`, as a target.
    fn slot(&self, index: usize) -> Enters {
        into(self.args.as_ref().and_then(|args| args.get(index)).cloned())
    }

    /// The receiver's type, as the target of another collection whose items it takes.
    fn whole(&self) -> Enters {
        into(self.ty.clone())
    }

    /// A value of the receiver's type.
    fn same(&self) -> Made {
        self.ty.clone().map_or(Made::Unknown, Made::At)
    }

    /// The kind `name` of `module` at the type arguments that `of` chooses.
    fn named(&self, module: &str, name: &str, of: impl Fn(&[Type; N]) -> Vec<Type>) -> Made {
        self.args.as_ref().map_or(Made::Unknown, |args| {
            Made::At(self.at(module, name, of(args)))
        })
    }

    fn at(&self, module: &str, name: &str, args: Vec<Type>) -> Type {
        Type::Base {
            base: Base::Named {
                module: module.to_owned(),
                name: name.to_owned(),
                args,
            },
            refinements: Vec::new(),
            label: self.label.clone(),
        }
    }

    /// The prelude's kind `name` of the type argument at `index`.
    fn holding(&self, name: &str, index: usize) -> Made {
        self.named(una_core::PRELUDE_MODULE, name, |args| {
            args.get(index).cloned().into_iter().collect()
        })
    }

    /// A list of the entries of a map.
    fn entries(&self) -> Made {
        self.named(una_core::PRELUDE_MODULE, "List", |args| {
            vec![self.at(una_core::PRELUDE_MODULE, "Entry", args.to_vec())]
        })
    }
}

/// What an operation enters and makes, given the type of its receiver, its first argument
/// (ADR 0103 rules 3 and 6, ADR 0119 rule 1): a value that is stored enters the type argument
/// that stores it, and what is read has the type argument it was stored at.
pub(super) fn prim_flows(prim: Prim, receiver: Option<Type>, binder: &Type) -> (Arguments, Made) {
    let collection = |name: &'static str| {
        move |module: &str, own: &str| is_collection(module, own) && own == name
    };
    let kept = Enters::Stays(Why::Receiver);
    let looked_up = Enters::Stays(Why::LookedUp);
    let truth = Made::Bare(Why::Compared);
    let (arguments, makes) = match prim {
        Prim::Map(op) => {
            let map = Receiver::<2>::new(receiver, binder, |module, name| {
                is_prelude(module) && name == "Map"
            });
            match op {
                MapOp::Has => (vec![kept, looked_up], truth),
                MapOp::Get => (vec![kept, looked_up], map.holding("Option", 1)),
                MapOp::With => (vec![kept, map.slot(0), map.slot(1)], map.same()),
                MapOp::Without => (vec![kept, looked_up], map.same()),
                MapOp::Keys => (vec![kept], map.holding("List", 0)),
                MapOp::Values => (vec![kept], map.holding("List", 1)),
                MapOp::Entries => (vec![kept], map.entries()),
            }
        }
        Prim::HashMap(op) => {
            let map = Receiver::<2>::new(receiver, binder, collection("HashMap"));
            match op {
                HashMapOp::Has => (vec![kept, looked_up], truth),
                HashMapOp::Get => (vec![kept, looked_up], map.holding("Option", 1)),
                HashMapOp::With => (vec![kept, map.slot(0), map.slot(1)], map.same()),
                HashMapOp::Without => (vec![kept, looked_up], map.same()),
                HashMapOp::Keys => (vec![kept], map.holding("List", 0)),
                HashMapOp::Values => (vec![kept], map.holding("List", 1)),
                HashMapOp::Entries => (vec![kept], map.entries()),
                HashMapOp::SameEntries => (vec![kept, Enters::Stays(Why::Compared)], truth),
            }
        }
        Prim::Seq(op) => {
            let seq = Receiver::<1>::new(receiver, binder, |module, name| {
                is_collection(module, name) && (name == "Stack" || name == "Queue")
            });
            match op {
                SeqOp::PushFront | SeqOp::PushBack => (vec![kept, seq.slot(0)], seq.same()),
                SeqOp::PopFront | SeqOp::PopBack => (vec![kept], seq.same()),
                SeqOp::PeekFront | SeqOp::PeekBack => (vec![kept], seq.holding("Option", 0)),
                SeqOp::Items => (vec![kept], seq.holding("List", 0)),
            }
        }
        Prim::Priority(op) => {
            let queue = Receiver::<2>::new(receiver, binder, collection("PriorityQueue"));
            match op {
                PriorityOp::Push => (vec![kept, queue.slot(0), queue.slot(1)], queue.same()),
                PriorityOp::Pop => (vec![kept], queue.same()),
                PriorityOp::Peek => (vec![kept], queue.holding("Option", 0)),
                PriorityOp::PeekPriority => (vec![kept], queue.holding("Option", 1)),
                PriorityOp::PeekRanked => (
                    vec![kept],
                    queue.named(una_core::PRELUDE_MODULE, "Option", |args| {
                        vec![queue.at(una_core::COLLECTIONS_MODULE, "Ranked", args.to_vec())]
                    }),
                ),
                PriorityOp::Items => (vec![kept], queue.holding("List", 0)),
            }
        }
        Prim::Set(op) => {
            let set = Receiver::<1>::new(receiver, binder, collection("Set"));
            match op {
                SetOp::Has => (vec![kept, looked_up], truth),
                SetOp::With => (vec![kept, set.slot(0)], set.same()),
                SetOp::Without => (vec![kept, looked_up], set.same()),
                SetOp::First | SetOp::Last => (vec![kept], set.holding("Option", 0)),
                SetOp::Between => (
                    vec![kept, looked_up.clone(), looked_up],
                    set.holding("List", 0),
                ),
                SetOp::Items => (vec![kept], set.holding("List", 0)),
                SetOp::Union => (vec![kept, set.whole()], set.same()),
                SetOp::Intersection | SetOp::Difference => {
                    (vec![kept, Enters::Stays(Why::Filters)], set.same())
                }
                SetOp::IsSubset => (vec![kept, Enters::Stays(Why::Compared)], truth),
            }
        }
        Prim::HashSet(op) => {
            let set = Receiver::<1>::new(receiver, binder, collection("HashSet"));
            match op {
                HashSetOp::Has => (vec![kept, looked_up], truth),
                HashSetOp::With => (vec![kept, set.slot(0)], set.same()),
                HashSetOp::Without => (vec![kept, looked_up], set.same()),
                HashSetOp::Items => (vec![kept], set.holding("List", 0)),
                HashSetOp::Union => (vec![kept, set.whole()], set.same()),
                HashSetOp::Intersection | HashSetOp::Difference => {
                    (vec![kept, Enters::Stays(Why::Filters)], set.same())
                }
                HashSetOp::IsSubset | HashSetOp::SameItems => {
                    (vec![kept, Enters::Stays(Why::Compared)], truth)
                }
            }
        }
        // A comparison takes values of any type and keeps none; a length is a number.
        Prim::Eq | Prim::Ne | Prim::Lt | Prim::Le | Prim::Gt | Prim::Ge => {
            return (Arguments::All(Why::Compared), truth);
        }
        Prim::Len | Prim::Shape(_) => {
            return (Arguments::All(Why::Read), Made::Bare(Why::Plain));
        }
        // Numbers, texts and truth values, from the same; the `Option` or the `Result` of an
        // operation of a number holds a number that it makes, at its base type. The items of a
        // bit set are `Int`, and its type has no type argument.
        Prim::Add
        | Prim::Sub
        | Prim::Mul
        | Prim::Div
        | Prim::Mod
        | Prim::Neg
        | Prim::Not
        | Prim::Concat
        | Prim::ToText
        | Prim::Convert(_)
        | Prim::Fixed(..)
        | Prim::Float(_)
        | Prim::Float32(_)
        | Prim::Decimal(_)
        | Prim::BitSet(
            BitSetOp::Size
            | BitSetOp::Has
            | BitSetOp::With
            | BitSetOp::Without
            | BitSetOp::Union
            | BitSetOp::Intersection
            | BitSetOp::Difference
            | BitSetOp::IsSubset
            | BitSetOp::First
            | BitSetOp::Last
            | BitSetOp::Items,
        ) => return (Arguments::All(Why::Plain), Made::Bare(Why::Plain)),
    };
    (Arguments::Each(arguments), makes)
}

/// The arguments of `rhs` that answer for themselves, and their spans; `span` is that of the
/// whole, for a form whose items have none of their own. Named field by field, as
/// [`Walker::rhs_flows`] is.
pub(super) fn arguments(rhs: &Rhs, span: Span) -> (Vec<Atom>, Vec<Span>) {
    let whole = |atoms: &[Atom]| (atoms.to_vec(), vec![span; atoms.len()]);
    match rhs {
        // The atom is the value itself.
        Rhs::Atom(_) => (Vec::new(), Vec::new()),
        Rhs::Tuple(items) | Rhs::List(items) => whole(items),
        Rhs::Prim {
            prim: _,
            args,
            arg_spans,
            span: _,
        }
        | Rhs::Call {
            function: _,
            type_args: _,
            args,
            arg_spans,
            span: _,
        }
        | Rhs::Apply {
            callee: _,
            args,
            arg_spans,
            span: _,
        }
        | Rhs::Op {
            cap: _,
            capability: _,
            capability_path: _,
            op: _,
            args,
            arg_spans,
            labels: _,
            outcome: _,
            span: _,
        }
        | Rhs::Construct {
            ctor: _,
            args,
            arg_spans,
        }
        | Rhs::Checked {
            value: _,
            it: _,
            predicate: _,
            formula: _,
            ctor: _,
            args,
            arg_spans,
            span: _,
        } => (args.clone(), arg_spans.clone()),
        Rhs::Field {
            value,
            field: _,
            index: _,
        } => whole(std::slice::from_ref(value)),
        Rhs::Lambda {
            params: _,
            body: _,
            function: _,
        } => (Vec::new(), Vec::new()),
        Rhs::Declassify {
            policy: _,
            via: _,
            arg,
            arg_span,
            span: _,
        } => (vec![arg.clone()], vec![*arg_span]),
    }
}

impl<'p, 'i> Walker<'p, 'i> {
    /// The flows of `rhs`, bound to a binder of type `binder`: what each argument enters, and
    /// the type of the value it makes (ADR 0103 rules 3, 4 and 6). `returned` says whether the
    /// binder is the tuple that the declaration returns, whose last component is the declared
    /// result. Linear in the size of the types it names.
    pub(super) fn rhs_flows(
        &mut self,
        rhs: &Rhs,
        binder: &Type,
        returned: bool,
        ctx: &Ctx,
    ) -> RhsFlows {
        match rhs {
            Rhs::Atom(atom) => RhsFlows::new(Vec::new(), Made::At(self.atom(atom, ctx).ty)),
            // `(a, ...)`: each item into the component that the binders of the tuple take
            // (`spec/17 §4`).
            Rhs::Tuple(items) => {
                let answers = match components(binder, items.len()) {
                    Some(targets) => targets
                        .iter()
                        .enumerate()
                        .map(|(index, target)| Enters::Into {
                            target: target.clone(),
                            top: if returned && index + 1 == items.len() {
                                Top::Returned
                            } else {
                                Top::Missing
                            },
                        })
                        .collect(),
                    None => vec![Enters::Unknown; items.len()],
                };
                RhsFlows {
                    arguments: Arguments::Each(answers),
                    order: Order::TopsFirst,
                    makes: Made::Built,
                    returns: None,
                }
            }
            Rhs::Prim {
                prim,
                args,
                arg_spans: _,
                span: _,
            } => {
                let receiver = args.first().map(|first| self.atom(first, ctx).ty);
                let (arguments, makes) = prim_flows(*prim, receiver, binder);
                RhsFlows {
                    arguments,
                    order: Order::PerArgument,
                    makes,
                    returns: None,
                }
            }
            Rhs::Call {
                function,
                type_args,
                args,
                arg_spans: _,
                span: _,
            } => {
                let key = (function.module.as_str(), function.name.as_str());
                // In the lambda that stands for a function value, the arguments are the
                // lambda's parameters, which carry the function's own refinements.
                let top = if self.eta.is_some() {
                    Top::Missing
                } else {
                    Top::Each
                };
                if let Some(contract) = self.index.contracts.get(&key) {
                    let at = |ty: &Type| substitute(ty, contract.type_params, type_args);
                    let answers = contract
                        .params
                        .iter()
                        .map(|(_, ty)| Enters::Into {
                            target: at(ty),
                            top,
                        })
                        .collect();
                    RhsFlows::new(answers, Made::At(at(contract.result)))
                } else if let Some((params, _)) = self.index.predicates.get(&key) {
                    let answers = params
                        .iter()
                        .map(|(_, ty)| into(Some(ty.clone())))
                        .collect();
                    RhsFlows::new(answers, Made::Bare(Why::Plain))
                } else {
                    self.index.uncalled(function.qualified(), "function");
                    RhsFlows::new(vec![Enters::Unknown; args.len()], Made::Unknown)
                }
            }
            Rhs::Apply {
                callee,
                args,
                arg_spans: _,
                span: _,
            } => match self.atom(callee, ctx).ty {
                Type::Fn {
                    params,
                    result,
                    uses: _,
                    fails: _,
                    label: _,
                } => RhsFlows::new(
                    params.into_iter().map(|param| into(Some(param))).collect(),
                    Made::At(*result),
                ),
                Type::Base { .. } => {
                    RhsFlows::new(vec![Enters::Unknown; args.len()], Made::Unknown)
                }
            },
            Rhs::Op {
                cap: _,
                capability: _,
                capability_path,
                op,
                args,
                arg_spans: _,
                labels: _,
                outcome: _,
                span: _,
            } => match self.index.operation(capability_path, op) {
                Some(signature) => RhsFlows::new(
                    signature
                        .params
                        .iter()
                        .map(|(_, ty)| into(Some(ty.clone())))
                        .collect(),
                    Made::At(signature.result.clone()),
                ),
                None => {
                    self.index
                        .uncalled(format!("{}.{op}", capability_path.qualified()), "operation");
                    RhsFlows::new(vec![Enters::Unknown; args.len()], Made::Unknown)
                }
            },
            // Each argument into its field, at the binder's type arguments, as `Box(item: n)`
            // at `Box[Pos]`.
            Rhs::Construct {
                ctor,
                args,
                arg_spans: _,
            } => RhsFlows {
                arguments: Arguments::Each(self.field_targets(binder, ctor, args.len())),
                order: if self.generic(binder) {
                    Order::FunctionsLast
                } else {
                    Order::PerArgument
                },
                makes: Made::Built,
                returns: None,
            },
            Rhs::Field {
                value,
                field: _,
                index,
            } => {
                let record = self.atom(value, ctx).ty;
                let makes = self
                    .index
                    .held_type(&record, 0, *index)
                    .map_or(Made::Unknown, Made::At);
                RhsFlows::new(vec![Enters::Stays(Why::Read)], makes)
            }
            Rhs::List(items) => {
                let element = positions::<1>(Some(binder), |module, name| {
                    is_prelude(module) && name == "List"
                })
                .map(|[element]| element);
                RhsFlows {
                    arguments: Arguments::Each(vec![into(element); items.len()]),
                    order: Order::FunctionsFirst,
                    makes: Made::Built,
                    returns: None,
                }
            }
            // A lambda's own type: its parameters, and the result of the function it stands
            // for, or for a lambda of the source the result its binder expects, which the
            // paths of its body enter (`spec/12 §3`, returns).
            Rhs::Lambda {
                params,
                body,
                function,
            } => {
                let Type::Fn {
                    params: _,
                    result: expected,
                    uses,
                    fails,
                    label,
                } = binder
                else {
                    return RhsFlows::new(Vec::new(), Made::Unknown);
                };
                let (result, returns) = match (function, body.as_ref()) {
                    (None, _) => (expected.as_ref(), Some(expected.as_ref().clone())),
                    (Some(_), Expr::Let { ty, .. }) => (ty, None),
                    // Any other body says nothing of the result.
                    (Some(_), _) => return RhsFlows::new(Vec::new(), Made::Unknown),
                };
                RhsFlows {
                    arguments: Arguments::Each(Vec::new()),
                    order: Order::PerArgument,
                    makes: Made::At(Type::Fn {
                        params: params.iter().map(|(_, ty)| ty.clone()).collect(),
                        result: Box::new(result.clone()),
                        uses: uses.clone(),
                        fails: fails.clone(),
                        label: label.clone(),
                    }),
                    returns,
                }
            }
            // `checked(a, φ, …)` is `a`: the predicate says nothing of its nested positions.
            // Its arguments are the fields of the failure.
            Rhs::Checked {
                value,
                it: _,
                predicate: _,
                formula: _,
                ctor,
                args,
                arg_spans: _,
                span: _,
            } => {
                let makes = Made::At(self.atom(value, ctx).ty);
                RhsFlows::new(self.failure_targets(ctor, args.len()), makes)
            }
            // A policy takes its `from` type and gives its `to` type (`spec/07 §5`).
            Rhs::Declassify {
                policy,
                via: _,
                arg: _,
                arg_span: _,
                span: _,
            } => {
                let key = (policy.module.as_str(), policy.name.as_str());
                match self.index.policies.get(&key) {
                    Some((from, to)) => {
                        RhsFlows::new(vec![into(Some((*from).clone()))], Made::At((*to).clone()))
                    }
                    None => {
                        self.index.uncalled(policy.qualified(), "policy");
                        RhsFlows::new(vec![Enters::Unknown], Made::Unknown)
                    }
                }
            }
        }
    }

    /// The flows of `expr` that are its own: the values that it gives a type. `expected` is the
    /// type of the binder of a `let` that `expr` is bound to. A value that is the expression's
    /// own flows with the enclosing expression, and the answer says so ([`Edges::none`]). O(1) for
    /// each value besides the size of its type.
    pub(super) fn edges(&mut self, expr: &Expr, expected: Option<&Type>) -> Edges {
        let element = |var: &(Name, Type)| (Part::Element, into_missing(var.1.clone()));
        let state_types = |state: &[(Name, Type)]| {
            base_type(Base::Tuple(
                state.iter().map(|(_, ty)| ty.clone()).collect(),
            ))
        };
        let numbered = |targets: Vec<Enters>| {
            targets
                .into_iter()
                .enumerate()
                .map(|(index, target)| (Part::Value(index), target))
        };
        let bound = |target: Option<Type>| match expected {
            Some(_) => into(target),
            None => Enters::Stays(Why::Unbound),
        };
        let edges = match expr {
            // A leaf, or a body in tail position.
            Expr::Atom { atom: _, span: _ }
            | Expr::If {
                cond: _,
                then: _,
                otherwise: _,
            }
            | Expr::Quiet {
                body: _,
                timing: _,
                span: _,
            }
            // The bound of `tasks` is a number, and its body the block's value.
            | Expr::Tasks {
                bound: _,
                body: _,
                span: _,
            } => return Edges::none(Why::Enclosing),
            Expr::Unreachable { span: _, goal: _ }
            // The value of a started task is given to nothing.
            | Expr::Start {
                task: _,
                rights: _,
                span: _,
            } => return Edges::none(Why::Unused),
            Expr::Let {
                name: _,
                ty: _,
                value: _,
                body: _,
                span: _,
                written: _,
            }
            | Expr::Attempt { body: _, span: _ } => return Edges::none(Why::Elsewhere),
            Expr::LetTuple {
                names,
                value: _,
                body: _,
                span: _,
            } => numbered(
                names
                    .iter()
                    .map(|(_, ty)| into_missing(ty.clone()))
                    .collect(),
            )
            .collect(),
            Expr::Loop {
                source: _,
                var,
                state,
                init: _,
                body: _,
                on_stop,
                span: _,
            } => {
                let mut edges = vec![element(var), (Part::Body, into_missing(state_types(state)))];
                edges.extend(numbered(
                    state
                        .iter()
                        .map(|(_, ty)| into_missing(ty.clone()))
                        .collect(),
                ));
                if let Some(on_stop) = on_stop {
                    let OnStop {
                        state: binders,
                        body: _,
                    } = on_stop.as_ref();
                    edges.extend(binders.iter().enumerate().map(|(index, (_, ty))| {
                        (Part::Stopped(index), into_missing(ty.clone()))
                    }));
                    edges.push((Part::OnStop, into_missing(state_types(state))));
                }
                edges
            }
            // The state of the enclosing loop.
            Expr::Exit {
                tag: _,
                state,
                span: _,
            } => {
                let types = self.states.last();
                let answers = (0..state.len())
                    .map(|index| {
                        types
                            .and_then(|types| types.get(index))
                            .cloned()
                            .map_or(Enters::Unknown, into_missing)
                    })
                    .collect();
                numbered(answers).collect()
            }
            Expr::Together { tasks, span: _ } => {
                let targets = expected.and_then(|ty| components(ty, tasks.len()));
                (0..tasks.len())
                    .map(|index| {
                        let target = targets.and_then(|types| types.get(index)).cloned();
                        (Part::Task(index), bound(target))
                    })
                    .collect()
            }
            Expr::TogetherFor {
                source: _,
                var,
                task: _,
                span: _,
            } => {
                let list = positions::<1>(expected, |module, name| {
                    is_prelude(module) && name == "List"
                });
                vec![
                    element(var),
                    (Part::Task(0), bound(list.map(|[item]| item))),
                ]
            }
            Expr::FirstOf { tasks, span: _ } => (0..tasks.len())
                .map(|index| (Part::Task(index), bound(expected.cloned())))
                .collect(),
            // The binders of an arm have the types of the scrutinee's fields, which is what
            // they are; none is given another.
            Expr::Case {
                scrutinee: _,
                arms: _,
                otherwise: _,
            } => return Edges::none(Why::Read),
            Expr::Fail {
                ctor,
                args,
                arg_spans: _,
                span: _,
            } => numbered(self.failure_targets(ctor, args.len())).collect(),
            // `error` stands for the failure, whose kind is a sum named without type arguments:
            // a value of it has no position below its top, and no refinement there. Core gives
            // the binder no type, and a program reads a field of it nowhere: the grammar has no
            // `when` in the clause (`spec/06 §3`), and a sum has no field to select. So what it
            // flows into, that kind, has nothing to compare; into any other type it is refused.
            // The handler's value is the enclosing expression's.
            Expr::Handle {
                body: _,
                error: _,
                handler: _,
            }
            // The deadline is a number. `timeout` has no field, and `wrap` holds a failure.
            | Expr::Within {
                deadline: _,
                deadline_span: _,
                body: _,
                timeout: _,
                wrap: _,
                span: _,
            } => return Edges::none(Why::Failure),
            Expr::With {
                cap: _,
                source,
                body: _,
            } => match source {
                // Another capability, which is no value.
                Source::Rebind(_) => return Edges::none(Why::Unused),
                Source::Handler {
                    handler,
                    args,
                    arg_spans: _,
                    given: _,
                    span: _,
                } => {
                    let key = (handler.module.as_str(), handler.name.as_str());
                    let answers = match self.index.handlers.get(&key) {
                        Some(params) => params
                            .iter()
                            .map(|(_, ty)| into(Some(ty.clone())))
                            .collect(),
                        // The engines provide it, and its arguments are numbers (ADR 0117
                        // rule 9).
                        None if key == (una_core::LIMIT_MODULE, una_core::LIMITER) => {
                            vec![Enters::Stays(Why::Plain); args.len()]
                        }
                        None => vec![Enters::Unknown; args.len()],
                    };
                    numbered(answers).collect()
                }
            },
        };
        Edges::new(edges)
    }

    /// The fields of the variant `ctor` of a value of type `owner`: one answer for each field of
    /// the kind. A variant that is not found, a defect of the compiler, has one for each of the
    /// `count` arguments, whose fields are recorded, so that [`obligations`] stops (U8001).
    fn field_targets(&self, owner: &Type, ctor: &Ctor, count: usize) -> Vec<Enters> {
        let fields = self.index.field_count(owner, ctor.index).unwrap_or(count);
        (0..fields)
            .map(|index| into(self.index.held_type(owner, ctor.index, index)))
            .collect()
    }

    /// The fields of a failure, a kind without type arguments, for `count` arguments. Its
    /// variant is recorded when it is not found, whether it has arguments or none.
    fn failure_targets(&self, ctor: &Ctor, count: usize) -> Vec<Enters> {
        let owner = base_type(Base::Named {
            module: ctor.kind.module.clone(),
            name: ctor.kind.name.clone(),
            args: Vec::new(),
        });
        if self.index.field_count(&owner, ctor.index).is_none() {
            self.index.untyped(show_type(&owner), ctor.index, 0);
        }
        self.field_targets(&owner, ctor, count)
    }

    /// Whether `ty` is a kind of the prelude, or one with type arguments.
    fn generic(&self, ty: &Type) -> bool {
        match ty {
            Type::Base {
                base: Base::Named { module, name, args },
                ..
            } => self.index.prelude_kind(module, name) || !args.is_empty(),
            Type::Base { .. } | Type::Fn { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(module: &str, name: &str, args: Vec<Type>) -> Type {
        base_type(Base::Named {
            module: module.to_owned(),
            name: name.to_owned(),
            args,
        })
    }

    /// The type argument at `index`, one that cannot be mistaken for another.
    fn argument(index: usize) -> Type {
        named("m", ["First", "Second"][index], Vec::new())
    }

    fn collection(name: &str, arity: usize) -> Type {
        named(
            una_core::COLLECTIONS_MODULE,
            name,
            (0..arity).map(argument).collect(),
        )
    }

    /// Every operation of a collection with type arguments, and the type of its receiver.
    fn operations() -> Vec<(Prim, Type)> {
        let map = named(
            una_core::PRELUDE_MODULE,
            "Map",
            vec![argument(0), argument(1)],
        );
        let mut all: Vec<(Prim, Type)> = [
            MapOp::Has,
            MapOp::Get,
            MapOp::With,
            MapOp::Without,
            MapOp::Keys,
            MapOp::Values,
            MapOp::Entries,
        ]
        .into_iter()
        .map(|op| (Prim::Map(op), map.clone()))
        .collect();
        all.extend(HashMapOp::ALL.map(|op| (Prim::HashMap(op), collection("HashMap", 2))));
        all.extend(SeqOp::ALL.map(|op| (Prim::Seq(op), collection("Stack", 1))));
        all.extend(SeqOp::ALL.map(|op| (Prim::Seq(op), collection("Queue", 1))));
        all.extend(PriorityOp::ALL.map(|op| (Prim::Priority(op), collection("PriorityQueue", 2))));
        all.extend(SetOp::ALL.map(|op| (Prim::Set(op), collection("Set", 1))));
        all.extend(HashSetOp::ALL.map(|op| (Prim::HashSet(op), collection("HashSet", 1))));
        all
    }

    #[test]
    fn an_argument_of_a_collection_is_stored_at_its_type_or_says_why_not() {
        // Each argument after the receiver has a type that names the receiver's type arguments,
        // as the item of `add`, the key of `get` or the other set of `union` do (`spec/21 §2`,
        // `spec/28`). So each one enters that type, except those listed here, which the
        // operation keeps nowhere. A new operation is added to one of the two lists.
        let stays = [
            // A key or an item that is only compared with those the collection holds.
            (Prim::Map(MapOp::Has), 1, Why::LookedUp),
            (Prim::Map(MapOp::Get), 1, Why::LookedUp),
            (Prim::Map(MapOp::Without), 1, Why::LookedUp),
            (Prim::HashMap(HashMapOp::Has), 1, Why::LookedUp),
            (Prim::HashMap(HashMapOp::Get), 1, Why::LookedUp),
            (Prim::HashMap(HashMapOp::Without), 1, Why::LookedUp),
            (Prim::Set(SetOp::Has), 1, Why::LookedUp),
            (Prim::Set(SetOp::Without), 1, Why::LookedUp),
            (Prim::Set(SetOp::Between), 1, Why::LookedUp),
            (Prim::Set(SetOp::Between), 2, Why::LookedUp),
            (Prim::HashSet(HashSetOp::Has), 1, Why::LookedUp),
            (Prim::HashSet(HashSetOp::Without), 1, Why::LookedUp),
            // The result has only items of the receiver.
            (Prim::Set(SetOp::Intersection), 1, Why::Filters),
            (Prim::Set(SetOp::Difference), 1, Why::Filters),
            (Prim::HashSet(HashSetOp::Intersection), 1, Why::Filters),
            (Prim::HashSet(HashSetOp::Difference), 1, Why::Filters),
            // The result is a `Bool`.
            (Prim::HashMap(HashMapOp::SameEntries), 1, Why::Compared),
            (Prim::Set(SetOp::IsSubset), 1, Why::Compared),
            (Prim::HashSet(HashSetOp::IsSubset), 1, Why::Compared),
            (Prim::HashSet(HashSetOp::SameItems), 1, Why::Compared),
        ];
        let stored = [
            (Prim::Map(MapOp::With), 1, argument(0)),
            (Prim::Map(MapOp::With), 2, argument(1)),
            (Prim::HashMap(HashMapOp::With), 1, argument(0)),
            (Prim::HashMap(HashMapOp::With), 2, argument(1)),
            (Prim::Seq(SeqOp::PushFront), 1, argument(0)),
            (Prim::Seq(SeqOp::PushBack), 1, argument(0)),
            (Prim::Priority(PriorityOp::Push), 1, argument(0)),
            (Prim::Priority(PriorityOp::Push), 2, argument(1)),
            (Prim::Set(SetOp::With), 1, argument(0)),
            (Prim::Set(SetOp::Union), 1, collection("Set", 1)),
            (Prim::HashSet(HashSetOp::With), 1, argument(0)),
            (Prim::HashSet(HashSetOp::Union), 1, collection("HashSet", 1)),
        ];
        for (prim, receiver) in operations() {
            let (Arguments::Each(answers), _) =
                prim_flows(prim, Some(receiver), &base_type(Base::Unit))
            else {
                panic!("{prim:?} answers for each argument");
            };
            assert_eq!(
                answers.first(),
                Some(&Enters::Stays(Why::Receiver)),
                "{prim:?}"
            );
            for (index, answer) in answers.iter().enumerate().skip(1) {
                match answer {
                    Enters::Stays(why) => assert!(
                        stays.contains(&(prim, index, *why)),
                        "{prim:?} argument {index}"
                    ),
                    Enters::Into { target, top } => {
                        assert_eq!(*top, Top::Each, "{prim:?} argument {index}");
                        assert!(
                            stored.contains(&(prim, index, target.clone())),
                            "{prim:?} argument {index}"
                        );
                    }
                    Enters::Unknown => panic!("{prim:?} argument {index} is not known"),
                }
            }
            for (listed, index) in stays
                .iter()
                .map(|(prim, index, _)| (prim, index))
                .chain(stored.iter().map(|(prim, index, _)| (prim, index)))
            {
                assert!(
                    *listed != prim || *index < answers.len(),
                    "{prim:?} {index}"
                );
            }
        }
    }

    #[test]
    fn an_operation_of_an_unknown_collection_leaves_nothing_out() {
        for (prim, _) in operations() {
            let other = named("m", "Other", vec![argument(0), argument(1)]);
            for receiver in [None, Some(other)] {
                let (Arguments::Each(answers), makes) =
                    prim_flows(prim, receiver, &base_type(Base::Unit))
                else {
                    panic!("{prim:?} answers for each argument");
                };
                assert!(
                    !answers
                        .iter()
                        .any(|answer| matches!(answer, Enters::Into { .. })),
                    "{prim:?}"
                );
                assert!(
                    matches!(makes, Made::Unknown | Made::Bare(Why::Compared)),
                    "{prim:?}"
                );
            }
        }
    }

    #[test]
    fn each_answer_of_an_expression_is_taken_once() {
        let answers = || {
            Edges::new(vec![
                (Part::Body, Enters::Unknown),
                (Part::Value(0), Enters::Stays(Why::Plain)),
                (Part::Value(1), Enters::Unknown),
            ])
        };
        let mut all = answers();
        assert!(!all.settled());
        assert_eq!(all.values(), [Enters::Stays(Why::Plain), Enters::Unknown]);
        assert!(!all.settled(), "the body's is left over");
        assert_eq!(all.take(Part::Body), Enters::Unknown);
        assert!(all.settled());
        let mut twice = answers();
        twice.values();
        twice.take(Part::Body);
        assert_eq!(twice.take(Part::Body), Enters::Unknown);
        assert!(!twice.settled(), "a value with no answer");
        assert!(Edges::none(Why::Read).settled());
    }

    /// A public function of `params` that gives an `Int`.
    fn function(name: &str, params: Vec<(Name, Type)>, body: Expr, span: Span) -> Decl {
        Decl::Fun(Box::new(Fun {
            name: name.to_owned(),
            type_params: Vec::new(),
            constraints: Vec::new(),
            params,
            result: base_type(Base::Int),
            edits: 0,
            uses: Vec::new(),
            uses_of: Vec::new(),
            locks: Vec::new(),
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            body,
            span,
            public: true,
        }))
    }

    #[test]
    fn a_failure_whose_variant_is_not_found_stops_the_verification() {
        // A defect of the elaborator, which no program writes, so it is no obligation of the
        // program (U8001), with arguments or without.
        let mut sources = SourceDb::default();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let verified = |index: usize, count: usize| {
            let fail = Expr::Fail {
                ctor: Ctor {
                    kind: Path {
                        module: una_core::PRELUDE_MODULE.to_owned(),
                        name: "ParseError".to_owned(),
                    },
                    name: "NotADigit".to_owned(),
                    index,
                },
                args: vec![Atom::Int("1".to_owned()); count],
                arg_spans: vec![span; count],
                span,
            };
            let program = Program {
                modules: vec![una_core::Module {
                    path: "m".to_owned(),
                    decls: vec![function("fails", Vec::new(), fail, span)],
                    ..una_core::Module::default()
                }],
                ..Program::default()
            };
            obligations(&program, &sources, SourceLayout::Joined).map(|all| all.len())
        };
        // `NotADigit` has one field and `Empty` none.
        assert_eq!(verified(1, 1), Ok(0));
        assert_eq!(verified(0, 0), Ok(0));
        for count in [0, 1, 2] {
            assert_eq!(
                verified(4, count),
                Err(Problem::UntypedField {
                    owner: "ParseError".to_owned(),
                    variant: 4,
                    index: 0,
                }),
                "{count}"
            );
        }
    }

    #[test]
    fn a_call_of_a_value_that_is_no_function_is_an_open_obligation() {
        // A defect of the elaborator, which no program writes: nothing says which type an
        // argument of the call enters, so each one is an obligation that tier 1 cannot follow.
        let mut sources = SourceDb::default();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let int = || base_type(Base::Int);
        let not_followed = |callee: Type, count: usize| {
            let call = Expr::Let {
                name: "r".to_owned(),
                ty: int(),
                value: Box::new(Bound::Rhs(Rhs::Apply {
                    callee: Atom::Var("f".to_owned()),
                    args: vec![Atom::Int("1".to_owned()); count],
                    arg_spans: vec![span; count],
                    span,
                })),
                body: Box::new(Expr::Atom {
                    atom: Atom::Var("r".to_owned()),
                    span,
                }),
                span,
                written: false,
            };
            let program = Program {
                modules: vec![una_core::Module {
                    path: "m".to_owned(),
                    decls: vec![function(
                        "calls",
                        vec![("f".to_owned(), callee)],
                        call,
                        span,
                    )],
                    ..una_core::Module::default()
                }],
                ..Program::default()
            };
            obligations(&program, &sources, SourceLayout::Joined)
                .unwrap()
                .iter()
                .filter(|o| {
                    o.site
                        .unknown
                        .as_deref()
                        .is_some_and(|reason| reason.starts_with("tier 1 cannot follow"))
                })
                .count()
        };
        let of_ints = |count: usize| Type::Fn {
            params: vec![int(); count],
            result: Box::new(int()),
            uses: Vec::new(),
            fails: None,
            label: una_core::Label::public(),
        };
        for count in [1, 2] {
            assert_eq!(not_followed(of_ints(count), count), 0, "{count}");
            assert_eq!(not_followed(int(), count), count, "{count}");
        }
    }

    /// The package `m` of an operation, a policy and a handler that name declarations of `m`:
    /// `caller` performs `K.op`, `gives` declassifies by the policy `p` with its `via` function
    /// `released`, and `h` handles `K.op`. A declaration in `without` is left out.
    fn naming_program(without: &str, span: Span) -> Program {
        let int = || base_type(Base::Int);
        let path = |name: &str| Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        };
        let param = || vec![("n".to_owned(), int())];
        let one = || Expr::Atom {
            atom: Atom::Int("1".to_owned()),
            span,
        };
        let bound = |rhs: Rhs| Expr::Let {
            name: "r".to_owned(),
            ty: int(),
            value: Box::new(Bound::Rhs(rhs)),
            body: Box::new(Expr::Atom {
                atom: Atom::Var("r".to_owned()),
                span,
            }),
            span,
            written: false,
        };
        let op = |name: &str| una_core::CapOp {
            name: name.to_owned(),
            params: param(),
            result: int(),
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            accepts: None,
        };
        let performed = bound(Rhs::Op {
            cap: "k".to_owned(),
            capability: "K".to_owned(),
            capability_path: path("K"),
            op: "performed".to_owned(),
            args: vec![Atom::Var("n".to_owned())],
            arg_spans: vec![span],
            labels: vec![una_core::Label::public()],
            outcome: una_core::Label::public(),
            span,
        });
        let declassified = bound(Rhs::Declassify {
            policy: path("p"),
            via: path("released"),
            arg: Atom::Var("n".to_owned()),
            arg_span: span,
            span,
        });
        let ops: Vec<una_core::CapOp> = ["performed", "handled"]
            .into_iter()
            .filter(|name| *name != without)
            .map(op)
            .collect();
        let mut decls = vec![
            Decl::Cap {
                name: "K".to_owned(),
                ops,
            },
            Decl::Handler {
                name: "h".to_owned(),
                params: Vec::new(),
                capability: "K".to_owned(),
                capability_path: path("K"),
                uses: Vec::new(),
                ops: vec![una_core::HandlerOp {
                    name: "handled".to_owned(),
                    params: vec!["n".to_owned()],
                    body: one(),
                }],
            },
            function("caller", param(), performed, span),
            function("gives", param(), declassified, span),
        ];
        if without != "released" {
            decls.push(function("released", param(), one(), span));
        }
        if without != "p" {
            decls.push(Decl::Policy {
                name: "p".to_owned(),
                from: int(),
                to: int(),
                via: path("released"),
            });
        }
        Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls,
                ..una_core::Module::default()
            }],
            ..Program::default()
        }
    }

    #[test]
    fn a_name_that_no_declaration_has_stops_the_verification() {
        // An operation that is performed or handled, a policy and its `via` function: a defect
        // of the elaborator, which no program writes, so nothing is reported as verified
        // (U8001), and the error names what has no declaration.
        let mut sources = SourceDb::default();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let verified = |without: &str| {
            obligations(
                &naming_program(without, span),
                &sources,
                SourceLayout::Joined,
            )
            .map(|all| all.len())
        };
        assert_eq!(verified(""), Ok(0));
        for (without, name, what) in [
            ("performed", "m.K.performed", "operation"),
            ("handled", "m.K.handled", "operation"),
            ("p", "m.p", "policy"),
            ("released", "m.released", "function"),
        ] {
            assert_eq!(
                verified(without),
                Err(Problem::UnresolvedCallee {
                    name: name.to_owned(),
                    what,
                }),
                "{without}"
            );
        }
    }

    #[test]
    fn a_call_with_a_missing_argument_stops_the_verification() {
        // A defect of the elaborator or of the answers, which no program writes: nothing is
        // reported as verified (U8001).
        let mut sources = SourceDb::default();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let int = || base_type(Base::Int);
        let fun =
            |name: &str, params: Vec<(Name, Type)>, body: Expr| function(name, params, body, span);
        let atom = |atom: Atom| Expr::Atom { atom, span };
        let verified = |args: Vec<Atom>| {
            let call = Expr::Let {
                name: "r".to_owned(),
                ty: int(),
                value: Box::new(Bound::Rhs(Rhs::Call {
                    function: Path {
                        module: "m".to_owned(),
                        name: "both".to_owned(),
                    },
                    type_args: Vec::new(),
                    arg_spans: vec![span; args.len()],
                    args,
                    span,
                })),
                body: Box::new(atom(Atom::Var("r".to_owned()))),
                span,
                written: false,
            };
            let params = ["a", "b"].map(|name| (name.to_owned(), int())).to_vec();
            let program = Program {
                modules: vec![una_core::Module {
                    path: "m".to_owned(),
                    decls: vec![
                        fun("both", params, atom(Atom::Int("1".to_owned()))),
                        fun("calls", Vec::new(), call),
                    ],
                    ..una_core::Module::default()
                }],
                ..Program::default()
            };
            obligations(&program, &sources, SourceLayout::Joined).map(|all| all.len())
        };
        let one = || Atom::Int("1".to_owned());
        assert_eq!(verified(vec![one(), one()]), Ok(0));
        assert_eq!(
            verified(vec![one()]),
            Err(Problem::Unanswered {
                declaration: "m.calls".to_owned(),
            })
        );
    }
}
