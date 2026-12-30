//! The second typing of the finished Core IR (`spec/09 §2`): every value has the type that its
//! binder, its parameter, its field or its body claims. The engines and the verifier take that
//! type as the type of the value: native code holds a value by it and calls a function value by
//! an address, and compares neither when it runs.
//!
//! It reads Core IR alone and shares no rule with the type checker or with elaboration, whose
//! mistakes it is there to find: its table of the primitives is a second one on purpose. It
//! compares bases and the types inside them, those of function values included
//! ([`shape::same`]).
//!
//! What it does not say. It does not compare the following, at the top of a type or anywhere in
//! it, a function type's parameters and result included:
//!
//! - labels: a `secret` value where Core IR says `public` passes;
//! - refinements: a value that does not meet one passes, and so does a function value whose
//!   parameter or result has another one;
//! - the `uses` and the `fails` of a function type, and the kind of failure that a body, an
//!   `attempt` or a handler has.
//!
//! The checker alone decides labels, `uses` and `fails`, and the checker and the verifier decide
//! refinements.
//!
//! One binder has no type in Core IR, that of a handled failure. Its value goes with any type,
//! and what does not depend on it is still compared: the number of the operands beside it, their
//! own types, and the result where it is the same for all.
//!
//! Inference leaves a type open only where no value ever comes, as in
//! `const y = if c then fail A else fail B`. A binder of such a type takes no value at all, so
//! what stands under it is never reached; only there does an open type go with any value.
//!
//! Clauses are not read as terms: a `requires`, an `ensures`, a refinement, a measure and the
//! formula of a predicate are the verifier's. An [`Expr::Unreachable`] passes wherever it
//! stands, since the obligation that it is never reached is the verifier's too. A capability
//! reference that no `uses`, `with` or `given` line around it binds is not refused here, and
//! one that a `uses` binds is compared by the name of its capability alone, which is all that
//! a `uses` holds.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use una_syntax::Span;

use crate::{
    Atom, Base, Bound, CapOp, Ctor, Decl, Expectation, Expr, HOST_MODULE, HandlerOp, LIMIT_MODULE,
    LIMITER, LoopSource, Name, PRELUDE_MODULE, Path, PreludeField, Prim, Program, Rhs, Source,
    Type, Use, prelude_variants,
};

mod prims;
mod shape;

use prims::{Ints, Seen};
use shape::{Place, Shape, Subst, open, plain};

/// A place where Core IR gives a value a type that it does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mistype {
    /// Its position, or the nearest one around it; `None` when the declaration has none.
    pub span: Option<Span>,
    /// What does not have its type.
    pub what: &'static str,
}

/// The first place of each declaration, example and constant of `program` where a value does
/// not have the type that Core IR gives it, in the program's order. The bodies of the prelude's
/// module are placeholders and are not read.
///
/// O(n · t) expected time and O(n + t) memory, for Core IR of size n whose largest type has
/// size t: each use of a value compares its type once, and type arguments are compared in place.
/// No recursion over expressions; the recursion over a type is as deep as the type.
pub fn mistyped(program: &Program) -> Vec<Mistype> {
    let index = Index::new(program);
    let mut found = Vec::new();
    for module in &program.modules {
        if module.path == PRELUDE_MODULE {
            continue;
        }
        for decl in &module.decls {
            found.extend(declaration(&index, decl).err());
        }
        for example in &module.examples {
            let body = Walk::new(&index).body(&example.body, Want::Type(&example.result));
            found.extend(body.err());
            for expectation in &example.expectations {
                if let Expectation::Holds { result, check, .. } = expectation {
                    let mut walk = Walk::new(&index);
                    // Of a type that is open when no path of the `do` line completes: no
                    // `expect` line is then reached.
                    walk.bind(result, &example.result);
                    found.extend(walk.body(check, Want::Bool).err());
                }
            }
        }
        for constant in &module.constants {
            let body = Walk::new(&index).body(&constant.body, Want::Any);
            found.extend(body.err());
        }
    }
    found
}

/// The first mistype of a declaration.
fn declaration(index: &Index<'_>, decl: &Decl) -> Result<(), Mistype> {
    let mut walk = Walk::new(index);
    match decl {
        Decl::Fun(fun) => {
            walk.bind_all(&fun.params);
            walk.uses(&fun.uses);
            walk.body(&fun.body, Want::Type(&fun.result))
        }
        Decl::Pred {
            reflect,
            params,
            body,
            ..
        } => {
            walk.bind_all(params);
            if *reflect {
                walk.around.ints = Ints::Reflect;
            }
            walk.body(body, Want::Bool)
        }
        Decl::Handler {
            params,
            capability_path,
            uses,
            ops,
            ..
        } => {
            walk.bind_all(params);
            walk.uses(uses);
            walk.operations(capability_path, ops)
        }
        // What a policy call runs is compared where it is called.
        Decl::Policy { .. } | Decl::Alias { .. } | Decl::Data { .. } | Decl::Cap { .. } => Ok(()),
    }
}

/// A function, a predicate or a function of the standard library, as a call sees it.
#[derive(Clone, Copy)]
struct Callee<'e> {
    type_params: &'e [String],
    params: &'e [(Name, Type)],
    /// `None` for a predicate, whose result is a `Bool`.
    result: Option<&'e Type>,
}

/// A kind that Core IR declares.
#[derive(Clone, Copy)]
struct Kind<'e> {
    params: &'e [String],
    variants: &'e [crate::DataVariant],
}

type Key<'e> = (&'e str, &'e str);

fn key(path: &Path) -> Key<'_> {
    (path.module.as_str(), path.name.as_str())
}

/// The capability that a handler implements, and the handler's parameters.
type Handler<'e> = (Key<'e>, &'e [(Name, Type)]);

/// The declarations of a program, by module and name.
struct Index<'e> {
    callees: HashMap<Key<'e>, Callee<'e>>,
    kinds: HashMap<Key<'e>, Kind<'e>>,
    capabilities: HashMap<Key<'e>, &'e [CapOp]>,
    /// The capability that each handler implements, and its parameters.
    handlers: HashMap<Key<'e>, Handler<'e>>,
    policies: HashMap<Key<'e>, (&'e Type, &'e Type)>,
}

impl<'e> Index<'e> {
    fn new(program: &'e Program) -> Index<'e> {
        let mut index = Index {
            callees: HashMap::new(),
            kinds: HashMap::new(),
            capabilities: HashMap::new(),
            handlers: HashMap::new(),
            policies: HashMap::new(),
        };
        for signature in &program.library {
            let callee = Callee {
                type_params: &signature.type_params,
                params: &signature.params,
                result: Some(&signature.result),
            };
            index.callees.insert(key(&signature.path), callee);
        }
        for decl in &program.host {
            index.declare(HOST_MODULE, decl);
        }
        for module in &program.modules {
            for decl in &module.decls {
                index.declare(&module.path, decl);
            }
        }
        index
    }

    fn declare(&mut self, module: &'e str, decl: &'e Decl) {
        match decl {
            Decl::Fun(fun) => {
                let callee = Callee {
                    type_params: &fun.type_params,
                    params: &fun.params,
                    result: Some(&fun.result),
                };
                self.callees.insert((module, &fun.name), callee);
            }
            Decl::Pred { name, params, .. } => {
                let callee = Callee {
                    type_params: &[],
                    params,
                    result: None,
                };
                self.callees.insert((module, name), callee);
            }
            Decl::Data {
                name,
                params,
                variants,
                ..
            } => {
                self.kinds.insert((module, name), Kind { params, variants });
            }
            Decl::Cap { name, ops } => {
                self.capabilities.insert((module, name), ops);
            }
            Decl::Handler {
                name,
                params,
                capability_path,
                ..
            } => {
                let handler = (key(capability_path), params.as_slice());
                self.handlers.insert((module, name), handler);
            }
            Decl::Policy { name, from, to, .. } => {
                self.policies.insert((module, name), (from, to));
            }
            Decl::Alias { .. } => {}
        }
    }

    /// The fields of variant `ctor` of its kind, at the kind's type arguments `args`, or for any
    /// when they are not known. `None` when nothing declares the variant so.
    fn fields<'t>(&self, ctor: &Ctor, args: Option<&'t [Type]>) -> Option<Vec<Shape<'t>>>
    where
        'e: 't,
    {
        if let Some(kind) = self.kinds.get(&key(&ctor.kind)) {
            let variant = kind.variants.get(ctor.index)?;
            let subst = Subst::new(kind.params, args)?;
            let fields = variant.fields.iter().map(|(_, ty)| Shape::Of(ty, subst));
            return (variant.name == ctor.name).then(|| fields.collect());
        }
        if ctor.kind.module != PRELUDE_MODULE {
            return None;
        }
        let (name, fields) = prelude_variants(&ctor.kind.name)?.get(ctor.index)?;
        let arity = match ctor.kind.name.as_str() {
            "Option" => 1,
            "Result" | "Entry" => 2,
            _ => 0,
        };
        if *name != ctor.name || args.is_some_and(|args| args.len() != arity) {
            return None;
        }
        let shapes = fields.iter().map(|(_, field)| match field {
            PreludeField::Int => Some(plain(Base::Int)),
            PreludeField::Arg(index) => match args {
                Some(args) => args.get(*index).map(|ty| Shape::Of(ty, Subst::NONE)),
                None => Some(Shape::Any),
            },
        });
        shapes.collect()
    }

    /// How many variants the kind at `path` has.
    fn variants(&self, path: &Path) -> Option<usize> {
        match self.kinds.get(&key(path)) {
            Some(kind) => Some(kind.variants.len()),
            None if path.module == PRELUDE_MODULE => prelude_variants(&path.name).map(<[_]>::len),
            None => None,
        }
    }
}

/// What is known of a binder.
enum Known<'e> {
    /// Core IR gives it no type.
    Open,
    /// Its type.
    Typed(Cow<'e, Type>),
}

/// What a capability reference is bound to.
#[derive(Clone, Copy)]
enum Cap<'e> {
    /// Not known here.
    Unknown,
    /// A capability of this name, by a `uses`.
    Named(&'e str),
    /// This capability, by a handler of it.
    Of(Key<'e>),
}

/// A capability reference in scope, with the one bound before it.
struct Bond<'e> {
    name: &'e str,
    cap: Cap<'e>,
    outer: Option<usize>,
}

/// The type that the value of an expression must have.
#[derive(Clone, Copy)]
enum Want<'e> {
    /// Its declaration gives none in Core IR.
    Any,
    /// This one.
    Type(&'e Type),
    /// The tuple of the state of a loop.
    State(&'e [(Name, Type)]),
    /// `Unit`.
    Unit,
    /// `Bool`.
    Bool,
}

/// An expression to compare.
struct Task<'e> {
    expr: &'e Expr,
    want: Want<'e>,
    /// The state of the loop whose iteration a `stop` or a `skip` here ends.
    exits: Option<&'e [(Name, Type)]>,
    /// The nearest position around it.
    at: Option<Span>,
    /// What it stands in.
    around: Around,
}

/// What an expression stands in.
#[derive(Clone, Copy)]
struct Around {
    /// How integers are computed.
    ints: Ints,
    /// Whether it is under a binder that no value comes to.
    dead: bool,
    /// The capability reference bound last, in [`Walk::bonds`].
    caps: Option<usize>,
}

/// That a value has its type, or what does not.
type Checked = Result<(), &'static str>;

fn holds(so: bool, what: &'static str) -> Checked {
    if so { Ok(()) } else { Err(what) }
}

/// The walk of the bodies of one declaration, in which each name is bound once
/// ([`crate::misbound`]), so that one table holds the types of them all.
struct Walk<'e, 'i> {
    index: &'i Index<'e>,
    names: HashMap<&'e str, Known<'e>>,
    pending: Vec<Task<'e>>,
    /// Every capability reference bound. A name may be bound again inside, so each expression
    /// says which of them it is in.
    bonds: Vec<Bond<'e>>,
    /// What the expression being compared stands in, and then those left in it.
    around: Around,
}

impl<'e, 'i> Walk<'e, 'i> {
    fn new(index: &'i Index<'e>) -> Self {
        Walk {
            index,
            names: HashMap::new(),
            pending: Vec::new(),
            bonds: Vec::new(),
            around: Around {
                ints: Ints::Code,
                dead: false,
                caps: None,
            },
        }
    }

    /// Binds `name` around the expressions left from here on.
    fn bind(&mut self, name: &'e str, ty: &'e Type) {
        self.around.dead |= open(ty);
        self.names.insert(name, Known::Typed(Cow::Borrowed(ty)));
    }

    fn bind_all(&mut self, names: &'e [(Name, Type)]) {
        for (name, ty) in names {
            self.bind(name, ty);
        }
    }

    /// Binds the capability reference `name` inside those in scope.
    fn bond(&mut self, name: &'e str, cap: Cap<'e>) {
        let outer = self.around.caps;
        self.around.caps = Some(self.bonds.len());
        self.bonds.push(Bond { name, cap, outer });
    }

    fn uses(&mut self, uses: &'e [Use]) {
        for one in uses {
            self.bond(&one.cap, Cap::Named(&one.capability));
        }
    }

    /// What the capability reference `name` is bound to. Linear in the references in scope.
    fn cap(&self, name: &str) -> Cap<'e> {
        let mut at = self.around.caps;
        while let Some(bond) = at.and_then(|at| self.bonds.get(at)) {
            if bond.name == name {
                return bond.cap;
            }
            at = bond.outer;
        }
        Cap::Unknown
    }

    /// The operations `ops` of a handler of the capability at `capability`: each one that it
    /// declares, once, with the parameters and the result of its declaration.
    fn operations(&mut self, capability: &'e Path, ops: &'e [HandlerOp]) -> Result<(), Mistype> {
        let what = "an operation of a handler";
        let at = |op: &HandlerOp| crate::depth::position(&op.body);
        let declared = self.index.capabilities.get(&key(capability)).copied();
        let declared: &'e [CapOp] = declared.ok_or(Mistype {
            span: ops.first().and_then(at),
            what,
        })?;
        let mut left: HashMap<&str, &'e CapOp> = HashMap::with_capacity(declared.len());
        left.extend(declared.iter().map(|def| (def.name.as_str(), def)));
        for op in ops {
            let declared = left.remove(op.name.as_str());
            let declared = declared.filter(|def| def.params.len() == op.params.len());
            let Some(declared) = declared else {
                let span = at(op);
                return Err(Mistype { span, what });
            };
            for (name, (_, ty)) in op.params.iter().zip(&declared.params) {
                self.bind(name, ty);
            }
            self.body(&op.body, Want::Type(&declared.result))?;
        }
        if left.is_empty() {
            Ok(())
        } else {
            let span = ops.first().and_then(at);
            Err(Mistype { span, what })
        }
    }

    /// Compares `body`, whose value must be `want`, and all in it. A binder is met before what
    /// reads it: an expression stands inside the one that binds its names.
    fn body(&mut self, body: &'e Expr, want: Want<'e>) -> Result<(), Mistype> {
        self.pending.push(Task {
            expr: body,
            want,
            exits: None,
            at: crate::depth::position(body),
            around: self.around,
        });
        let outside = self.around;
        while let Some(task) = self.pending.pop() {
            let at = crate::depth::span_of(task.expr).or(task.at);
            self.around = task.around;
            self.expr(&Task { at, ..task })
                .map_err(|what| Mistype { span: at, what })?;
        }
        self.around = outside;
        Ok(())
    }

    /// Leaves `expr`, inside `task`, to be compared with `want`; `exits` is the loop it can end
    /// an iteration of. It has the capability references in scope now.
    fn push(
        &mut self,
        task: &Task<'e>,
        expr: &'e Expr,
        want: Want<'e>,
        exits: Option<&'e [(Name, Type)]>,
    ) {
        self.pending.push(Task {
            expr,
            want,
            exits,
            at: task.at,
            around: self.around,
        });
    }

    /// Compares what `task`'s expression itself says, and leaves the expressions in it.
    fn expr(&mut self, task: &Task<'e>) -> Checked {
        let (want, exits) = (task.want, task.exits);
        match task.expr {
            Expr::Atom { atom, .. } => holds(self.gives(atom, want), "the value of a body"),
            Expr::Let {
                name,
                ty,
                value,
                body,
                ..
            } => {
                match value.as_ref() {
                    Bound::Expr(inner) => self.push(task, inner, Want::Type(ty), exits),
                    Bound::Rhs(rhs) => self.rhs(task, rhs, ty)?,
                }
                self.bind(name, ty);
                self.push(task, body, want, exits);
                Ok(())
            }
            Expr::LetTuple {
                names, value, body, ..
            } => {
                holds(self.gives(value, Want::State(names)), "a tuple taken apart")?;
                self.bind_all(names);
                self.push(task, body, want, exits);
                Ok(())
            }
            Expr::Loop {
                source,
                var,
                state,
                init,
                body,
                on_stop,
                ..
            } => {
                let place = self.place();
                holds(self.all(init, state), "the state before a loop")?;
                holds(is_state(state, want, place), "the value of a loop")?;
                let (name, ty) = var.as_ref();
                // A condition reads the state, and what a loop visits is outside it.
                self.bind_all(state);
                self.source(task, source, ty)?;
                self.bind(name, ty);
                self.push(task, body, Want::State(state), Some(state));
                if let Some(on_stop) = on_stop {
                    let after = Want::State(&on_stop.state);
                    holds(is_state(state, after, place), "the state after a loop")?;
                    // It runs after a loop whose variable no value came to, too.
                    self.around = task.around;
                    self.bind_all(&on_stop.state);
                    self.push(task, &on_stop.body, Want::State(state), None);
                }
                Ok(())
            }
            Expr::Exit { state, .. } => {
                let ends = exits.is_some_and(|names| self.all(state, names));
                holds(ends, "the state at a `stop` or a `skip`")
            }
            Expr::Together { tasks, .. } => {
                for (index, inner) in tasks.iter().enumerate() {
                    let one = component(want, index, tasks.len(), self.place());
                    let one = one.ok_or("the tasks of a block")?;
                    self.push(task, inner, one, None);
                }
                Ok(())
            }
            Expr::TogetherFor {
                source,
                var,
                task: inner,
                ..
            } => {
                let element = inside(want, "List", 0, self.place());
                let element = element.ok_or("the list of a block's tasks")?;
                let (name, ty) = var.as_ref();
                self.source(task, source, ty)?;
                self.bind(name, ty);
                self.push(task, inner, element, None);
                Ok(())
            }
            Expr::FirstOf { tasks, .. } => {
                for inner in tasks {
                    self.push(task, inner, want, None);
                }
                Ok(())
            }
            Expr::Tasks { bound, body, .. } => {
                if let Some((bound, _)) = bound {
                    holds(self.fits(bound, &plain(Base::Int)), "the bound of `tasks`")?;
                }
                self.push(task, body, want, exits);
                Ok(())
            }
            Expr::Start { task: inner, .. } => {
                self.push(task, inner, Want::Unit, None);
                let unit = match want {
                    Want::Any | Want::Unit => true,
                    Want::Type(ty) => plain(Base::Unit).goes_to(ty, self.place()),
                    Want::State(_) | Want::Bool => false,
                };
                holds(unit, "the value of a `start`")
            }
            Expr::Quiet { body, .. } => {
                self.push(task, body, want, exits);
                Ok(())
            }
            Expr::If {
                cond,
                then,
                otherwise,
            } => {
                holds(self.gives(cond, Want::Bool), "a condition")?;
                self.push(task, then, want, exits);
                self.push(task, otherwise, want, exits);
                Ok(())
            }
            Expr::Case {
                scrutinee,
                arms,
                otherwise,
            } => {
                holds(self.gives(scrutinee, Want::Any), "the value of a `case`")?;
                for arm in arms {
                    self.arm(scrutinee, arm)?;
                    self.push(task, &arm.body, want, exits);
                    self.around = task.around;
                }
                match otherwise {
                    Some(otherwise) => self.push(task, otherwise, want, exits),
                    None => holds(self.covers(arms), "the arms of a `case`")?,
                }
                Ok(())
            }
            Expr::Fail { ctor, args, .. } => {
                let fields = self.index.fields(ctor, None).ok_or("a failure's variant")?;
                holds(self.each(args, &fields), "a field of a failure")
            }
            Expr::Handle {
                body,
                error,
                handler,
            } => {
                self.names.insert(error, Known::Open);
                self.push(task, body, want, exits);
                self.push(task, handler, want, exits);
                Ok(())
            }
            Expr::Attempt { body, .. } => {
                let ok =
                    inside(want, "Result", 0, self.place()).ok_or("the value of an `attempt`")?;
                self.push(task, body, ok, exits);
                Ok(())
            }
            Expr::Within {
                deadline,
                body,
                timeout,
                wrap,
                ..
            } => {
                holds(self.fits(deadline, &plain(Base::Int)), "a deadline")?;
                let count = |ctor: &Ctor| self.index.fields(ctor, None).map(|all| all.len());
                holds(count(timeout) == Some(0), "the failure of a deadline")?;
                if let Some(wrap) = wrap {
                    holds(count(wrap) == Some(1), "the failure inside a deadline")?;
                }
                self.push(task, body, want, exits);
                Ok(())
            }
            Expr::With { cap, source, body } => {
                let bound = match source {
                    Source::Rebind(name) => self.cap(name),
                    Source::Handler { handler, args, .. } => {
                        let installed = self.installs(handler, args);
                        Cap::Of(installed.ok_or("an argument of a handler")?)
                    }
                };
                self.bond(cap, bound);
                self.push(task, body, want, exits);
                Ok(())
            }
            Expr::Unreachable { .. } => Ok(()),
        }
    }

    /// Compares what a loop visits with the type `var` of its variable.
    fn source(&mut self, task: &Task<'e>, source: &'e LoopSource, var: &'e Type) -> Checked {
        let int = plain(Base::Int);
        let place = self.place();
        match source {
            LoopSource::List(list) => {
                let elements = Shape::Of(var, Subst::NONE);
                let of = Shape::Named(PRELUDE_MODULE, "List", vec![elements]);
                holds(self.fits(list, &of), "the list of a loop")
            }
            LoopSource::Range { low, high, .. } => {
                let of = Shape::Of(var, Subst::NONE);
                let number = Shape::Integer { param: false }.goes_to(var, place);
                let bounds = self.fits(low, &of) && self.fits(high, &of);
                holds(number && bounds, "the range of a loop")
            }
            LoopSource::Until { cond, .. } => {
                self.push(task, cond, Want::Bool, None);
                holds(
                    plain(Base::Unit).goes_to(var, place),
                    "the variable of a loop",
                )
            }
            LoopSource::Ever { within } => {
                let deadline = within.as_ref().is_none_or(|(d, _)| self.fits(d, &int));
                holds(deadline, "the deadline of a loop")?;
                holds(
                    plain(Base::Unit).goes_to(var, place),
                    "the variable of a loop",
                )
            }
        }
    }

    /// Compares an arm of a `case` with the value it examines, and binds the fields it names.
    fn arm(&mut self, scrutinee: &'e Atom, arm: &'e crate::Arm) -> Checked {
        let args = match self.see(scrutinee) {
            Seen::Open => None,
            Seen::Typed(ty) => Some(args_of(ty, &arm.ctor.kind).ok_or("the value of a `case`")?),
            Seen::Unbound | Seen::Literal(_) => return Err("the value of a `case`"),
        };
        let fields = self.index.fields(&arm.ctor, args);
        let fields = fields.ok_or("the variant of an arm")?;
        holds(fields.len() == arm.binds.len(), "the fields of an arm")?;
        let mut dead = self.around.dead;
        let mut bound = Vec::new();
        for (name, field) in arm.binds.iter().zip(&fields) {
            if let Some(name) = name {
                // Of a value whose type is not known, neither is that of a field.
                let ty = field.to_type().filter(|ty| args.is_some() || !open(ty));
                dead |= ty.as_ref().is_some_and(open);
                let known = ty.map_or(Known::Open, |ty| Known::Typed(Cow::Owned(ty)));
                bound.push((name.as_str(), known));
            }
        }
        self.names.extend(bound);
        self.around.dead = dead;
        Ok(())
    }

    /// Whether `arms` have an arm for every variant of their kind.
    fn covers(&self, arms: &[crate::Arm]) -> bool {
        let Some(first) = arms.first() else {
            return false;
        };
        let kind = &first.ctor.kind;
        let covered: BTreeSet<usize> = arms.iter().map(|arm| arm.ctor.index).collect();
        arms.iter().all(|arm| arm.ctor.kind == *kind)
            && self.index.variants(kind) == Some(covered.len())
    }

    /// Compares `rhs`, bound to a name of type `ty`.
    fn rhs(&mut self, task: &Task<'e>, rhs: &'e Rhs, ty: &'e Type) -> Checked {
        match rhs {
            Rhs::Atom(atom) => holds(self.gives(atom, Want::Type(ty)), "a value bound to a name"),
            Rhs::Tuple(atoms) => {
                let count = atoms.len();
                let items = atoms.iter().enumerate().all(|(index, atom)| {
                    component(Want::Type(ty), index, count, self.place())
                        .is_some_and(|want| self.gives(atom, want))
                });
                // The empty tuple, the state of a loop that updates nothing.
                let empty = count > 0 || is_state(&[], Want::Type(ty), self.place());
                holds(items && empty, "an item of a tuple")
            }
            Rhs::Prim { prim, args, .. } => {
                let seen: Vec<Seen<'_>> = args.iter().map(|arg| self.see(arg)).collect();
                let signature = prims::signature(*prim, &seen, ty, self.around.ints);
                let (operands, result) = signature.map_err(|_| "the operands of a primitive")?;
                // The least value of a signed type is written `neg(128)`, whose operand is not
                // a value of the type itself.
                let place = self.place();
                let wide = place.wide || matches!(prim, Prim::Neg);
                let each = self.each_at(args, &operands, Place { wide, ..place });
                holds(each, "an operand of a primitive")?;
                holds(result.goes_to(ty, place), "the result of a primitive")
            }
            Rhs::Call {
                function,
                type_args,
                args,
                ..
            } => self.call(function, type_args, args, ty),
            Rhs::Apply { callee, args, .. } => match self.see(callee) {
                Seen::Open => {
                    let bound = args.iter().all(|arg| self.gives(arg, Want::Any));
                    holds(bound, "an argument of a function value")?;
                    holds(self.known(ty), "the result of a function value")
                }
                Seen::Typed(Type::Fn { params, result, .. }) => {
                    let params: Vec<Shape<'_>> = params.iter().map(own).collect();
                    holds(self.each(args, &params), "an argument of a function value")?;
                    holds(
                        own(result).goes_to(ty, self.place()),
                        "the result of a function value",
                    )
                }
                Seen::Typed(Type::Base { .. }) | Seen::Unbound | Seen::Literal(_) => {
                    Err("a value that is called")
                }
            },
            Rhs::Op {
                cap,
                capability,
                capability_path,
                op,
                args,
                ..
            } => {
                let bound = match self.cap(cap) {
                    Cap::Unknown => true,
                    Cap::Named(name) => name == capability_path.name,
                    Cap::Of(declared) => declared == key(capability_path),
                };
                let same = bound && *capability == capability_path.name;
                holds(same, "the capability of an operation")?;
                let ops = self.index.capabilities.get(&key(capability_path));
                let def = ops.and_then(|ops| ops.iter().find(|def| def.name == *op));
                let def = def.ok_or("an operation that a capability declares")?;
                holds(self.all(args, &def.params), "an argument of an operation")?;
                holds(
                    own(&def.result).goes_to(ty, self.place()),
                    "the result of an operation",
                )
            }
            Rhs::Construct { ctor, args, .. } => {
                let of = if self.known(ty) && !open(ty) {
                    Some(args_of(ty, &ctor.kind).ok_or("a constructed value")?)
                } else {
                    holds(self.known(ty), "a constructed value")?;
                    None
                };
                let fields = self.index.fields(ctor, of).ok_or("a constructor")?;
                holds(self.each(args, &fields), "a field of a constructor")
            }
            Rhs::Field {
                value,
                field,
                index,
            } => self.field(value, field, *index, ty),
            Rhs::List(items) => {
                let item = inside(Want::Type(ty), "List", 0, self.place()).ok_or("a list")?;
                let all = items.iter().all(|atom| self.gives(atom, item));
                holds(all, "an item of a list")
            }
            Rhs::Lambda { params, body, .. } => {
                let result = match ty {
                    Type::Fn {
                        params: declared,
                        result,
                        uses,
                        ..
                    } => {
                        let place = self.place();
                        let count = params.len() == declared.len();
                        let mut pairs = params.iter().zip(declared);
                        let same = pairs.all(|((_, param), ty)| own(param).has_type(ty, place));
                        holds(count && same, "a parameter of a function value")?;
                        for one in uses {
                            // The type of the function value may name another capability so.
                            let own = match self.cap(&one.cap) {
                                Cap::Named(name) => name == one.capability,
                                Cap::Of((_, name)) => name == one.capability,
                                Cap::Unknown => true,
                            };
                            if !own {
                                self.bond(&one.cap, Cap::Unknown);
                            }
                        }
                        Want::Type(result)
                    }
                    Type::Base { .. } if open(ty) && self.around.dead => Want::Any,
                    Type::Base { .. } => return Err("a function value"),
                };
                self.bind_all(params);
                self.push(task, body, result, None);
                self.around = task.around;
                Ok(())
            }
            Rhs::Checked {
                value,
                it,
                predicate,
                ctor,
                args,
                ..
            } => {
                holds(self.gives(value, Want::Type(ty)), "a checked value")?;
                let fields = self.index.fields(ctor, None).ok_or("a failure's variant")?;
                holds(self.each(args, &fields), "a field of a failure")?;
                self.bind(it, ty);
                self.around.ints = Ints::Mixed;
                self.push(task, predicate, Want::Bool, None);
                self.around = task.around;
                Ok(())
            }
            Rhs::Declassify {
                policy, via, arg, ..
            } => {
                let sides = self.index.policies.get(&key(policy));
                let (from, to) = sides.ok_or("a policy")?;
                let place = self.place();
                let runs = self.index.callees.get(&key(via));
                let runs = runs.is_some_and(|via| {
                    let [(_, param)] = via.params else {
                        return false;
                    };
                    own(from).goes_to(param, place)
                        && via
                            .result
                            .is_some_and(|result| own(result).goes_to(to, place))
                });
                holds(runs, "the function of a policy")?;
                holds(self.fits(arg, &own(from)), "the argument of a policy")?;
                holds(own(to).goes_to(ty, place), "the result of a policy")
            }
        }
    }

    /// Compares a call of a declared function with its declaration.
    fn call(&self, function: &Path, type_args: &[Type], args: &[Atom], ty: &Type) -> Checked {
        let callee = self.index.callees.get(&key(function));
        let callee = callee.ok_or("a function that is called")?;
        let subst = Subst::new(callee.type_params, Some(type_args));
        let subst = subst.ok_or("the type arguments of a call")?;
        let shapes = callee.params.iter().map(|(_, ty)| Shape::Of(ty, subst));
        let shapes: Vec<Shape<'_>> = shapes.collect();
        holds(self.each(args, &shapes), "an argument of a call")?;
        let result = match callee.result {
            None => plain(Base::Bool),
            Some(result) => scaled(function, args).unwrap_or(Shape::Of(result, subst)),
        };
        holds(result.goes_to(ty, self.place()), "the result of a call")
    }

    /// Compares the read of field `index` of the record `value`.
    fn field(&self, value: &Atom, field: &str, index: usize, ty: &Type) -> Checked {
        let what = "the record of a field";
        let (module, name, args) = match self.see(value) {
            Seen::Open => return holds(self.known(ty), "the value of a field"),
            Seen::Typed(Type::Base {
                base: Base::Named { module, name, args },
                ..
            }) => (module, name, args),
            Seen::Typed(_) | Seen::Unbound | Seen::Literal(_) => return Err(what),
        };
        if let Some(kind) = self.index.kinds.get(&(module.as_str(), name.as_str())) {
            // A record's one variant has the kind's name.
            let [record] = kind.variants else {
                return Err(what);
            };
            let subst = Subst::new(kind.params, Some(args)).filter(|_| record.name == *name);
            let subst = subst.ok_or(what)?;
            let (own, of) = record.fields.get(index).ok_or("a field")?;
            holds(own == field, "a field")?;
            let shape = Shape::Of(of, subst);
            return holds(shape.goes_to(ty, self.place()), "the value of a field");
        }
        let ctor = Ctor {
            kind: Path {
                module: module.clone(),
                name: name.clone(),
            },
            name: name.clone(),
            index: 0,
        };
        let fields = self.index.fields(&ctor, Some(args)).ok_or(what)?;
        let names = prelude_variants(name).and_then(|variants| variants.first());
        let name = names.and_then(|(_, fields)| fields.get(index));
        let named = name.is_some_and(|(name, _)| *name == field);
        let shape = fields.get(index).filter(|_| named).ok_or("a field")?;
        holds(shape.goes_to(ty, self.place()), "the value of a field")
    }

    /// The capability of `handler`, when `args` are what installing it takes.
    fn installs(&self, handler: &'e Path, args: &[Atom]) -> Option<Key<'e>> {
        let (capability, takes) = match self.index.handlers.get(&key(handler)) {
            Some((capability, params)) => (*capability, self.all(args, params)),
            // The engines provide it: `at_most`, `per` and `waiting`, each an `Int`.
            None if key(handler) == (LIMIT_MODULE, LIMITER) => {
                let int = plain(Base::Int);
                let takes = args.len() == 3 && args.iter().all(|arg| self.fits(arg, &int));
                ((LIMIT_MODULE, "Limit"), takes)
            }
            None => return None,
        };
        takes.then_some(capability)
    }

    /// Where the values compared now stand.
    fn place(&self) -> Place {
        Place {
            wide: self.around.ints != Ints::Code,
            dead: self.around.dead,
        }
    }

    /// Whether a value of a type that is not known may be bound to a name of type `ty`.
    fn known(&self, ty: &Type) -> bool {
        self.around.dead || !open(ty)
    }

    /// What is known of `atom`.
    fn see<'s>(&'s self, atom: &'s Atom) -> Seen<'s> {
        let Atom::Var(name) = atom else {
            return Seen::Literal(atom);
        };
        match self.names.get(name.as_str()) {
            None => Seen::Unbound,
            Some(Known::Open) => Seen::Open,
            Some(Known::Typed(ty)) if open(ty) => Seen::Open,
            Some(Known::Typed(ty)) => Seen::Typed(ty),
        }
    }

    /// Whether `atom` is a value of `shape`.
    fn fits(&self, atom: &Atom, shape: &Shape<'_>) -> bool {
        self.fits_at(atom, shape, self.place())
    }

    /// [`Walk::fits`], for a value that stands at `place`.
    fn fits_at(&self, atom: &Atom, shape: &Shape<'_>, place: Place) -> bool {
        match self.see(atom) {
            Seen::Open => place.dead || !shape.is_open(),
            Seen::Unbound => false,
            Seen::Typed(ty) => shape.has_type(ty, place),
            Seen::Literal(atom) => shape.has_literal(atom, place),
        }
    }

    /// Whether `atoms` are values of `shapes`, one for one.
    fn each(&self, atoms: &[Atom], shapes: &[Shape<'_>]) -> bool {
        self.each_at(atoms, shapes, self.place())
    }

    /// [`Walk::each`], for values that stand at `place`.
    fn each_at(&self, atoms: &[Atom], shapes: &[Shape<'_>], place: Place) -> bool {
        let mut pairs = atoms.iter().zip(shapes);
        atoms.len() == shapes.len() && pairs.all(|(atom, shape)| self.fits_at(atom, shape, place))
    }

    /// Whether `atoms` are values of the types of `names`, one for one.
    fn all(&self, atoms: &[Atom], names: &[(Name, Type)]) -> bool {
        let mut pairs = atoms.iter().zip(names);
        atoms.len() == names.len() && pairs.all(|(atom, (_, ty))| self.gives(atom, Want::Type(ty)))
    }

    /// Whether the value of `atom` is what `want` says.
    fn gives(&self, atom: &Atom, want: Want<'_>) -> bool {
        match want {
            Want::Any => !matches!(self.see(atom), Seen::Unbound),
            Want::Type(ty) => self.fits(atom, &own(ty)),
            Want::Unit => self.fits(atom, &plain(Base::Unit)),
            Want::Bool => self.fits(atom, &plain(Base::Bool)),
            Want::State(names) => match self.see(atom) {
                Seen::Open => true,
                Seen::Typed(Type::Base {
                    base: Base::Tuple(types),
                    ..
                }) => {
                    let mut pairs = types.iter().zip(names);
                    let place = self.place();
                    types.len() == names.len()
                        && pairs.all(|(ty, (_, binder))| own(ty).goes_to(binder, place))
                }
                Seen::Typed(_) | Seen::Unbound | Seen::Literal(_) => false,
            },
        }
    }
}

/// `ty`, with no declaration's type parameters in it.
fn own(ty: &Type) -> Shape<'_> {
    Shape::Of(ty, Subst::NONE)
}

/// The type arguments of `ty`, when it is a type of `kind`.
fn args_of<'t>(ty: &'t Type, kind: &Path) -> Option<&'t [Type]> {
    match ty {
        Type::Base {
            base: Base::Named { module, name, args },
            ..
        } if *module == kind.module && *name == kind.name => Some(args),
        Type::Base { .. } | Type::Fn { .. } => None,
    }
}

/// The result of the prelude's `parse_decimal(t, scale: s)` and `as_decimal(j, scale: s)`, whose
/// scale is their literal argument (`spec/29 §16`), not the one of their declaration. `None` for
/// any other function; a scale that is no literal of one gives a type that no value has.
fn scaled<'t>(function: &Path, args: &[Atom]) -> Option<Shape<'t>> {
    let parses = match key(function) {
        (PRELUDE_MODULE, "parse_decimal") => true,
        (PRELUDE_MODULE, "as_decimal") => false,
        _ => return None,
    };
    let scale = match args.get(1) {
        Some(Atom::Int(digits)) => digits.parse().ok(),
        _ => None,
    };
    let decimal = plain(Base::Decimal(scale.unwrap_or(u8::MAX)));
    Some(if parses {
        decimal
    } else {
        shape::option(decimal)
    })
}

/// What item `index` of a tuple of `count` items must be, when `want` is such a tuple.
fn component(want: Want<'_>, index: usize, count: usize, place: Place) -> Option<Want<'_>> {
    match want {
        Want::Any => Some(Want::Any),
        Want::Type(ty) if open(ty) && place.dead => Some(Want::Any),
        Want::Type(Type::Base {
            base: Base::Tuple(types),
            ..
        }) if types.len() == count => types.get(index).map(Want::Type),
        Want::State(names) if names.len() == count => {
            names.get(index).map(|(_, ty)| Want::Type(ty))
        }
        Want::Type(_) | Want::State(_) | Want::Unit | Want::Bool => None,
    }
}

/// Type argument `index` of the prelude's `kind`, when `want` is one of its types.
fn inside<'e>(want: Want<'e>, kind: &str, index: usize, place: Place) -> Option<Want<'e>> {
    match want {
        Want::Any => Some(Want::Any),
        Want::Type(ty) if open(ty) && place.dead => Some(Want::Any),
        Want::Type(Type::Base {
            base: Base::Named { module, name, args },
            ..
        }) if module == PRELUDE_MODULE && name == kind => args.get(index).map(Want::Type),
        Want::Type(_) | Want::State(_) | Want::Unit | Want::Bool => None,
    }
}

/// Whether `want` takes the tuple of the values of `state`.
fn is_state(state: &[(Name, Type)], want: Want<'_>, place: Place) -> bool {
    match want {
        Want::Any => true,
        Want::Type(ty) => match ty {
            Type::Base {
                base: Base::Tuple(types),
                ..
            } => {
                let mut pairs = state.iter().zip(types);
                state.len() == types.len() && pairs.all(|((_, a), b)| own(a).goes_to(b, place))
            }
            Type::Base { .. } | Type::Fn { .. } => open(ty) && place.dead,
        },
        Want::State(names) => {
            let mut pairs = state.iter().zip(names);
            state.len() == names.len() && pairs.all(|((_, a), (_, b))| own(a).goes_to(b, place))
        }
        Want::Unit | Want::Bool => false,
    }
}

#[cfg(test)]
mod tests;
