//! Obligation generation (`spec/12 §3`): a walk over Core IR that keeps the path context Π,
//! and builds the query of each obligation (`spec/12 §4`).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

use sha2::{Digest, Sha256};
use una_core::flow::Variance;
use una_core::{
    Atom, Base, BinOp, BitSetOp, Bound, CapOp, Clause, Ctor, DataVariant, DecimalOp, Decl, Expr,
    FixedOp, FloatOp, Fun, HashMapOp, HashSetOp, IntType, LoopSource, MapOp, Name, OnStop, Path,
    PreludeField, Prim, PriorityOp, Profile, Program, Refinement, Rhs, SeqOp, SetOp, ShapeFun,
    Source, Term, TermArm, Type, Use, print_term_with,
};
use una_diag::ObligationKind;
use una_syntax::{Interner, KeywordSet, SourceDb, Span, TokenKind, lex_in};

use crate::kept::{Flow, Kept, Obligations};
use crate::run::Problem;
use crate::scopes::Facts;
use crate::smt::{
    ARRAY, Combine, Const, ConstRole, Definition, F, FLOAT32, FLOAT64, Fun as SmtFun, FunRole,
    HASHED, LIST, LU, MAP, MATRIX, Query, REPLY_RIGHT, Sort, TENSOR, TEXT, UNIT, kind_sort,
    path_selector,
};
use crate::written::shown as written_text;

mod flows;
mod forms;

use flows::states_refinement;
use forms::{Arguments, Edges, Enters, Made, Order, Part, RhsFlows};

/// How the source text of an obligation's goal and hypotheses is normalized: by the edition of
/// the package, whose canonical form decides the layout of that text (`spec/12 §8`, ADR 0125,
/// amendment of 2026-10-25).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceLayout {
    /// Editions 0.1 to 0.3, whose canonical form keeps each logical line without comments on
    /// one line: the goal's white space collapses to single spaces, and the hypotheses are
    /// shown as written, exactly as before soft wrapping.
    #[default]
    Joined,
    /// Edition 0.4, whose canonical form wraps long lines: [`unwrap_layout`] normalizes the
    /// goal and each hypothesis, so wrapping a line changes neither an obligation's id nor its
    /// shown text.
    Wrapped,
}

/// A proof obligation of `spec/12 §3`, with its query.
#[derive(Clone, Debug)]
pub struct Obligation {
    /// The stable id, `ob-` and 12 hex digits (`spec/12 §8`).
    pub id: String,
    /// The kind.
    pub kind: ObligationKind,
    /// The module path.
    pub module: String,
    /// The enclosing declaration, qualified.
    pub declaration: String,
    /// The goal, as text.
    pub goal: String,
    /// The site of the obligation, or the clause of a return obligation.
    pub source: Span,
    /// The declaring clause, and what it is.
    pub related: Option<(Span, &'static str)>,
    /// For a return obligation, the returned expression of each path, in the order of the
    /// query's path selectors.
    pub paths: Vec<Span>,
    /// The hypotheses of the path context, as text.
    pub hypotheses: Vec<String>,
    /// The query: `Π ∧ ¬goal`.
    pub(crate) query: Query,
    /// The terms whose values a counterexample shows.
    pub(crate) shown: Vec<Shown>,
    /// Where the obligation arises, which decides its repairs (`spec/13 §3`).
    pub site: Site,
    /// The source names of the values that a loop made fresh and that the counterexample
    /// shows, with what each one holds (ADR 0071 D3): a refutation is then unknown.
    pub(crate) forgotten: Vec<(String, Collection)>,
    /// The equalities that put the enclosing loops at their first iteration, for the second
    /// query of a refutation that sets loop-fresh values (ADR 0071 D3).
    pub(crate) entry: Vec<F>,
    /// The divisions by a value that is not a literal that each path evaluates before the
    /// obligation, in the order of `paths` (one entry for an obligation at one site): the
    /// divisor and the division. A model that sets one of them to zero is no run (ADR 0054,
    /// amendment of 2026-10-08).
    pub(crate) divisions: Vec<Vec<(F, Span)>>,
    /// For a `contract_lock` whose locked condition is outside the encoding, that condition:
    /// the obligation is then unknown at the lock, never proven by the missing goal (#638).
    /// The checker rejects such a lock as U7002 first, so the conformance suite and the
    /// corpus cross-check fail on any obligation that sets it: it means the checker admitted
    /// a condition that the encoding does not cover.
    pub unencodable: Option<String>,
    /// The full query of an obligation whose query is the cone of `spec/29 §8` with an `F64`
    /// hypothesis dropped, when a refutation of the cone query is not final: the refutation is
    /// then decided by this one (ADR 0114 rule 8.3, "Order").
    pub(crate) full: Option<Query>,
    /// The paths of the joins that tie a shown term (`Shown::joins`), each a formula of the
    /// query whose value the model gives (#3088).
    pub(crate) join_paths: Vec<F>,
}

impl Obligation {
    /// The SHA-256, in hex, of the obligation's query as SMT-LIB text, and of its full query
    /// when it has one, without the lock's options: what a guarantee snapshot records of a
    /// proof (`spec/33 §2.2` rule 5). Two obligations of one goal whose digests differ were
    /// proven in different contexts. Linear in the size of the queries.
    pub fn query_digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.query.text_with(&[]).as_bytes());
        if let Some(full) = &self.full {
            hasher.update(b"\0");
            hasher.update(full.text_with(&[]).as_bytes());
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

/// What a binding that a loop updates holds, for the reason of an obligation the loop leaves
/// unknown: a loop keeps a list's length when it only `set`s its elements (ADR 0071 D2), and
/// keeps nothing else of a map or another value (#404).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Collection {
    /// A list.
    List,
    /// A map.
    Map,
    /// Any other value.
    Other,
}

impl Collection {
    /// What `ty` holds.
    fn of(ty: &Type) -> Collection {
        match ty {
            Type::Base {
                base: Base::Named { module, name, .. },
                ..
            } if is_prelude(module) && name == "List" => Collection::List,
            Type::Base {
                base: Base::Named { module, name, .. },
                ..
            } if is_prelude(module) && name == "Map" => Collection::Map,
            _ => Collection::Other,
        }
    }
}

/// Where an obligation arises: what decides which repair candidates of `spec/13 §3` apply
/// ("when applicable", R-021).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// The declaration that encloses the obligation.
    pub within: Within,
    /// The parameter of the enclosing function that the value is, when the goal's only free
    /// binder is that parameter.
    pub parameter: Option<String>,
    /// Whether the goal has free binders, all of them parameters of the enclosing function,
    /// so that a `requires` clause can state it.
    pub over_parameters: bool,
    /// Whether the goal has no free binder: no type, `requires` or guard can make it hold.
    pub ground: bool,
    /// For an obligation of a function value flowing into a function type, or of a lambda's
    /// result, its only repair (ADR 0037 rule 6).
    pub flow: Option<String>,
    /// Whether it is one of a function type's: a refinement of a parameter or of the result,
    /// which [`una_core::flow::Kinds::function_types_owed`] counts.
    pub function_type: bool,
    /// For a precondition of a named function passed as a function value, the function's
    /// name: the function type it flows into has no precondition (issue #76).
    pub function_value: Option<String>,
    /// For an `overflow` obligation, a guard that is valid code and states its goal: the
    /// operand's range for a conversion, the operation on `Int` for a fixed-width type, and
    /// the operation with its operands as written for `Int` (`spec/18 §3`).
    pub guard: Option<String>,
    /// Whether the obligation is an `overflow` one on `Int` in a `systems` package, whose
    /// repairs are those of ADR 0109 rule 3: a guard, a refinement of the operands, a
    /// fixed-width type, or the wrapping or saturating methods of one.
    pub int: bool,
    /// Whether the obligation is an `overflow` one on the coefficient of a decimal in a
    /// `systems` package, whose repairs are a guard and a refinement of the operands (ADR 0120
    /// rule 19).
    pub decimal: bool,
    /// For an `overflow` obligation over the result of a prelude call that states no bound on
    /// it, as `sum`'s, the callee: a refutation sets that result freely, so it is no run, and
    /// the obligation is unknown (ADR 0109 rule 3).
    pub unbounded: Option<String>,
    /// For an obligation unknown by construction, its reason: no query is sent. The `overflow`
    /// obligation of `abs` or `sum` used as a function value in a `systems` package is one,
    /// since their operands have no bounds at that use (ADR 0109 rule 3).
    pub unknown: Option<String>,
    /// For an `effect_condition` obligation, the conditioned operation and where it is
    /// charged, which decide its message and repairs (ADR 0092 rules 3 and 5).
    pub effect: Option<Effect>,
}

/// The conditioned operation of an `effect_condition` obligation (ADR 0092 rule 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effect {
    /// The operation through the caller's binding, as `@catalog.journal`.
    pub operation: String,
    /// The caller's condition on it, as written.
    pub condition: String,
    /// Where the obligation is charged.
    pub at: EffectAt,
    /// At a call or a `with`, the edit that writes the condition on the callee or handler:
    /// its range and replacement, kept when condition (f) holds (ADR 0092, amendment of
    /// 2026-10-14). At a lock, the edit that restores the locked condition in the header, kept
    /// when condition (c) holds (amendment of 2026-10-15). The report applies (h), or (e).
    pub edit: Option<(Span, String)>,
}

/// Where an `effect_condition` obligation is charged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EffectAt {
    /// The operation itself.
    Operation,
    /// A call of the named function, which receives the binding.
    Call(String),
    /// A `with` that installs the named handler, which uses the binding.
    With(String),
    /// A call of a function value, whose type has no conditions.
    Value,
    /// A `contract_lock` obligation: the header of the named function against its lock in
    /// `una.toml` (ADR 0092 rule 8, as amended), and whether the header lists the operation
    /// once.
    Lock {
        /// The function.
        function: String,
        /// Whether its header lists the operation once in the binding.
        once: bool,
    },
}

/// The kind of declaration that encloses an obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    /// A function, public or not.
    Function {
        /// Whether it is `pub`.
        public: bool,
    },
    /// An example.
    Example,
    /// No declaration: the host's call of `main`, which has no caller in the program.
    HostCall,
    /// An operation of a handler, or the body of an opaque predicate.
    Other,
}

/// A term that a counterexample shows, by source name.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    pub(crate) name: String,
    pub(crate) term: F,
    pub(crate) show: Show,
    /// The label of its declared type, deeply, joined with its owner's for a field or a
    /// length (ADR 0078).
    pub(crate) label: una_core::Label,
    /// For a field of a variant of a sum, or a term below one: each owner's tag and the
    /// variant it must name. A field function of a variant the owner does not hold is
    /// unconstrained, so such a term shows only when the model's tags name its variants
    /// (#2582).
    pub(crate) guards: Vec<(F, usize)>,
    /// For a term of a binder that only some paths of a return obligation bind: the numbers
    /// of those paths, from 0. The binder is unconstrained on the others, so it shows only
    /// when the model takes one of them (#3075). Empty: it shows on every path.
    pub(crate) paths: Vec<usize>,
    /// For a term of a binder that only some paths of a join bind (a branch that is not in
    /// tail position, or a task of `together`): for each join that ties it, the indices into
    /// the obligation's `join_paths` of the paths that bind it. The join asserts its paths
    /// only as a disjunction, so the binder is unconstrained unless the model makes one of
    /// those paths true; it shows only when the model does, at every join (#3088). Empty: no
    /// join ties it.
    pub(crate) joins: Vec<Vec<usize>>,
}

/// How a value shows.
#[derive(Clone, Debug)]
pub(crate) enum Show {
    /// An `Int` or a `Bool`, as the solver writes it.
    Value,
    /// A `Decimal[s]`, its coefficient written with s digits after the point (ADR 0120).
    Decimal(u8),
    /// A value of a sum, by the variant its tag names.
    Variant { tag: F, names: Vec<String> },
    /// Another value, as `<Kind>#<n>`.
    Opaque(String),
}

/// The obligations of `program`, in the order of `spec/12 §5`: file, start offset, kind, with
/// the source text of their goals and hypotheses normalized by `layout`, the edition's.
///
/// # Errors
///
/// [`Problem::UnresolvedKind`] when Core IR names a kind that no declaration has: a lookup
/// that finds nothing would drop a fact or skip a check, so generation fails closed (#407).
/// [`Problem::UnresolvedCallee`] when a call or a handler names a function, an operation or a
/// policy that no declaration has.
pub fn obligations(
    program: &Program,
    sources: &SourceDb,
    layout: SourceLayout,
) -> Result<Vec<Obligation>, Problem> {
    generated(program, sources, layout).map(|generated| generated.obligations)
}

/// What [`generated`] gives.
#[derive(Clone, Debug)]
pub struct Generated<'p> {
    /// The obligations, as [`obligations`] gives them.
    pub obligations: Vec<Obligation>,
    /// The bindings whose value no path completes, as `const y = if c then fail A else fail B`.
    unreached: Vec<Unreached<'p>>,
    constant_values: std::rc::Rc<[Span]>,
}

/// A binding whose value no path completes: nothing after it is reached, so nothing in it has
/// an obligation (#274).
#[derive(Clone, Copy, Debug)]
struct Unreached<'p> {
    /// The bound value, when its binder's refinement would have an obligation at it.
    written: Option<Span>,
    /// What comes after it.
    rest: &'p Expr,
}

impl Generated<'_> {
    /// The places in the source where no obligation is generated since they are never reached:
    /// one of any kind inside a span with no kind, and only one of that kind that starts where
    /// a span with a kind does. Linear in the code that is never reached.
    pub fn unreached(&self) -> Vec<(Option<ObligationKind>, Span)> {
        let mut out = Vec::new();
        for one in &self.unreached {
            out.extend(one.written.map(|at| (Some(ObligationKind::Refinement), at)));
            una_core::depth::spans(one.rest, &mut |span| {
                // The value of a module constant has its own check, wherever it is read.
                if !inside_constant_value(&self.constant_values, span) {
                    out.push((None, span));
                }
            });
        }
        out
    }
}

/// [`obligations`], with the places that have none since nothing reaches them.
///
/// # Errors
///
/// As [`obligations`].
pub fn generated<'p>(
    program: &'p Program,
    sources: &SourceDb,
    layout: SourceLayout,
) -> Result<Generated<'p>, Problem> {
    // A hook that cannot stop: `Infallible` proves that generation ends with its result.
    match generated_while(program, sources, layout, &mut || Ok::<(), Infallible>(())) {
        Ok(generated) => generated,
        Err(never) => match never {},
    }
}

/// [`obligations`], stopped as [`generated_while`] is.
pub fn obligations_while<E>(
    program: &Program,
    sources: &SourceDb,
    layout: SourceLayout,
    going: &mut dyn FnMut() -> Result<(), E>,
) -> Result<Result<Vec<Obligation>, Problem>, E> {
    let generated = generated_while(program, sources, layout, going)?;
    Ok(generated.map(|generated| generated.obligations))
}

/// [`generated`], which calls `going` before each declaration, each operation of a handler,
/// each module constant, each test and the host's call of `main`, and ends with its error: a
/// generation that is stopped gives no obligation at all, so a part of them is never taken for
/// the whole.
pub fn generated_while<'p, E>(
    program: &'p Program,
    sources: &SourceDb,
    layout: SourceLayout,
    going: &mut dyn FnMut() -> Result<(), E>,
) -> Result<Result<Generated<'p>, Problem>, E> {
    let index = Index::new(program);
    let mut all = Vec::new();
    let mut unreached = Vec::new();
    let mut spans: Vec<Span> = program
        .modules
        .iter()
        .flat_map(|module| module.constants.iter().map(|check| check.span))
        .collect();
    spans.sort_by_key(|s| (s.file, s.start, s.end));
    let constant_values: std::rc::Rc<[Span]> = std::rc::Rc::from(spans);
    for module in &program.modules {
        for decl in &module.decls {
            going()?;
            let mut walker = Walker::new(&index, sources, &module.path, layout);
            walker.constant_values = constant_values.clone();
            match decl {
                Decl::Fun(fun) => walker.function(fun),
                Decl::Handler {
                    name,
                    params,
                    capability_path,
                    ops,
                    uses,
                    ..
                } => {
                    for op in ops {
                        going()?;
                        walker.declaration = format!("{}.{name}.{}", module.path, op.name);
                        walker.lambdas.clear();
                        // Each operation's definitions are its own (ADR 0114 rule 8.3).
                        walker.let_defs.clear();
                        // And its binders: a name of another operation's join is not one of
                        // its own (#3088).
                        walker.join_paths.clear();
                        walker.join_binders.clear();
                        walker.handler_op(params, uses, capability_path, op);
                    }
                }
                Decl::Pred {
                    name,
                    reflect: false,
                    params,
                    body,
                    ..
                } => {
                    walker.declaration = format!("{}.{name}", module.path);
                    walker.lambdas.clear();
                    walker.opaque(params, body);
                }
                _ => {}
            }
            all.extend(walker.obligations);
            unreached.extend(walker.unreached);
        }
        // ADR 0126 rule 7: the obligations of each module constant's declared type, at its
        // value, with no hypothesis: the value is closed.
        for check in &module.constants {
            going()?;
            let mut walker = Walker::new(&index, sources, &module.path, layout);
            walker.constant_values = constant_values.clone();
            walker.in_constant = true;
            walker.declaration = format!("{}.{}", module.path, check.name);
            walker.lambdas.clear();
            let mut leaves = Vec::new();
            walker.walk(&check.body, &Ctx::default(), &mut leaves);
            all.extend(walker.obligations);
            unreached.extend(walker.unreached);
        }
        for example in &module.examples {
            going()?;
            let mut walker = Walker::new(&index, sources, &module.path, layout);
            walker.constant_values = constant_values.clone();
            // ADR 0105: a test is named with the keyword its edition writes, `test` from
            // edition `0.3` and `example` before (`spec/13 §2`).
            walker.declaration = format!(
                "{}.{} {}",
                module.path,
                module.test_keyword.as_str(),
                una_core::quote(&example.name)
            );
            walker.within = Within::Example;
            let mut leaves = Vec::new();
            walker.walk(&example.body, &Ctx::default(), &mut leaves);
            // `spec/08 §2` rule 4: `expect` lines are verified too, with `result` the value of
            // one of the `do` line's paths. It has the type of the `do` line, whatever path
            // gives it, so each path is proved to have that type, as a function's returns are
            // proved to have its declared result's (ADR 0103 rule 3).
            let checks: Vec<_> = example
                .expectations
                .iter()
                .filter_map(|expectation| match expectation {
                    una_core::Expectation::Holds { result, check, .. } => Some((result, check)),
                    una_core::Expectation::Fails { .. }
                    | una_core::Expectation::Performed { .. } => None,
                })
                .collect();
            if !checks.is_empty() {
                walker.returned_functions(&Ctx::default(), &leaves, &example.result, None, false);
            }
            for (result, check) in checks {
                let mut ctx = Ctx::default();
                let join_binders = walker.join_binders.clone();
                std::rc::Rc::make_mut(&mut ctx.types)
                    .insert(result.clone(), example.result.clone());
                // With no path, the `do` line never returns: `result` is any value.
                if !leaves.is_empty() {
                    let x = own(&ctx, result);
                    let paths: Vec<F> =
                        leaves.iter().map(|leaf| walker.path(leaf, 0, &x)).collect();
                    // A binder of some of the paths is tied to them (#3088), for this
                    // expectation only: the next one joins the paths under its own `result`.
                    walker.tie_join(&ctx, &paths);
                    ctx.define(F::or(paths));
                }
                let mut discarded = Vec::new();
                walker.walk(check, &ctx, &mut discarded);
                walker.join_binders = join_binders;
            }
            all.extend(walker.obligations);
            unreached.extend(walker.unreached);
        }
    }
    // `spec/12 §3`: the host calls `main` before any code of the program runs, so nothing but
    // the call itself could prove its preconditions, which its body assumes. Each is proven at
    // its clause, with no hypothesis.
    if let Some((module, main)) = program.host_main() {
        going()?;
        let mut walker = Walker::new(&index, sources, &module.path, layout);
        walker.constant_values = constant_values.clone();
        walker.host_call(main);
        all.extend(walker.obligations);
    }
    if let Some((module, name)) = index.unresolved().into_iter().next() {
        return Ok(Err(Problem::UnresolvedKind { module, name }));
    }
    if let Some((owner, variant, index)) = index.untyped.take().into_iter().next() {
        return Ok(Err(Problem::UntypedField {
            owner,
            variant,
            index,
        }));
    }
    if let Some((name, what)) = index.uncalled.borrow().iter().next() {
        return Ok(Err(Problem::UnresolvedCallee {
            name: name.clone(),
            what,
        }));
    }
    if let Some(declaration) = index.unanswered.borrow().iter().next() {
        return Ok(Err(Problem::Unanswered {
            declaration: declaration.clone(),
        }));
    }
    all.sort_by_key(|o| (o.source.file, o.source.start, o.kind));
    Ok(Ok(Generated {
        obligations: all,
        unreached,
        constant_values,
    }))
}

/// Whether `span` lies inside one of `values`, the sorted spans of the values of module
/// constants, which do not overlap.
fn inside_constant_value(values: &[Span], span: Span) -> bool {
    let at = values.partition_point(|s| (s.file, s.start) <= (span.file, span.start));
    at.checked_sub(1)
        .and_then(|i| values.get(i))
        .is_some_and(|s| s.file == span.file && s.start <= span.start && span.end <= s.end)
}

/// For each `ensures` clause of a public function, a query without any hypothesis, its
/// parameters and `result` unconstrained: a clause the solver proves this way is trivial, a
/// missing contract (`spec/13 §6`). Their text is normalized by `layout`, the edition's.
pub fn trivial_ensures(
    program: &Program,
    sources: &SourceDb,
    layout: SourceLayout,
) -> Vec<Obligation> {
    let index = Index::new(program);
    let mut all = Vec::new();
    for module in &program.modules {
        for decl in &module.decls {
            let Decl::Fun(fun) = decl else {
                continue;
            };
            if !fun.public || fun.ensures.is_empty() {
                continue;
            }
            let mut walker = Walker::new(&index, sources, &module.path, layout);
            walker.declaration = format!("{}.{}", module.path, fun.name);
            walker.lambdas.clear();
            let mut ctx = Ctx::default();
            for (name, ty) in &fun.params {
                std::rc::Rc::make_mut(&mut ctx.types).insert(name.clone(), ty.clone());
            }
            std::rc::Rc::make_mut(&mut ctx.types).insert("result".to_owned(), fun.result.clone());
            let result = own(&ctx, "result");
            for clause in &fun.ensures {
                let goal = {
                    let vars = |name: &str| Some(own(&ctx, name));
                    let env = Env {
                        vars: &vars,
                        it: None,
                        result: Some(result.clone()),
                    };
                    walker.term(&clause.term, &env)
                };
                walker.site(
                    ObligationKind::Postcondition,
                    &ctx,
                    goal.map(|g| g.f),
                    clause.text.clone(),
                    clause.span.unwrap_or(fun.span),
                    None,
                );
            }
            all.extend(walker.obligations);
        }
    }
    all
}

// ----- declarations -----

/// The contract of a callee: a function of the package or of the standard library.
struct Contract<'p> {
    /// The type parameters of a generic callee.
    type_params: &'p [String],
    params: &'p [(Name, Type)],
    result: &'p Type,
    requires: &'p [Clause],
    ensures: &'p [Clause],
    /// The error kind of a function that can fail.
    fails: Option<&'p str>,
    /// The result at the callee's type arguments, for the text of a repair; the result
    /// itself when the callee is not generic.
    instantiated_result: Option<&'p Type>,
}

/// A predicate: its parameters, and the definition of a reflect one.
type Predicate<'p> = (&'p [(Name, Type)], Option<&'p Term>);

/// A kind's variants, with its type parameters.
struct Kind<'p> {
    params: &'p [String],
    variants: &'p [DataVariant],
    record: bool,
}

/// The declarations of a program that obligations refer to.
pub(crate) struct Index<'p> {
    contracts: BTreeMap<(&'p str, &'p str), Contract<'p>>,
    predicates: BTreeMap<(&'p str, &'p str), Predicate<'p>>,
    /// Capabilities by qualified identity (`spec/10 §11` rule 8), the host ones included.
    capabilities: BTreeMap<(&'p str, &'p str), &'p [CapOp]>,
    handlers: BTreeMap<(&'p str, &'p str), &'p [(Name, Type)]>,
    /// The `uses` of each function and handler, with the conditions on their operations
    /// (ADR 0092).
    uses: BTreeMap<(&'p str, &'p str), &'p [Use]>,
    /// The `uses of` parameters of each function (ADR 0062).
    uses_of: BTreeMap<(&'p str, &'p str), &'p [Name]>,
    /// The functions of the standard library, native and without `uses` of their own: a
    /// parameter of function type is the only way their calls perform effects.
    library: BTreeSet<(&'p str, &'p str)>,
    kinds: BTreeMap<(&'p str, &'p str), Kind<'p>>,
    /// The program's kinds for the variance of refined flows (ADR 0103 rule 4), shared with
    /// the type checker's pending sites.
    flow_kinds: una_core::flow::Kinds<'p>,
    policies: BTreeMap<(&'p str, &'p str), (&'p Type, &'p Type)>,
    /// The `to` type of each policy, by its `via` function.
    vias: BTreeMap<(&'p str, &'p str), Vec<&'p Type>>,
    /// The kinds looked up that resolve to nothing (#407): [`obligations`] stops on them.
    unresolved: RefCell<BTreeSet<(String, String)>>,
    /// The fields that Core IR gives a value, reads or binds and whose type was not found: the
    /// type of the owner, the variant and the field's index. [`obligations`] stops on them.
    untyped: RefCell<BTreeSet<(String, usize, usize)>>,
    /// The declarations where a form and the answers for its values disagree, a defect of the
    /// verifier ([`Walker::unanswered`]).
    unanswered: RefCell<BTreeSet<String>>,
    /// The functions, operations and policies that a call or a handler names and no declaration
    /// has, with what each is: nothing says what it proves. [`obligations`] stops on them.
    uncalled: RefCell<BTreeSet<(String, &'static str)>>,
    /// The edits of callees' conditions, by site, caller's binding and operation (ADR 0092,
    /// amendment of 2026-10-14).
    condition_edits: BTreeMap<(Span, &'p str, &'p str), &'p una_core::ConditionEdit>,
    /// The root package's profile, as the program records it: in `systems`, `Int` arithmetic
    /// has `overflow` obligations (ADR 0109 rules 3 and 6).
    profile: Profile,
    /// The profile of each module of a dependency, by its path, when its package's differs
    /// from the root's (ADR 0122 rule 50): its obligations are generated under it.
    module_profiles: BTreeMap<&'p str, Profile>,
    /// The joins whose function-type flows sit at each completing branch (ADR 0103, amendment
    /// of 2026-12-20, item 1), by span: [`Program::branch_joins`].
    branch_joins: &'p BTreeSet<Span>,
    /// The modules, by path, whose joins flow as a whole too, those of editions `0.1` and `0.2`
    /// ([`una_core::Module::whole_joins`]).
    whole_joins: BTreeSet<&'p str>,
    /// Whether a map's update keeps its other keys, in edition `0.4` (ADR 0069, amendment of
    /// 2026-10-19; ADR 0119 V3).
    map_frames: bool,
}

/// Whether `module` is the prelude's (`spec/14 §1`). The prelude is identified by its module
/// path, which no module of a package that reaches the verifier can have: a user module path
/// whose first segment is `prelude` is U1009 at tier 0 (ADR 0038 D7), and tier 1 runs only
/// when tier 0 reports nothing. D-135: the reserved path is the
/// prelude's identity, rather than a new Core IR path that no source can spell, and a kind the
/// package declares is never taken for a prelude kind ([`Index::prelude_kind`]).
fn is_prelude(module: &str) -> bool {
    module == una_core::PRELUDE_MODULE
}

/// How deep [`Walker::fields_equal`] looks into nested records before it compares a nested
/// record by `==`, whose own instance then needs the pair in the query (#3036). Records nest
/// records only finitely (`spec/03 §2` rule 5), so the bound only caps the size of a fact.
const MAX_RECORD_NESTING: usize = 8;

/// The prefix of the sorts of `Stack[T]`, `i!Stack_<T>` (ADR 0119 V1).
const STACK: &str = "i!Stack_";

/// The prefix of the sorts of `Queue[T]`, `i!Queue_<T>` (ADR 0119 V1).
const QUEUE: &str = "i!Queue_";

/// The sort of `BitSet`, `i!BitSet` (ADR 0119 V1): it has no type argument.
const BITSET: &str = "i!BitSet";

/// The prefix of the sorts of `Set[T]`, `i!Set_<T>` (ADR 0119 V1).
const SET: &str = "i!Set_";

/// The prefix of the sorts of `HashMap[K, V]`, `i!HashMap_<K>_<V>` (ADR 0119 V1).
const HASH_MAP: &str = "i!HashMap_";

/// The prefix of the sorts of `HashSet[T]`, `i!HashSet_<T>` (ADR 0119 V1).
const HASH_SET: &str = "i!HashSet_";

/// Whether `sort` is the sort of a collection with a membership `i!has!<Sort>`: a map, and a
/// `Set`, a `HashSet`, a `HashMap` or a `BitSet` (ADR 0119 V1).
fn has_membership(sort: &str) -> bool {
    sort.starts_with(MAP)
        || sort.starts_with(SET)
        || sort.starts_with(HASH_SET)
        || sort.starts_with(HASH_MAP)
        || sort == BITSET
}

/// Whether the members of a collection of `sort` are items, written `has(item:)`, rather than
/// keys, written `has(key:)`: a `Set`, a `HashSet` and a `BitSet` (`spec/28`).
fn has_items(sort: &str) -> bool {
    sort.starts_with(SET) || sort.starts_with(HASH_SET) || sort == BITSET
}

/// `Option[T]` of the prelude.
fn option_type(item: Type) -> Type {
    Type::Base {
        base: Base::Named {
            module: una_core::PRELUDE_MODULE.to_owned(),
            name: "Option".to_owned(),
            args: vec![item],
        },
        refinements: Vec::new(),
        label: una_core::Label::public(),
    }
}

/// The item type of a `Set[T]`, a `HashSet[T]` or a `BitSet` (`Int`) of `std.collections`,
/// or the key type of a `HashMap[K, V]`, refinements included; `None` for any other type.
fn member_type(ty: &Type) -> Option<Type> {
    match ty {
        Type::Base {
            base: Base::Named { module, name, args },
            ..
        } if module == una_core::COLLECTIONS_MODULE => match (name.as_str(), args.as_slice()) {
            ("Set" | "HashSet", [item]) | ("HashMap", [item, _]) => Some(item.clone()),
            ("BitSet", []) => Some(base_type(Base::Int)),
            _ => None,
        },
        _ => None,
    }
}

/// The element type of a `Stack[T]` or a `Queue[T]` of `std.collections`, refinements
/// included; `None` for any other type.
fn seq_element(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Base {
            base: Base::Named { module, name, args },
            ..
        } if module == una_core::COLLECTIONS_MODULE
            && (name == "Stack" || name == "Queue")
            && args.len() == 1 =>
        {
            args.first()
        }
        _ => None,
    }
}

/// The prefix of the sorts of `PriorityQueue[T, P]`, `i!PriorityQueue_<T>_<P>` (ADR 0119 V1).
const PRIORITY_QUEUE: &str = "i!PriorityQueue_";

/// The item and priority types of a `PriorityQueue[T, P]` of `std.collections`, refinements
/// included; `None` for any other type.
fn priority_positions(ty: &Type) -> Option<(&Type, &Type)> {
    match ty {
        Type::Base {
            base: Base::Named { module, name, args },
            ..
        } if module == una_core::COLLECTIONS_MODULE && name == "PriorityQueue" => {
            match args.as_slice() {
                [item, priority] => Some((item, priority)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether (`module`, `name`) is a collection type of `std.collections` (ADR 0119), which Core
/// does not declare: its sort is the encoder's, as a list's is (V1).
fn is_collection(module: &str, name: &str) -> bool {
    module == una_core::COLLECTIONS_MODULE && una_core::Coll::from_name(name).is_some()
}

impl<'p> Index<'p> {
    /// The profile the obligations of module `module` are generated under: its package's,
    /// a dependency's own or the root's (ADR 0122 rule 50). O(log modules).
    fn profile_of(&self, module: &str) -> Profile {
        self.module_profiles
            .get(module)
            .copied()
            .unwrap_or(self.profile)
    }

    fn new(program: &'p Program) -> Index<'p> {
        let mut index = Index {
            contracts: BTreeMap::new(),
            predicates: BTreeMap::new(),
            capabilities: BTreeMap::new(),
            handlers: BTreeMap::new(),
            uses: BTreeMap::new(),
            uses_of: BTreeMap::new(),
            library: BTreeSet::new(),
            kinds: BTreeMap::new(),
            flow_kinds: una_core::flow::Kinds::new(program),
            policies: BTreeMap::new(),
            vias: BTreeMap::new(),
            unresolved: RefCell::new(BTreeSet::new()),
            untyped: RefCell::new(BTreeSet::new()),
            unanswered: RefCell::new(BTreeSet::new()),
            uncalled: RefCell::new(BTreeSet::new()),
            map_frames: program.map_frames,
            condition_edits: program
                .condition_edits
                .iter()
                .map(|edit| ((edit.site, edit.binding.as_str(), edit.op.as_str()), edit))
                .collect(),
            profile: program.profile,
            module_profiles: program
                .modules
                .iter()
                .filter_map(|module| {
                    let own = module.profile_in(program.profile);
                    (own != program.profile).then_some((module.path.as_str(), own))
                })
                .collect(),
            branch_joins: &program.branch_joins,
            whole_joins: program
                .modules
                .iter()
                .filter(|module| module.whole_joins)
                .map(|module| module.path.as_str())
                .collect(),
        };
        for signature in &program.library {
            index
                .library
                .insert((signature.path.module.as_str(), signature.path.name.as_str()));
            index.contracts.insert(
                (signature.path.module.as_str(), signature.path.name.as_str()),
                Contract {
                    type_params: &signature.type_params,
                    params: &signature.params,
                    result: &signature.result,
                    requires: &signature.requires,
                    ensures: &signature.ensures,
                    fails: None,
                    instantiated_result: None,
                },
            );
        }
        // `spec/14 §3`: the host capabilities, declared in `std.host`.
        for decl in &program.host {
            if let Decl::Cap { name, ops } = decl {
                index
                    .capabilities
                    .insert((una_core::HOST_MODULE, name.as_str()), ops);
            }
        }
        for module in &program.modules {
            let path = module.path.as_str();
            for decl in &module.decls {
                match decl {
                    Decl::Fun(fun) => {
                        index.uses.insert((path, fun.name.as_str()), &fun.uses);
                        index
                            .uses_of
                            .insert((path, fun.name.as_str()), &fun.uses_of);
                        index.contracts.insert(
                            (path, fun.name.as_str()),
                            Contract {
                                type_params: &fun.type_params,
                                params: &fun.params,
                                result: &fun.result,
                                requires: &fun.requires,
                                ensures: &fun.ensures,
                                fails: fun.fails.as_deref(),
                                instantiated_result: None,
                            },
                        );
                    }
                    Decl::Pred {
                        name,
                        params,
                        formula,
                        ..
                    } => {
                        index
                            .predicates
                            .insert((path, name.as_str()), (params, formula.as_ref()));
                    }
                    Decl::Cap { name, ops } => {
                        index.capabilities.insert((path, name.as_str()), ops);
                    }
                    Decl::Handler {
                        name, params, uses, ..
                    } => {
                        index.handlers.insert((path, name.as_str()), params);
                        index.uses.insert((path, name.as_str()), uses);
                    }
                    Decl::Data {
                        name,
                        params,
                        variants,
                        record,
                    } => {
                        index.kinds.insert(
                            (path, name.as_str()),
                            Kind {
                                params,
                                variants,
                                record: *record,
                            },
                        );
                    }
                    Decl::Policy {
                        name,
                        from,
                        to,
                        via,
                    } => {
                        index.policies.insert((path, name.as_str()), (from, to));
                        index
                            .vias
                            .entry((via.module.as_str(), via.name.as_str()))
                            .or_default()
                            .push(to);
                    }
                    Decl::Alias { .. } => {}
                }
            }
        }
        index
    }

    /// The operation `op` of the capability declared as `capability`, looked up by resolved
    /// identity, never by bare name (ADR 0038 D6, `spec/10 §11` rule 8).
    fn operation(&self, capability: &una_core::Path, op: &str) -> Option<&'p CapOp> {
        self.capabilities
            .get(&(capability.module.as_str(), capability.name.as_str()))
            .and_then(|ops| ops.iter().find(|o| o.name == op))
    }

    /// The refinements of the `to` types of the policies whose `via` function is `name` of
    /// `module`, except those of `result`, the via function's own result type, which its own
    /// result obligations prove already.
    fn via_refinements(&self, module: &str, name: &str, result: &Type) -> Vec<&'p Refinement> {
        let own = refinements(result);
        let mut out: Vec<&'p Refinement> = Vec::new();
        for to in self.vias.get(&(module, name)).into_iter().flatten() {
            for refinement in refinements(to) {
                if !own.contains(refinement) && !out.contains(&refinement) {
                    out.push(refinement);
                }
            }
        }
        out
    }

    /// Whether the kind at (`module`, `name`) is a kind of the prelude. A kind the package
    /// declares never is, whatever its module is called. Every lookup of a kind starts here,
    /// so a kind that resolves to nothing is recorded (#407).
    fn prelude_kind(&self, module: &str, name: &str) -> bool {
        if self.kinds.contains_key(&(module, name)) {
            return false;
        }
        let collection = is_collection(module, name);
        let prelude = is_prelude(module) || collection;
        // The kinds Core does not declare: `una_core::prelude_variants` has the variants of
        // those that hold data, and the verifier does not look into the others' values, nor
        // into a collection's.
        if !(collection || (prelude && una_core::PRELUDE_ENGINE_KINDS.contains(&name))) {
            self.unresolved
                .borrow_mut()
                .insert((module.to_owned(), name.to_owned()));
        }
        prelude
    }

    /// Records that a call or a handler names `name`, a `what` that no declaration has.
    fn uncalled(&self, name: String, what: &'static str) {
        self.uncalled.borrow_mut().insert((name, what));
    }

    /// The kinds looked up that resolve to nothing, in order.
    fn unresolved(&self) -> Vec<(String, String)> {
        self.unresolved.borrow().iter().cloned().collect()
    }

    /// The number of variants of the kind at (`module`, `name`), and their names.
    fn variant_names(&self, module: &str, name: &str) -> Vec<String> {
        if self.prelude_kind(module, name)
            && let Some(variants) = una_core::prelude_variants(name)
        {
            return variants.iter().map(|(v, _)| (*v).to_owned()).collect();
        }
        self.kinds
            .get(&(module, name))
            .map(|kind| kind.variants.iter().map(|v| v.name.clone()).collect())
            .unwrap_or_default()
    }

    /// Whether the kind at (`module`, `name`) is a record: declared as one, or a kind of the
    /// prelude whose one variant has its name, as `Entry`.
    fn is_record(&self, module: &str, name: &str) -> bool {
        if self.prelude_kind(module, name) {
            return matches!(
                una_core::prelude_variants(name),
                Some([(variant, _)]) if *variant == name
            );
        }
        self.kinds
            .get(&(module, name))
            .is_some_and(|kind| kind.record)
    }

    /// Whether the kind is a sum whose variants have no fields, so that equality and order
    /// are those of its tags (`spec/03 §1`).
    fn payload_free(&self, module: &str, name: &str) -> bool {
        if self.prelude_kind(module, name) {
            return una_core::prelude_variants(name)
                .is_some_and(|variants| variants.iter().all(|(_, fields)| fields.is_empty()));
        }
        self.kinds
            .get(&(module, name))
            .is_some_and(|kind| !kind.record && kind.variants.iter().all(|v| v.fields.is_empty()))
    }

    /// The number of fields of `variant` of the kind of `ty`; `None` when it is not found.
    fn field_count(&self, ty: &Type, variant: usize) -> Option<usize> {
        let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = ty
        else {
            return None;
        };
        if self.prelude_kind(module, name) {
            let (_, fields) = una_core::prelude_variants(name)?.get(variant)?;
            return Some(fields.len());
        }
        let kind = self.kinds.get(&(module.as_str(), name.as_str()))?;
        Some(kind.variants.get(variant)?.fields.len())
    }

    /// The declared type of field `index` of `variant` of the kind of `ty`, with the kind's
    /// type parameters replaced by its arguments. `None` past the last field, and where the
    /// type is not found: a caller that must have the type uses [`Index::held_type`].
    fn field_type(&self, ty: &Type, variant: usize, index: usize) -> Option<Type> {
        let Type::Base {
            base: Base::Named { module, name, args },
            ..
        } = ty
        else {
            return None;
        };
        if self.prelude_kind(module, name) {
            let (_, fields) = una_core::prelude_variants(name)?.get(variant)?;
            return match fields.get(index)? {
                (_, PreludeField::Arg(position)) => args.get(*position).cloned(),
                (_, PreludeField::Int) => Some(base_type(Base::Int)),
            };
        }
        let kind = self.kinds.get(&(module.as_str(), name.as_str()))?;
        let (_, field) = kind.variants.get(variant)?.fields.get(index)?;
        Some(substitute(field, kind.params, args))
    }

    /// [`Index::field_type`] of a field that Core IR gives a value, reads or binds. Such a field
    /// exists, and without its type its obligations and facts would be left out: one that is not
    /// found is recorded, so that [`obligations`] stops.
    fn held_type(&self, ty: &Type, variant: usize, index: usize) -> Option<Type> {
        let found = self.field_type(ty, variant, index);
        if found.is_none() {
            self.untyped(show_type(ty), variant, index);
        }
        found
    }

    /// Whether the encoding looks into the values of the kind at (`module`, `name`): it does
    /// not for `Entry` and `ParseError` of the prelude. A value of one has no tag and no field
    /// terms, so no fact speaks of them and a goal that reads one is unknown. The types of their
    /// fields are known all the same, and so are the obligations of the values they are given.
    fn looks_into(&self, module: &str, name: &str) -> bool {
        !(self.prelude_kind(module, name) && matches!(name, "Entry" | "ParseError"))
    }

    /// Records a field whose type was not found.
    fn untyped(&self, owner: String, variant: usize, index: usize) {
        self.untyped.borrow_mut().insert((owner, variant, index));
    }
}

/// `ty` with every refinement removed, at every position: what is known of a value whose
/// type was not found (ADR 0103 rule 4).
fn unrefined(ty: &Type) -> Type {
    match ty {
        Type::Base { base, label, .. } => Type::Base {
            base: base.map_types(&mut unrefined),
            refinements: Vec::new(),
            label: label.clone(),
        },
        Type::Fn {
            params,
            result,
            uses,
            fails,
            label,
        } => Type::Fn {
            params: params.iter().map(unrefined).collect(),
            result: Box::new(unrefined(result)),
            uses: uses.clone(),
            fails: fails.clone(),
            label: label.clone(),
        },
    }
}

/// `ty` without the refinements at its top; those nested in it stay.
fn without_top(ty: Type) -> Type {
    match ty {
        Type::Base { base, label, .. } => Type::Base {
            base,
            refinements: Vec::new(),
            label,
        },
        Type::Fn { .. } => ty,
    }
}

/// `ty` with the type parameters `params` replaced by `args`.
fn substitute(ty: &Type, params: &[String], args: &[Type]) -> Type {
    match ty {
        Type::Base {
            base: Base::Param(name),
            refinements,
            label,
        } => match params
            .iter()
            .position(|p| p == name)
            .and_then(|i| args.get(i))
        {
            Some(Type::Base {
                base,
                refinements: own,
                ..
            }) => Type::Base {
                base: base.clone(),
                refinements: own.iter().chain(refinements).cloned().collect(),
                label: label.clone(),
            },
            Some(other) => other.clone(),
            None => ty.clone(),
        },
        Type::Base {
            base,
            refinements,
            label,
        } => Type::Base {
            base: base.map_types(&mut |inner| substitute(inner, params, args)),
            refinements: refinements.clone(),
            label: label.clone(),
        },
        Type::Fn {
            params: own,
            result,
            uses,
            fails,
            label,
        } => Type::Fn {
            params: own.iter().map(|p| substitute(p, params, args)).collect(),
            result: Box::new(substitute(result, params, args)),
            uses: uses.clone(),
            fails: fails.clone(),
            label: label.clone(),
        },
    }
}

/// The refinements of a type (`spec/03 §2` rule 3).
fn refinements(ty: &Type) -> &[Refinement] {
    match ty {
        Type::Base { refinements, .. } => refinements,
        Type::Fn { .. } => &[],
    }
}

fn base_type(base: Base) -> Type {
    Type::Base {
        base,
        refinements: Vec::new(),
        label: una_core::Label::public(),
    }
}

/// The sort of a Una type (`spec/12 §4`), in the namespaces of ADR 0038 D8:
/// `Int` and `Bool` are SMT-LIB's, the other built-in types and the kinds of the prelude are
/// the encoder's (`i!Text`, `i!List_<T>`, `i!Option_<T>`, `i!FileError`), and the kinds and
/// type parameters of the program are the user's (`u!Kind_<module>_<Name>`, `u!Param_<name>`).
pub(crate) fn sort(ty: &Type) -> Sort {
    match ty {
        Type::Fn { .. } => "i!Fn".to_owned(),
        Type::Base { base, .. } => match base {
            // A fixed-width integer is an `Int` with its range bounds (`spec/18 §6`).
            Base::Int | Base::Fixed(_) => "Int".to_owned(),
            Base::Bool => "Bool".to_owned(),
            Base::Text => TEXT.to_owned(),
            Base::Unit => UNIT.to_owned(),
            Base::Hashed => HASHED.to_owned(),
            Base::ReplyRight => REPLY_RIGHT.to_owned(),
            // `(_ FloatingPoint 11 53)`: the encoding is the run-time semantics (`spec/29 §8`).
            Base::F64 => FLOAT64.to_owned(),
            // A decimal is its coefficient, an `Int` (ADR 0120 V2): its queries stay linear.
            Base::Decimal(_) => "Int".to_owned(),
            // `(_ FloatingPoint 8 24)` (ADR 0120 V1).
            Base::F32 => FLOAT32.to_owned(),
            Base::Named { module, name, args } => {
                let args: Vec<Sort> = args.iter().map(sort).collect();
                if is_prelude(module) || is_collection(module, name) {
                    let mut sort = format!("i!{name}");
                    for arg in &args {
                        sort.push('_');
                        sort.push_str(arg);
                    }
                    sort
                } else {
                    kind_sort(module, name, &args)
                }
            }
            Base::Param(name) => format!("u!Param_{name}"),
            // A tuple of the memory model's desugaring (`spec/17 §4`): an uninterpreted sort
            // with a projection per component.
            Base::Tuple(types) => tuple_sort(types),
            Base::Unknown => "i!Unknown".to_owned(),
        },
    }
}

/// `RNE`, the rounding mode of every operation of `F64` (ADR 0114 rule 3).
fn rne() -> F {
    F::op("RNE", Vec::new())
}

/// A binary floating-point format of the encoding: `F64` or `F32` (ADR 0120 V1).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fmt {
    F64,
    F32,
}

impl Fmt {
    /// The SMT sort.
    fn sort(self) -> &'static str {
        match self {
            Fmt::F64 => FLOAT64,
            Fmt::F32 => FLOAT32,
        }
    }

    /// The defined function of `<` on the format.
    fn lt(self) -> &'static str {
        match self {
            Fmt::F64 => "i!lt!F64",
            Fmt::F32 => "i!lt!F32",
        }
    }

    /// The defined function of `<=` on the format.
    fn le(self) -> &'static str {
        match self {
            Fmt::F64 => "i!le!F64",
            Fmt::F32 => "i!le!F32",
        }
    }

    /// The conversion to the format, signed or unsigned.
    fn to_fp(self, signed: bool) -> &'static str {
        match (self, signed) {
            (Fmt::F64, true) => "(_ to_fp 11 53)",
            (Fmt::F64, false) => "(_ to_fp_unsigned 11 53)",
            (Fmt::F32, true) => "(_ to_fp 8 24)",
            (Fmt::F32, false) => "(_ to_fp_unsigned 8 24)",
        }
    }

    /// The uninterpreted conversion of an `Int` beyond 64 bits.
    fn beyond(self) -> &'static str {
        match self {
            Fmt::F64 => "i!to_f64!Int",
            Fmt::F32 => "i!to_f32!Int",
        }
    }
}

/// The defined functions `i!lt!F64`, `i!le!F64`, `i!lt!F32` and `i!le!F32`: IEEE totalOrder on
/// the canonical values of each format, which the FloatingPoint theory's one NaN and two zeros
/// are (ADR 0114 rule 8.1, ADR 0120 V1). A query holds only those it uses.
fn float_order_definitions() -> BTreeMap<String, Definition> {
    let mut definitions = BTreeMap::new();
    for fmt in [Fmt::F64, Fmt::F32] {
        let local = |name: &str| F::Local {
            name: name.to_owned(),
            sort: fmt.sort().to_owned(),
        };
        let (a, b) = (local("a"), local("b"));
        let lt = F::and(vec![
            F::not(F::op("fp.isNaN", vec![a.clone()])),
            F::or(vec![
                F::op("fp.isNaN", vec![b.clone()]),
                F::op("fp.lt", vec![a.clone(), b.clone()]),
                F::and(vec![
                    F::op("fp.isZero", vec![a.clone()]),
                    F::op("fp.isZero", vec![b.clone()]),
                    F::op("fp.isNegative", vec![a.clone()]),
                    F::op("fp.isPositive", vec![b.clone()]),
                ]),
            ]),
        ]);
        let params = vec![
            ("a".to_owned(), fmt.sort().to_owned()),
            ("b".to_owned(), fmt.sort().to_owned()),
        ];
        let le = F::or(vec![
            float_order(fmt, fmt.lt(), a.clone(), b.clone()),
            F::eq(a, b),
        ]);
        definitions.insert(
            fmt.lt().to_owned(),
            Definition {
                params: params.clone(),
                body: lt,
            },
        );
        definitions.insert(fmt.le().to_owned(), Definition { params, body: le });
    }
    definitions
}

/// An application of the order function `name` of the format `fmt`.
fn float_order(fmt: Fmt, name: &str, a: F, b: F) -> F {
    F::App {
        fun: SmtFun {
            name: name.to_owned(),
            args: vec![fmt.sort().to_owned(), fmt.sort().to_owned()],
            result: "Bool".to_owned(),
            role: FunRole::Predicate,
        },
        args: vec![a, b],
    }
}

/// The term of an operation of `F64` of the refinement language on `args`, the receiver first
/// (ADR 0114 rule 8.1); `None` for a code-only method, whose result is a fresh binder.
fn float_term(fmt: Fmt, op: FloatOp, args: &[F]) -> Option<F> {
    let arg = |i: usize| args.get(i).cloned();
    let rounded =
        |name: &'static str| -> Option<F> { Some(F::op(name, vec![rne(), arg(0)?, arg(1)?])) };
    let unary = |name: &'static str| -> Option<F> { Some(F::op(name, vec![arg(0)?])) };
    let binary = |name: &'static str| -> Option<F> { Some(F::op(name, vec![arg(0)?, arg(1)?])) };
    Some(match op {
        FloatOp::Add => rounded("fp.add")?,
        FloatOp::Sub => rounded("fp.sub")?,
        FloatOp::Mul => rounded("fp.mul")?,
        FloatOp::Div => rounded("fp.div")?,
        FloatOp::Neg => unary("fp.neg")?,
        FloatOp::Abs => unary("fp.abs")?,
        FloatOp::Sqrt => F::op("fp.sqrt", vec![rne(), arg(0)?]),
        // SMT `=` on `Float64` is identity, exactly `==` (ADR 0114 rule 5.1).
        FloatOp::Eq => F::eq(arg(0)?, arg(1)?),
        FloatOp::Ne => F::not(F::eq(arg(0)?, arg(1)?)),
        FloatOp::Lt => float_order(fmt, fmt.lt(), arg(0)?, arg(1)?),
        FloatOp::Le => float_order(fmt, fmt.le(), arg(0)?, arg(1)?),
        FloatOp::Gt => float_order(fmt, fmt.lt(), arg(1)?, arg(0)?),
        FloatOp::Ge => float_order(fmt, fmt.le(), arg(1)?, arg(0)?),
        // The conversions between the formats, `convertFormat` in RNE (ADR 0120 V1).
        FloatOp::ToF32 if fmt == Fmt::F64 => F::op(Fmt::F32.to_fp(true), vec![rne(), arg(0)?]),
        FloatOp::ToF64 if fmt == Fmt::F32 => F::op(Fmt::F64.to_fp(true), vec![rne(), arg(0)?]),
        FloatOp::ToF32 | FloatOp::ToF64 => return None,
        FloatOp::IeeeEq => binary("fp.eq")?,
        FloatOp::IeeeNe => F::not(binary("fp.eq")?),
        FloatOp::IeeeLt => binary("fp.lt")?,
        FloatOp::IeeeLe => binary("fp.leq")?,
        FloatOp::IeeeGt => binary("fp.gt")?,
        FloatOp::IeeeGe => binary("fp.geq")?,
        FloatOp::IsNan => unary("fp.isNaN")?,
        FloatOp::IsFinite => F::not(F::or(vec![unary("fp.isNaN")?, unary("fp.isInfinite")?])),
        FloatOp::IsInfinite => unary("fp.isInfinite")?,
        FloatOp::IsSignNegative => {
            F::and(vec![unary("fp.isNegative")?, F::not(unary("fp.isNaN")?)])
        }
        FloatOp::IsZero => unary("fp.isZero")?,
        FloatOp::IsPositiveZero => F::and(vec![unary("fp.isZero")?, unary("fp.isPositive")?]),
        FloatOp::IsNegativeZero => F::and(vec![unary("fp.isZero")?, unary("fp.isNegative")?]),
        FloatOp::Fma
        | FloatOp::Rem
        | FloatOp::Floor
        | FloatOp::Ceil
        | FloatOp::Trunc
        | FloatOp::RoundHalfEven
        | FloatOp::RoundHalfAway
        | FloatOp::CopySign
        | FloatOp::IeeeMin
        | FloatOp::IeeeMax
        | FloatOp::Clamp
        | FloatOp::ToBits
        | FloatOp::ToIntExact
        | FloatOp::FromInt
        | FloatOp::ToText => return None,
    })
}

/// The fixed-width type of an integer value, `None` for `Int`.
fn integer_type(ty: &Type) -> Option<IntType> {
    match ty {
        Type::Base {
            base: Base::Fixed(int),
            ..
        } => Some(*int),
        _ => None,
    }
}

/// `n.to_f64()` (ADR 0114 rule 8.1) or `n.to_f32()` (ADR 0120 V1): through a bit-vector of
/// the integer type's own width, signed or unsigned, exact for every value of the type, and
/// rounded once to the format; for an `Int`, interpreted for `-2^63 <= n < 2^63` and the
/// uninterpreted `i!to_f64!Int` or `i!to_f32!Int` beyond.
///
/// The narrow form applies only where `n` lies in its type's range: `int2bv w` takes
/// `n mod 2^w`, and a term the language computes exactly (the body of a `reflect` predicate, a
/// clause, an argument of `Int` given to a fixed-width parameter, `spec/18 §2` rule 4) may lie
/// outside it although its static type is fixed-width. So the term is
/// `(ite (in range) <narrow> <the Int form>)`: exact for every integer, and the narrow form, the
/// one the solver decides fast, wherever the range holds.
///
/// `guarded` is false only for a conversion in code (`FloatOp::FromInt` as a primitive), whose
/// operand is a value of its type: a parameter, a field, or the result of an operation with an
/// `overflow` obligation (`spec/18 §3`), so it lies in the range by construction, and the
/// narrow form is exact unguarded (a program whose obligation fails is rejected).
fn to_float(fmt: Fmt, n: F, from: Option<IntType>, guarded: bool) -> Option<F> {
    let through = |width: u32, signed: bool, n: F| -> F {
        let int2bv: &'static str = match width {
            8 => "(_ int2bv 8)",
            16 => "(_ int2bv 16)",
            32 => "(_ int2bv 32)",
            _ => "(_ int2bv 64)",
        };
        F::op(fmt.to_fp(signed), vec![rne(), F::op(int2bv, vec![n])])
    };
    let range = |low: i128, high: i128, n: &F| {
        F::and(vec![
            F::op("<=", vec![F::Int(low.to_string()), n.clone()]),
            F::op("<", vec![n.clone(), F::Int(high.to_string())]),
        ])
    };
    let int_form = |n: F| -> F {
        let beyond = F::App {
            fun: SmtFun {
                name: fmt.beyond().to_owned(),
                args: vec!["Int".to_owned()],
                result: fmt.sort().to_owned(),
                role: FunRole::Other,
            },
            args: vec![n.clone()],
        };
        let (low, high) = (-(1_i128 << 63), 1_i128 << 63);
        F::op(
            "ite",
            vec![range(low, high, &n), through(64, true, n.clone()), beyond],
        )
    };
    Some(match from {
        Some(int) if !guarded => through(int.bits(), int.signed(), n),
        Some(int) => {
            let width = int.bits();
            let (low, high) = if int.signed() {
                (-(1_i128 << (width - 1)), 1_i128 << (width - 1))
            } else {
                (0, 1_i128 << width)
            };
            F::op(
                "ite",
                vec![
                    range(low, high, &n),
                    through(width, int.signed(), n.clone()),
                    int_form(n),
                ],
            )
        }
        None => int_form(n),
    })
}

/// The sort of a tuple of `types`, `i!Tuple<n>!<id>`: `<id>` is the first 32 hex digits of
/// SHA-256 over the components' sorts, so the name has the same length whatever `n` is (#333).
/// Each projection names the sort, so spelling every component in it made a query of n
/// components O(n²) long; now it is O(n). Two distinct tuple sorts share a name only if their
/// spellings collide in 128 bits of SHA-256, and a test checks the names of every query of the
/// repository's programs.
fn tuple_sort(types: &[Type]) -> Sort {
    let mut spelling = String::new();
    for ty in types {
        spelling.push_str(&self::sort(ty));
        spelling.push('\n');
    }
    let digest = Sha256::digest(spelling.as_bytes());
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("i!Tuple{}!{hex}", types.len())
}

/// How the values of a type show in a counterexample that cannot print them, `<name>#<n>`
/// (`spec/12 §7`): by the type's source name, never its sort.
fn type_name(ty: &Type) -> String {
    match ty {
        Type::Fn { .. } => "Fn".to_owned(),
        Type::Base { base, .. } => match base {
            Base::Int => "Int".to_owned(),
            Base::Fixed(int) => int.as_str().to_owned(),
            Base::Bool => "Bool".to_owned(),
            Base::Text => "Text".to_owned(),
            Base::Unit => "Unit".to_owned(),
            Base::Hashed => "Hashed".to_owned(),
            Base::ReplyRight => "ReplyRight".to_owned(),
            Base::F64 => "F64".to_owned(),
            Base::F32 => "F32".to_owned(),
            Base::Decimal(scale) => format!("Decimal[{scale}]"),
            Base::Named { name, .. } | Base::Param(name) => name.clone(),
            Base::Tuple(_) => "Tuple".to_owned(),
            Base::Unknown => "Unknown".to_owned(),
        },
    }
}

// ----- the walk -----

/// A value with its Una type, whose sort and fields the encoding needs.
#[derive(Clone, Debug)]
struct Tv {
    f: F,
    ty: Type,
}

/// The measure of a `for until` loop whose body is walked (ADR 0116 V1): the clause, its value
/// at the start of the iteration, the loop's state binders, and where `decreases` is written.
#[derive(Clone)]
struct Measure {
    clause: una_core::Clause,
    start: F,
    state: Vec<Name>,
    decreases: Span,
}

/// Whether `expr`, a loop's body, holds a `stop` of that loop: one outside the loops in it.
fn stops(expr: &Expr) -> bool {
    match expr {
        Expr::Exit { tag, .. } => *tag == una_core::ExitTag::Stop,
        Expr::Let { value, body, .. } => {
            matches!(value.as_ref(), Bound::Expr(inner) if stops(inner)) || stops(body)
        }
        Expr::LetTuple { body, .. }
        | Expr::With { body, .. }
        | Expr::Attempt { body, .. }
        | Expr::Within { body, .. }
        | Expr::Tasks { body, .. }
        | Expr::Quiet { body, .. } => stops(body),
        Expr::If {
            then, otherwise, ..
        } => stops(then) || stops(otherwise),
        Expr::Case {
            arms, otherwise, ..
        } => arms.iter().any(|arm| stops(&arm.body)) || otherwise.as_deref().is_some_and(stops),
        Expr::Handle { body, handler, .. } => stops(body) || stops(handler),
        Expr::Atom { .. }
        | Expr::Fail { .. }
        | Expr::Unreachable { .. }
        | Expr::Loop { .. }
        | Expr::Together { .. }
        | Expr::TogetherFor { .. }
        | Expr::FirstOf { .. }
        | Expr::Start { .. } => false,
    }
}

/// A hypothesis of the path context; a hidden one defines a temporary and is not listed.
#[derive(Clone, Debug)]
struct Hyp {
    f: F,
    shown: bool,
}

/// The hypotheses of a path, in order: a persistent list, so a context is copied in O(1)
/// whatever its length, and a path extends its parent's hypotheses without copying them
/// (#326). Iteration yields them in the order they were added, as a `Vec` did.
#[derive(Clone, Debug, Default)]
struct Hyps {
    last: Option<std::rc::Rc<HypNode>>,
    len: usize,
}

#[derive(Debug)]
struct HypNode {
    hyp: Hyp,
    previous: Option<std::rc::Rc<HypNode>>,
}

impl Hyps {
    fn push(&mut self, hyp: Hyp) {
        let previous = self.last.take();
        self.last = Some(std::rc::Rc::new(HypNode { hyp, previous }));
        self.len += 1;
    }

    fn len(&self) -> usize {
        self.len
    }

    /// The hypotheses in the order they were added.
    fn iter(&self) -> std::vec::IntoIter<&Hyp> {
        let mut out = Vec::with_capacity(self.len);
        let mut node = self.last.as_deref();
        while let Some(current) = node {
            out.push(&current.hyp);
            node = current.previous.as_deref();
        }
        out.reverse();
        out.into_iter()
    }
}

impl Drop for Hyps {
    // Dropping a long list node by node would recurse: unlink the nodes nothing else holds.
    fn drop(&mut self) {
        let mut node = self.last.take();
        while let Some(current) = node {
            match std::rc::Rc::try_unwrap(current) {
                Ok(mut owned) => node = owned.previous.take(),
                Err(_) => break,
            }
        }
    }
}

/// The path context Π and the types of the binders in scope.
#[derive(Clone, Debug, Default)]
struct Ctx {
    hyps: Hyps,
    /// Shared until changed, so a context is copied in O(1) (#326).
    types: std::rc::Rc<BTreeMap<Name, Type>>,
    /// In a loop body, the equalities that put every enclosing loop at its first iteration:
    /// each state binding at its value on entry, and a range's variable at its lower bound
    /// (ADR 0071 D3). Shared until changed, as `types`.
    entry: std::rc::Rc<Vec<F>>,
    /// The divisions by a value that is not a literal evaluated on this path, with their
    /// divisors (ADR 0054, amendment of 2026-10-08). Shared until changed, as `types`.
    divisions: std::rc::Rc<Vec<(F, Span)>>,
    /// The capability references in scope, innermost last: the binding of the declaration
    /// walked that each one holds, or `None` for one a `with` binds to a handler (ADR 0092
    /// rule 3). Shared until changed, as `types`.
    caps: std::rc::Rc<Vec<(Name, Option<Name>)>>,
}

impl Ctx {
    /// The binding of the declaration walked that `cap` holds here, if any.
    fn binding(&self, cap: &str) -> Option<Name> {
        self.caps
            .iter()
            .rev()
            .find(|(name, _)| name.as_str() == cap)
            .and_then(|(_, binding)| binding.clone())
    }

    fn assume(&mut self, f: F) {
        self.hyps.push(Hyp { f, shown: true });
    }

    fn define(&mut self, f: F) {
        self.hyps.push(Hyp { f, shown: false });
    }
}

/// The ground facts of a query ([`Walker::ground_facts`]).
struct GroundFacts {
    /// The facts asserted beside the assertions of the query.
    everywhere: Vec<F>,
    /// The facts asserted inside a path of an assertion.
    inside: BTreeSet<F>,
    /// The refinements of record fields that a diagnostic lists among the hypotheses.
    listed: Vec<F>,
}

/// A normal return path: its context, the value it returns and where it is written.
#[derive(Clone, Debug)]
struct Leaf {
    hyps: Hyps,
    /// The divisions its path evaluates, as [`Ctx::divisions`].
    divisions: std::rc::Rc<Vec<(F, Span)>>,
    value: Option<Tv>,
    span: Span,
    /// For the value of an `attempt`, the normal returns of the attempted call.
    returns: Vec<Leaf>,
    /// For a leaf with no value, how its values reach the type it flows into.
    cover: Cover,
}

/// How the values of a [`Leaf`] with no value are checked against the type they flow into
/// (`spec/12 §3`, #2858). A flow never skips such a leaf: a value that no rule checks cannot
/// reach a refined position.
#[derive(Clone, Debug)]
enum Cover {
    /// A leaf with a value, which the flows compare.
    Value,
    /// The value of an `attempt`: each value in `returns` flows into the `Ok` position.
    Attempt,
    /// The final state of a loop, of these types, which the body's rebinds check.
    Typed(Type),
    /// A `together for` or `first of` bound by a `let`, whose own rule checked each of its
    /// values against the binder's type (ADR 0103 rule 3, `spec/27 §6`).
    Checked,
    /// Nothing checks its values: a flow into a type with a refinement or a function type at a
    /// position it reaches is refused.
    Unchecked,
}

/// How the terms of a clause are replaced: its binders, `it` and `result`.
struct Env<'a> {
    vars: &'a dyn Fn(&str) -> Option<Tv>,
    it: Option<Tv>,
    result: Option<Tv>,
}

struct Walker<'p, 'i> {
    index: &'i Index<'p>,
    /// The spans of the values of the program's module constants, sorted, and whether this
    /// walk is a constant's own check (ADR 0126 rules 7 and 8): outside it, an obligation at a
    /// position inside a constant's value is the check's, generated there once.
    constant_values: std::rc::Rc<[Span]>,
    in_constant: bool,
    /// How many obligations [`Walker::push`] was asked for and did not add.
    left_out: usize,
    /// Whether the code walked is the predicate of a `checked`, which runs and computes
    /// exactly (`spec/18 §2` rule 4): its operations carry the obligations of code but no
    /// `overflow` obligation, as no result of it is tested against a type's range.
    exact: bool,
    sources: &'i SourceDb,
    module: &'p str,
    /// The profile of the package `module` is a module of, the root's or a dependency's (ADR
    /// 0122 rule 50): in `systems`, its `Int` arithmetic has `overflow` obligations.
    profile: Profile,
    /// How the text of goals and hypotheses is normalized, by the package's edition.
    layout: SourceLayout,
    declaration: String,
    obligations: Vec<Obligation>,
    /// The bindings met whose value no path completes.
    unreached: Vec<Unreached<'p>>,
    /// The definitions of the reflect predicates met so far.
    definitions: BTreeMap<String, Definition>,
    /// For each reflect predicate met whose own body has a `when`, by the name of its
    /// definition: its parameters, and the tag of each scrutinee over them, each once, in the
    /// order of the body (ADR 0147 rule 4).
    scrutinees: BTreeMap<String, (Vec<String>, Vec<F>)>,
    /// The tag of the scrutinee of each `when` met in the definition being made.
    scrutinee_tags: Vec<F>,
    /// How each temporary shows in listed hypotheses.
    temps: BTreeMap<String, String>,
    /// The term each temporary is defined as, where it is one: how it shows.
    defs: BTreeMap<String, F>,
    /// The type of the value of each path of a temporary that is one of several, as a call with
    /// `edit` arguments and its `use` default: of the component at the index, for a tuple. Each
    /// flows into the temporary's target on its own (ADR 0103, amendment of 2026-12-20, item 1).
    paths: BTreeMap<(String, Option<usize>), Vec<Kept>>,
    /// The declaration being walked, for the repairs of its obligations.
    within: Within,
    /// The parameters of the function being walked.
    parameters: BTreeSet<String>,
    /// The tuples that the function being walked returns, `(params..., result)`: the
    /// refinements of their last component are the declared result's, proved over every return
    /// path ([`Walker::function`]), so the tuples themselves give none for it.
    returned: BTreeSet<&'p str>,
    /// The types of the state of each loop being walked, the innermost last.
    states: Vec<Vec<Type>>,
    /// How each temporary bound to a lambda names it in the obligations of its flows
    /// (ADR 0037 rules 3 and 4).
    lambdas: BTreeMap<Name, Who>,
    /// The number of fresh binders introduced so far for function-type flows (rule 9).
    fresh: usize,
    /// Whether the walk is in the body of a lambda that stands for a declared function, whose
    /// call passes each parameter at its declared type: the refinements of its arguments
    /// hold by the parameters' own, and give no obligation. It holds the source names of
    /// the lambda's parameters, which the goal text of the call's `requires` prints (R-032).
    eta: Option<Vec<String>>,
    /// The type of the binder of a `let` whose bound expression is walked next, which the values
    /// of a `together for` or a `first of` flow into (ADR 0103 rule 3, `spec/27 §6`).
    expected: Option<Type>,
    /// The name of the named function whose eta-expansion is walked (issue #76).
    eta_name: Option<String>,
    /// The binder that an assignment's refinement obligation is about, which a counterexample
    /// shows as `x (assigned)` (#277).
    assigned: Option<String>,
    /// Whether each state binding of each loop met so far keeps its length (ADR 0071 D1).
    frames: BTreeMap<Span, Vec<bool>>,
    /// The values that loops make fresh, by binder, with their source names (ADR 0071 D3).
    loop_fresh: BTreeMap<String, BTreeSet<String>>,
    /// For each loop whose body is walked, innermost last, its measure when it is a `for
    /// until`: what each `skip` must decrease (ADR 0116 V1).
    measures: Vec<Option<Measure>>,
    /// What each source name of [`Walker::loop_fresh`] holds (#404).
    loop_collections: BTreeMap<String, Collection>,
    /// The binders of loops' final values, with the source names of their components.
    loop_results: BTreeMap<Name, Vec<String>>,
    /// The loop-fresh binders that come from a loop's final value, which no equality of an
    /// enclosing loop's first iteration fixes (ADR 0071 D3).
    unpinned: BTreeSet<String>,
    /// Whether the paths of the return obligation being pushed return such a value.
    returned_unpinned: bool,
    /// The loop-fresh values that the paths of the return obligation being pushed return.
    returned_forgotten: Vec<(String, Collection)>,
    /// For the return obligation being pushed: each binder that some of its paths mention and
    /// others do not, with the numbers of the paths that mention it, from 0 (#3075).
    returned_paths: BTreeMap<String, Vec<usize>>,
    /// The paths of the joins of the declaration walked that tie a binder, by number (#3088).
    join_paths: Vec<F>,
    /// For each binder that only some paths of a join bind: at each join that ties it, the
    /// numbers in `join_paths` of the paths that bind it (#3088).
    join_binders: BTreeMap<String, Vec<Vec<usize>>>,
    /// The conditions on the operations of the bindings of the declaration walked, by binding
    /// and operation (ADR 0092): every one that is written, since each holds.
    conditions: BTreeMap<(Name, String), Vec<&'p Clause>>,
    /// The `uses of` parameters of the function walked (ADR 0062).
    uses_of: BTreeSet<Name>,
    /// The binders bound to a lambda, which is charged where it is defined (ADR 0092 rule 3).
    lambda_binders: BTreeSet<Name>,
    /// The selfified `let`s whose value has an `F64` term, each `y = t`: the definitions of
    /// ADR 0114 rule 8.3, which the cone may drop and a refutation survives.
    let_defs: BTreeSet<F>,
    /// The record kinds whose values `==` has compared in this walk, by sort, at the type of
    /// the first comparison: each `=` of two terms of one of these sorts in a query gets its
    /// instance of the kind's extensionality (`spec/03 §1`, #3036).
    records: RefCell<BTreeMap<Sort, Type>>,
}

/// How the obligations of a function value flowing into a function type name the value and
/// the binders of its parameters (ADR 0037 rules 3 and 4).
#[derive(Clone, Debug)]
struct Who {
    /// `takes_pos` for a named function, `the lambda`, or the value's source text.
    name: String,
    /// The binders of its parameters: the declared or written names; empty when the value
    /// has no names of its own, and the binders are then `arg1` to `argN`.
    params: Vec<String>,
}

impl Obligations for Walker<'_, '_> {
    fn counts(&self) -> (usize, usize) {
        (self.obligations.len(), self.left_out)
    }
}

impl<'p, 'i> Walker<'p, 'i> {
    fn new(
        index: &'i Index<'p>,
        sources: &'i SourceDb,
        module: &'p str,
        layout: SourceLayout,
    ) -> Self {
        Walker {
            index,
            constant_values: std::rc::Rc::from(Vec::new()),
            in_constant: false,
            left_out: 0,
            exact: false,
            sources,
            module,
            profile: index.profile_of(module),
            layout,
            declaration: String::new(),
            obligations: Vec::new(),
            unreached: Vec::new(),
            definitions: float_order_definitions(),
            scrutinees: BTreeMap::new(),
            scrutinee_tags: Vec::new(),
            temps: BTreeMap::new(),
            defs: BTreeMap::new(),
            paths: BTreeMap::new(),
            within: Within::Other,
            parameters: BTreeSet::new(),
            returned: BTreeSet::new(),
            states: Vec::new(),
            lambdas: BTreeMap::new(),
            fresh: 0,
            eta: None,
            expected: None,
            eta_name: None,
            assigned: None,
            frames: BTreeMap::new(),
            loop_fresh: BTreeMap::new(),
            measures: Vec::new(),
            loop_collections: BTreeMap::new(),
            loop_results: BTreeMap::new(),
            returned_forgotten: Vec::new(),
            returned_paths: BTreeMap::new(),
            join_paths: Vec::new(),
            join_binders: BTreeMap::new(),
            conditions: BTreeMap::new(),
            uses_of: BTreeSet::new(),
            lambda_binders: BTreeSet::new(),
            unpinned: BTreeSet::new(),
            returned_unpinned: false,
            let_defs: BTreeSet::new(),
            records: RefCell::new(BTreeMap::new()),
        }
    }

    fn text(&self, span: Span) -> String {
        self.sources
            .file(span.file)
            .text()
            .get(span.start..span.end)
            .unwrap_or("")
            .to_owned()
    }

    /// Whether the operand of unary `-` at `span` is written as an integer literal, as the
    /// checker reads one (`fixed::plain_literal` in `una-check`): its text is a literal token,
    /// inside parentheses when `parenthesized` allows them. A folded constant is a name, and a
    /// constant expression holds an operator, so neither is one; an unknown span is not one
    /// either, so the site is kept. Linear in the operand's text.
    fn written_literal(&self, span: Option<&Span>, parenthesized: bool) -> bool {
        let Some(span) = span else {
            return false;
        };
        let text = self.text(*span);
        let mut written = text.trim();
        while parenthesized && written.starts_with('(') && written.ends_with(')') {
            written = written[1..written.len() - 1].trim();
        }
        written.starts_with(|c: char| c.is_ascii_digit())
            && written
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
    }

    /// Whether the operand of unary `-` at `span` is written as a float literal, inside
    /// parentheses or not, as the checker reads one (`decimal::plain_literal` in `una-check`):
    /// a constant's name and a constant expression are not one. Linear in the operand's text.
    fn written_decimal(&self, span: Option<&Span>) -> bool {
        span.is_some_and(|span| float_text(&self.text(*span), false))
    }

    /// Whether the operand at `span` is written as a float literal, negated or not, as the
    /// checker reads one (`decimal::float_text` in `una-check`). Linear in the operand's text.
    fn written_signed_decimal(&self, span: Option<&Span>) -> bool {
        span.is_some_and(|span| float_text(&self.text(*span), true))
    }

    // ----- declarations -----

    fn function(&mut self, fun: &'p Fun) {
        self.declaration = format!("{}.{}", self.module, fun.name);
        self.lambdas.clear();
        self.let_defs.clear();
        self.within = Within::Function { public: fun.public };
        self.parameters = fun.params.iter().map(|(name, _)| name.clone()).collect();
        self.returned = returned_tuples(fun);
        let mut ctx = Ctx::default();
        for (name, ty) in &fun.params {
            self.bind(&mut ctx, name, ty);
        }
        self.own_bindings(&mut ctx, &fun.uses);
        self.uses_of = fun.uses_of.iter().cloned().collect();
        self.lambda_binders.clear();
        for clause in &fun.requires {
            let vars = |name: &str| Some(own(&ctx, name));
            let env = Env {
                vars: &vars,
                it: None,
                result: None,
            };
            if let Some(f) = self.term(&clause.term, &env) {
                ctx.assume(f.f);
            }
        }
        // ADR 0092 rule 8, as amended: the header's condition on each locked operation implies
        // the lock's, over the parameters on entry.
        for lock in &fun.locks {
            self.contract_lock(&ctx, &fun.name, lock);
        }
        let mut leaves = Vec::new();
        self.forget_loops();
        self.walk(&fun.body, &ctx, &mut leaves);
        self.returned.clear();
        // ADR 0037 rule 2: a function value returned into a declared function type.
        self.returned_functions(&ctx, &leaves, &fun.result, None, false);
        let result = Tv {
            f: constant("result", &fun.result),
            ty: fun.result.clone(),
        };
        // With `edit` parameters, the result is the last component of the tuple (`spec/17
        // §4`); the components of the parameters hold by their rebinds.
        let subject = match &fun.result {
            Type::Base {
                base: Base::Tuple(types),
                ..
            } => projection(&result, types.len().saturating_sub(1)),
            _ => Some(result.clone()),
        };
        if let Some(subject) = &subject {
            for refinement in refinements(&subject.ty) {
                self.result_refinement(&ctx, &leaves, &result, subject, refinement, fun.span);
            }
        }
        // ADR 0038 D5: the result of a policy's `via` function satisfies the refinement of the
        // policy's `to` type, which T-Declassify assumes (`spec/12 §3`, `spec/07 §5` rule 3).
        for refinement in self
            .index
            .via_refinements(self.module, &fun.name, &fun.result)
        {
            self.result_refinement(&ctx, &leaves, &result, &result, refinement, fun.span);
        }
        for clause in &fun.ensures {
            let goal = {
                let vars = |name: &str| Some(own(&ctx, name));
                let env = Env {
                    vars: &vars,
                    it: None,
                    result: Some(result.clone()),
                };
                self.term(&clause.term, &env)
            };
            let source = clause.span.unwrap_or(fun.span);
            self.returns(
                ObligationKind::Postcondition,
                &ctx,
                &leaves,
                &result,
                goal,
                clause.text.clone(),
                source,
                clause.span.map(|span| (span, "ensures clause")),
            );
        }
    }

    /// The `precondition` obligations of the host's call of `main` (`spec/12 §3`): one for each
    /// `requires` clause, under an empty path context. `main` has no parameter, so each goal is
    /// closed.
    fn host_call(&mut self, main: &'p Fun) {
        self.declaration = format!("{}.{}", self.module, main.name);
        self.within = Within::HostCall;
        self.lambdas.clear();
        let ctx = Ctx::default();
        for clause in &main.requires {
            let goal = {
                let vars = |_: &str| -> Option<Tv> { None };
                let env = Env {
                    vars: &vars,
                    it: None,
                    result: None,
                };
                self.term(&clause.term, &env)
            };
            self.site(
                ObligationKind::Precondition,
                &ctx,
                goal.map(|g| g.f),
                clause.text.clone(),
                clause.span.unwrap_or(main.span),
                None,
            );
        }
    }

    /// A `refinement` obligation over every return path: `subject`, `result` or a component
    /// of it, satisfies `refinement`.
    fn result_refinement(
        &mut self,
        ctx: &Ctx,
        leaves: &[Leaf],
        result: &Tv,
        subject: &Tv,
        refinement: &Refinement,
        source: Span,
    ) {
        let goal = {
            let vars = |name: &str| Some(own(ctx, name));
            let env = Env {
                vars: &vars,
                it: Some(subject.clone()),
                result: Some(subject.clone()),
            };
            self.term(&refinement.clause.term, &env)
        };
        let text = instantiate(&refinement.clause, "result");
        self.returns(
            ObligationKind::Refinement,
            ctx,
            leaves,
            result,
            goal,
            text,
            source,
            refinement
                .clause
                .span
                .map(|span| (span, clause_role(refinement))),
        );
    }

    /// An operation of a handler, checked against the contract of its capability's operation
    /// (`spec/10 §8`).
    fn handler_op(
        &mut self,
        handler_params: &'p [(Name, Type)],
        handler_uses: &'p [Use],
        capability: &una_core::Path,
        op: &'p una_core::HandlerOp,
    ) {
        let mut ctx = Ctx::default();
        for (name, ty) in handler_params {
            self.bind(&mut ctx, name, ty);
        }
        self.own_bindings(&mut ctx, handler_uses);
        self.uses_of.clear();
        self.lambda_binders.clear();
        let signature = self.index.operation(capability, &op.name);
        let mut renames: BTreeMap<&str, &str> = BTreeMap::new();
        if let Some(signature) = signature {
            for ((name, ty), binder) in signature.params.iter().zip(&op.params) {
                self.bind(&mut ctx, binder, ty);
                renames.insert(name.as_str(), binder.as_str());
            }
            for clause in &signature.requires {
                let vars = |name: &str| renames.get(name).map(|binder| own(&ctx, binder));
                let env = Env {
                    vars: &vars,
                    it: None,
                    result: None,
                };
                if let Some(f) = self.term(&clause.term, &env) {
                    ctx.assume(f.f);
                }
            }
        }
        let mut leaves = Vec::new();
        self.forget_loops();
        self.walk(&op.body, &ctx, &mut leaves);
        let Some(signature) = signature else {
            self.index.uncalled(
                format!("{}.{}", capability.qualified(), op.name),
                "operation",
            );
            return;
        };
        // ADR 0037 rule 2: a function value returned by a handler operation flows into the
        // operation's declared result, as a function's does into its own (flow sweep).
        self.returned_functions(&ctx, &leaves, &signature.result, None, false);
        let result = Tv {
            f: constant("result", &signature.result),
            ty: signature.result.clone(),
        };
        let Some(span) = leaves.first().map(|leaf| leaf.span) else {
            return;
        };
        for refinement in refinements(&signature.result) {
            let goal = {
                let env = Env {
                    vars: &|_| None,
                    it: Some(result.clone()),
                    result: Some(result.clone()),
                };
                self.term(&refinement.clause.term, &env)
            };
            let text = instantiate(&refinement.clause, "result");
            self.returns(
                ObligationKind::Refinement,
                &ctx,
                &leaves,
                &result,
                goal,
                text,
                span,
                refinement
                    .clause
                    .span
                    .map(|span| (span, clause_role(refinement))),
            );
        }
        for clause in &signature.ensures {
            let goal = {
                let vars = |name: &str| renames.get(name).map(|binder| own(&ctx, binder));
                let env = Env {
                    vars: &vars,
                    it: None,
                    result: Some(result.clone()),
                };
                self.term(&clause.term, &env)
            };
            self.returns(
                ObligationKind::Postcondition,
                &ctx,
                &leaves,
                &result,
                goal,
                clause.text.clone(),
                clause.span.unwrap_or(span),
                clause.span.map(|span| (span, "ensures clause")),
            );
        }
    }

    /// The body of an opaque predicate: code, whose obligations are generated as usual.
    fn opaque(&mut self, params: &'p [(Name, Type)], body: &'p Expr) {
        let mut ctx = Ctx::default();
        for (name, ty) in params {
            self.bind(&mut ctx, name, ty);
        }
        let mut leaves = Vec::new();
        self.forget_loops();
        self.walk(body, &ctx, &mut leaves);
    }

    /// Brings a binder into scope with the refinements of its type as hypotheses.
    fn bind(&mut self, ctx: &mut Ctx, name: &str, ty: &Type) {
        std::rc::Rc::make_mut(&mut ctx.types).insert(name.to_owned(), ty.clone());
        let value = own(ctx, name);
        self.assume_refinements(ctx, &value);
    }

    fn assume_refinements(&mut self, ctx: &mut Ctx, value: &Tv) {
        // A value of a fixed-width type lies in its range (`spec/18 §6`).
        if let Type::Base {
            base: Base::Fixed(int),
            ..
        } = &value.ty
            && value.f.sort() == "Int"
        {
            ctx.define(in_range(value.f.clone(), *int));
        }
        for refinement in refinements(&value.ty) {
            let env = Env {
                vars: &|_| None,
                it: Some(value.clone()),
                result: None,
            };
            if let Some(f) = self.term(&refinement.clause.term, &env) {
                ctx.assume(f.f);
            }
        }
        // ADR 0103 rule 6: the refinements of its nested positions, of the terms that project
        // them, under the tags of their variants.
        self.assume_projections(ctx, value, &[], 8);
    }

    /// The refinements of the value `result` of a call, at the callee's result type. With
    /// `edit` parameters that is `(params..., result)` (`spec/17 §4`): the callee proves the
    /// refinements of its declared result, and those of its parameters at their rebinds, so
    /// each component carries its own here, before a `use` default can take its place.
    fn assume_result(&mut self, ctx: &mut Ctx, result: &Tv) {
        self.assume_refinements(ctx, result);
        if let Type::Base {
            base: Base::Tuple(components),
            ..
        } = &result.ty
        {
            for index in 0..components.len() {
                if let Some(component) = projection(result, index) {
                    self.assume_refinements(ctx, &component);
                }
            }
        }
    }

    /// One `refinement` obligation per refinement of `goals`, of the value `x` that a binder or
    /// a component takes at `span` (`spec/12 §3`). Linear in `goals`.
    fn binder_refinements(&mut self, goals: &[Refinement], x: &Tv, span: Span, ctx: &Ctx) {
        let value_text = self.text(span);
        for refinement in goals {
            let env = Env {
                vars: &|_| None,
                it: Some(x.clone()),
                result: None,
            };
            let goal = self.term(&refinement.clause.term, &env);
            let text = instantiate(&refinement.clause, &value_text);
            self.site(
                ObligationKind::Refinement,
                ctx,
                goal.map(|g| g.f),
                text,
                span,
                refinement
                    .clause
                    .span
                    .map(|span| (span, clause_role(refinement))),
            );
        }
    }

    /// The facts on access of ADR 0103 rule 6 for the fields of `value` whose instantiated
    /// type is refined: each refinement of a field, applied to the field's term, under `guard`
    /// and, for a sum, the tag of the field's variant. Bounded by `depth`, so a recursive kind
    /// adds a bounded number of facts; linear in the fields of the kinds it reaches.
    fn assume_projections(&mut self, ctx: &mut Ctx, value: &Tv, guard: &[F], depth: usize) {
        let Type::Base {
            base: Base::Named { module, name, args },
            ..
        } = &value.ty
        else {
            return;
        };
        if depth == 0 || !args.iter().any(states_refinement) {
            return;
        }
        let variants = self.index.variant_names(module, name).len().max(1);
        let tag = if variants > 1 { self.tag(value) } else { None };
        for variant in 0..variants {
            let mut guarded = guard.to_vec();
            if let Some(tag) = &tag {
                guarded.push(F::eq(tag.clone(), F::Int(variant.to_string())));
            }
            for index in 0.. {
                let Some(field) = self.field(value, variant, index) else {
                    break;
                };
                // A field of a generic kind is encoded at its parameter's sort, which a
                // refinement of the argument does not speak of: no fact about it or below it
                // (sound, incomplete).
                if !states_refinement(&field.ty) || field.f.sort() != sort(&field.ty) {
                    continue;
                }
                for refinement in refinements(&field.ty) {
                    let env = Env {
                        vars: &|_| None,
                        it: Some(field.clone()),
                        result: None,
                    };
                    if let Some(f) = self.term(&refinement.clause.term, &env) {
                        let fact = if guarded.is_empty() {
                            f.f
                        } else {
                            F::op("=>", vec![F::and(guarded.clone()), f.f])
                        };
                        ctx.define(fact);
                    }
                }
                self.assume_projections(ctx, &field, &guarded, depth - 1);
            }
        }
    }

    // ----- expressions -----

    fn walk(&mut self, expr: &'p Expr, start: &Ctx, leaves: &mut Vec<Leaf>) {
        let mut ctx = start.clone();
        let mut next = Some(expr);
        while let Some(expr) = next {
            let expected = self.expected.take();
            let mut edges = self.edges(expr, expected.as_ref());
            next = self.step(expr, &mut ctx, &mut edges, leaves);
            self.settle(&edges);
        }
    }

    /// Walks `expr` up to the expression that goes on from it, which it gives: the body of a
    /// `let`, the last branch. `edges` answers for the values that `expr` gives a type, and
    /// each answer is taken once.
    fn step(
        &mut self,
        expr: &'p Expr,
        ctx: &mut Ctx,
        edges: &mut Edges,
        leaves: &mut Vec<Leaf>,
    ) -> Option<&'p Expr> {
        match expr {
            Expr::Atom { atom, span } => {
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: Some(self.atom(atom, ctx)),
                    span: *span,
                    returns: Vec::new(),
                    cover: Cover::Value,
                });
                None
            }
            // A `for` loop (`spec/17 §4`, `§5` rule 3; ADR 0056, amendment of
            // 2026-10-02). The body is checked once, for any iteration: the state is fresh
            // at its declared types, whose refinements are the invariant, and the context
            // of the loop is kept, since the bindings it does not update keep their values.
            // The loop's value says nothing but the types of its components, so no fact
            // about the state survives it.
            Expr::Loop {
                source,
                var,
                state,
                init,
                body,
                on_stop,
                span,
            } => {
                // `on stop` runs with the state fresh at its declared types (ADR 0116 V3):
                // its leaves give no fact, as the loop's value gives none.
                if let Some(on_stop) = on_stop {
                    let mut stop_ctx = ctx.clone();
                    for (index, (name, ty)) in on_stop.state.iter().enumerate() {
                        let held = state.get(index).map(|(_, held)| held.clone());
                        let enters = edges.take(Part::Stopped(index));
                        self.bind_from(&mut stop_ctx, held, name, ty, enters, *span);
                    }
                    let mut stop_leaves = Vec::new();
                    self.walk(&on_stop.body, &stop_ctx, &mut stop_leaves);
                    let enters = edges.take(Part::OnStop);
                    self.returned_state(&stop_ctx, &stop_leaves, &enters, *span);
                }
                // `for ever within d` (`spec/26 §7`, ADR 0116 rule 11): `d >= 1`, a
                // `refinement` obligation at `d`, in the context before the loop.
                if let LoopSource::Ever {
                    within: Some((deadline, deadline_span)),
                } = source.as_ref()
                {
                    let value = self.atom(deadline, ctx);
                    let goal = (value.f.sort() == "Int")
                        .then(|| F::op(">=", vec![value.f, F::Int("1".to_owned())]));
                    let text = format!("{} >= 1", self.text(*deadline_span));
                    self.site(
                        ObligationKind::Refinement,
                        ctx,
                        goal,
                        text,
                        *deadline_span,
                        None,
                    );
                }
                // The body assumes the state's types of the values it starts from.
                self.enter_state(edges, init, *span, ctx);
                self.states
                    .push(state.iter().map(|(_, ty)| ty.clone()).collect());
                let mut body_ctx = ctx.clone();
                let element = edges.take(Part::Element);
                self.bind_element(&mut body_ctx, source, var, element, *span);
                if let LoopSource::Range {
                    low,
                    high,
                    inclusive,
                } = source.as_ref()
                {
                    let x = own(&body_ctx, &var.0);
                    let low = self.atom(low, ctx);
                    let high = self.atom(high, ctx);
                    if x.f.sort() == low.f.sort() && x.f.sort() == high.f.sort() {
                        std::rc::Rc::make_mut(&mut body_ctx.entry)
                            .push(F::eq(x.f.clone(), low.f.clone()));
                        body_ctx.assume(F::op("<=", vec![low.f, x.f.clone()]));
                        let op = if *inclusive { "<=" } else { "<" };
                        body_ctx.assume(F::op(op, vec![x.f, high.f]));
                    }
                }
                // The body of a loop over a list runs only when the list has an element
                // (#278).
                if let LoopSource::List(list) = source.as_ref() {
                    let list = self.atom(list, ctx);
                    if let Some(length) = self.len(&list) {
                        body_ctx.assume(F::op(">=", vec![length, F::Int("1".to_owned())]));
                    }
                }
                for ((name, ty), atom) in state.iter().zip(init) {
                    self.bind(&mut body_ctx, name, ty);
                    self.loop_fresh
                        .insert(name.clone(), BTreeSet::from([source_name(name)]));
                    self.loop_collections
                        .insert(source_name(name), Collection::of(ty));
                    // A state that starts from an earlier loop's final value is fixed by
                    // no first iteration (ADR 0071 D3, #278).
                    if let Atom::Var(start) = atom
                        && self.unpinned.contains(start)
                    {
                        self.unpinned.insert(name.clone());
                    }
                }
                for ((name, _), atom) in state.iter().zip(init) {
                    let x = own(&body_ctx, name);
                    let entry = self.atom(atom, ctx);
                    if x.f.sort() == entry.f.sort() {
                        std::rc::Rc::make_mut(&mut body_ctx.entry).push(F::eq(x.f, entry.f));
                    }
                }
                // ADR 0071 D2: a length-preserving binding keeps its length at entry.
                let preserved = self.preserved(*span, state, body);
                for (((name, _), atom), kept) in state.iter().zip(init).zip(&preserved) {
                    if !kept {
                        continue;
                    }
                    let x = own(&body_ctx, name);
                    let entry = self.atom(atom, ctx);
                    // The shape frame of ADR 0120 V4: a matrix's rows and columns too.
                    let (now, then) = (self.shape_terms(&x), self.shape_terms(&entry));
                    if now.len() == then.len() {
                        for (now, then) in now.into_iter().zip(then) {
                            body_ctx.assume(F::eq(now, then));
                        }
                    }
                }
                // `for until c decreases m` (ADR 0116 V1): `c` is false in the body when it
                // is in the refinement language, and `m` is at least 0 there.
                let measure = match source.as_ref() {
                    LoopSource::Until {
                        cond,
                        holds,
                        measure,
                        decreases,
                    } => {
                        // `c` is code that runs before each iteration (`spec/26 §4` rules 2
                        // and 6), not a clause (`spec/18 §2` rule 4): it carries the
                        // obligations of code, `overflow`, `division`, `precondition` and the
                        // rest (`spec/12 §3`), at the start of an iteration, where the state
                        // is fresh at its declared types and the context of the loop is kept
                        // (#2460). Its value gives no fact here: `holds` gives it below.
                        let mut cond_leaves = Vec::new();
                        self.walk(cond, &body_ctx, &mut cond_leaves);
                        let lookup = |name: &str| {
                            body_ctx
                                .types
                                .contains_key(name)
                                .then(|| own(&body_ctx, name))
                        };
                        let env = Env {
                            vars: &lookup,
                            it: None,
                            result: None,
                        };
                        let holds = holds
                            .as_ref()
                            .and_then(|holds| self.term(&holds.term, &env));
                        let start = self.term(&measure.term, &env);
                        if let Some(holds) = holds {
                            body_ctx.assume(F::not(holds.f));
                        }
                        let goal = start
                            .as_ref()
                            .map(|m| F::op(">=", vec![m.f.clone(), F::Int("0".to_owned())]));
                        self.site(
                            ObligationKind::DecreasesBound,
                            &body_ctx,
                            goal,
                            measure.text.clone(),
                            *decreases,
                            None,
                        );
                        start.map(|start| Measure {
                            clause: measure.as_ref().clone(),
                            start: start.f,
                            state: state.iter().map(|(name, _)| name.clone()).collect(),
                            decreases: *decreases,
                        })
                    }
                    _ => None,
                };
                self.measures.push(measure.clone());
                let mut body_leaves = Vec::new();
                self.walk(body, &body_ctx, &mut body_leaves);
                self.measures.pop();
                self.states.pop();
                let enters = edges.take(Part::Body);
                self.returned_state(&body_ctx, &body_leaves, &enters, *span);
                // Each path that ends the body goes on to the next iteration: `m` is less
                // there than at the start (`decreases_step`).
                if let Some(measure) = &measure {
                    for leaf in &body_leaves {
                        let Some(tuple) = &leaf.value else {
                            continue;
                        };
                        let mut leaf_ctx = body_ctx.clone();
                        leaf_ctx.hyps = leaf.hyps.clone();
                        leaf_ctx.divisions = leaf.divisions.clone();
                        let components: Vec<Option<Tv>> = (0..measure.state.len())
                            .map(|index| projection(tuple, index))
                            .collect();
                        self.decreases_step(measure, &leaf_ctx, &components);
                    }
                }
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: None,
                    span: *span,
                    returns: Vec::new(),
                    cover: Cover::Typed(Type::Base {
                        base: Base::Tuple(state.iter().map(|(_, ty)| ty.clone()).collect()),
                        refinements: Vec::new(),
                        label: una_core::Label::public(),
                    }),
                });
                None
            }
            // `together_for x in s. e` (`spec/19 §4`): the task is checked once, for any
            // element, in the context before it, with the facts of a range on its variable
            // as in a loop. The list it makes says nothing but its type.
            Expr::TogetherFor {
                source,
                var,
                task,
                span,
            } => {
                let mut task_ctx = ctx.clone();
                let element = edges.take(Part::Element);
                self.bind_element(&mut task_ctx, source, var, element, *span);
                if let LoopSource::Range {
                    low,
                    high,
                    inclusive,
                } = source.as_ref()
                {
                    let x = own(&task_ctx, &var.0);
                    let low = self.atom(low, ctx);
                    let high = self.atom(high, ctx);
                    if x.f.sort() == low.f.sort() && x.f.sort() == high.f.sort() {
                        task_ctx.assume(F::op("<=", vec![low.f, x.f.clone()]));
                        let op = if *inclusive { "<=" } else { "<" };
                        task_ctx.assume(F::op(op, vec![x.f, high.f]));
                    }
                }
                // The binder's element type checks every value of the list; with none,
                // the list's values are unchecked (#2858).
                let enters = edges.take(Part::Task(0));
                let together_cover = match enters {
                    Enters::Into { .. } => Cover::Checked,
                    Enters::Unknown | Enters::Stays(_) => Cover::Unchecked,
                };
                let mut task_leaves = Vec::new();
                self.walk(task, &task_ctx, &mut task_leaves);
                // ADR 0103 rule 3: each task's value is an element of the list, an
                // `attempt`'s at its `Ok` position, and a function value is compared by
                // its function type (ADR 0037 rule 2, #2858).
                self.enter_leaves(&enters, &task_leaves, &task_ctx);
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: None,
                    span: *span,
                    returns: Vec::new(),
                    cover: together_cover,
                });
                None
            }
            // `first_of(e₁ | ... | eₙ)` (`spec/27 §6`, ADR 0117 Verification): each branch
            // is verified alone, in the context before the block, and each of its values
            // flows into the type of the result, which carries the facts of that type only:
            // which branch wins is timing.
            Expr::FirstOf { tasks, span } => {
                // The binder's type checks every value; with none, they are unchecked.
                let mut first_of_cover = Cover::Checked;
                for (index, task) in tasks.iter().enumerate() {
                    let mut task_leaves = Vec::new();
                    self.walk(task, ctx, &mut task_leaves);
                    let enters = edges.take(Part::Task(index));
                    self.enter_leaves(&enters, &task_leaves, ctx);
                    if !matches!(enters, Enters::Into { .. }) {
                        first_of_cover = Cover::Unchecked;
                    }
                }
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: None,
                    span: *span,
                    returns: Vec::new(),
                    cover: first_of_cover,
                });
                None
            }
            // `tasks(b) e` (`spec/27 §7`, ADR 0117 Verification): `b >= 1`, a `refinement`
            // obligation at `b`; the block runs in the current task, so it is walked as a
            // block, and its `start`s change no outer binding.
            Expr::Tasks { bound, body, .. } => {
                if let Some((bound, bound_span)) = bound {
                    let value = self.atom(bound, ctx);
                    let goal = (value.f.sort() == "Int")
                        .then(|| F::op(">=", vec![value.f, F::Int("1".to_owned())]));
                    let text = format!("{} >= 1", self.text(*bound_span));
                    self.site(
                        ObligationKind::Refinement,
                        ctx,
                        goal,
                        text,
                        *bound_span,
                        None,
                    );
                }
                Some(body)
            }
            // `start e`: `e` is verified alone, in the context of the `start`, as a
            // `together` task is; its value is `unit`, and it gives no fact.
            // `quiet e` is `e` for verification (S-39): only the trace differs.
            Expr::Quiet { body, .. } => Some(body),
            Expr::Start { task, span, .. } => {
                let mut task_leaves = Vec::new();
                self.walk(task, ctx, &mut task_leaves);
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: None,
                    span: *span,
                    returns: Vec::new(),
                    cover: Cover::Unchecked,
                });
                None
            }
            // The tasks of a `together` block outside the `let` that binds their tuple,
            // which the desugar never makes: each is checked in the context before it.
            Expr::Together { tasks, span } => {
                for (index, task) in tasks.iter().enumerate() {
                    let mut task_leaves = Vec::new();
                    self.walk(task, ctx, &mut task_leaves);
                    let enters = edges.take(Part::Task(index));
                    self.enter_leaves(&enters, &task_leaves, ctx);
                }
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: None,
                    span: *span,
                    returns: Vec::new(),
                    cover: Cover::Unchecked,
                });
                None
            }
            // `let (x, ...) = a in e`: each binder is a projection of the tuple
            // (`spec/17 §4`), with the refinements of its type.
            Expr::LetTuple {
                names,
                value,
                body,
                span,
            } => {
                let tuple = self.atom(value, ctx);
                // The components of a loop's final value are fresh (ADR 0071 D3).
                if let Atom::Var(tuple_name) = value
                    && let Some(sources) = self.loop_results.get(tuple_name).cloned()
                {
                    for ((name, _), source) in names.iter().zip(sources) {
                        self.loop_fresh
                            .insert(name.clone(), BTreeSet::from([source]));
                        self.unpinned.insert(name.clone());
                    }
                } else if let Atom::Var(tuple_name) = value
                    && let Some(sources) = self.loop_fresh.get(tuple_name).cloned()
                {
                    let unpinned = self.unpinned.contains(tuple_name);
                    for (name, _) in names {
                        self.loop_fresh.insert(name.clone(), sources.clone());
                        if unpinned {
                            self.unpinned.insert(name.clone());
                        }
                    }
                }
                let targets = edges.values();
                for (index, ((name, ty), enters)) in names.iter().zip(targets).enumerate() {
                    std::rc::Rc::make_mut(&mut ctx.types).insert(name.clone(), ty.clone());
                    let x = own(ctx, name);
                    if let Some(component) = projection(&tuple, index)
                        && component.f.sort() == x.f.sort()
                    {
                        ctx.define(F::eq(x.f.clone(), component.f.clone()));
                        if name.starts_with('%') {
                            self.defs.insert(name.clone(), component.f);
                        }
                    }
                    // The binder's type is the component's; what it states beyond it is
                    // proved here, never only assumed.
                    let held = projection(&tuple, index).map(|component| component.ty);
                    let sources = self.component_kept(&tuple, index, &[]);
                    self.taken(held.as_ref(), sources, enters, &x, *span, ctx);
                    if name.starts_with('%') {
                        // Only the top is proved here: below it, the component keeps what
                        // the tuple has.
                        let kept = self.component_kept(&tuple, index, &[]);
                        self.keep_paths(name, None, ty, kept);
                    }
                    self.assume_refinements(ctx, &x);
                }
                Some(body)
            }
            Expr::Unreachable { span, goal } => {
                // The path after the last arm is infeasible.
                self.site(
                    ObligationKind::Exhaustive,
                    ctx,
                    Some(F::Bool(false)),
                    goal.clone(),
                    *span,
                    None,
                );
                None
            }
            Expr::Let {
                name,
                ty,
                value,
                body,
                span,
                written,
            } => {
                self.taint(name, value);
                // A `quiet` expression is its body to the verifier (S-39): the facts of a
                // task construct it marks are those of the construct.
                let bound = match value.as_ref() {
                    Bound::Rhs(rhs) => Err(rhs),
                    Bound::Expr(inner) => {
                        let mut inner = inner;
                        while let Expr::Quiet { body, .. } = inner {
                            inner = body;
                        }
                        Ok(inner)
                    }
                };
                // What the binder's type states and its value has to prove: every
                // refinement where the source writes the type (`spec/12 §3`), and otherwise
                // each one that the value's own type does not carry. Below, the binder's
                // refinements are assumed, so none may be left without one of the two.
                let mut goals = if *written {
                    refinements(ty).to_vec()
                } else {
                    Vec::new()
                };
                let mut component_goals: Vec<(usize, Vec<Refinement>)> = Vec::new();
                match bound {
                    Err(rhs) => {
                        let returned = self.returned.contains(name.as_str());
                        let flows = self.rhs_flows(rhs, ty, returned, ctx);
                        if !*written && !refinements(ty).is_empty() {
                            goals = match &flows.makes {
                                Made::At(held) => una_core::flow::missing(held, ty)
                                    .into_iter()
                                    .cloned()
                                    .collect(),
                                Made::Bare(_) | Made::Built | Made::Unknown => {
                                    refinements(ty).to_vec()
                                }
                            };
                        }
                        self.rhs(name, ty, rhs, &flows, *span, ctx);
                    }
                    // The tuple of a `together` block (`spec/19 §4`): each task is checked
                    // in the context before the block, with none of its siblings' facts,
                    // and each component of the tuple is the value of one of its task's
                    // paths, so each branch's binding carries its facts after the join.
                    Ok(together @ Expr::Together { tasks, .. }) => {
                        let mut edges = self.edges(together, Some(ty));
                        std::rc::Rc::make_mut(&mut ctx.types).insert(name.clone(), ty.clone());
                        let x = own(ctx, name);
                        let base = ctx.hyps.len();
                        let mut paths = Vec::new();
                        for (index, task) in tasks.iter().enumerate() {
                            let mut task_leaves = Vec::new();
                            self.walk(task, ctx, &mut task_leaves);
                            let enters = edges.take(Part::Task(index));
                            let (Enters::Into { target, .. }, Some(component)) =
                                (&enters, projection(&x, index))
                            else {
                                self.enter_leaves(&Enters::Unknown, &task_leaves, ctx);
                                continue;
                            };
                            self.returned_functions(ctx, &task_leaves, target, Some(*span), false);
                            if !task_leaves.is_empty() {
                                let options: Vec<F> = task_leaves
                                    .iter()
                                    .map(|leaf| self.path(leaf, base, &component))
                                    .collect();
                                self.tie_join(ctx, &options);
                                let paths_of = F::or(options);
                                // A component's own refinements, over its task's paths.
                                let uncarried = uncarried(&task_leaves, None, &component.ty);
                                if !uncarried.is_empty() {
                                    let mut at = ctx.clone();
                                    at.define(paths_of.clone());
                                    self.binder_refinements(&uncarried, &component, *span, &at);
                                }
                                paths.push(paths_of);
                            }
                        }
                        self.settle(&edges);
                        for path in paths {
                            ctx.define(path);
                        }
                    }
                    Ok(inner) => {
                        self.expected = Some(ty.clone());
                        let mut inner_leaves = Vec::new();
                        self.walk(inner, ctx, &mut inner_leaves);
                        // No path of the bound expression completes, as `fail`: the rest
                        // is never reached, so it has no obligation and no return (#274).
                        if inner_leaves.is_empty() {
                            self.unreached.push(Unreached {
                                written: written.then_some(*span),
                                rest: body,
                            });
                            return None;
                        }
                        if !*written {
                            goals = uncarried(&inner_leaves, None, ty);
                        }
                        component_goals = places(ty)
                            .into_iter()
                            .filter_map(|(index, component)| {
                                let index = index?;
                                let goals = uncarried(&inner_leaves, Some(index), component);
                                (!goals.is_empty()).then_some((index, goals))
                            })
                            .collect();
                        // ADR 0037 rule 2: the value of each path flows into the binder,
                        // at the bound expression.
                        let joined = self.index.branch_joins.contains(span);
                        let flowed =
                            self.returned_functions(ctx, &inner_leaves, ty, Some(*span), joined);
                        if name.starts_with('%') {
                            self.record_paths(name, ty, &inner_leaves, &flowed);
                        }
                        std::rc::Rc::make_mut(&mut ctx.types).insert(name.clone(), ty.clone());
                        let x = own(ctx, name);
                        // `spec/03 §7`: a value in the refinement language is selfified;
                        // `and`, `or`, `implies`, `in` and `is` are branches in Core.
                        let mut locals = BTreeMap::new();
                        if let Some(value) = self.pure(inner, ctx, &mut locals)
                            && value.sort() == x.f.sort()
                        {
                            ctx.define(F::eq(x.f.clone(), value.clone()));
                            if name.starts_with('%') {
                                self.defs.insert(name.clone(), value);
                            }
                        } else if !inner_leaves.is_empty() {
                            // The binder is the value of one of the paths.
                            let base = ctx.hyps.len();
                            let paths: Vec<F> = inner_leaves
                                .iter()
                                .map(|leaf| self.path(leaf, base, &x))
                                .collect();
                            // A branch that is not in tail position: a binder of some of
                            // its paths is tied to them (#3088).
                            self.tie_join(ctx, &paths);
                            ctx.define(F::or(paths));
                        }
                        // ADR 0071 D2: after a loop, a length-preserving binding has its
                        // length at entry; the others are fresh (D3).
                        if let Expr::Loop {
                            source,
                            state,
                            init,
                            body,
                            on_stop,
                            span: loop_span,
                            ..
                        } = inner
                        {
                            // ADR 0116 V3: after a `for until` with no `stop`, `c` holds.
                            if let LoopSource::Until {
                                holds: Some(holds), ..
                            } = source.as_ref()
                                && !stops(body)
                            {
                                let lookup = |name: &str| match state
                                    .iter()
                                    .position(|(state, _)| state == name)
                                {
                                    Some(index) => projection(&x, index),
                                    None => ctx.types.contains_key(name).then(|| own(ctx, name)),
                                };
                                let env = Env {
                                    vars: &lookup,
                                    it: None,
                                    result: None,
                                };
                                if let Some(holds) = self.term(&holds.term, &env) {
                                    ctx.assume(holds.f);
                                }
                            }
                            // The loop's value is the state `on stop` returns, when
                            // there is the block (`spec/26 §5` rule 6), so the frame
                            // holds only of what the body and the block both keep.
                            let preserved = self.after(*loop_span, state, body, on_stop.as_deref());
                            let sources = state.iter().map(|(name, _)| source_name(name));
                            self.loop_results.insert(name.clone(), sources.collect());
                            for (name, ty) in state {
                                self.loop_collections
                                    .insert(source_name(name), Collection::of(ty));
                            }
                            for (index, ((_, _), atom)) in state.iter().zip(init).enumerate() {
                                let Some(component) = projection(&x, index) else {
                                    continue;
                                };
                                if !preserved.get(index).copied().unwrap_or(false) {
                                    continue;
                                }
                                let entry = self.atom(atom, ctx);
                                let (now, then) =
                                    (self.shape_terms(&component), self.shape_terms(&entry));
                                if now.len() == then.len() {
                                    for (now, then) in now.into_iter().zip(then) {
                                        ctx.define(F::eq(now, then));
                                    }
                                }
                            }
                        }
                        // The list of a `together for` has one element per task (`spec/19
                        // §4` rule 2).
                        if let Expr::TogetherFor { source, .. } = inner
                            && let Some(length) = self.len(&x)
                            && let Some(count) = self.task_count(source, ctx)
                        {
                            ctx.define(F::eq(length, count));
                        }
                    }
                }
                if name.starts_with('%') && !self.temps.contains_key(name.as_str()) {
                    let text = self.text(*span);
                    self.temps.insert(name.clone(), text);
                }
                let x = own(ctx, name);
                // An assignment's refinement is about the new value; the counterexample
                // names it apart from the value before (#277).
                self.assigned = (*written && name.contains('%')).then(|| name.clone());
                self.binder_refinements(&goals, &x, *span, ctx);
                self.assigned = None;
                // The binders that take a tuple apart assume its components' refinements.
                for (index, goals) in component_goals {
                    if let Some(component) = projection(&x, index) {
                        self.binder_refinements(&goals, &component, *span, ctx);
                    }
                }
                self.assume_refinements(ctx, &x);
                Some(body)
            }
            Expr::If {
                cond,
                then,
                otherwise,
            } => {
                let condition = self.atom(cond, ctx).f;
                let mut then_ctx = ctx.clone();
                then_ctx.assume(condition.clone());
                self.walk(then, &then_ctx, leaves);
                ctx.assume(F::not(condition));
                Some(otherwise)
            }
            Expr::Case {
                scrutinee,
                arms,
                otherwise,
            } => {
                let value = self.atom(scrutinee, ctx);
                for arm in arms {
                    let mut arm_ctx = ctx.clone();
                    if let Some(tag) = self.tag(&value) {
                        arm_ctx.assume(F::eq(tag, F::Int(arm.ctor.index.to_string())));
                    }
                    for (index, bind) in arm.binds.iter().enumerate() {
                        let Some(bind) = bind else {
                            continue;
                        };
                        // The binder has the field's type, which is what it holds. With none
                        // found it has no type and no fact: a refinement it flows into is
                        // proved there.
                        let Some(field_ty) = self.index.held_type(&value.ty, arm.ctor.index, index)
                        else {
                            std::rc::Rc::make_mut(&mut arm_ctx.types).remove(bind.as_str());
                            continue;
                        };
                        std::rc::Rc::make_mut(&mut arm_ctx.types)
                            .insert(bind.clone(), field_ty.clone());
                        // A temporary that unwraps the value of `if none` or `if error`
                        // shows as the expression it unwraps (final review F-004).
                        if bind.starts_with('%')
                            && !self.temps.contains_key(bind.as_str())
                            && let Atom::Var(scrutinee) = scrutinee
                        {
                            let shown = self.show_name(scrutinee);
                            self.temps.insert(bind.clone(), shown);
                        }
                        let x = own(&arm_ctx, bind);
                        if let Some(field) = self.field(&value, arm.ctor.index, index) {
                            arm_ctx.define(F::eq(x.f.clone(), field.f));
                        }
                        self.assume_refinements(&mut arm_ctx, &x);
                    }
                    self.walk(&arm.body, &arm_ctx, leaves);
                }
                let Some(otherwise) = otherwise else {
                    return None;
                };
                if let Some(tag) = self.tag(&value) {
                    for arm in arms {
                        ctx.assume(F::not(F::eq(
                            tag.clone(),
                            F::Int(arm.ctor.index.to_string()),
                        )));
                    }
                }
                Some(otherwise)
            }
            Expr::Fail {
                ctor: _,
                args,
                arg_spans,
                span,
            } => {
                let values: Vec<Tv> = args.iter().map(|a| self.atom(a, ctx)).collect();
                let fields = Arguments::Each(edges.values());
                self.enter(&fields, Order::PerArgument, &values, arg_spans, *span, ctx);
                None
            }
            // `skip` or `stop`: the path leaves the body with the state, whose refinements
            // its rebinds already proved (ADR 0116 V2); the loop's value says nothing but
            // their types.
            Expr::Exit { tag, state, span } => {
                self.enter_state(edges, state, *span, ctx);
                if *tag == una_core::ExitTag::Next
                    && let Some(Some(measure)) = self.measures.last().cloned()
                {
                    let components: Vec<Option<Tv>> = state
                        .iter()
                        .map(|atom| Some(self.atom(atom, ctx)))
                        .collect();
                    self.decreases_step(&measure, ctx, &components);
                }
                None
            }
            Expr::Handle {
                body,
                error: _,
                handler,
            } => {
                self.walk(body, ctx, leaves);
                Some(handler)
            }
            // `e within d` (`spec/27 §5`, ADR 0117 rule 5): `d >= 1`, a `refinement`
            // obligation at `d`; on success the facts of `e` hold as without the deadline,
            // and a time-out carries none, as any failure.
            Expr::Within {
                deadline,
                deadline_span,
                body,
                ..
            } => {
                let value = self.atom(deadline, ctx);
                let goal = (value.f.sort() == "Int")
                    .then(|| F::op(">=", vec![value.f, F::Int("1".to_owned())]));
                let text = format!("{} >= 1", self.text(*deadline_span));
                self.site(
                    ObligationKind::Refinement,
                    ctx,
                    goal,
                    text,
                    *deadline_span,
                    None,
                );
                Some(body)
            }
            Expr::Attempt { body, span } => {
                let mut returns = Vec::new();
                self.walk(body, ctx, &mut returns);
                leaves.push(Leaf {
                    hyps: ctx.hyps.clone(),
                    divisions: ctx.divisions.clone(),
                    value: None,
                    span: *span,
                    returns,
                    cover: Cover::Attempt,
                });
                None
            }
            Expr::With { cap, source, body } => {
                let holds = match source {
                    Source::Rebind(other) => ctx.binding(other),
                    Source::Handler {
                        handler,
                        args,
                        arg_spans,
                        span,
                        ..
                    } => {
                        let key = (handler.module.as_str(), handler.name.as_str());
                        let values: Vec<Tv> = args.iter().map(|a| self.atom(a, ctx)).collect();
                        let targets = Arguments::Each(edges.values());
                        self.enter(&targets, Order::PerArgument, &values, arg_spans, *span, ctx);
                        if let Some(params) = self.index.handlers.get(&key).copied() {
                            // ADR 0092 rule 3: the handler's bindings receive the
                            // context's, and it is charged where it is installed.
                            self.effect_call(
                                ctx,
                                key,
                                params,
                                &values,
                                *span,
                                &EffectAt::With(handler.name.clone()),
                            );
                        } else if key == (una_core::LIMIT_MODULE, una_core::LIMITER) {
                            // `limiter(at_most, per, waiting)` of `std.limit` (ADR 0117
                            // rule 9, `spec/27 §10`): the engines provide it, so Core
                            // declares no handler; its installation carries
                            // `at_most >= 1`, `per >= 1` and `waiting >= 0`, a
                            // `refinement` obligation at each argument.
                            let bounds = ["1", "1", "0"];
                            for ((arg, arg_span), bound) in args.iter().zip(arg_spans).zip(bounds) {
                                let value = self.atom(arg, ctx);
                                let goal = (value.f.sort() == "Int")
                                    .then(|| F::op(">=", vec![value.f, F::Int(bound.to_owned())]));
                                let text = format!("{} >= {bound}", self.text(*arg_span));
                                self.site(
                                    ObligationKind::Refinement,
                                    ctx,
                                    goal,
                                    text,
                                    *arg_span,
                                    None,
                                );
                            }
                        }
                        None
                    }
                };
                std::rc::Rc::make_mut(&mut ctx.caps).push((cap.clone(), holds));
                Some(body)
            }
        }
    }

    /// `x is Ok implies ...` for the value `x` of an `attempt`: `Ok` is a normal return of the
    /// attempted call (`spec/06 §5`), so the facts of one of its return paths hold, among them
    /// the callee's `ensures`, and `x.value` is its value; `Err` carries nothing, as failures
    /// have no postcondition (`spec/04 §2`).
    fn attempted(&self, x: &Tv, leaf: &Leaf) -> Option<F> {
        if leaf.returns.is_empty() {
            return None;
        }
        let tag = self.tag(x)?;
        let payload = self.field(x, 0, 0)?;
        let base = leaf.hyps.len();
        let paths: Vec<F> = leaf
            .returns
            .iter()
            .map(|path| self.path(path, base, &payload))
            .collect();
        Some(F::op(
            "=>",
            vec![F::eq(tag, F::Int("0".to_owned())), F::or(paths)],
        ))
    }

    /// One path of an expression as a formula: its facts after the first `base` hypotheses,
    /// and `x` equal to its value, or for an `attempt`, to what the call returned.
    fn path(&self, leaf: &Leaf, base: usize, x: &Tv) -> F {
        let mut parts: Vec<F> = leaf.hyps.iter().skip(base).map(|h| h.f.clone()).collect();
        if let Some(value) = &leaf.value
            && value.f.sort() == x.f.sort()
        {
            parts.push(F::eq(x.f.clone(), value.f.clone()));
        }
        if let Some(ok) = self.attempted(x, leaf) {
            parts.push(ok);
        }
        F::and(parts)
    }

    /// A pure expression of Core as one term, when it is one: atoms, primitives and fields
    /// bound by `let`, `if`, and `case` on a single variant without bindings, which is how
    /// `and`, `or`, `implies`, `in` and `is` elaborate.
    fn pure(&mut self, expr: &Expr, ctx: &Ctx, locals: &mut BTreeMap<String, Tv>) -> Option<F> {
        let value = |walker: &mut Self, atom: &Atom, locals: &BTreeMap<String, Tv>| match atom {
            Atom::Var(name) => locals.get(name).cloned().unwrap_or_else(|| own(ctx, name)),
            other => walker.atom(other, ctx),
        };
        match expr {
            Expr::Atom { atom, .. } => Some(value(self, atom, locals).f),
            Expr::Let {
                name,
                ty,
                value: bound,
                body,
                ..
            } => {
                let Bound::Rhs(rhs) = bound.as_ref() else {
                    return None;
                };
                let bound_value = match rhs {
                    Rhs::Atom(atom) => value(self, atom, locals),
                    Rhs::Prim { prim, args, .. } => {
                        let values: Vec<Tv> = args.iter().map(|a| value(self, a, locals)).collect();
                        Tv {
                            f: self.prim(*prim, &values)?,
                            ty: ty.clone(),
                        }
                    }
                    Rhs::Field {
                        value: record,
                        index,
                        ..
                    } => {
                        let record = value(self, record, locals);
                        self.field(&record, 0, *index)?
                    }
                    _ => return None,
                };
                locals.insert(name.clone(), bound_value);
                self.pure(body, ctx, locals)
            }
            Expr::If {
                cond,
                then,
                otherwise,
            } => {
                let condition = value(self, cond, locals).f;
                let then = self.pure(then, ctx, locals)?;
                let otherwise = self.pure(otherwise, ctx, locals)?;
                Some(F::op("ite", vec![condition, then, otherwise]))
            }
            Expr::Case {
                scrutinee,
                arms,
                otherwise: Some(otherwise),
            } => {
                let [arm] = arms.as_slice() else {
                    return None;
                };
                if arm.binds.iter().any(Option::is_some) {
                    return None;
                }
                let scrutinee = value(self, scrutinee, locals);
                let test = F::eq(self.tag(&scrutinee)?, F::Int(arm.ctor.index.to_string()));
                let then = self.pure(&arm.body, ctx, locals)?;
                let otherwise = self.pure(otherwise, ctx, locals)?;
                Some(F::op("ite", vec![test, then, otherwise]))
            }
            _ => None,
        }
    }

    /// The values `state` of a loop's state bindings, before the loop or at the end of an
    /// iteration (`spec/26 §3`): the body assumes the bindings' types of them, so what the own
    /// type of each does not carry is proved here. The elaborator gives both the binding's
    /// type, which leaves nothing.
    fn enter_state(&mut self, edges: &mut Edges, state: &[Atom], span: Span, ctx: &Ctx) {
        let values: Vec<Tv> = state.iter().map(|atom| self.atom(atom, ctx)).collect();
        let targets = Arguments::Each(edges.values());
        self.enter(&targets, Order::PerArgument, &values, &[], span, ctx);
    }

    /// The values that the paths `leaves` of a task return, each at its own expression, into
    /// what the task's block answers for them (ADR 0103 rule 3, `spec/27 §6`): an `attempt`'s at
    /// its `Ok` position (#2858).
    fn enter_leaves(&mut self, enters: &Enters, leaves: &[Leaf], entry: &Ctx) {
        for leaf in leaves {
            match (&leaf.value, enters) {
                (Some(value), _) => {
                    let mut ctx = entry.clone();
                    ctx.hyps = leaf.hyps.clone();
                    self.enter_one(enters.clone(), value, leaf.span, &ctx);
                }
                (None, Enters::Into { target, .. }) => {
                    self.valueless_flows(entry, leaf, target, None, true);
                }
                // The block's own value has no type then, and the flow of it is refused.
                (None, Enters::Unknown | Enters::Stays(_)) => {}
            }
        }
    }

    /// `let x: ty = rhs`: the obligations of the right-hand side, then its facts.
    /// `flows` is what its form answers ([`Walker::rhs_flows`]).
    fn rhs(
        &mut self,
        name: &str,
        ty: &Type,
        rhs: &'p Rhs,
        flows: &RhsFlows,
        span: Span,
        ctx: &mut Ctx,
    ) {
        // ADR 0037 rule 2 and ADR 0103 rule 4: the value flows into the binder's type, whatever
        // form it has: its function types and its nested positions. A binder at the value's own
        // type gives none. The refinements of either side count: a contravariant or invariant
        // position proves the value's.
        match rhs {
            Rhs::Atom(atom) => {
                let value = self.atom(atom, ctx);
                let who = self.who(&value);
                let mut settled = Vec::new();
                for origin in self.origins(&value) {
                    let mut flow = Flow::new(origin);
                    flow.part(self, |walker, source| {
                        walker.value_flow(source, ty, &who, span, ctx);
                    });
                    settled.push(flow.end(ty));
                }
                if name.starts_with('%') {
                    for (index, own) in places(ty) {
                        let kept = match index {
                            None => settled.clone(),
                            Some(index) => self.component_kept(&value, index, &settled),
                        };
                        self.keep_paths(name, index, own, kept);
                    }
                }
            }
            Rhs::Prim { .. }
            | Rhs::Call { .. }
            | Rhs::Apply { .. }
            | Rhs::Op { .. }
            | Rhs::Field { .. }
            | Rhs::Checked { .. }
            | Rhs::Declassify { .. } => {
                let made = match &flows.makes {
                    Made::At(made) => Some(made.clone()),
                    // Nothing it holds has a refinement or a function type.
                    Made::Bare(_) => Some(unrefined(ty)),
                    Made::Unknown => {
                        self.unknown_flow(ty, span, span, ctx);
                        None
                    }
                    Made::Built => None,
                };
                if let Some(made) = made {
                    let who = Who {
                        name: self.text(span),
                        params: Vec::new(),
                    };
                    let made = self.at_base(rhs, ty).unwrap_or(made);
                    let mut flow = Flow::new(Kept::origin(made));
                    flow.part(self, |walker, made| {
                        walker.value_flow(made, ty, &who, span, ctx);
                    });
                    // With nothing left out, the value is proved at `ty`, the binder's own type.
                    if flow.left_out() && name.starts_with('%') {
                        let kept = flow.end(ty);
                        for (index, own) in places(ty) {
                            let kept = match index {
                                None => Some(kept.clone()),
                                Some(index) => kept.component(index),
                            };
                            self.keep_paths(name, index, own, kept.into_iter().collect());
                        }
                    }
                }
            }
            // Built at the binder's type from their arguments, below: each component, each field
            // at the binder's type arguments, each element (ADR 0103 rule 3).
            Rhs::Tuple(_) | Rhs::Construct { .. } | Rhs::List(_) => {}
            // Its own type flows into the binder's once its body is walked, below.
            Rhs::Lambda { .. } => {}
        }
        std::rc::Rc::make_mut(&mut ctx.types).insert(name.to_owned(), ty.clone());
        let x = own(ctx, name);
        // Every argument, into what the form answers for it: the one place that does.
        let (atoms, spans) = forms::arguments(rhs, span);
        let values: Vec<Tv> = atoms.iter().map(|atom| self.atom(atom, ctx)).collect();
        let kept = self.enter(&flows.arguments, flows.order, &values, &spans, span, ctx);
        if let Rhs::Tuple(_) = rhs
            && name.starts_with('%')
        {
            for ((index, own), kept) in places(ty).into_iter().zip(kept) {
                self.keep_paths(name, index, own, kept);
            }
        }
        match rhs {
            Rhs::Atom(atom) => {
                // ADR 0109 rule 3: an `Int` literal outside the tagged range, which
                // elaboration binds at its span in a `systems` package.
                self.literal_site(ty, atom, span, ctx);
                let value = self.atom(atom, ctx);
                if value.f.sort() == x.f.sort() {
                    let definition = F::eq(x.f.clone(), value.f.clone());
                    if definition.mentions_float() {
                        self.let_defs.insert(definition.clone());
                    }
                    ctx.define(definition);
                    if name.starts_with('%') {
                        self.defs.insert(name.to_owned(), value.f);
                    }
                }
                self.show_temp(name, atom);
            }
            Rhs::Prim {
                prim,
                args,
                arg_spans,
                span,
            } => {
                let values: Vec<Tv> = args.iter().map(|a| self.atom(a, ctx)).collect();
                if matches!(prim, Prim::Div | Prim::Mod)
                    && let (Some(divisor), Some(divisor_atom)) = (values.get(1), args.get(1))
                    && !matches!(divisor_atom, Atom::Int(digits) if digits.trim_start_matches('-') != "0")
                    // A negated literal, as in `a / -1`, is a nonzero literal divisor, as the
                    // checker reads it (`spec/12 §3`).
                    && !nonzero_literal(&divisor.f)
                    && !matches!(divisor_atom, Atom::Var(name) if self.defs.get(name).is_some_and(nonzero_literal))
                {
                    let text = format!(
                        "{} != 0",
                        arg_spans.get(1).map_or_else(String::new, |s| self.text(*s))
                    );
                    self.site(
                        ObligationKind::Division,
                        ctx,
                        Some(F::not(F::eq(divisor.f.clone(), F::Int("0".to_owned())))),
                        text,
                        *span,
                        None,
                    );
                    std::rc::Rc::make_mut(&mut ctx.divisions).push((divisor.f.clone(), *span));
                }
                self.decimal_sites(*prim, args, &values, arg_spans, *span, ctx);
                self.coefficient_sites(*prim, args, &values, arg_spans, &x, *span, ctx);
                self.fixed_sites(ty, *prim, args, &values, arg_spans, *span, ctx);
                if let Prim::Fixed(op, int) = prim {
                    self.fixed_facts(*op, *int, args, &values, &x.f, ctx);
                }
                if let Prim::Map(op) = prim {
                    self.map_facts(*op, &values, &x, ctx);
                }
                if let Prim::Seq(op) = prim {
                    self.seq_facts(*op, &values, &x, ctx);
                }
                if let Prim::Priority(op) = prim {
                    self.priority_facts(*op, &values, &x, ctx);
                }
                // ADR 0119 V2 to V4: the facts of an operation of a set, a hash set or a hash
                // map.
                if matches!(prim, Prim::Set(_) | Prim::HashSet(_) | Prim::HashMap(_)) {
                    self.table_facts(*prim, &values, &x, ctx);
                }
                // ADR 0119 rule 14 and V2: the range and size preconditions of a bit set, then
                // the facts of its operation.
                if let Prim::BitSet(op) = prim {
                    self.bit_set_sites(*op, &values, arg_spans, *span, ctx);
                    self.bit_set_facts(*op, &values, &x, ctx);
                }
                if let Some(value) = self.prim(*prim, &values)
                    && value.sort() == x.f.sort()
                {
                    let definition = F::eq(x.f.clone(), value.clone());
                    if definition.mentions_float() {
                        self.let_defs.insert(definition.clone());
                    }
                    ctx.define(definition);
                    if name.starts_with('%') {
                        self.defs.insert(name.to_owned(), value);
                    }
                    let texts: Vec<String> = arg_spans.iter().map(|s| self.text(*s)).collect();
                    if name.starts_with('%') {
                        self.temps
                            .insert(name.to_owned(), prim_text(*prim, &texts, &self.text(*span)));
                    }
                }
            }
            Rhs::Call {
                function,
                type_args,
                args,
                arg_spans,
                span,
            } => {
                let values: Vec<Tv> = args.iter().map(|a| self.atom(a, ctx)).collect();
                let key = (function.module.as_str(), function.name.as_str());
                // ADR 0092 rule 3: the callee's bindings receive the caller's of the same
                // name, and promise their own conditions.
                if let Some(contract) = self.index.contracts.get(&key) {
                    self.effect_call(
                        ctx,
                        key,
                        contract.params,
                        &values,
                        *span,
                        &EffectAt::Call(function.name.clone()),
                    );
                    let library = self.index.library.contains(&key);
                    let of = self.index.uses_of.get(&key).copied().unwrap_or(&[]);
                    for ((param, _), (atom, value)) in
                        contract.params.iter().zip(args.iter().zip(&values))
                    {
                        // A `uses of` parameter of the function walked is charged wherever it
                        // is passed, since its argument may run any of the bindings.
                        let held = matches!(atom, Atom::Var(name) if self.uses_of.contains(name));
                        if library || of.contains(param) || held {
                            self.passed_function(ctx, atom, value, *span);
                        }
                    }
                }
                if let Some(contract) = self.index.contracts.get(&key) {
                    // A generic callee's parameters, at its type arguments, for the flows of
                    // function values (ADR 0037 rule 2).
                    let params: Vec<(Name, Type)> = contract
                        .params
                        .iter()
                        .map(|(name, ty)| {
                            (
                                name.clone(),
                                substitute(ty, contract.type_params, type_args),
                            )
                        })
                        .collect();
                    let result = substitute(contract.result, contract.type_params, type_args);
                    let contract = Contract {
                        params: &params,
                        instantiated_result: Some(&result),
                        ..*contract
                    };
                    self.call(&contract, &values, arg_spans, *span, &x, ctx);
                    // ADR 0103 rule 6: a generic callee's result at refined type arguments
                    // carries their refinements. It returns only values it was given at those
                    // types, each a flow with its obligation, as `fold`'s accumulator is
                    // `initial` or a result of `step`.
                    if !contract.type_params.is_empty() && states_refinement(&result) {
                        let value = Tv {
                            f: x.f.clone(),
                            ty: result.clone(),
                        };
                        self.assume_result(ctx, &value);
                    }
                    if is_prelude(&function.module) {
                        self.text_facts(&function.name, &values, &x, ctx);
                        self.dense_facts(&function.name, &values, &x, ctx);
                        // ADR 0109 rule 3: after the callee's `ensures`, which bound `abs`.
                        self.prelude_site(&function.name, &x, arg_spans, *span, ctx);
                    }
                    // ADR 0119 rule 14: `empty_bit_set(size: n)` ensures `result.size == n`
                    // and `result.len == 0`, which its declaration cannot write until V5: facts
                    // after the call's precondition, as its `ensures` would be.
                    if key == (una_core::COLLECTIONS_MODULE, "empty_bit_set")
                        && x.f.sort() == BITSET
                        && let Some(size) = values.first()
                    {
                        ctx.assume(F::eq(size_of(&x.f), size.f.clone()));
                        ctx.assume(F::eq(len_of(&x.f), F::Int("0".to_owned())));
                    }
                    // ADR 0119 rules 5 to 13 and 16: each empty collection `ensures result.len
                    // == 0`, and a conversion to a set or a table `ensures result.len <=
                    // xs.len`, which the declarations do not write.
                    if function.module == una_core::COLLECTIONS_MODULE
                        && let Some(len) = self.len(&x)
                    {
                        match function.name.as_str() {
                            "empty_stack" | "empty_queue" | "empty_set" | "empty_hash_map"
                            | "empty_hash_set" | "lowest_first" | "highest_first" => {
                                ctx.assume(F::eq(len, F::Int("0".to_owned())));
                            }
                            "to_set" | "to_hash_set" | "to_hash_map" => {
                                if let Some(list) = values.first().and_then(|xs| self.len(xs)) {
                                    ctx.assume(F::op("<=", vec![len, list]));
                                }
                            }
                            _ => {}
                        }
                    }
                } else if let Some((params, formula)) = self.index.predicates.get(&key) {
                    let predicate = self.predicate(function, params, *formula, &values);
                    if let Some(predicate) = predicate {
                        ctx.define(F::eq(x.f.clone(), predicate));
                    }
                }
            }
            // ADR 0037 rule 7: a call through a function value proves the refinements of its
            // parameters at the arguments and assumes those of its result (T-App).
            Rhs::Apply { callee, span, .. } => {
                let callee_atom = callee;
                let callee = self.atom(callee, ctx);
                // ADR 0092 rule 3, as amended: a call of a function value performs its type's
                // `uses` through the caller's bindings, and a function type has no conditions.
                // A `uses of` parameter's argument runs through any of the bindings.
                if let Atom::Var(name) = callee_atom
                    && self.uses_of.contains(name)
                {
                    self.every_condition(ctx, *span, &EffectAt::Value);
                }
                if let Type::Fn { uses, .. } = &callee.ty {
                    for usage in uses {
                        self.effect_sites(
                            ctx,
                            &usage.cap,
                            &usage.ops,
                            &|_, _| None,
                            *span,
                            &EffectAt::Value,
                        );
                    }
                }
                if let Type::Fn { result, .. } = &callee.ty {
                    let value = Tv {
                        f: x.f.clone(),
                        ty: (**result).clone(),
                    };
                    self.assume_refinements(ctx, &value);
                }
            }
            Rhs::Op {
                cap,
                capability_path,
                op,
                args,
                arg_spans,
                span,
                ..
            } => {
                let values: Vec<Tv> = args.iter().map(|a| self.atom(a, ctx)).collect();
                // ADR 0092 rule 3: the operation runs where its binding's condition holds.
                self.effect_sites(
                    ctx,
                    cap,
                    std::slice::from_ref(op),
                    &|_, _| None,
                    *span,
                    &EffectAt::Operation,
                );
                let signature = self.index.operation(capability_path, op);
                if let Some(signature) = signature {
                    let contract = Contract {
                        type_params: &[],
                        params: &signature.params,
                        result: &signature.result,
                        requires: &signature.requires,
                        ensures: &signature.ensures,
                        fails: signature.fails.as_deref(),
                        instantiated_result: None,
                    };
                    self.call(&contract, &values, arg_spans, *span, &x, ctx);
                }
            }
            Rhs::Construct { ctor, args, .. } => {
                if let Some(tag) = self.tag(&x) {
                    ctx.define(F::eq(tag, F::Int(ctor.index.to_string())));
                }
                for (index, atom) in args.iter().enumerate() {
                    let value = self.atom(atom, ctx);
                    if let Some(field) = self.field(&x, ctor.index, index)
                        && field.f.sort() == value.f.sort()
                    {
                        ctx.define(F::eq(field.f, value.f));
                    }
                }
            }
            Rhs::Field { value, index, .. } => {
                let record = self.atom(value, ctx);
                if let Some(projection) = self.field(&record, 0, *index)
                    && projection.f.sort() == x.f.sort()
                {
                    ctx.define(F::eq(x.f.clone(), projection.f.clone()));
                    if name.starts_with('%') {
                        self.defs.insert(name.to_owned(), projection.f);
                    }
                }
            }
            // `(a, ...)`: each projection of the binder is a component (`spec/17 §4`).
            Rhs::Tuple(items) => {
                for (index, atom) in items.iter().enumerate() {
                    let value = self.atom(atom, ctx);
                    if let Some(component) = projection(&x, index)
                        && component.f.sort() == value.f.sort()
                    {
                        ctx.define(F::eq(component.f, value.f));
                    }
                }
            }
            Rhs::List(items) => {
                if let Some(len) = self.len(&x) {
                    ctx.define(F::eq(len, F::Int(items.len().to_string())));
                }
            }
            Rhs::Lambda {
                params,
                body,
                function,
            } => {
                // ADR 0109 rule 3: `abs` or `sum` of the prelude used as a value.
                if let Some(path) = function {
                    self.prelude_value_site(path, span, ctx);
                }
                self.lambda_binders.insert(name.to_owned());
                let mut inner = ctx.clone();
                for (param, ty) in params {
                    self.bind(&mut inner, param, ty);
                }
                let mut leaves = Vec::new();
                let names = function
                    .as_ref()
                    .map(|_| params.iter().map(|(p, _)| source_name(p)).collect());
                let eta = std::mem::replace(&mut self.eta, names);
                let eta_name = std::mem::replace(
                    &mut self.eta_name,
                    function.as_ref().map(|f| f.name.clone()),
                );
                self.walk(body, &inner, &mut leaves);
                self.eta = eta;
                self.eta_name = eta_name;
                let who = Who {
                    name: function
                        .as_ref()
                        .map_or_else(|| "the lambda".to_owned(), |f| f.name.clone()),
                    params: params.iter().map(|(p, _)| source_name(p)).collect(),
                };
                // The paths of a lambda of the source return the result its binder expects
                // (`spec/12 §3`, returns).
                if let Some(expected) = &flows.returns {
                    self.lambda_result(&inner, &leaves, expected, &who, span);
                }
                // Then its own type flows into its binder's.
                match &flows.makes {
                    Made::At(own) => self.value_flow(own, ty, &who, span, ctx),
                    Made::Bare(_) | Made::Built | Made::Unknown => {
                        self.unchecked_flow(ctx, "", &who.name, ty, span);
                    }
                }
                if name.starts_with('%') {
                    self.lambdas.insert(name.to_owned(), who);
                }
            }
            Rhs::Checked {
                value,
                it,
                predicate,
                formula,
                ..
            } => {
                let checked = self.atom(value, ctx);
                // The predicate runs (`spec/03 §4`, `spec/06 §6`): it is walked as code, with
                // `it` the checked value, so each argument it passes to a predicate's refined
                // parameter is a `refinement` obligation (`spec/12 §3`), whose fact the
                // predicate's body assumes (#2863). It computes exactly (`spec/18 §2` rule 4),
                // so no `overflow` obligation. Its value gives no fact here: `formula` gives it
                // below.
                let mut predicate_ctx = ctx.clone();
                self.bind(&mut predicate_ctx, it, &checked.ty);
                let bound = own(&predicate_ctx, it);
                if bound.f.sort() == checked.f.sort() {
                    predicate_ctx.define(F::eq(bound.f, checked.f.clone()));
                }
                let exact = std::mem::replace(&mut self.exact, true);
                // The joins of the predicate's body tie its own binders, for its own
                // obligations, and none of its facts reaches the code after it; the caller's
                // ties stay out of it, so that no name of either can reach the other (#3088).
                let join_binders = std::mem::take(&mut self.join_binders);
                let mut predicate_leaves = Vec::new();
                self.walk(predicate, &predicate_ctx, &mut predicate_leaves);
                self.join_binders = join_binders;
                self.exact = exact;
                let env = Env {
                    vars: &|name| Some(own(ctx, name)),
                    it: Some(checked.clone()),
                    result: None,
                };
                if let Some(fact) = self.term(formula, &env) {
                    ctx.assume(fact.f);
                }
                if checked.f.sort() == x.f.sort() {
                    ctx.define(F::eq(x.f.clone(), checked.f));
                }
            }
            Rhs::Declassify {
                policy,
                via,
                arg,
                span,
                ..
            } => {
                // ADR 0092 rule 3: a policy uses as its `via` function does, so the call runs
                // the `via` with the caller's bindings: a call of it that passes them.
                let via_key = (via.module.as_str(), via.name.as_str());
                if let Some(contract) = self.index.contracts.get(&via_key) {
                    let value = self.atom(arg, ctx);
                    self.effect_call(
                        ctx,
                        via_key,
                        contract.params,
                        std::slice::from_ref(&value),
                        *span,
                        &EffectAt::Call(via.name.clone()),
                    );
                } else {
                    self.index.uncalled(via.qualified(), "function");
                }
                let key = (policy.module.as_str(), policy.name.as_str());
                if let Some((_, to)) = self.index.policies.get(&key) {
                    let result = Tv {
                        f: x.f.clone(),
                        ty: (*to).clone(),
                    };
                    self.assume_refinements(ctx, &result);
                }
            }
        }
    }

    /// A call of a function or an operation, whose arguments [`Walker::enter`] took: its
    /// `requires`, then the refinements of its result and its `ensures` as facts about `x` (T-Call, T-Op).
    fn call(
        &mut self,
        contract: &Contract<'_>,
        values: &[Tv],
        arg_spans: &[Span],
        span: Span,
        x: &Tv,
        ctx: &mut Ctx,
    ) {
        let by_name: BTreeMap<&str, Tv> = contract
            .params
            .iter()
            .zip(values)
            .map(|((name, _), value)| (name.as_str(), value.clone()))
            .collect();
        // In the lambda that stands for a function value, every argument spans the value's
        // name, so the goal text names the lambda's parameters instead (R-032).
        let texts: BTreeMap<&str, String> = contract
            .params
            .iter()
            .zip(arg_spans)
            .enumerate()
            .map(|(index, ((name, _), span))| {
                let text = self
                    .eta
                    .as_ref()
                    .and_then(|names| names.get(index).cloned())
                    .unwrap_or_else(|| self.text(*span));
                (name.as_str(), text)
            })
            .collect();
        let vars = |name: &str| by_name.get(name).cloned();
        // Issue #106 (V12-003): the repair of a function value's precondition guards the
        // conjunction of every `requires`, so applying it settles them all, and uses a named
        // helper with a handling clause when the function can fail, since a failing call must
        // be a whole statement (U3013).
        let shown: Vec<String> = contract
            .requires
            .iter()
            .map(|clause| {
                written_text(clause, &|term| match term {
                    Term::Var(name) => texts.get(name.as_str()).cloned(),
                    _ => None,
                })
            })
            .collect();
        let all = shown.join(" and ");
        // The label of the parameters the precondition reads, which a guard on it branches on.
        let read = std::cell::RefCell::new(BTreeSet::new());
        for clause in contract.requires {
            print_term_with(&clause.term, &|term| {
                if let Term::Var(name) = term {
                    read.borrow_mut().insert(name.clone());
                }
                None
            });
        }
        let read = read.into_inner();
        let guard_label = contract
            .params
            .iter()
            .filter(|(param, _)| read.contains(param.as_str()))
            .fold(una_core::Label::public(), |label, (_, ty)| {
                label.join(&type_label(ty).concrete())
            });
        let value_repair = self.eta.as_ref().zip(self.eta_name.clone()).map(|(params, name)| {
            let args = params.join(", ");
            let repair = match contract.fails {
                None => format!(
                    "pass a lambda that calls `{name}` only where `{all}` holds, as in `fn({args}) -> if {all} then {name}({args}) else ...`"
                ),
                // A guard on labeled data around a call that can fail reveals that data through
                // the failure (U4002), so no helper checks: the repair says so instead (#126).
                Some(_) if !guard_label.is_public() => format!(
                    "`{name}` can fail, and `{all}` reads `{guard_label}` data, so a guard around the call would reveal that data through its failure (U4002): pass a function whose type has no precondition and that cannot fail on these values, or make `{name}`'s precondition hold for every argument"
                ),
                Some(kind) => {
                    let kind = kind.rsplit('.').next().unwrap_or(kind);
                    let typed: Vec<String> = params
                        .iter()
                        .zip(contract.params)
                        .map(|(param, (_, ty))| format!("{param}: {}", written_type(ty)))
                        .collect();
                    // The types as the value's use instantiates them, labels and refinements
                    // included, so the helper checks once written (P-1, #126).
                    format!(
                        "pass a named function that calls `{name}` only where `{all}` holds: `{name}_where_defined({}) -> {} fails {kind}`, whose body is `if {all}` with `let v = {name}({args})`, `if error pass` and `v` in its block, and a value in its `else` block",
                        typed.join(", "),
                        written_type(contract.instantiated_result.unwrap_or(contract.result))
                    )
                }
            };
            (name, repair)
        });
        for clause in contract.requires {
            let env = Env {
                vars: &vars,
                it: None,
                result: None,
            };
            let goal = self.term(&clause.term, &env);
            let text = written_text(clause, &|term| match term {
                Term::Var(name) => texts.get(name.as_str()).cloned(),
                _ => None,
            });
            // Issue #76 (UI-007): in the eta-expansion of a named function passed as a value,
            // the precondition cannot follow the value, since a function type has none; its
            // only repair is a lambda that calls the function where the precondition holds.
            let function_value = value_repair.clone();
            let related = clause.span.map(|span| (span, "requires clause"));
            match function_value {
                Some((name, repair)) => {
                    self.function_value_site(
                        ctx,
                        goal.map(|g| g.f),
                        text,
                        span,
                        related,
                        name,
                        repair,
                    );
                }
                None => self.site(
                    ObligationKind::Precondition,
                    ctx,
                    goal.map(|g| g.f),
                    text,
                    span,
                    related,
                ),
            }
        }
        let result = Tv {
            f: x.f.clone(),
            ty: contract.result.clone(),
        };
        self.assume_result(ctx, &result);
        for clause in contract.ensures {
            let env = Env {
                vars: &vars,
                it: None,
                result: Some(x.clone()),
            };
            if let Some(fact) = self.term(&clause.term, &env) {
                ctx.assume(fact.f);
            }
        }
    }

    // ----- function types (ADR 0037) -----

    /// The types `value` can have, one per path that gives it ([`Walker::paths`]), or its own.
    /// Every path's value has one of them, so a target that each flows into holds of `value`.
    fn origins(&self, value: &Tv) -> Vec<Kept> {
        let paths = match &value.f {
            F::Const(constant) => self.paths.get(&(constant.name.clone(), None)),
            _ => None,
        };
        paths
            .cloned()
            .unwrap_or_else(|| vec![Kept::origin(value.ty.clone())])
    }

    /// The types of [`Walker::origins`].
    fn sources(&self, value: &Tv) -> Vec<Type> {
        self.origins(value)
            .iter()
            .map(|origin| origin.ty().clone())
            .collect()
    }

    /// What is kept for the component `index` of the tuple `value`, one per path that gives it,
    /// once the whole has flowed into a binder that keeps `whole`: the component of each type
    /// the tuple is proved at, and otherwise the component's own origins.
    fn component_kept(&self, value: &Tv, index: usize, whole: &[Kept]) -> Vec<Kept> {
        if !whole.is_empty() && whole.iter().all(Kept::proved) {
            return whole
                .iter()
                .filter_map(|kept| kept.component(index))
                .collect();
        }
        let paths = match &value.f {
            F::Const(constant) => self.paths.get(&(constant.name.clone(), Some(index))),
            _ => None,
        };
        paths.cloned().unwrap_or_else(|| {
            let component = projection(value, index).map(|component| Kept::origin(component.ty));
            component.into_iter().collect()
        })
    }

    /// Keeps `kept` as the types that the paths of the temporary `name`, or of its component
    /// `index`, give it. With none, or only its own type `own`, it has `own` alone: a flow from
    /// it is never left without a source. In editions `0.1` and `0.2` it has `own` beside them,
    /// so the whole value flows too: those editions refuse a join whose own type does not carry
    /// what its target states, though each branch does (ADR 0103, amendment of 2026-12-08).
    fn keep_paths(&mut self, name: &str, index: Option<usize>, own: &Type, mut kept: Vec<Kept>) {
        let key = (name.to_owned(), index);
        if kept.iter().all(|kept| kept.ty() == own) {
            self.paths.remove(&key);
            return;
        }
        if self.index.whole_joins.contains(self.module) && !kept.iter().any(|kept| kept.ty() == own)
        {
            kept.push(Kept::origin(own.clone()));
        }
        self.paths.insert(key, kept);
    }

    /// Records the types that the paths `leaves` give the temporary `name` of type `ty`, where
    /// `flowed` is what each path's flow into it keeps. A path that has no value to type leaves
    /// the temporary at `ty`: its flow is refused or proved by a rule of its own. Linear in the
    /// paths and the components, but for the comparison of the types.
    fn record_paths(&mut self, name: &str, ty: &Type, leaves: &[Leaf], flowed: &[Vec<Kept>]) {
        for (index, own) in places(ty) {
            let mut types: Vec<Kept> = Vec::new();
            let mut typed = true;
            for (leaf, whole) in leaves.iter().zip(flowed) {
                let kept = match (&leaf.value, index) {
                    (Some(value), Some(index)) => self.component_kept(value, index, whole),
                    (Some(_), None) => whole.clone(),
                    (None, _) => Vec::new(),
                };
                typed &= !kept.is_empty();
                for one in kept {
                    if !types.contains(&one) {
                        types.push(one);
                    }
                }
            }
            if !typed {
                types.clear();
            }
            self.keep_paths(name, index, own, types);
        }
    }

    /// How the obligations of a flowing value name it (ADR 0037 rules 3 and 4): a lambda or
    /// a named function by what it is, another value by its source name, with no names of its
    /// own for its parameters.
    fn who(&self, value: &Tv) -> Who {
        let name = match &value.f {
            F::Const(Const {
                name,
                role: ConstRole::Plain,
                ..
            }) => name.clone(),
            _ => String::new(),
        };
        if let Some(who) = self.lambdas.get(&name) {
            return who.clone();
        }
        Who {
            name: self.show_name(&name),
            params: Vec::new(),
        }
    }

    /// A fresh binder of a function-type flow, which shows as `name` (ADR 0037 rules 5, 9).
    fn fresh_binder(&mut self, name: &str) -> Name {
        self.fresh += 1;
        format!("{name}%f{}", self.fresh)
    }

    /// The paths of a lambda's body flowing into the result its binder expects (`spec/12 §3`,
    /// returns): an obligation over every path per refinement, named `result of the lambda`
    /// (ADR 0037 rule 4), and the flows of the function values it returns.
    fn lambda_result(
        &mut self,
        entry: &Ctx,
        leaves: &[Leaf],
        expected: &Type,
        who: &Who,
        span: Span,
    ) {
        self.returned_functions(entry, leaves, expected, None, false);
        let result = Tv {
            f: constant("result", expected),
            ty: expected.clone(),
        };
        for refinement in refinements(expected) {
            let goal = {
                let env = Env {
                    vars: &|_| None,
                    it: Some(result.clone()),
                    result: Some(result.clone()),
                };
                self.term(&refinement.clause.term, &env)
            };
            let shown = instantiate(&refinement.clause, "result");
            let before = self.obligations.len();
            self.returns(
                ObligationKind::Refinement,
                entry,
                leaves,
                &result,
                goal,
                format!("result of {}: {shown}", who.name),
                span,
                refinement
                    .clause
                    .span
                    .map(|span| (span, clause_role(refinement))),
            );
            // D-152: the repair of a lambda's result, which has no written type,
            // is a guard in its body.
            for obligation in self.obligations.iter_mut().skip(before) {
                obligation.site.parameter = None;
                obligation.site.over_parameters = false;
                obligation.site.ground = false;
                obligation.site.flow = Some(format!(
                    "add a guard or an arm so that the failing path of the lambda returns a value for which `{shown}` holds"
                ));
            }
        }
    }

    // ----- values -----

    fn atom(&mut self, atom: &Atom, ctx: &Ctx) -> Tv {
        match atom {
            Atom::Var(name) => own(ctx, name),
            Atom::Int(digits) => Tv {
                f: F::Int(digits.clone()),
                ty: base_type(Base::Int),
            },
            Atom::Bool(value) => Tv {
                f: F::Bool(*value),
                ty: base_type(Base::Bool),
            },
            Atom::Text(text) => text_literal(text),
            // A decimal literal is its coefficient (ADR 0120 V2).
            Atom::Decimal { coefficient, scale } => Tv {
                f: F::Int(coefficient.clone()),
                ty: base_type(Base::Decimal(*scale)),
            },
            // A float literal is its exact bits (ADR 0114 rule 8.1).
            Atom::F64(bits) => Tv {
                f: F::Float(*bits),
                ty: base_type(Base::F64),
            },
            Atom::F32(bits) => Tv {
                f: F::Float32(*bits),
                ty: base_type(Base::F32),
            },
            Atom::Unit => Tv {
                f: F::Const(Const {
                    name: "unit".to_owned(),
                    sort: UNIT.to_owned(),
                    role: ConstRole::Internal,
                }),
                ty: base_type(Base::Unit),
            },
        }
    }

    /// The tag of a value of a kind, `i!tag!<Sort>`, when its kind is a sum.
    fn tag(&self, value: &Tv) -> Option<F> {
        let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = &value.ty
        else {
            return None;
        };
        if !self.index.looks_into(module, name) {
            return None;
        }
        let names = self.index.variant_names(module, name);
        if names.is_empty() || self.index.is_record(module, name) {
            return None;
        }
        Some(tag_of(&value.f, module, name, names.len()))
    }

    /// Field `index` of `variant` of a value: `u!f!<field>!<Sort>` for a record,
    /// `u!f!<field>!<Variant>!<Sort>` for a variant of a sum, so that variants sharing a field
    /// name with different types have distinct functions, and `i!f!<field>!<Sort>` for the
    /// fields of the prelude's kinds (ADR 0038 D8).
    fn field(&self, value: &Tv, variant: usize, index: usize) -> Option<Tv> {
        let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = &value.ty
        else {
            return None;
        };
        if !self.index.looks_into(module, name) {
            return None;
        }
        let field_ty = self.index.field_type(&value.ty, variant, index)?;
        let sort = value.f.sort();
        let symbol = if self.index.prelude_kind(module, name) {
            let (field, _) = una_core::prelude_variants(name)
                .and_then(|variants| variants.get(variant))
                .and_then(|(_, fields)| fields.get(index))?;
            format!("i!f!{field}!{sort}")
        } else {
            let kind = self.index.kinds.get(&(module.as_str(), name.as_str()))?;
            let declared = kind.variants.get(variant)?;
            let (field, _) = declared.fields.get(index)?;
            if una_core::complex::is_kind(module, name) {
                // `i!f!re!` and `i!f!im!` into the float sort (ADR 0120 V3).
                format!("i!f!{field}!{sort}")
            } else if kind.record {
                format!("u!f!{field}!{sort}")
            } else {
                format!("u!f!{field}!{}!{sort}", declared.name)
            }
        };
        let variants = self.index.variant_names(module, name).len();
        Some(Tv {
            f: F::App {
                fun: SmtFun {
                    name: symbol,
                    args: vec![sort],
                    result: self::sort(&field_ty),
                    role: FunRole::Field {
                        module: module.clone(),
                        kind: name.clone(),
                        variant,
                        index,
                        variants,
                    },
                },
                args: vec![value.f.clone()],
            },
            ty: field_ty,
        })
    }

    /// `find` and `contains_text` share an uninterpreted `i!contains!Text`: one is `Some`
    /// exactly when the other holds (`spec/22 §2` rule 2). Both engines run them over one
    /// search, so the symbol stands for the same relation. A position `find` returns lies in
    /// the text with its match after it.
    fn text_facts(&mut self, name: &str, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let (Some(t), Some(part)) = (values.first(), values.get(1)) else {
            return;
        };
        if t.f.sort() != TEXT || part.f.sort() != TEXT {
            return;
        }
        let contains = F::App {
            fun: SmtFun {
                name: "i!contains!i!Text".to_owned(),
                args: vec![TEXT.to_owned(), TEXT.to_owned()],
                result: "Bool".to_owned(),
                role: FunRole::Other,
            },
            args: vec![t.f.clone(), part.f.clone()],
        };
        match name {
            "contains_text" if x.f.sort() == "Bool" => ctx.define(F::eq(x.f.clone(), contains)),
            "find" => {
                let Some(tag) = self.tag(x) else {
                    return;
                };
                let some = F::eq(tag, F::Int("0".to_owned()));
                ctx.assume(F::eq(some.clone(), contains));
                // The position of a match lies in the text, with the match after it.
                if let (Some(at), Some(t_len), Some(part_len)) =
                    (self.field(x, 0, 0), self.len(t), self.len(part))
                    && at.f.sort() == "Int"
                {
                    ctx.assume(F::op(
                        "=>",
                        vec![
                            some,
                            F::and(vec![
                                F::op("<=", vec![F::Int("0".to_owned()), at.f.clone()]),
                                F::op("<=", vec![F::op("+", vec![at.f, part_len]), t_len]),
                            ]),
                        ],
                    ));
                }
            }
            _ => {}
        }
    }

    /// `.len` of a text, list or map, `i!len!<Sort>`.
    fn len(&self, value: &Tv) -> Option<F> {
        let sort = value.f.sort();
        // Every collection of ADR 0119 has a length too (V1), with its ground fact `len >= 0`,
        // and a bit set's `len <= size` besides (V2).
        let has_len = sort == TEXT
            || sort.starts_with(LIST)
            || sort.starts_with(MAP)
            || sort.starts_with(ARRAY)
            || sort.starts_with(STACK)
            || sort.starts_with(QUEUE)
            || sort.starts_with(PRIORITY_QUEUE)
            || sort.starts_with(SET)
            || sort.starts_with(HASH_SET)
            || sort.starts_with(HASH_MAP)
            || sort == BITSET;
        has_len.then(|| len_of(&value.f))
    }

    /// `m.rows` or `m.columns` of a matrix, `t.rank` or the element count of a tensor, and
    /// `f.size` of an `Lu[T]`: `i!<fun>!<Sort>` (ADR 0120 V4).
    fn shape(&self, value: &Tv, fun: ShapeFun) -> Option<F> {
        let sort = value.f.sort();
        let has = match fun {
            ShapeFun::Rows | ShapeFun::Columns => sort.starts_with(MATRIX),
            ShapeFun::Rank | ShapeFun::Count => sort.starts_with(TENSOR),
            ShapeFun::Size => sort.starts_with(LU),
        };
        has.then(|| shape_of(&value.f, fun))
    }

    /// The shape of a value as the terms that the frame of a loop keeps (ADR 0071, ADR 0120
    /// V4): its length; or its rows and its columns; or a tensor's rank, its element count
    /// and its length along each of the 8 axes a rank allows.
    fn shape_terms(&self, value: &Tv) -> Vec<F> {
        let sort = value.f.sort();
        if sort.starts_with(MATRIX) {
            vec![
                shape_of(&value.f, ShapeFun::Rows),
                shape_of(&value.f, ShapeFun::Columns),
            ]
        } else if sort.starts_with(TENSOR) {
            let mut terms = vec![
                shape_of(&value.f, ShapeFun::Rank),
                shape_of(&value.f, ShapeFun::Count),
            ];
            terms.extend((0..MAX_RANK).map(|axis| dim_of(&value.f, &F::Int(axis.to_string()))));
            terms
        } else {
            self.len(value).into_iter().collect()
        }
    }

    /// The facts of the prelude's dense methods whose result is an `Option` (ADR 0120 rule
    /// 38), which a clause cannot state: on `Some`, `lu` holds an `Lu[T]` of the matrix's size,
    /// `solve` a matrix of the right-hand side's shape, `solve_array` an array of its length,
    /// and `cholesky` a matrix of the receiver's shape. Each kernel checks the shape it gives
    /// before it returns. `to_finite` holds its receiver (rule 36), so every term of its shape
    /// is the receiver's.
    ///
    /// `get` gives an element of its receiver, so its result has the refinements of the
    /// receiver's element type (ADR 0103 rule 6), by [`Walker::assume_refinements`] as any
    /// refined result. O(size of the element type).
    fn dense_facts(&mut self, name: &str, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        if matches!(name, "dense_array_get" | "dense_matrix_get")
            || name.starts_with("dense_tensor_get_")
        {
            // A result whose own type is refined has had its facts.
            if !states_refinement(&x.ty)
                && let Some(Type::Base {
                    base: Base::Named { args, .. },
                    ..
                }) = values.first().map(|receiver| &receiver.ty)
                && let Some(element) = args.first()
                && states_refinement(element)
                && sort(element) == x.f.sort()
            {
                let read = Tv {
                    f: x.f.clone(),
                    ty: element.clone(),
                };
                self.assume_refinements(ctx, &read);
            }
            return;
        }
        if matches!(
            name,
            "dense_array_to_finite" | "dense_matrix_to_finite" | "dense_tensor_to_finite"
        ) {
            if let (Some(tag), Some(payload), Some(receiver)) =
                (self.tag(x), self.field(x, 0, 0), values.first())
            {
                let facts: Vec<F> = self
                    .shape_terms(&payload)
                    .into_iter()
                    .zip(self.shape_terms(receiver))
                    .map(|(kept, own)| F::eq(kept, own))
                    .collect();
                let some = F::eq(tag, F::Int("0".to_owned()));
                ctx.assume(F::op("=>", vec![some, F::and(facts)]));
            }
            return;
        }
        if !matches!(
            name,
            "dense_matrix_lu"
                | "dense_matrix_solve"
                | "dense_matrix_solve_array"
                | "dense_matrix_cholesky"
        ) {
            return;
        }
        let (Some(tag), Some(payload), Some(m)) =
            (self.tag(x), self.field(x, 0, 0), values.first())
        else {
            return;
        };
        let some = F::eq(tag, F::Int("0".to_owned()));
        let (Some(rows), Some(columns)) = (
            self.shape(m, ShapeFun::Rows),
            self.shape(m, ShapeFun::Columns),
        ) else {
            return;
        };
        let facts = match name {
            "dense_matrix_lu" => self
                .shape(&payload, ShapeFun::Size)
                .map(|size| vec![F::eq(size, rows)]),
            "dense_matrix_solve" => {
                let rhs = values.get(1);
                match (
                    self.shape(&payload, ShapeFun::Rows),
                    self.shape(&payload, ShapeFun::Columns),
                    rhs.and_then(|rhs| self.shape(rhs, ShapeFun::Columns)),
                ) {
                    (Some(r), Some(c), Some(rhs_columns)) => {
                        Some(vec![F::eq(r, rows), F::eq(c, rhs_columns)])
                    }
                    _ => None,
                }
            }
            "dense_matrix_solve_array" => self.len(&payload).map(|len| vec![F::eq(len, rows)]),
            _ => match (
                self.shape(&payload, ShapeFun::Rows),
                self.shape(&payload, ShapeFun::Columns),
            ) {
                (Some(r), Some(c)) => Some(vec![F::eq(r, rows), F::eq(c, columns)]),
                _ => None,
            },
        };
        if let Some(facts) = facts {
            ctx.assume(F::op("=>", vec![some, F::and(facts)]));
        }
    }

    /// The contract of a map's operation as facts of its result `x` (`spec/21 §4`): `has` and
    /// `get` are uninterpreted, and only the key the operation names is described.
    fn map_facts(&mut self, op: MapOp, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let Some(map) = values.first() else {
            return;
        };
        let Some(old_len) = self.len(map) else {
            return;
        };
        let key = values.get(1);
        match op {
            MapOp::Has => {
                if let Some(key) = key {
                    ctx.define(F::eq(x.f.clone(), has_of(&map.f, &key.f)));
                }
            }
            MapOp::Get => {
                let Some(key) = key else {
                    return;
                };
                ctx.define(F::eq(x.f.clone(), get_of(&map.f, &key.f, &x.f.sort())));
                // `result` is `Some` exactly when `m.has(key: k)`; `Some` is variant 0.
                if let Some(tag) = self.tag(x) {
                    ctx.define(F::eq(
                        F::eq(tag, F::Int("0".to_owned())),
                        has_of(&map.f, &key.f),
                    ));
                }
            }
            MapOp::With | MapOp::Without => {
                let (Some(key), Some(new_len)) = (key, self.len(x)) else {
                    return;
                };
                let had = has_of(&map.f, &key.f);
                let one = F::Int("1".to_owned());
                let (with_key, without_key) = if op == MapOp::With {
                    (old_len.clone(), F::op("+", vec![old_len.clone(), one]))
                } else {
                    (F::op("-", vec![old_len.clone(), one]), old_len.clone())
                };
                ctx.assume(F::eq(
                    new_len,
                    F::op("ite", vec![had, with_key, without_key]),
                ));
                let has_now = has_of(&x.f, &key.f);
                // ADR 0069, amendment of 2026-10-19: in edition `0.5` (the root's), the update keeps `has`
                // and `get` at every other key (ADR 0119 V3); editions `0.2` and `0.3` keep M3
                // and M8 as written.
                if self.index.map_frames
                    && x.f.sort() == map.f.sort()
                    && let Some(option) = option_of(&map.ty)
                {
                    ctx.define(frame_of(&map.f, &x.f, &key.f, Some(self::sort(&option))));
                }
                if op == MapOp::Without {
                    ctx.assume(F::not(has_now));
                    return;
                }
                ctx.assume(has_now);
                // `m.get(key: k) == Some(v)` after `set` and `with`.
                let (Some(value), Some(option)) = (values.get(2), option_of(&x.ty)) else {
                    return;
                };
                let got = Tv {
                    f: get_of(&x.f, &key.f, &sort(&option)),
                    ty: option,
                };
                if let Some(tag) = self.tag(&got) {
                    ctx.assume(F::eq(tag, F::Int("0".to_owned())));
                }
                if let Some(payload) = self.field(&got, 0, 0)
                    && payload.f.sort() == value.f.sort()
                {
                    ctx.assume(F::eq(payload.f, value.f.clone()));
                }
            }
            MapOp::Keys | MapOp::Values | MapOp::Entries => {
                if let Some(new_len) = self.len(x) {
                    ctx.assume(F::eq(new_len, old_len));
                }
            }
        }
    }

    /// Facts of a `Stack`'s or a `Queue`'s operation on its result `x` (ADR 0119 rules 5 and 6,
    /// V2), each true of every sequence: a push adds one to the length, a removal takes one off
    /// a nonempty sequence and keeps an empty one, `items()` has the sequence's length, and a
    /// read is `None` exactly when the sequence is empty. Which item a read gives is the
    /// uninterpreted `peek` or `peekback` of V1: a push puts its item at its end, and keeps the
    /// other end of a nonempty sequence; a stack's push has the stack before as its `below`,
    /// and a stack's pop of a nonempty stack gives that `below`. O(1) facts per call.
    fn seq_facts(&mut self, op: SeqOp, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let Some(seq) = values.first() else {
            return;
        };
        let Some(old_len) = self.len(seq) else {
            return;
        };
        let zero = || F::Int("0".to_owned());
        let one = || F::Int("1".to_owned());
        let stack = seq.f.sort().starts_with(STACK);
        match op {
            SeqOp::PushFront | SeqOp::PushBack => {
                if let Some(new_len) = self.len(x) {
                    ctx.assume(F::eq(new_len, F::op("+", vec![old_len.clone(), one()])));
                }
                let Some(item) = values.get(1) else {
                    return;
                };
                if x.f.sort() != seq.f.sort() {
                    return;
                }
                // The end the item goes to, and the other end.
                let (near, far) = if op == SeqOp::PushFront {
                    ("peek", "peekback")
                } else {
                    ("peekback", "peek")
                };
                let Some(pushed) = self.seq_read(x, near) else {
                    return;
                };
                if let Some(fact) = self.some_is(&pushed, &item.f) {
                    ctx.assume(fact);
                }
                if stack {
                    // A stack has no back: its push is at the front, with the stack before
                    // under it.
                    ctx.assume(F::eq(below_of(&x.f), seq.f.clone()));
                    return;
                }
                let (Some(other), Some(before)) = (self.seq_read(x, far), self.seq_read(seq, far))
                else {
                    return;
                };
                if let Some(fact) = self.some_is(&other, &item.f) {
                    ctx.assume(F::op("=>", vec![F::eq(old_len.clone(), zero()), fact]));
                }
                ctx.assume(F::op(
                    "=>",
                    vec![F::op(">", vec![old_len, zero()]), F::eq(other.f, before.f)],
                ));
            }
            SeqOp::PopFront | SeqOp::PopBack => {
                if let Some(new_len) = self.len(x) {
                    let nonempty = F::op(">", vec![old_len.clone(), zero()]);
                    let shorter = F::op("-", vec![old_len.clone(), one()]);
                    ctx.assume(F::eq(
                        new_len,
                        F::op("ite", vec![nonempty, shorter, zero()]),
                    ));
                }
                // A stack's pop gives the stack under its top, and keeps an empty stack.
                if stack && op == SeqOp::PopFront && x.f.sort() == seq.f.sort() {
                    ctx.assume(F::op(
                        "=>",
                        vec![
                            F::op(">", vec![old_len.clone(), zero()]),
                            F::eq(x.f.clone(), below_of(&seq.f)),
                        ],
                    ));
                    ctx.assume(F::op(
                        "=>",
                        vec![F::eq(old_len, zero()), F::eq(x.f.clone(), seq.f.clone())],
                    ));
                }
            }
            SeqOp::Items => {
                if let Some(new_len) = self.len(x) {
                    ctx.assume(F::eq(new_len, old_len));
                }
            }
            // `None` is variant 1 of `Option`.
            SeqOp::PeekFront | SeqOp::PeekBack => {
                if let Some(tag) = self.tag(x) {
                    ctx.assume(F::eq(F::eq(tag, one()), F::eq(old_len, zero())));
                }
                let read = if op == SeqOp::PeekFront {
                    "peek"
                } else {
                    "peekback"
                };
                if let Some(read) = self.seq_read(seq, read)
                    && read.f.sort() == x.f.sort()
                {
                    ctx.define(F::eq(x.f.clone(), read.f));
                }
            }
        }
    }

    /// The read `read` (`peek` or `peekback`) of a `Stack`, a `Queue` or a `PriorityQueue`, of
    /// the type `Option` of its item (ADR 0119 V1); `None` for any other value.
    fn seq_read(&self, seq: &Tv, read: &str) -> Option<Tv> {
        let item = seq_element(&seq.ty)
            .or_else(|| priority_positions(&seq.ty).map(|(item, _)| item))?
            .clone();
        let ty = option_type(item);
        Some(Tv {
            f: read_of(&seq.f, read, sort(&ty)),
            ty,
        })
    }

    /// `option == Some(item)`, as its tag and its payload; `None` when the payload's sort is
    /// not the item's.
    fn some_is(&self, option: &Tv, item: &F) -> Option<F> {
        let tag = self.tag(option)?;
        let payload = self.field(option, 0, 0)?;
        if payload.f.sort() != item.sort() {
            return None;
        }
        Some(F::and(vec![
            F::eq(tag, F::Int("0".to_owned())),
            F::eq(payload.f, item.clone()),
        ]))
    }

    /// Facts of a `PriorityQueue`'s operation on its result `x` (ADR 0119 rule 13, V2): the
    /// length facts of a sequence's, since a push adds one item, a pop removes one from a
    /// nonempty queue and keeps an empty one, `items()` has the queue's length, and a read is
    /// `None` exactly when the queue is empty. `peek` is the uninterpreted read of V1: a push
    /// onto an empty queue puts its item first, and any push either puts its item first or
    /// keeps the first item, since the heap is stable. Which item a pop leaves first is not
    /// known. O(1) facts per call.
    fn priority_facts(&mut self, op: PriorityOp, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let same = match op {
            PriorityOp::Push => SeqOp::PushBack,
            PriorityOp::Pop => SeqOp::PopFront,
            PriorityOp::Items => SeqOp::Items,
            PriorityOp::Peek | PriorityOp::PeekPriority | PriorityOp::PeekRanked => {
                SeqOp::PeekFront
            }
        };
        let Some(queue) = values.first() else {
            return;
        };
        match op {
            // The length facts only: a priority queue has no `peekback`, and its `peek` is
            // set below.
            PriorityOp::Push => {
                if let (Some(old_len), Some(new_len)) = (self.len(queue), self.len(x)) {
                    ctx.assume(F::eq(
                        new_len,
                        F::op("+", vec![old_len.clone(), F::Int("1".to_owned())]),
                    ));
                    let (Some(item), Some(after), Some(before)) = (
                        values.get(1),
                        self.seq_read(x, "peek"),
                        self.seq_read(queue, "peek"),
                    ) else {
                        return;
                    };
                    if x.f.sort() != queue.f.sort() {
                        return;
                    }
                    if let Some(first) = self.some_is(&after, &item.f) {
                        ctx.assume(F::op(
                            "=>",
                            vec![F::eq(old_len, F::Int("0".to_owned())), first.clone()],
                        ));
                        ctx.assume(F::or(vec![first, F::eq(after.f, before.f)]));
                    }
                }
            }
            // The item read is the queue's `peek`; its priority and its ranked form are known
            // only by their `None`.
            PriorityOp::Peek => self.seq_facts(same, values, x, ctx),
            PriorityOp::PeekPriority | PriorityOp::PeekRanked => {
                if let (Some(old_len), Some(tag)) = (self.len(queue), self.tag(x)) {
                    ctx.assume(F::eq(
                        F::eq(tag, F::Int("1".to_owned())),
                        F::eq(old_len, F::Int("0".to_owned())),
                    ));
                }
            }
            PriorityOp::Pop | PriorityOp::Items => self.seq_facts(same, values, x, ctx),
        }
    }

    /// Facts of an operation of a `Set`, a `HashSet` or a `HashMap` on its result `x` (ADR 0119
    /// V2 to V4). An update at a key makes it a member or not one, changes the length by the
    /// `ite` of its membership before, and records its frame (V3); a map's `set` gives `get`
    /// at the key. `get` is the uninterpreted `get` of V1, `Some` exactly when the key is a
    /// member; `first` and `last` are reads that are `None` exactly when the set is empty and
    /// otherwise members; listings have the length; the set operations give their length
    /// facts and record their relation (V4); `same_items` and `same_entries` are the
    /// uninterpreted `same`, which implies equal lengths and nothing about order. Membership is
    /// a term (`Walker::prim`). O(1) facts per call.
    fn table_facts(&mut self, prim: Prim, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let Some(table) = values.first() else {
            return;
        };
        let sort = table.f.sort();
        if !(sort.starts_with(SET) || sort.starts_with(HASH_SET) || sort.starts_with(HASH_MAP)) {
            return;
        }
        // The key or item argument, when its sort is the members' sort: `has` and `get` are
        // declared once per collection sort.
        let member_sort = member_type(&table.ty).map(|ty| self::sort(&ty));
        let key = values
            .get(1)
            .filter(|key| Some(key.f.sort()) == member_sort);
        let get = option_of(&table.ty)
            .filter(|_| sort.starts_with(HASH_MAP))
            .map(|option| self::sort(&option));
        match prim {
            Prim::Set(SetOp::With) | Prim::HashSet(HashSetOp::With) => {
                if let Some(key) = key {
                    self.member_update(table, key, x, true, None, ctx);
                }
            }
            Prim::Set(SetOp::Without) | Prim::HashSet(HashSetOp::Without) => {
                if let Some(key) = key {
                    self.member_update(table, key, x, false, None, ctx);
                }
            }
            Prim::HashMap(HashMapOp::Without) => {
                if let Some(key) = key {
                    self.member_update(table, key, x, false, get, ctx);
                }
            }
            Prim::HashMap(HashMapOp::With) => {
                let Some(key) = key else {
                    return;
                };
                self.member_update(table, key, x, true, get, ctx);
                // `m.get(key: k) == Some(v)` after `set`, `with` and `update`.
                if let (Some(value), Some(option)) = (values.get(2), option_of(&table.ty)) {
                    let got = Tv {
                        f: get_of(&x.f, &key.f, &self::sort(&option)),
                        ty: option,
                    };
                    if let Some(fact) = self.some_is(&got, &value.f) {
                        ctx.assume(fact);
                    }
                }
            }
            Prim::HashMap(HashMapOp::Get) => {
                let Some(key) = key else {
                    return;
                };
                if get.as_ref() != Some(&x.f.sort()) {
                    return;
                }
                ctx.define(F::eq(x.f.clone(), get_of(&table.f, &key.f, &x.f.sort())));
                // `result` is `Some` exactly when `m.has(key: k)`; `Some` is variant 0.
                if let Some(tag) = self.tag(x) {
                    ctx.define(F::eq(
                        F::eq(tag, F::Int("0".to_owned())),
                        has_of(&table.f, &key.f),
                    ));
                }
            }
            Prim::Set(SetOp::First) => self.first_or_last(table, "first", x, ctx),
            Prim::Set(SetOp::Last) => self.first_or_last(table, "last", x, ctx),
            Prim::Set(SetOp::Between) => {
                if let Some(len) = self.len(x) {
                    ctx.assume(F::op("<=", vec![len, len_of(&table.f)]));
                }
            }
            Prim::Set(SetOp::Items)
            | Prim::HashSet(HashSetOp::Items)
            | Prim::HashMap(HashMapOp::Keys | HashMapOp::Values | HashMapOp::Entries) => {
                if let Some(len) = self.len(x) {
                    ctx.assume(F::eq(len, len_of(&table.f)));
                }
            }
            Prim::Set(SetOp::Union) | Prim::HashSet(HashSetOp::Union) => {
                self.set_relation(Combine::Union, values, x, ctx);
            }
            Prim::Set(SetOp::Intersection) | Prim::HashSet(HashSetOp::Intersection) => {
                self.set_relation(Combine::Intersection, values, x, ctx);
            }
            Prim::Set(SetOp::Difference) | Prim::HashSet(HashSetOp::Difference) => {
                self.set_relation(Combine::Difference, values, x, ctx);
            }
            Prim::Set(SetOp::IsSubset) | Prim::HashSet(HashSetOp::IsSubset) => {
                self.set_relation(Combine::Subset, values, x, ctx);
            }
            Prim::HashSet(HashSetOp::SameItems) | Prim::HashMap(HashMapOp::SameEntries) => {
                let Some(other) = values.get(1) else {
                    return;
                };
                if other.f.sort() != sort || x.f.sort() != "Bool" {
                    return;
                }
                ctx.define(F::eq(x.f.clone(), same_of(&table.f, &other.f)));
                ctx.assume(F::op(
                    "=>",
                    vec![x.f.clone(), F::eq(len_of(&table.f), len_of(&other.f))],
                ));
            }
            _ => {}
        }
    }

    /// The facts of an update of a set, a hash set, a hash map or a bit set at `key`, giving
    /// `x` (ADR 0119 V2, V3): `key` is a member of `x` after `add`, `with`, `set` and `update`
    /// and not one after `remove` and `without`; the length changes by one exactly when the
    /// membership changes; and `x` is `table` updated at `key` only, with `get` the option
    /// sort of a map's `get`.
    fn member_update(
        &mut self,
        table: &Tv,
        key: &Tv,
        x: &Tv,
        add: bool,
        get: Option<Sort>,
        ctx: &mut Ctx,
    ) {
        if x.f.sort() != table.f.sort() {
            return;
        }
        let had = has_of(&table.f, &key.f);
        let old = len_of(&table.f);
        let one = || F::Int("1".to_owned());
        if add {
            ctx.assume(has_of(&x.f, &key.f));
            ctx.assume(F::eq(
                len_of(&x.f),
                F::op("ite", vec![had, old.clone(), F::op("+", vec![old, one()])]),
            ));
        } else {
            ctx.assume(F::not(has_of(&x.f, &key.f)));
            ctx.assume(F::eq(
                len_of(&x.f),
                F::op("ite", vec![had, F::op("-", vec![old.clone(), one()]), old]),
            ));
        }
        ctx.define(frame_of(&table.f, &x.f, &key.f, get));
    }

    /// `x = s.first()` or `s.last()` of a `Set` or a `BitSet` (ADR 0119 V2): the read `read`
    /// of V1, `None` exactly when the set is empty, and a member otherwise.
    fn first_or_last(&mut self, set: &Tv, read: &str, x: &Tv, ctx: &mut Ctx) {
        ctx.define(F::eq(x.f.clone(), read_of(&set.f, read, x.f.sort())));
        let member_sort = member_type(&set.ty).map(|ty| self::sort(&ty));
        if let (Some(tag), Some(value)) = (self.tag(x), self.field(x, 0, 0))
            && Some(value.f.sort()) == member_sort
        {
            ctx.assume(F::op(
                "=>",
                vec![F::eq(tag, F::Int("0".to_owned())), has_of(&set.f, &value.f)],
            ));
        }
    }

    /// The facts of `s.union(other: t)` and the other set operations of a `Set`, a `HashSet`
    /// or a `BitSet`, on its result `x` (ADR 0119 rules 7, 12 and 14, V4): the length facts of
    /// their contracts, and the record of their relation, which every item term of a query
    /// instantiates (`instances`).
    fn set_relation(&mut self, op: Combine, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let (Some(s), Some(t)) = (values.first(), values.get(1)) else {
            return;
        };
        let sort = s.f.sort();
        let Some(item) = member_type(&s.ty).map(|ty| self::sort(&ty)) else {
            return;
        };
        if t.f.sort() != sort {
            return;
        }
        let (ls, lt) = (len_of(&s.f), len_of(&t.f));
        if op == Combine::Subset {
            if x.f.sort() != "Bool" {
                return;
            }
            ctx.define(F::eq(
                x.f.clone(),
                combine_of(op, &[s.f.clone(), t.f.clone()], item),
            ));
            ctx.assume(F::op("=>", vec![x.f.clone(), F::op("<=", vec![ls, lt])]));
            return;
        }
        if x.f.sort() != sort {
            return;
        }
        let lx = len_of(&x.f);
        match op {
            Combine::Union => {
                ctx.assume(F::op(">=", vec![lx.clone(), ls]));
                ctx.assume(F::op(">=", vec![lx, lt]));
            }
            Combine::Intersection => {
                ctx.assume(F::op("<=", vec![lx.clone(), ls]));
                ctx.assume(F::op("<=", vec![lx, lt]));
            }
            Combine::Difference | Combine::Subset => {
                ctx.assume(F::op("<=", vec![lx, ls]));
            }
        }
        ctx.define(combine_of(
            op,
            &[s.f.clone(), t.f.clone(), x.f.clone()],
            item,
        ));
    }

    /// The preconditions of a bit set's operation (ADR 0119 rule 14), each a `precondition`
    /// obligation at its argument: `0 <= i and i < b.size` for `add` and `with`, and
    /// `c.size == b.size` for a set operation. O(1) per call.
    fn bit_set_sites(
        &mut self,
        op: BitSetOp,
        values: &[Tv],
        arg_spans: &[Span],
        span: Span,
        ctx: &Ctx,
    ) {
        let (Some(bits), Some(argument)) = (values.first(), values.get(1)) else {
            return;
        };
        if bits.f.sort() != BITSET {
            return;
        }
        let at = arg_spans.get(1).copied().unwrap_or(span);
        let receiver = arg_spans
            .first()
            .map_or_else(String::new, |receiver| self.text(*receiver));
        let shown = self.text(at);
        let (goal, text) = if op == BitSetOp::With {
            (
                F::and(vec![
                    F::op("<=", vec![F::Int("0".to_owned()), argument.f.clone()]),
                    F::op("<", vec![argument.f.clone(), size_of(&bits.f)]),
                ]),
                format!("0 <= {shown} and {shown} < {receiver}.size"),
            )
        } else if op.pairs() && argument.f.sort() == BITSET {
            (
                F::eq(size_of(&argument.f), size_of(&bits.f)),
                format!("{shown}.size == {receiver}.size"),
            )
        } else {
            return;
        };
        self.site(
            ObligationKind::Precondition,
            ctx,
            Some(goal),
            text,
            at,
            None,
        );
    }

    /// The facts of a bit set's operation as facts of its result `x` (ADR 0119 V2 to V4): an
    /// update keeps the size, makes its item a member or not one, changes the length by the
    /// `ite` of its membership before, and records its frame (V3); a set operation keeps the
    /// size, gives its length facts and records its relation (V4); `first` and `last` are
    /// reads, `None` exactly when the bit set is empty and members otherwise; `items` has its
    /// length. `size` and `has` are terms (`Walker::prim`). O(1) per call.
    fn bit_set_facts(&mut self, op: BitSetOp, values: &[Tv], x: &Tv, ctx: &mut Ctx) {
        let Some(bits) = values.first() else {
            return;
        };
        if bits.f.sort() != BITSET {
            return;
        }
        let b = &bits.f;
        let zero = || F::Int("0".to_owned());
        let one = || F::Int("1".to_owned());
        match op {
            BitSetOp::With | BitSetOp::Without => {
                let Some(item) = values.get(1) else {
                    return;
                };
                if x.f.sort() != BITSET || item.f.sort() != "Int" {
                    return;
                }
                ctx.assume(F::eq(size_of(&x.f), size_of(b)));
                self.member_update(bits, item, x, op == BitSetOp::With, None, ctx);
            }
            BitSetOp::Union | BitSetOp::Intersection | BitSetOp::Difference => {
                if x.f.sort() == BITSET {
                    ctx.assume(F::eq(size_of(&x.f), size_of(b)));
                }
                let relation = match op {
                    BitSetOp::Union => Combine::Union,
                    BitSetOp::Intersection => Combine::Intersection,
                    _ => Combine::Difference,
                };
                self.set_relation(relation, values, x, ctx);
            }
            BitSetOp::IsSubset => self.set_relation(Combine::Subset, values, x, ctx),
            // `None` is variant 1 of `Option`.
            BitSetOp::First | BitSetOp::Last => {
                if let Some(tag) = self.tag(x) {
                    ctx.assume(F::eq(F::eq(tag, one()), F::eq(len_of(b), zero())));
                }
                let read = if op == BitSetOp::First {
                    "first"
                } else {
                    "last"
                };
                self.first_or_last(bits, read, x, ctx);
            }
            BitSetOp::Items => {
                if let Some(len) = self.len(x) {
                    ctx.assume(F::eq(len, len_of(b)));
                }
            }
            BitSetOp::Size | BitSetOp::Has => {}
        }
    }

    /// How many tasks a `together for` over `source` runs: the length of its list, or the
    /// number of integers of its range, zero when it is empty.
    fn task_count(&mut self, source: &LoopSource, ctx: &Ctx) -> Option<F> {
        match source {
            LoopSource::Until { .. } | LoopSource::Ever { .. } => None,
            LoopSource::List(list) => {
                let list = self.atom(list, ctx);
                self.len(&list)
            }
            LoopSource::Range {
                low,
                high,
                inclusive,
            } => {
                let low = self.atom(low, ctx).f;
                let high = self.atom(high, ctx).f;
                if low.sort() != "Int" || high.sort() != "Int" {
                    return None;
                }
                let (nonempty, count) = if *inclusive {
                    (
                        F::op("<=", vec![low.clone(), high.clone()]),
                        F::op(
                            "+",
                            vec![F::op("-", vec![high, low]), F::Int("1".to_owned())],
                        ),
                    )
                } else {
                    (
                        F::op("<", vec![low.clone(), high.clone()]),
                        F::op("-", vec![high, low]),
                    )
                };
                Some(F::op("ite", vec![nonempty, count, F::Int("0".to_owned())]))
            }
        }
    }

    /// The obligations of an operation of `Decimal` (ADR 0120 rule 15, V2): `division` for
    /// `divide` and `remainder` by a divisor that is not a nonzero literal, and the
    /// precondition of `rescale_exact` that no nonzero digit is dropped,
    /// `(= (mod c 10^k) 0)`, linear.
    fn decimal_sites(
        &mut self,
        prim: Prim,
        args: &[Atom],
        values: &[Tv],
        arg_spans: &[Span],
        span: Span,
        ctx: &mut Ctx,
    ) {
        let Prim::Decimal(op) = prim else {
            return;
        };
        match op {
            DecimalOp::Divide(..) | DecimalOp::Remainder(..) => {
                let (Some(divisor), Some(divisor_atom)) = (values.get(1), args.get(1)) else {
                    return;
                };
                let literal = match divisor_atom {
                    Atom::Decimal { coefficient, .. } => coefficient.trim_start_matches('-') != "0",
                    Atom::Var(name) => self.defs.get(name).is_some_and(nonzero_literal),
                    _ => false,
                };
                if literal || nonzero_literal(&divisor.f) {
                    return;
                }
                let text = format!(
                    "{} != 0",
                    arg_spans.get(1).map_or_else(String::new, |s| self.text(*s))
                );
                self.site(
                    ObligationKind::Division,
                    ctx,
                    Some(F::not(F::eq(divisor.f.clone(), F::Int("0".to_owned())))),
                    text,
                    span,
                    None,
                );
                std::rc::Rc::make_mut(&mut ctx.divisions).push((divisor.f.clone(), span));
            }
            DecimalOp::RescaleExact(a, s) => {
                let Some(value) = values.first() else {
                    return;
                };
                let k = a.saturating_sub(s);
                let goal = F::eq(
                    F::op("mod", vec![value.f.clone(), F::Int(pow10(k))]),
                    F::Int("0".to_owned()),
                );
                let text = format!(
                    "{} drops no nonzero digit at scale {s}",
                    arg_spans
                        .first()
                        .map_or_else(String::new, |at| self.text(*at))
                );
                self.site(
                    ObligationKind::Precondition,
                    ctx,
                    Some(goal),
                    text,
                    span,
                    None,
                );
            }
            _ => {}
        }
    }

    /// The `overflow` obligations of an operation of `Decimal` in a `systems` package (ADR 0120
    /// rule 19): each coefficient it computes, over the operands' coefficients as
    /// [`Walker::decimal`] encodes it, lies in the tagged range, [`INT_LEAST`] to
    /// [`INT_GREATEST`], as the result of an `Int` operation does (ADR 0109 rule 3): first each
    /// coefficient that [`Walker::coefficient_steps`] lists, then the result. `to_int()`
    /// computes an `Int`, and `to_decimal()` takes an `I64` or a `U64`, which can lie outside
    /// that range, as `to_int()` of one does. A comparison computes only its aligned operands,
    /// and `coefficient()` nothing. A value that enters from a text, a `Json` or a float is an
    /// entry point, which carries none, as `parse_int`'s. The operands are bounded by nothing
    /// here but what the hypotheses say, and no step is a hypothesis of a later one. At most
    /// six obligations per operation.
    #[allow(clippy::too_many_arguments)]
    fn coefficient_sites(
        &mut self,
        prim: Prim,
        args: &[Atom],
        values: &[Tv],
        arg_spans: &[Span],
        x: &Tv,
        span: Span,
        ctx: &Ctx,
    ) {
        let Prim::Decimal(op) = prim else {
            return;
        };
        if self.profile != Profile::Systems {
            return;
        }
        // Every operation is named, so that a new one says whether its result is a coefficient
        // it computes.
        let computes = match op {
            DecimalOp::Add(..)
            | DecimalOp::Sub(..)
            | DecimalOp::Mul
            | DecimalOp::Widen(..)
            | DecimalOp::Rescale(..)
            | DecimalOp::RescaleExact(..)
            | DecimalOp::Divide(..)
            | DecimalOp::Remainder(..)
            | DecimalOp::ToInt(_)
            | DecimalOp::Abs => true,
            // A negated literal is one literal (`spec/18 §3` rule 5), as the checker reads it.
            DecimalOp::Neg => {
                !(matches!(args.first(), Some(Atom::Decimal { .. }))
                    && self.written_decimal(arg_spans.first()))
            }
            DecimalOp::FromInt => matches!(
                values.first().map(|v| &v.ty),
                Some(Type::Base {
                    base: Base::Fixed(IntType::I64 | IntType::U64),
                    ..
                })
            ),
            DecimalOp::Eq(..)
            | DecimalOp::Ne(..)
            | DecimalOp::Lt(..)
            | DecimalOp::Le(..)
            | DecimalOp::Gt(..)
            | DecimalOp::Ge(..)
            | DecimalOp::Coefficient
            | DecimalOp::FromF64(_)
            | DecimalOp::ToF64(_)
            | DecimalOp::FromF32(_)
            | DecimalOp::ToF32(_)
            | DecimalOp::ToText(_)
            | DecimalOp::Parse(_)
            | DecimalOp::FromJson(_)
            | DecimalOp::ToJson(_) => false,
        };
        let steps = self.coefficient_steps(op, values, arg_spans, span);
        if steps.is_empty() && !computes {
            return;
        }
        let guard = self.coefficient_guard(op, values, arg_spans);
        for step in &steps {
            let of = OverflowOf::Decimal {
                scale: step.scale,
                step: Some(&step.what),
            };
            self.overflow_site(
                step.exact.clone(),
                (INT_LEAST, INT_GREATEST),
                guard.clone(),
                of,
                span,
                ctx,
            );
        }
        if !computes {
            return;
        }
        let scale = decimal_scale(&x.ty).unwrap_or(0);
        // An operation with no term is still not proven: its obligation is over the result,
        // which nothing bounds.
        let (exact, of) = match self.decimal(op, values) {
            Some(exact) => (exact, OverflowOf::Decimal { scale, step: None }),
            None => (x.f.clone(), OverflowOf::Unbounded(op.as_str())),
        };
        self.overflow_site(exact, (INT_LEAST, INT_GREATEST), guard, of, span, ctx);
    }

    /// The coefficients that `op` computes before its result (ADR 0120 rule 19), in the order it
    /// computes them: an operand aligned to a larger scale, which is a product by a power of ten
    /// (rule 20), in `+`, `-`, the comparisons and `remainder`; the magnitudes that a rounded
    /// division works on, aligned in `divide` and `remainder`, and twice its remainder when a
    /// `Half` mode compares it with the divisor (rules 14 and 15, V2); the quotient of
    /// `remainder` and its products. A literal that fits, once aligned, is left out, and so is
    /// twice a remainder that the literal divisor bounds. The
    /// other values of a rounded division are at most the dividend's magnitude, or are the
    /// result. Constant work.
    fn coefficient_steps(
        &self,
        op: DecimalOp,
        values: &[Tv],
        arg_spans: &[Span],
        span: Span,
    ) -> Vec<CoefficientStep> {
        let (Some(first), second) = (values.first(), values.get(1)) else {
            return Vec::new();
        };
        let operand = |value: &Tv| literal_int(self.literal(value.f.clone()));
        let written = |i: usize| arg_spans.get(i).map_or_else(String::new, |s| self.text(*s));
        let whole = self.text(span);
        let mut steps = Vec::new();
        match op {
            DecimalOp::Add(a, b)
            | DecimalOp::Sub(a, b)
            | DecimalOp::Eq(a, b)
            | DecimalOp::Ne(a, b)
            | DecimalOp::Lt(a, b)
            | DecimalOp::Le(a, b)
            | DecimalOp::Gt(a, b)
            | DecimalOp::Ge(a, b) => {
                let m = a.max(b);
                for (i, value, scale) in [(0, Some(first), a), (1, second, b)] {
                    let Some(value) = value.filter(|_| scale < m) else {
                        continue;
                    };
                    let exact = decimal_aligned(operand(value), m - scale);
                    // A folded constant is a site, proven at once, as the checker records it.
                    if matches!(&exact, F::Int(digits) if fits_word(digits))
                        && self.written_signed_decimal(arg_spans.get(i))
                    {
                        continue;
                    }
                    steps.push(CoefficientStep {
                        exact,
                        scale: m,
                        what: format!("{} aligned to scale {m}", written(i)),
                    });
                }
            }
            DecimalOp::Rescale(a, _) | DecimalOp::ToInt(a) => {
                let s = match op {
                    DecimalOp::Rescale(_, s) => s,
                    _ => 0,
                };
                let magnitude = magnitude(operand(first));
                let divisor = F::Int(pow10(a.saturating_sub(s)));
                steps.push(CoefficientStep {
                    exact: magnitude.clone(),
                    scale: a,
                    what: format!("the magnitude of {}", written(0)),
                });
                let mode = second.and_then(|mode| self.rounding_tag(mode));
                steps.extend(doubled_remainder(magnitude, divisor, mode, &whole));
            }
            DecimalOp::Divide(a, b, s) | DecimalOp::Remainder(a, b, s) => {
                let Some(second) = second else {
                    return steps;
                };
                let (x, y) = (operand(first), operand(second));
                let n = decimal_aligned(x.clone(), b.saturating_add(s));
                let d = decimal_aligned(y.clone(), a);
                let (dividend, divisor) = (magnitude(n.clone()), magnitude(d.clone()));
                steps.push(CoefficientStep {
                    exact: dividend.clone(),
                    scale: 0,
                    what: format!("the aligned dividend of {whole}"),
                });
                if !matches!(&divisor, F::Int(digits) if fits_word(digits)) {
                    steps.push(CoefficientStep {
                        exact: divisor.clone(),
                        scale: 0,
                        what: format!("the aligned divisor of {whole}"),
                    });
                }
                if matches!(op, DecimalOp::Divide(..)) {
                    let mode = values.get(2).and_then(|mode| self.rounding_tag(mode));
                    steps.extend(doubled_remainder(dividend, divisor, mode, &whole));
                } else {
                    // The quotient of `remainder` is truncated, which compares no remainder.
                    let q = rounded_quotient(n, d, &F::Int(TOWARD_ZERO.to_string()));
                    let product = arithmetic(BinOp::Mul, y, q.clone());
                    let (own, t) = (
                        b.saturating_add(s),
                        una_core::decimal::remainder_scale(a, b, s),
                    );
                    steps.push(CoefficientStep {
                        exact: q,
                        scale: s,
                        what: format!("the quotient of {whole}"),
                    });
                    steps.push(CoefficientStep {
                        exact: product.clone(),
                        scale: own,
                        what: format!("the divisor times the quotient of {whole}"),
                    });
                    if own < t {
                        steps.push(CoefficientStep {
                            exact: decimal_aligned(product, t - own),
                            scale: t,
                            what: format!(
                                "the divisor times the quotient of {whole} aligned to scale {t}"
                            ),
                        });
                    }
                    if a < t {
                        steps.push(CoefficientStep {
                            exact: decimal_aligned(x, t - a),
                            scale: t,
                            what: format!("{} aligned to scale {t}", written(0)),
                        });
                    }
                }
            }
            DecimalOp::Mul
            | DecimalOp::Neg
            | DecimalOp::Abs
            | DecimalOp::Widen(..)
            | DecimalOp::RescaleExact(..)
            | DecimalOp::Coefficient
            | DecimalOp::FromInt
            | DecimalOp::FromF64(_)
            | DecimalOp::ToF64(_)
            | DecimalOp::FromF32(_)
            | DecimalOp::ToF32(_)
            | DecimalOp::ToText(_)
            | DecimalOp::Parse(_)
            | DecimalOp::FromJson(_)
            | DecimalOp::ToJson(_) => {}
        }
        steps
    }

    /// The guard of the `overflow` obligation of `op` (ADR 0120 rule 19): it bounds the
    /// operands by value, as in `a >= -1.00 and a <= 1.00`, never the result, whose test would
    /// be an operation of its own. For `+` and `-`, each aligned coefficient in -(2^61 - 1) to
    /// 2^61 - 1; for a comparison, the operand it aligns; for a product by a literal, the other
    /// factor; for the other operations, the receiver, when a divisor is a literal. One guard
    /// proves every step of the operation. `None` when no such test proves the goal: a
    /// product or a quotient of two values, which the encoding leaves uninterpreted
    /// (`spec/12 §2`), or a scale so much larger that no nonzero operand fits.
    fn coefficient_guard(
        &self,
        op: DecimalOp,
        values: &[Tv],
        arg_spans: &[Span],
    ) -> Option<String> {
        let written = |i: usize| arg_spans.get(i).map(|s| self.text(*s));
        // The coefficient of a literal operand; one past `i128` counts as its greatest value.
        let literal = |i: usize| -> Option<i128> {
            match literal_int(self.literal(values.get(i)?.f.clone())) {
                F::Int(digits) => Some(digits.parse::<i128>().unwrap_or(i128::MAX)),
                _ => None,
            }
        };
        // The greatest coefficient that stays within `bound` once multiplied by 10^k.
        let aligned = |bound: i128, k: u8| {
            10i128
                .checked_pow(u32::from(k))
                .map_or(0, |power| bound / power)
        };
        let half = (1i128 << 61) - 1;
        // Whether operand `i` is written as a mode that compares no remainder with one half.
        let directed = |i: usize| {
            written(i).is_some_and(|mode| {
                una_core::decimal::Rounding::ALL
                    .iter()
                    .any(|rounding| !rounding.compares_half() && rounding.name() == mode.trim())
            })
        };
        // The greatest magnitude that a division by `divisor`, a literal, rounds within the
        // range. A `Half` mode doubles its remainder, which is less than the divisor and at most
        // the dividend.
        let dividend = |divisor: &F, directed: bool| match divisor {
            F::Int(digits) if directed || fits(digits, 0, half + 1) => INT_GREATEST,
            _ => half,
        };
        let bounds = match op {
            DecimalOp::Add(a, b) | DecimalOp::Sub(a, b) => {
                let m = a.max(b);
                vec![(0, aligned(half, m - a)), (1, aligned(half, m - b))]
            }
            // The operand of smaller scale is the one a comparison aligns.
            DecimalOp::Eq(a, b)
            | DecimalOp::Ne(a, b)
            | DecimalOp::Lt(a, b)
            | DecimalOp::Le(a, b)
            | DecimalOp::Gt(a, b)
            | DecimalOp::Ge(a, b) => {
                let i = usize::from(b < a);
                vec![(i, aligned(INT_GREATEST, a.abs_diff(b)))]
            }
            DecimalOp::Mul => {
                let (value, factor) = match (literal(0), literal(1)) {
                    (None, Some(factor)) => (0, factor),
                    (Some(factor), None) => (1, factor),
                    _ => return None,
                };
                vec![(value, INT_GREATEST.checked_div(factor.checked_abs()?)?)]
            }
            DecimalOp::Widen(a, s) => vec![(0, aligned(INT_GREATEST, s.saturating_sub(a)))],
            // The magnitude of the result is at most the operand's.
            DecimalOp::Neg | DecimalOp::Abs | DecimalOp::RescaleExact(..) => {
                vec![(0, INT_GREATEST)]
            }
            DecimalOp::Rescale(a, s) => {
                vec![(
                    0,
                    dividend(&F::Int(pow10(a.saturating_sub(s))), directed(1)),
                )]
            }
            DecimalOp::ToInt(a) => vec![(0, dividend(&F::Int(pow10(a)), directed(1)))],
            // With a literal divisor that fits once aligned, every later step is at most the
            // aligned dividend in magnitude.
            DecimalOp::Divide(a, b, s) | DecimalOp::Remainder(a, b, s) => {
                let divisor = literal_int(self.literal(values.get(1)?.f.clone()));
                let divisor = magnitude(decimal_aligned(divisor, a));
                if !matches!(&divisor, F::Int(digits) if fits_word(digits)) {
                    return None;
                }
                let directed = matches!(op, DecimalOp::Remainder(..)) || directed(2);
                let bound = dividend(&divisor, directed);
                vec![(0, aligned(bound, b.saturating_add(s)))]
            }
            DecimalOp::FromInt => {
                return Some(format!("{} in {INT_LEAST}..{INT_GREATEST}", written(0)?));
            }
            _ => return None,
        };
        let mut tests = Vec::new();
        for (i, bound) in bounds {
            if bound == 0 {
                return None;
            }
            // A literal within its bound needs no test; no test helps one beyond it.
            if let Some(value) = literal(i) {
                if value.unsigned_abs() > bound.unsigned_abs() {
                    return None;
                }
                continue;
            }
            let scale = decimal_scale(&values.get(i)?.ty)?;
            let operand = written(i)?;
            // A literal with a point has a scale of at least 1, to which a comparison would
            // align an operand of scale 0, so the guard tests its coefficient.
            if scale == 0 {
                let named = operand
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'));
                let receiver = if named {
                    operand
                } else {
                    format!("({operand})")
                };
                tests.push(format!("{receiver}.coefficient() in -{bound}..{bound}"));
                continue;
            }
            let limit = coefficient_text(bound, scale);
            tests.push(format!("{operand} >= -{limit} and {operand} <= {limit}"));
        }
        (!tests.is_empty()).then(|| tests.join(" and "))
    }

    /// The obligations of a primitive of fixed-width integers (`spec/18 §3`, `§5`): an
    /// `overflow` obligation for arithmetic whose result has a fixed-width type and for a
    /// narrowing conversion, and the precondition `0 <= n and n < width` of a shift. Unary `-`
    /// on an integer atom has its obligation too, ground: the atom may be a negated literal, which
    /// the checker bounds (U2022), but also a parenthesized literal, as in `-(5)`, or a folded
    /// constant, as in `-step`, which the checker types as any negation, so the verifier never
    /// assumes the result in range without a goal for it (`spec/18 §3` rule 1). In a `systems`
    /// package, `Int` arithmetic has its `overflow` obligations too ([`Walker::int_sites`],
    /// ADR 0109 rule 3).
    #[allow(clippy::too_many_arguments)]
    fn fixed_sites(
        &mut self,
        ty: &Type,
        prim: Prim,
        args: &[Atom],
        values: &[Tv],
        arg_spans: &[Span],
        span: Span,
        ctx: &Ctx,
    ) {
        let arg = |i: usize| values.get(i).map(|v| v.f.clone());
        if let Prim::Fixed(op, int) = prim {
            if op.shift()
                && let Some(n) = arg(1)
            {
                let amount = arg_spans.get(1).map_or_else(String::new, |s| self.text(*s));
                let goal = F::and(vec![
                    F::op("<=", vec![F::Int("0".to_owned()), n.clone()]),
                    F::op("<", vec![n, F::Int(int.bits().to_string())]),
                ]);
                let text = format!("0 <= {amount} and {amount} < {}", int.bits());
                self.site(
                    ObligationKind::Precondition,
                    ctx,
                    Some(goal),
                    text,
                    span,
                    None,
                );
            }
            return;
        }
        let int = match ty {
            Type::Base {
                base: Base::Fixed(int),
                ..
            } => *int,
            Type::Base {
                base: Base::Int, ..
            } if self.profile == Profile::Systems => {
                self.int_sites(prim, args, values, arg_spans, span, ctx);
                return;
            }
            _ => return,
        };
        let exact = match prim {
            Prim::Add | Prim::Sub | Prim::Mul | Prim::Div | Prim::Mod => self.prim(prim, values),
            // Unary `-` on an integer atom: its value is known, so its goal is ground, refuted
            // at once when the value does not fit. A literal written right after the `-`, as in
            // `-5`, is one literal, which the checker bounds (U2022) and records no site for:
            // in range, it has none. `-(5)` and `-step` are negations, whose site the checker
            // records: they keep it in range too, proven at once (#2881).
            Prim::Neg => match args.first() {
                Some(Atom::Int(digits)) => {
                    let value = negated(digits);
                    if fits(&value, int.least(), int.greatest())
                        && self.written_literal(arg_spans.first(), false)
                    {
                        return;
                    }
                    self.overflow_site(
                        F::Int(value),
                        (int.least(), int.greatest()),
                        None,
                        OverflowOf::Fixed,
                        span,
                        ctx,
                    );
                    return;
                }
                _ => self.prim(prim, values),
            },
            Prim::Convert(Some(_)) => {
                let source = values.first().map(|v| &v.ty);
                let widening = matches!(
                    source,
                    Some(Type::Base { base: Base::Fixed(from), .. }) if from.widens_to(int)
                );
                if widening { None } else { arg(0) }
            }
            _ => None,
        };
        let Some(exact) = exact else {
            return;
        };
        let range = format!("{}..{}", int.least(), int.greatest());
        // The operands as `Int`: a literal as written, any other value converted.
        let operand = |i: usize| -> String {
            let written = arg_spans.get(i).map_or_else(String::new, |s| self.text(*s));
            let literal = written
                .strip_prefix('-')
                .unwrap_or(&written)
                .chars()
                .all(|c| c.is_ascii_digit());
            if matches!(args.get(i), Some(Atom::Int(_))) || (literal && !written.is_empty()) {
                written
            } else {
                format!("{written}.to_int()")
            }
        };
        // An element-wise operator of dense values (ADR 0120 rule 34) applies the operation to
        // the elements its lambda receives, whose operands carry the operator's own span: no
        // guard written on the operands' text would test them.
        let element_wise = arg_spans.contains(&span);
        let guard = match prim {
            _ if element_wise => None,
            Prim::Convert(_) => {
                let written = arg_spans
                    .first()
                    .map_or_else(String::new, |s| self.text(*s));
                Some(format!("{written} in {range}"))
            }
            _ => operation_guard(prim, &operand, &range),
        };
        self.overflow_site(
            exact,
            (int.least(), int.greatest()),
            guard,
            OverflowOf::Fixed,
            span,
            ctx,
        );
    }

    /// The `overflow` obligations of a primitive whose result is an `Int` in a `systems`
    /// package (ADR 0109 rule 3, `spec/18 §3`): its exact result lies in the tagged range,
    /// [`INT_LEAST`] to [`INT_GREATEST`]. They are those of `+`, `-`, `*`, `/`, `mod`, of
    /// unary `-` on a value that is not a literal, of the product by its ratio that
    /// `convert()` elaborates to, and of `to_int()` on `I64` and `U64`. A negated literal is
    /// one literal: outside the range, its ground goal is refuted at once. An element-wise
    /// operator of dense values carries none on `Int` elements, as the checker records none
    /// (ADR 0120 rule 34 states the element obligation for fixed-width elements).
    fn int_sites(
        &mut self,
        prim: Prim,
        args: &[Atom],
        values: &[Tv],
        arg_spans: &[Span],
        span: Span,
        ctx: &Ctx,
    ) {
        // The operands of an element-wise operator carry the operator's span; the ratio of
        // `convert()` does too, as a literal.
        let element_wise = args
            .iter()
            .zip(arg_spans)
            .any(|(atom, at)| *at == span && !matches!(atom, Atom::Int(_)));
        if element_wise {
            return;
        }
        let range = format!("{INT_LEAST}..{INT_GREATEST}");
        // The operands as they are written: `Int` needs no conversion, and the ratio of
        // `convert()` is its digits.
        let operand = |i: usize| -> String {
            match args.get(i) {
                Some(Atom::Int(digits)) => digits.clone(),
                _ => arg_spans.get(i).map_or_else(String::new, |s| self.text(*s)),
            }
        };
        // The literal operand of a product, as the ratio of `convert()` is.
        let literal = |i: usize| match args.get(i) {
            Some(Atom::Int(digits)) => digits.parse::<i128>().ok(),
            _ => None,
        };
        // `convert()` multiplies its receiver by the ratio, at the method's own span.
        let ratio = (prim == Prim::Mul && arg_spans.get(1) == Some(&span))
            .then(|| literal(1))
            .flatten()
            .filter(|k| *k > 0);
        let (exact, guard) = match prim {
            Prim::Mul if ratio.is_some() => {
                let k = ratio.unwrap_or(1);
                (
                    self.prim(prim, values),
                    Some(format!(
                        "{} in -{}..{}",
                        operand(0),
                        -INT_LEAST / k,
                        INT_GREATEST / k
                    )),
                )
            }
            Prim::Add | Prim::Sub | Prim::Mul | Prim::Div | Prim::Mod => {
                (self.prim(prim, values), int_guard(prim, &operand, &literal))
            }
            Prim::Neg => match args.first() {
                // A negated literal, in parentheses or not, is one literal: a site only outside
                // the range. A negated folded constant, as `-low`, is a negation, whose site the
                // checker records: it keeps it in range too, proven at once (#2881).
                Some(Atom::Int(digits)) => {
                    let value = negated(digits);
                    if fits_word(&value) && self.written_literal(arg_spans.first(), true) {
                        return;
                    }
                    (Some(F::Int(value)), None)
                }
                _ => (self.prim(prim, values), int_guard(prim, &operand, &literal)),
            },
            // `to_int()` on a 64-bit value, which can lie outside the tagged range.
            Prim::Convert(None)
                if matches!(
                    values.first().map(|v| &v.ty),
                    Some(Type::Base {
                        base: Base::Fixed(IntType::I64 | IntType::U64),
                        ..
                    })
                ) =>
            {
                (
                    values.first().map(|v| v.f.clone()),
                    Some(format!("{} in {range}", operand(0))),
                )
            }
            _ => return,
        };
        let Some(exact) = exact else {
            return;
        };
        self.overflow_site(
            exact,
            (INT_LEAST, INT_GREATEST),
            guard,
            OverflowOf::Int,
            span,
            ctx,
        );
    }

    /// The `overflow` obligation of an `Int` literal outside the tagged range, bound to its
    /// own temporary in a `systems` package (ADR 0109 rule 3): its goal is ground, and
    /// refuted at once.
    fn literal_site(&mut self, ty: &Type, atom: &Atom, span: Span, ctx: &Ctx) {
        if self.profile != Profile::Systems {
            return;
        }
        let (
            Type::Base {
                base: Base::Int, ..
            },
            Atom::Int(digits),
        ) = (ty, atom)
        else {
            return;
        };
        if fits_word(digits) {
            return;
        }
        self.overflow_site(
            F::Int(digits.clone()),
            (INT_LEAST, INT_GREATEST),
            None,
            OverflowOf::Int,
            span,
            ctx,
        );
    }

    /// The `overflow` obligation of a call of the prelude's `abs` or `sum` in a `systems`
    /// package, over the call's result `x` (ADR 0109 rule 3): `abs`'s `ensures`, assumed
    /// already, proves it when the operand is bounded; `sum` states no bound on its result, so
    /// a refutation sets it freely and the obligation is unknown.
    fn prelude_site(&mut self, name: &str, x: &Tv, arg_spans: &[Span], span: Span, ctx: &Ctx) {
        if self.profile != Profile::Systems || self.eta.is_some() {
            return;
        }
        // The guard bounds the operand, never the result: in the range and off the least
        // value, `abs` stays in it. `sum` has none, as no test on its operands bounds its result.
        let (of, guard) = match name {
            "abs" => (
                OverflowOf::Int,
                arg_spans.first().map(|at| off_least(&self.text(*at))),
            ),
            "sum" => (OverflowOf::Unbounded(name), None),
            _ => return,
        };
        self.overflow_site(x.f.clone(), (INT_LEAST, INT_GREATEST), guard, of, span, ctx);
    }

    /// The `overflow` obligation of the prelude's `abs` or `sum` used as a function value at
    /// `span`, as in `xs.map(abs)`, in a `systems` package (ADR 0109 rule 3): unknown by
    /// construction, since the operands have no bounds at that use, so no query is sent. Its
    /// one repair is the call inside a lambda, where the operand's bounds apply.
    fn prelude_value_site(&mut self, path: &Path, span: Span, ctx: &Ctx) {
        if self.exact || self.profile != Profile::Systems || !is_prelude(&path.module) {
            return;
        }
        let name = path.name.as_str();
        let operand = match name {
            "abs" => "x",
            "sum" => "xs",
            _ => return,
        };
        let text = format!("{} in {INT_LEAST}..{INT_GREATEST}", self.text(span));
        let mut place = self.place(ObligationKind::Overflow, None);
        place.int = true;
        place.unknown = Some(format!(
            "the operands of `{name}` have no bounds at this use"
        ));
        place.flow = Some(format!(
            "write the call inside a lambda, `fn({operand}) -> {name}({operand})`, so its operand's bounds apply"
        ));
        self.push(
            ObligationKind::Overflow,
            text,
            span,
            None,
            Vec::new(),
            Vec::new(),
            vec![F::Bool(false)],
            ctx,
            place,
            vec![ctx.divisions.to_vec()],
        );
    }

    /// An `overflow` obligation at `span`: `exact` lies in `least..greatest` (`spec/18 §3`).
    /// Its goal text is the operation's source text in that range, or the step of a decimal
    /// operation that `of` names, and `guard`, when given, is the repair's guard.
    fn overflow_site(
        &mut self,
        exact: F,
        (least, greatest): (i128, i128),
        guard: Option<String>,
        of: OverflowOf<'_>,
        span: Span,
        ctx: &Ctx,
    ) {
        // The predicate of `checked` computes exactly and tests no range (`spec/18 §2` rule 4).
        if self.exact {
            return;
        }
        let goal = within(exact, least, greatest);
        // A decimal's range is shown by value, at the scale of the coefficient.
        let shown = |bound: i128| match of {
            OverflowOf::Decimal { scale, .. } => coefficient_text(bound, scale),
            _ => bound.to_string(),
        };
        let subject = match of {
            OverflowOf::Decimal {
                step: Some(what), ..
            } => what.to_owned(),
            _ => self.text(span),
        };
        let text = format!("{subject} in {}..{}", shown(least), shown(greatest));
        let mut assertions: Vec<F> = ctx.hyps.iter().map(|h| h.f.clone()).collect();
        let mut place = self.place(ObligationKind::Overflow, Some(&goal));
        place.guard = guard;
        place.int = matches!(of, OverflowOf::Int | OverflowOf::Unbounded(_));
        place.decimal = matches!(of, OverflowOf::Decimal { .. });
        if place.decimal && uninterpreted(&goal) {
            place.flow = Some(TWO_VALUES.to_owned());
        }
        if let OverflowOf::Unbounded(callee) = of {
            place.unbounded = Some(callee.to_owned());
        }
        assertions.push(F::not(goal));
        let hypotheses = self.shown_hypotheses(&ctx.hyps);
        self.push(
            ObligationKind::Overflow,
            text,
            span,
            None,
            Vec::new(),
            hypotheses,
            assertions,
            ctx,
            place,
            vec![ctx.divisions.to_vec()],
        );
    }

    /// The contract of a method of a fixed-width type over its result `r` (`spec/18 §5`): the
    /// exact result of the wrapping and saturating methods, and of `wrapping_shift_left` by a
    /// literal; the partial contracts of the bit methods and `shift_right`; and, for every
    /// one, the type's range.
    fn fixed_facts(
        &mut self,
        op: FixedOp,
        int: IntType,
        args: &[Atom],
        values: &[Tv],
        r: &F,
        ctx: &mut Ctx,
    ) {
        let (Some(a), b) = (
            values.first().map(|v| v.f.clone()),
            values.get(1).map(|v| v.f.clone()),
        ) else {
            return;
        };
        ctx.define(in_range(r.clone(), int));
        let unsigned = !int.signed();
        let mut facts = Vec::new();
        match (op, b) {
            (FixedOp::WrappingAdd, Some(b)) => {
                facts.push(F::eq(r.clone(), wrapped(F::op("+", vec![a, b]), int)));
            }
            (FixedOp::WrappingSub, Some(b)) => {
                facts.push(F::eq(r.clone(), wrapped(F::op("-", vec![a, b]), int)));
            }
            (FixedOp::WrappingMul, Some(b)) => {
                facts.push(F::eq(r.clone(), wrapped(arithmetic(BinOp::Mul, a, b), int)));
            }
            (FixedOp::SaturatingAdd, Some(b)) => {
                facts.push(F::eq(r.clone(), clamped(F::op("+", vec![a, b]), int)));
            }
            (FixedOp::SaturatingSub, Some(b)) => {
                facts.push(F::eq(r.clone(), clamped(F::op("-", vec![a, b]), int)));
            }
            (FixedOp::SaturatingMul, Some(b)) => {
                facts.push(F::eq(r.clone(), clamped(arithmetic(BinOp::Mul, a, b), int)));
            }
            (FixedOp::BitAnd, Some(b)) if unsigned => {
                facts.push(F::op("<=", vec![r.clone(), a]));
                facts.push(F::op("<=", vec![r.clone(), b]));
            }
            (FixedOp::BitOr, Some(b)) if unsigned => {
                facts.push(F::op(">=", vec![r.clone(), a]));
                facts.push(F::op(">=", vec![r.clone(), b]));
            }
            (FixedOp::ShiftRight, Some(_)) if unsigned => {
                facts.push(F::op("<=", vec![r.clone(), a]));
            }
            (FixedOp::WrappingShiftLeft, Some(_)) => {
                // Exact only by a literal amount, where `2^n` is a numeral and the product
                // is linear.
                if let Some(Atom::Int(digits)) = args.get(1)
                    && let Ok(n) = digits.parse::<u32>()
                    && n < int.bits()
                {
                    let factor = F::Int((1u128 << n).to_string());
                    facts.push(F::eq(r.clone(), wrapped(F::op("*", vec![a, factor]), int)));
                }
            }
            _ => {}
        }
        for fact in facts {
            ctx.define(fact);
        }
    }

    /// `f`, or the literal that defines it when it is a temporary bound to one, as the Core
    /// IR binds `-3` before `e mod -3`, so that the operation stays linear (#188).
    fn literal(&self, f: F) -> F {
        if let F::Const(constant) = &f
            && let Some(def) = self.defs.get(&constant.name)
            && int_literal(def)
        {
            return def.clone();
        }
        f
    }

    /// A primitive of code as a term, when it is one of the refinement language (`spec/10 §3`:
    /// "RL-expressible results are selfified").
    fn prim(&self, prim: Prim, values: &[Tv]) -> Option<F> {
        let arg = |i: usize| values.get(i).cloned();
        Some(match prim {
            Prim::Add | Prim::Sub => {
                let (a, b) = (arg(0)?.f, arg(1)?.f);
                F::op(if prim == Prim::Add { "+" } else { "-" }, vec![a, b])
            }
            Prim::Mul => arithmetic(BinOp::Mul, self.literal(arg(0)?.f), self.literal(arg(1)?.f)),
            Prim::Div => arithmetic(BinOp::Div, self.literal(arg(0)?.f), self.literal(arg(1)?.f)),
            Prim::Mod => arithmetic(BinOp::Mod, self.literal(arg(0)?.f), self.literal(arg(1)?.f)),
            Prim::Neg => F::op("-", vec![arg(0)?.f]),
            Prim::Not => F::not(arg(0)?.f),
            Prim::Eq | Prim::Ne => {
                let (a, b) = (arg(0)?, arg(1)?);
                let eq = self.equal(&a, &b)?;
                if prim == Prim::Eq { eq } else { F::not(eq) }
            }
            Prim::Lt | Prim::Le | Prim::Gt | Prim::Ge => {
                let (a, b) = (arg(0)?, arg(1)?);
                let op = match prim {
                    Prim::Lt => BinOp::Lt,
                    Prim::Le => BinOp::Le,
                    Prim::Gt => BinOp::Gt,
                    _ => BinOp::Ge,
                };
                self.order(op, &a, &b)?
            }
            Prim::Len => self.len(&arg(0)?)?,
            // `m.rows` and `m.columns` (ADR 0120 V4).
            Prim::Shape(fun) => self.shape(&arg(0)?, fun)?,
            // `to_int()` on a type parameter under `Integer` is uninterpreted (`spec/20 §5`).
            Prim::Convert(None) if is_param_sort(&arg(0)?.f.sort()) => {
                let value = arg(0)?.f;
                let sort = value.sort();
                F::App {
                    fun: SmtFun {
                        name: format!("i!to_int!{sort}"),
                        args: vec![sort],
                        result: "Int".to_owned(),
                        role: FunRole::Other,
                    },
                    args: vec![value],
                }
            }
            // A conversion keeps the value; a narrowing one has an `overflow` obligation
            // (`spec/18 §4`).
            Prim::Convert(_) => arg(0)?.f,
            // The methods of `spec/18 §5` are known by their contracts, not as terms.
            // `n.to_f64()` of an integer, by the integer's type (ADR 0114 rule 8.1).
            Prim::Float(FloatOp::FromInt) => {
                let value = arg(0)?;
                to_float(Fmt::F64, value.f, integer_type(&value.ty), false)?
            }
            Prim::Float32(FloatOp::FromInt) => {
                let value = arg(0)?;
                to_float(Fmt::F32, value.f, integer_type(&value.ty), false)?
            }
            // The other operations of the refinement language; a code-only method's result is
            // a fresh binder (ADR 0114 rule 8.1).
            Prim::Float(op) => {
                let args: Vec<F> = values.iter().map(|v| v.f.clone()).collect();
                float_term(Fmt::F64, op, &args)?
            }
            Prim::Float32(op) => {
                let args: Vec<F> = values.iter().map(|v| v.f.clone()).collect();
                float_term(Fmt::F32, op, &args)?
            }
            // Membership of a set, a hash set and a hash map is a term, `i!has!<Sort>` (ADR
            // 0119 V1), as a bit set's is below.
            Prim::Set(SetOp::Has)
            | Prim::HashSet(HashSetOp::Has)
            | Prim::HashMap(HashMapOp::Has) => {
                let (table, key) = (arg(0)?, arg(1)?.f);
                if !has_membership(&table.f.sort())
                    || member_type(&table.ty).map(|ty| self::sort(&ty)) != Some(key.sort())
                {
                    return None;
                }
                has_of(&table.f, &key)
            }
            // A sequence's operations are known by their facts (`seq_facts`), not as terms, and
            // so are the other methods of a set, a hash map and a hash set (`table_facts`,
            // ADR 0119 V2 to V4).
            Prim::Concat
            | Prim::ToText
            | Prim::Fixed(..)
            | Prim::Map(_)
            | Prim::Seq(_)
            | Prim::Set(_)
            | Prim::HashMap(_)
            | Prim::HashSet(_)
            | Prim::Priority(_) => {
                return None;
            }
            // A bit set's size and its membership are terms, `i!size!i!BitSet` and
            // `i!has!i!BitSet` (ADR 0119 V1); its other operations are known by their facts
            // (`bit_set_facts`).
            Prim::BitSet(BitSetOp::Size) => {
                let bits = arg(0)?.f;
                if bits.sort() != BITSET {
                    return None;
                }
                size_of(&bits)
            }
            Prim::BitSet(BitSetOp::Has) => {
                let bits = arg(0)?.f;
                if bits.sort() != BITSET {
                    return None;
                }
                has_of(&bits, &arg(1)?.f)
            }
            Prim::BitSet(_) => return None,
            Prim::Decimal(op) => return self.decimal(op, values),
        })
    }

    /// The term of an operation of `Decimal` over its operands' coefficients (ADR 0120 V2):
    /// linear wherever a divisor or a factor is a literal. `None` for the operations known
    /// only by their contracts (text, JSON and floats), whose results are fresh binders.
    fn decimal(&self, op: DecimalOp, values: &[Tv]) -> Option<F> {
        let arg = |i: usize| values.get(i).map(|v| v.f.clone());
        let aligned = decimal_aligned;
        let pair = |a: u8, b: u8| -> Option<(F, F)> {
            let m = a.max(b);
            Some((aligned(arg(0)?, m - a), aligned(arg(1)?, m - b)))
        };
        Some(match op {
            DecimalOp::Add(a, b) => {
                let (x, y) = pair(a, b)?;
                F::op("+", vec![x, y])
            }
            DecimalOp::Sub(a, b) => {
                let (x, y) = pair(a, b)?;
                F::op("-", vec![x, y])
            }
            DecimalOp::Mul => arithmetic(BinOp::Mul, self.literal(arg(0)?), self.literal(arg(1)?)),
            DecimalOp::Neg => F::op("-", vec![arg(0)?]),
            DecimalOp::Eq(a, b) => {
                let (x, y) = pair(a, b)?;
                F::eq(x, y)
            }
            DecimalOp::Ne(a, b) => {
                let (x, y) = pair(a, b)?;
                F::not(F::eq(x, y))
            }
            DecimalOp::Lt(a, b)
            | DecimalOp::Le(a, b)
            | DecimalOp::Gt(a, b)
            | DecimalOp::Ge(a, b) => {
                let (x, y) = pair(a, b)?;
                let symbol = match op {
                    DecimalOp::Lt(..) => "<",
                    DecimalOp::Le(..) => "<=",
                    DecimalOp::Gt(..) => ">",
                    _ => ">=",
                };
                F::op(symbol, vec![x, y])
            }
            DecimalOp::Widen(a, s) => aligned(arg(0)?, s.saturating_sub(a)),
            DecimalOp::Rescale(a, s) => {
                let mode = self.rounding_tag(values.get(1)?)?;
                rounded_quotient(arg(0)?, F::Int(pow10(a.saturating_sub(s))), &mode)
            }
            DecimalOp::ToInt(a) => {
                let mode = self.rounding_tag(values.get(1)?)?;
                rounded_quotient(arg(0)?, F::Int(pow10(a)), &mode)
            }
            // The precondition makes the quotient exact, so Euclidean `div` by the literal is
            // the exact quotient for either sign.
            DecimalOp::RescaleExact(a, s) => {
                F::op("div", vec![arg(0)?, F::Int(pow10(a.saturating_sub(s)))])
            }
            DecimalOp::Divide(a, b, s) => {
                let mode = self.rounding_tag(values.get(2)?)?;
                let n = aligned(self.literal(arg(0)?), b.saturating_add(s));
                let d = aligned(literal_int(self.literal(arg(1)?)), a);
                rounded_quotient(n, d, &mode)
            }
            DecimalOp::Remainder(a, b, s) => {
                let toward_zero = F::Int(TOWARD_ZERO.to_string());
                let n = aligned(self.literal(arg(0)?), b.saturating_add(s));
                let d = aligned(literal_int(self.literal(arg(1)?)), a);
                let q = rounded_quotient(n, d, &toward_zero);
                let t = una_core::decimal::remainder_scale(a, b, s);
                let product = arithmetic(BinOp::Mul, arg(1)?, q);
                F::op(
                    "-",
                    vec![
                        aligned(arg(0)?, t.saturating_sub(a)),
                        aligned(product, t.saturating_sub(b.saturating_add(s))),
                    ],
                )
            }
            DecimalOp::Abs => {
                let x = arg(0)?;
                F::op(
                    "ite",
                    vec![
                        F::op(">=", vec![x.clone(), F::Int("0".to_owned())]),
                        x.clone(),
                        F::op("-", vec![x]),
                    ],
                )
            }
            DecimalOp::Coefficient | DecimalOp::FromInt => arg(0)?,
            DecimalOp::FromF64(_)
            | DecimalOp::ToF64(_)
            | DecimalOp::FromF32(_)
            | DecimalOp::ToF32(_)
            | DecimalOp::ToText(_)
            | DecimalOp::Parse(_)
            | DecimalOp::FromJson(_)
            | DecimalOp::ToJson(_) => return None,
        })
    }

    /// The tag of a `Rounding` operand: the position of its variant, in the order of
    /// `una_core::decimal::Rounding::ALL`.
    fn rounding_tag(&self, rounding: &Tv) -> Option<F> {
        self.tag(rounding)
    }

    /// Equality of two values: of tags for a sum without payloads, of the values otherwise.
    fn equal(&self, a: &Tv, b: &Tv) -> Option<F> {
        if a.f.sort() != b.f.sort() {
            return None;
        }
        // A record is equal to another when each field is (`spec/03 §1`): the identity of the
        // sort, with the kind's extensionality at the query's pairs ([`Walker::extensionality`]).
        if self.extensional(&a.ty) {
            self.records
                .borrow_mut()
                .entry(a.f.sort())
                .or_insert_with(|| a.ty.clone());
        }
        // `Complex[F64]` and `Complex[F32]` are equal when both components are, by identity
        // (ADR 0120 rule 23, V3), whichever elements of the sort they are.
        if let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = &a.ty
            && una_core::complex::is_kind(module, name)
        {
            let mut parts = Vec::new();
            for index in 0..2 {
                let (x, y) = (self.field(a, 0, index)?, self.field(b, 0, index)?);
                parts.push(F::eq(x.f, y.f));
            }
            return Some(F::and(parts));
        }
        if let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = &a.ty
            && self.index.payload_free(module, name)
        {
            return Some(F::eq(self.tag(a)?, self.tag(b)?));
        }
        Some(F::eq(a.f.clone(), b.f.clone()))
    }

    /// Whether `ty` is a record kind of the program whose `==` compares fields that all have
    /// one (`spec/03 §1`): at least one field, and no function, `HashMap`, `HashSet` or
    /// `PriorityQueue` held at any depth, which the type checker refuses to compare (U2001,
    /// ADR 0119 rule 2). The complex kinds have their own equality, by components.
    fn extensional(&self, ty: &Type) -> bool {
        let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = ty
        else {
            return false;
        };
        if una_core::complex::is_kind(module, name) {
            return false;
        }
        let Some(kind) = self.index.kinds.get(&(module.as_str(), name.as_str())) else {
            return false;
        };
        if !kind.record
            || kind.variants.len() != 1
            || kind.variants.iter().all(|v| v.fields.is_empty())
        {
            return false;
        }
        self.comparable(ty, &mut BTreeSet::new())
    }

    /// Whether `==` is defined on values of `ty`: it holds no function and no collection
    /// without `==`, at its top, in a type argument or in a field of a kind of the program,
    /// at the kind's type arguments. Each instantiated kind is looked into once, by its sort,
    /// so a recursive kind ends; a kind that resolves to nothing is not comparable. Linear in
    /// the size of the types reached.
    fn comparable(&self, ty: &Type, seen: &mut BTreeSet<Sort>) -> bool {
        let Type::Base { base, .. } = ty else {
            return false;
        };
        match base {
            Base::Named { module, name, args } => {
                if !seen.insert(sort(ty)) {
                    return true;
                }
                if !args.iter().all(|arg| self.comparable(arg, seen)) {
                    return false;
                }
                if let Some(kind) = self.index.kinds.get(&(module.as_str(), name.as_str())) {
                    for (variant, declared) in kind.variants.iter().enumerate() {
                        for index in 0..declared.fields.len() {
                            match self.index.field_type(ty, variant, index) {
                                Some(field) if self.comparable(&field, seen) => {}
                                _ => return false,
                            }
                        }
                    }
                    return true;
                }
                if module == una_core::COLLECTIONS_MODULE {
                    return una_core::Coll::from_name(name).is_some_and(una_core::Coll::has_eq);
                }
                is_prelude(module)
            }
            Base::Tuple(types) => types.iter().all(|t| self.comparable(t, seen)),
            Base::Unknown => false,
            _ => true,
        }
    }

    /// The instances of extensionality that a query needs (`spec/03 §1`, #3036): for each
    /// `(= a b)` in its assertions whose sort is a record kind that `==` compared in this walk
    /// ([`Walker::records`]), `fields_equal(a, b) => a = b`. A record is its fields: values
    /// are immutable and have no identity (`spec/17`), and no other observation of a record
    /// exists, so every run makes each instance true, and no quantifier enters the query (the
    /// logic stays QF_UFLIA). The converse holds by congruence. A query with e such equalities
    /// gains e facts of O(f) terms each, f the fields reached.
    fn extensionality(&self, query: &Query) -> Vec<F> {
        // A copy: [`Walker::equal`] of a nested field writes into the map.
        let records = self.records.borrow().clone();
        if records.is_empty() {
            return Vec::new();
        }
        let mut terms = Vec::new();
        for assertion in &query.assertions {
            assertion.visit(&mut terms);
        }
        let mut pairs: BTreeSet<(F, F)> = BTreeSet::new();
        for term in terms {
            if let F::Op { op: "=", args } = term
                && let [a, b] = args.as_slice()
                && a != b
                && records.contains_key(&a.sort())
            {
                pairs.insert(if a < b {
                    (a.clone(), b.clone())
                } else {
                    (b.clone(), a.clone())
                });
            }
        }
        let mut facts = Vec::new();
        for (a, b) in pairs {
            let Some(ty) = records.get(&a.sort()) else {
                continue;
            };
            let (x, y) = (
                Tv {
                    f: a.clone(),
                    ty: ty.clone(),
                },
                Tv {
                    f: b.clone(),
                    ty: ty.clone(),
                },
            );
            if let Some(fields) = self.fields_equal(&x, &y, 0) {
                facts.push(F::op("=>", vec![fields, F::eq(a, b)]));
            }
        }
        facts
    }

    /// The conjunction of `==` on each field of two records of one kind (`spec/03 §1`): a
    /// nested record by its own fields, to [`MAX_RECORD_NESTING`] levels, and any other field
    /// by [`Walker::equal`], so a list, a map or a payload-free sum compares as its `==`
    /// does. `None` when a field has no term.
    fn fields_equal(&self, a: &Tv, b: &Tv, depth: usize) -> Option<F> {
        let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = &a.ty
        else {
            return None;
        };
        let count = self
            .index
            .kinds
            .get(&(module.as_str(), name.as_str()))?
            .variants
            .first()?
            .fields
            .len();
        let mut parts = Vec::new();
        for index in 0..count {
            let (x, y) = (self.field(a, 0, index)?, self.field(b, 0, index)?);
            if x.f.sort() != y.f.sort() {
                return None;
            }
            parts.push(if depth < MAX_RECORD_NESTING && self.extensional(&x.ty) {
                self.fields_equal(&x, &y, depth + 1)?
            } else {
                self.equal(&x, &y)?
            });
        }
        Some(F::and(parts))
    }

    /// `left == right` where one side is `complex(re: a, im: b)` (ADR 0120 V3): each component
    /// of one side equals the same component of the other by identity, a component of a
    /// construction being its argument and any other a field of its value.
    fn complex_equal(&mut self, left: &Term, right: &Term, env: &Env<'_>) -> Option<F> {
        let ((Term::Complex { ctor, .. }, _) | (_, Term::Complex { ctor, .. })) = (left, right)
        else {
            return None;
        };
        let mut parts = Vec::new();
        for (index, field) in ["re", "im"].into_iter().enumerate() {
            let component = |side: &Term| Term::Field {
                value: Box::new(side.clone()),
                kind: ctor.kind.clone(),
                field: field.to_owned(),
                index,
            };
            let (l, r) = (
                self.term(&component(left), env)?,
                self.term(&component(right), env)?,
            );
            if l.f.sort() != r.f.sort() {
                return None;
            }
            parts.push(F::eq(l.f, r.f));
        }
        Some(F::and(parts))
    }

    /// Order of two values: `Int` natively, a sum without payloads by its tags, `Text` and a
    /// type parameter under `Ord` by uninterpreted relations, with no axioms (`spec/20 §5`).
    fn order(&self, op: BinOp, a: &Tv, b: &Tv) -> Option<F> {
        let symbol = match op {
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            _ => ">=",
        };
        let sort = a.f.sort();
        if sort == "Int" {
            return Some(F::op(symbol, vec![a.f.clone(), b.f.clone()]));
        }
        // `F64` by IEEE totalOrder, also for a type parameter instantiated with it (ADR 0114
        // rules 8.1 and 8.7).
        if sort == FLOAT64 || sort == FLOAT32 {
            let fmt = if sort == FLOAT32 { Fmt::F32 } else { Fmt::F64 };
            let float_op = match op {
                BinOp::Lt => FloatOp::Lt,
                BinOp::Le => FloatOp::Le,
                BinOp::Gt => FloatOp::Gt,
                _ => FloatOp::Ge,
            };
            return float_term(fmt, float_op, &[a.f.clone(), b.f.clone()]);
        }
        if sort == TEXT || is_param_sort(&sort) {
            let relation = match op {
                BinOp::Lt => "lt",
                BinOp::Le => "le",
                BinOp::Gt => "gt",
                _ => "ge",
            };
            // `Text` keeps its symbols of `spec/12 §4`, `i!lt!Text` and the others.
            let name = if sort == TEXT {
                format!("i!{relation}!Text")
            } else {
                format!("i!{relation}!{sort}")
            };
            return Some(F::App {
                fun: SmtFun {
                    name,
                    args: vec![sort.clone(), sort.clone()],
                    result: "Bool".to_owned(),
                    role: FunRole::Other,
                },
                args: vec![a.f.clone(), b.f.clone()],
            });
        }
        Some(F::op(symbol, vec![self.tag(a)?, self.tag(b)?]))
    }

    /// A call of a predicate as a term; a reflect predicate's definition is kept for the
    /// queries that use it.
    fn predicate(
        &mut self,
        path: &una_core::Path,
        params: &[(Name, Type)],
        formula: Option<&Term>,
        args: &[Tv],
    ) -> Option<F> {
        let name = format!("u!p!{}", path.qualified());
        let sorts: Vec<Sort> = args.iter().map(|a| a.f.sort()).collect();
        if let Some(formula) = formula
            && !self.definitions.contains_key(&name)
        {
            let locals: Vec<Tv> = params
                .iter()
                .zip(&sorts)
                .map(|((param, ty), sort)| Tv {
                    f: F::Local {
                        name: param.clone(),
                        sort: sort.clone(),
                    },
                    ty: ty.clone(),
                })
                .collect();
            let by_name: BTreeMap<&str, Tv> = params
                .iter()
                .zip(&locals)
                .map(|((param, _), local)| (param.as_str(), local.clone()))
                .collect();
            let vars = |n: &str| by_name.get(n).cloned();
            let env = Env {
                vars: &vars,
                it: None,
                result: None,
            };
            // The definitions that this one calls collect their own scrutinees.
            let outer = std::mem::take(&mut self.scrutinee_tags);
            let body = self.term(formula, &env);
            let mut tags = std::mem::replace(&mut self.scrutinee_tags, outer);
            // Each tag once, at its first place, with one set lookup per scrutinee.
            let mut met = BTreeSet::new();
            tags.retain(|tag| met.insert(tag.clone()));
            let body = body?;
            if !tags.is_empty() {
                let names = params.iter().map(|(param, _)| param.clone()).collect();
                self.scrutinees.insert(name.clone(), (names, tags));
            }
            self.definitions.insert(
                name.clone(),
                Definition {
                    params: params
                        .iter()
                        .zip(&sorts)
                        .map(|((param, _), sort)| (param.clone(), sort.clone()))
                        .collect(),
                    body: body.f,
                },
            );
        }
        Some(F::App {
            fun: SmtFun {
                name,
                args: sorts,
                result: "Bool".to_owned(),
                role: FunRole::Predicate,
            },
            args: args.iter().map(|a| a.f.clone()).collect(),
        })
    }

    /// A term of the refinement language as a formula; `None` when it uses a value the
    /// encoding does not have.
    fn term(&mut self, term: &Term, env: &Env<'_>) -> Option<Tv> {
        let int = || base_type(Base::Int);
        let boolean = || base_type(Base::Bool);
        Some(match term {
            Term::Var(name) => (env.vars)(name)?,
            Term::It => env.it.clone()?,
            Term::Result => env.result.clone()?,
            Term::Proj { value, index } => {
                let tuple = self.term(value, env)?;
                projection(&tuple, *index)?
            }
            Term::Int(digits) => Tv {
                f: F::Int(digits.clone()),
                ty: int(),
            },
            Term::Bool(value) => Tv {
                f: F::Bool(*value),
                ty: boolean(),
            },
            Term::Text(text) => text_literal(text),
            Term::F64(bits) => Tv {
                f: F::Float(*bits),
                ty: base_type(Base::F64),
            },
            Term::F32(bits) => Tv {
                f: F::Float32(*bits),
                ty: base_type(Base::F32),
            },
            Term::Float { op, args } | Term::Float32 { op, args } => {
                let fmt = if matches!(term, Term::Float32 { .. }) {
                    Fmt::F32
                } else {
                    Fmt::F64
                };
                let values: Vec<F> = args
                    .iter()
                    .map(|a| self.term(a, env).map(|v| v.f))
                    .collect::<Option<_>>()?;
                let f = float_term(fmt, *op, &values)?;
                let sort = f.sort();
                let ty = if sort == FLOAT64 {
                    base_type(Base::F64)
                } else if sort == FLOAT32 {
                    base_type(Base::F32)
                } else {
                    boolean()
                };
                Tv { f, ty }
            }
            Term::ToF64 { value, from } => {
                let value = self.term(value, env)?;
                Tv {
                    f: to_float(Fmt::F64, value.f, *from, true)?,
                    ty: base_type(Base::F64),
                }
            }
            Term::ToF32 { value, from } => {
                let value = self.term(value, env)?;
                Tv {
                    f: to_float(Fmt::F32, value.f, *from, true)?,
                    ty: base_type(Base::F32),
                }
            }
            Term::Unit => return None,
            Term::Ctor(_) => return None,
            // A component of `complex(re: a, im: b)` is that component (ADR 0120 V3).
            Term::Field { value, index, .. } if matches!(value.as_ref(), Term::Complex { .. }) => {
                let Term::Complex { re, im, .. } = value.as_ref() else {
                    return None;
                };
                match *index {
                    0 => self.term(re, env)?,
                    1 => self.term(im, env)?,
                    _ => return None,
                }
            }
            Term::Field { value, index, .. } => {
                let value = self.term(value, env)?;
                self.field(&value, 0, *index)?
            }
            // A construction has no term of its own: `==` and `!=` and the fields read its
            // components (`binary`, above), and any other use is outside the encoding.
            Term::Complex { .. } => return None,
            Term::Len(value) => {
                let value = self.term(value, env)?;
                Tv {
                    f: self.len(&value)?,
                    ty: int(),
                }
            }
            Term::Shape { fun, value } => {
                let value = self.term(value, env)?;
                Tv {
                    f: self.shape(&value, *fun)?,
                    ty: int(),
                }
            }
            // `t.dim(axis: k)`, `i!dim!<Sort>` (ADR 0120 V4).
            Term::Dim { value, axis } => {
                let value = self.term(value, env)?;
                let axis = self.term(axis, env)?;
                if !value.f.sort().starts_with(TENSOR) || axis.f.sort() != "Int" {
                    return None;
                }
                Tv {
                    f: dim_of(&value.f, &axis.f),
                    ty: int(),
                }
            }
            // The element of a dense value, uninterpreted, of its element type's sort (ADR
            // 0120 V4): no fact relates it to other elements, which would need a quantifier. A
            // tensor has one function per rank, so each application has a fixed arity.
            Term::Element { value, indices, .. } => {
                let value = self.term(value, env)?;
                let sort = value.f.sort();
                if !(sort.starts_with(ARRAY)
                    || sort.starts_with(MATRIX)
                    || sort.starts_with(TENSOR))
                {
                    return None;
                }
                let element = match &value.ty {
                    Type::Base {
                        base: Base::Named { args, .. },
                        ..
                    } => args.first()?.clone(),
                    _ => return None,
                };
                let mut args = vec![value.f.clone()];
                for index in indices {
                    args.push(self.term(index, env)?.f);
                }
                Tv {
                    f: element_of(&args, &self::sort(&element)),
                    ty: element,
                }
            }
            // A key of a map or a hash map, an item of a set, a hash set or a bit set (ADR 0119
            // V5), each at the sort of its members, so that `has` is declared once per sort.
            Term::Has {
                map: set,
                key: item,
            }
            | Term::Member { set, item } => {
                let set = self.term(set, env)?;
                let item = self.term(item, env)?;
                let sort = set.f.sort();
                let members = if sort.starts_with(MAP) {
                    Some(item.f.sort())
                } else {
                    member_type(&set.ty).map(|ty| self::sort(&ty))
                };
                if !has_membership(&sort) || members != Some(item.f.sort()) {
                    return None;
                }
                Tv {
                    f: has_of(&set.f, &item.f),
                    ty: boolean(),
                }
            }
            // `b.size` of a bit set (ADR 0119 V5).
            Term::Size(value) => {
                let value = self.term(value, env)?;
                if value.f.sort() != BITSET {
                    return None;
                }
                Tv {
                    f: size_of(&value.f),
                    ty: int(),
                }
            }
            Term::Neg(value) => Tv {
                f: F::op("-", vec![self.term(value, env)?.f]),
                ty: int(),
            },
            Term::Not(value) => Tv {
                f: F::not(self.term(value, env)?.f),
                ty: boolean(),
            },
            Term::Is { value, ctor } => {
                let value = self.term(value, env)?;
                Tv {
                    f: F::eq(self.tag(&value)?, F::Int(ctor.index.to_string())),
                    ty: boolean(),
                }
            }
            Term::In {
                value,
                low,
                high,
                exclusive,
            } => {
                let value = self.term(value, env)?.f;
                let upper = if *exclusive { "<" } else { "<=" };
                Tv {
                    f: F::and(vec![
                        F::op("<=", vec![F::Int(low.clone()), value.clone()]),
                        F::op(upper, vec![value, F::Int(high.clone())]),
                    ]),
                    ty: boolean(),
                }
            }
            Term::Call { predicate, args } => {
                let values: Vec<Tv> = args
                    .iter()
                    .map(|a| self.term(a, env))
                    .collect::<Option<_>>()?;
                let key = (predicate.module.as_str(), predicate.name.as_str());
                let (params, formula) = self.index.predicates.get(&key).copied()?;
                Tv {
                    f: self.predicate(predicate, params, formula, &values)?,
                    ty: boolean(),
                }
            }
            Term::Binary { op, left, right } => self.binary(*op, left, right, env)?,
            Term::Case {
                value,
                arms,
                otherwise,
            } => self.case_term(value, arms, otherwise.as_deref(), env)?,
        })
    }

    /// The `when` of a `reflect` predicate's body (`spec/12 §4`, ADR 0147 rule 3): a chain of
    /// `ite`, one test `tag = k_V` for each arm but the last, with the arm of the final branch,
    /// or `else`, untested. In the arm of V, a binding is the accessor of its field applied to
    /// the scrutinee, as the `case` of code reads it. The arms cover every variant (U2007), so
    /// the final branch holds exactly the values that no test takes, and the accessors of V
    /// decide the result only on values of V.
    ///
    /// `None` when any part has no encoding: a chain never leaves an arm out. Linear in the
    /// arms and their bodies, but for the lookup of a binder, which walks the enclosing arms.
    fn case_term(
        &mut self,
        value: &Term,
        arms: &[TermArm],
        otherwise: Option<&Term>,
        env: &Env<'_>,
    ) -> Option<Tv> {
        let value = self.term(value, env)?;
        let tag = self.tag(&value)?;
        self.scrutinee_tags.push(tag.clone());
        let mut branches: Vec<(F, F)> = Vec::with_capacity(arms.len());
        for arm in arms {
            let mut fields: BTreeMap<&str, Tv> = BTreeMap::new();
            for (index, bind) in arm.binds.iter().enumerate() {
                if let Some(name) = bind {
                    fields.insert(name.as_str(), self.field(&value, arm.ctor.index, index)?);
                }
            }
            let vars = |name: &str| fields.get(name).cloned().or_else(|| (env.vars)(name));
            let inner = Env {
                vars: &vars,
                it: env.it.clone(),
                result: env.result.clone(),
            };
            let body = self.term(&arm.body, &inner)?;
            let test = F::eq(tag.clone(), F::Int(arm.ctor.index.to_string()));
            branches.push((test, body.f));
        }
        let last = match otherwise {
            Some(otherwise) => self.term(otherwise, env)?.f,
            None => branches.pop()?.1,
        };
        let f = branches.into_iter().rev().fold(last, |rest, (test, body)| {
            F::op("ite", vec![test, body, rest])
        });
        Some(Tv {
            f,
            ty: base_type(Base::Bool),
        })
    }

    fn binary(&mut self, op: BinOp, left: &Term, right: &Term, env: &Env<'_>) -> Option<Tv> {
        let boolean = base_type(Base::Bool);
        // `==` and `!=` with `complex(re: a, im: b)` compare the components by identity (ADR
        // 0120 V3): the construction is never a term of its own.
        if matches!(op, BinOp::Eq | BinOp::Ne)
            && (matches!(left, Term::Complex { .. }) || matches!(right, Term::Complex { .. }))
        {
            let eq = self.complex_equal(left, right, env)?;
            let f = if op == BinOp::Eq { eq } else { F::not(eq) };
            return Some(Tv { f, ty: boolean });
        }
        // A variant without fields compares by its tag.
        if let (Term::Ctor(ctor), other) | (other, Term::Ctor(ctor)) = (left, right)
            && matches!(op, BinOp::Eq | BinOp::Ne)
        {
            let value = self.term(other, env)?;
            let eq = F::eq(self.tag(&value)?, F::Int(ctor.index.to_string()));
            let f = if op == BinOp::Eq { eq } else { F::not(eq) };
            return Some(Tv { f, ty: boolean });
        }
        if let (Term::Ctor(ctor), _) | (_, Term::Ctor(ctor)) = (left, right)
            && matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
        {
            let k = F::Int(ctor.index.to_string());
            let ctor_on_left = matches!(left, Term::Ctor(_));
            let other = if ctor_on_left { right } else { left };
            let value = self.term(other, env)?;
            let tag = self.tag(&value)?;
            let (l, r) = if ctor_on_left { (k, tag) } else { (tag, k) };
            let symbol = match op {
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                _ => ">=",
            };
            return Some(Tv {
                f: F::op(symbol, vec![l, r]),
                ty: boolean,
            });
        }
        let l = self.term(left, env)?;
        let r = self.term(right, env)?;
        Some(match op {
            BinOp::And | BinOp::Or | BinOp::Implies => Tv {
                f: F::op(
                    match op {
                        BinOp::And => "and",
                        BinOp::Or => "or",
                        _ => "=>",
                    },
                    vec![l.f, r.f],
                ),
                ty: boolean,
            },
            BinOp::Eq => Tv {
                f: self.equal(&l, &r)?,
                ty: boolean,
            },
            BinOp::Ne => Tv {
                f: F::not(self.equal(&l, &r)?),
                ty: boolean,
            },
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Tv {
                f: self.order(op, &l, &r)?,
                ty: boolean,
            },
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => Tv {
                f: arithmetic(op, l.f, r.f),
                ty: base_type(Base::Int),
            },
        })
    }

    // ----- obligations -----

    /// An obligation at one site: `Π ⊢ goal`.
    /// `decreases_step` at the end of a path of an iteration of a `for until` loop whose state
    /// is then `components` (ADR 0116 V1): the measure there is less than at the start.
    fn decreases_step(&mut self, measure: &Measure, ctx: &Ctx, components: &[Option<Tv>]) {
        let lookup = |name: &str| match measure.state.iter().position(|state| state == name) {
            Some(index) => components.get(index).cloned().flatten(),
            None => ctx.types.contains_key(name).then(|| own(ctx, name)),
        };
        let env = Env {
            vars: &lookup,
            it: None,
            result: None,
        };
        let goal = self
            .term(&measure.clause.term, &env)
            .map(|end| F::op("<", vec![end.f, measure.start.clone()]));
        self.site(
            ObligationKind::DecreasesStep,
            ctx,
            goal,
            measure.clause.text.clone(),
            measure.decreases,
            None,
        );
    }

    fn site(
        &mut self,
        kind: ObligationKind,
        ctx: &Ctx,
        goal: Option<F>,
        text: String,
        span: Span,
        related: Option<(Span, &'static str)>,
    ) {
        let mut assertions: Vec<F> = ctx.hyps.iter().map(|h| h.f.clone()).collect();
        let place = self.place(kind, goal.as_ref());
        // A goal outside the encoding is not assumed proven: its query has no negated goal
        // and stays satisfiable, so the obligation is refuted, never silently proven.
        assertions.push(F::not(goal.unwrap_or(F::Bool(false))));
        let hypotheses = self.shown_hypotheses(&ctx.hyps);
        self.push(
            kind,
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

    /// Puts the bindings of the declaration walked in scope, each holding itself, and records
    /// the conditions on their operations (ADR 0092).
    fn own_bindings(&mut self, ctx: &mut Ctx, uses: &'p [Use]) {
        self.conditions.clear();
        let caps = std::rc::Rc::make_mut(&mut ctx.caps);
        for usage in uses {
            caps.push((usage.cap.clone(), Some(usage.cap.clone())));
            for (op, clause) in &usage.conds {
                self.conditions
                    .entry((usage.cap.clone(), op.clone()))
                    .or_default()
                    .push(clause);
            }
        }
    }

    /// The `effect_condition` obligations of a site that may perform `ops` of the binding the
    /// reference `cap` holds here (ADR 0092 rule 3): for each operation the declaration
    /// walked conditions by `C` on that binding, the goal `C`, or `C′ ⇒ C` when `promised`
    /// gives the condition `C′` the site's callee or handler writes on it.
    fn effect_sites(
        &mut self,
        ctx: &Ctx,
        cap: &str,
        ops: &[String],
        promised: &dyn Fn(&mut Self, &str) -> Option<Option<F>>,
        span: Span,
        at: &EffectAt,
    ) {
        let Some(binding) = ctx.binding(cap) else {
            return;
        };
        for op in ops {
            let Some(clauses) = self.conditions.get(&(binding.clone(), op.clone())).cloned() else {
                continue;
            };
            let premise = promised(self, op);
            for clause in clauses {
                self.condition_site(ctx, &binding, op, clause, premise.clone(), span, at);
            }
        }
    }

    /// The `effect_condition` obligation of `op` of the declaration's binding `binding`,
    /// conditioned by `clause`, at `span`: the goal `C`, or `C′ ⇒ C` with `premise`.
    #[allow(clippy::too_many_arguments)]
    fn condition_site(
        &mut self,
        ctx: &Ctx,
        binding: &str,
        op: &str,
        clause: &'p Clause,
        premise: Option<Option<F>>,
        span: Span,
        at: &EffectAt,
    ) {
        let condition = {
            let vars = |name: &str| Some(own(ctx, name));
            let env = Env {
                vars: &vars,
                it: None,
                result: None,
            };
            self.term(&clause.term, &env).map(|tv| tv.f)
        };
        // ADR 0092, amendment of 2026-10-14: the edit that the checker computed for this site
        // is kept under condition (f), when the caller's condition and the callee's, if it
        // writes one, are both within the encoding.
        let edit = match at {
            EffectAt::Call(callee) | EffectAt::With(callee)
                if condition.is_some() && !matches!(premise, Some(None)) =>
            {
                self.index
                    .condition_edits
                    .get(&(span, binding, op))
                    .filter(|edit| edit.callee == *callee)
                    .map(|edit| (edit.range, edit.replacement.clone()))
            }
            _ => None,
        };
        // A caller's condition outside the encoding is no goal that holds: the query keeps
        // `not false` and is refuted, never silently proven. A callee's outside it is
        // dropped, which only strengthens the goal.
        let goal = match premise {
            None | Some(None) => condition,
            Some(Some(premise)) => condition.map(|c| F::op("=>", vec![premise, c])),
        };
        let mut assertions: Vec<F> = ctx.hyps.iter().map(|h| h.f.clone()).collect();
        let mut place = self.place(ObligationKind::EffectCondition, goal.as_ref());
        place.effect = Some(Effect {
            operation: format!("@{binding}.{op}"),
            condition: clause.text.clone(),
            at: at.clone(),
            edit,
        });
        assertions.push(F::not(goal.unwrap_or(F::Bool(false))));
        let hypotheses = self.shown_hypotheses(&ctx.hyps);
        self.push(
            ObligationKind::EffectCondition,
            clause.text.clone(),
            span,
            clause.span.map(|span| (span, "condition")),
            Vec::new(),
            hypotheses,
            assertions,
            ctx,
            place,
            vec![ctx.divisions.to_vec()],
        );
    }

    /// The `contract_lock` obligation of `lock` in the function `name`: `C_src ⇒ C_lock`, or
    /// `C_lock` when the header writes no condition (ADR 0092 rule 8, as amended).
    fn contract_lock(&mut self, ctx: &Ctx, name: &str, lock: &'p una_core::Lock) {
        let (locked, header) = {
            let vars = |name: &str| Some(own(ctx, name));
            let env = Env {
                vars: &vars,
                it: None,
                result: None,
            };
            let locked = self.term(&lock.lock.term, &env).map(|tv| tv.f);
            let header = lock
                .header
                .as_ref()
                .and_then(|clause| self.term(&clause.term, &env))
                .map(|tv| tv.f);
            (locked, header)
        };
        // A lock condition outside the encoding is no goal that holds: the query keeps `not
        // false` and is refuted, never silently proven. A header condition outside it is
        // dropped, which only strengthens the goal.
        let unencodable = locked.is_none();
        // ADR 0092, amendment of 2026-10-15, condition (c): the edit that restores the lock is
        // kept when the lock's condition, and the header's if it writes one, are both within
        // the encoding; a header condition outside it is dropped from the premise, and a
        // conjunction with it would be dropped too.
        let edit = lock
            .edit
            .clone()
            .filter(|_| restorable(!unencodable, lock.header.as_ref().map(|_| header.is_some())));
        let goal = match header {
            Some(premise) => locked.map(|c| F::op("=>", vec![premise, c])),
            None => locked,
        };
        let mut assertions: Vec<F> = ctx.hyps.iter().map(|h| h.f.clone()).collect();
        let mut place = self.place(ObligationKind::ContractLock, goal.as_ref());
        place.effect = Some(Effect {
            operation: format!("@{}.{}", lock.cap, lock.op),
            condition: lock.lock.text.clone(),
            at: EffectAt::Lock {
                function: name.to_owned(),
                once: lock.once,
            },
            edit,
        });
        assertions.push(F::not(goal.unwrap_or(F::Bool(false))));
        let hypotheses = self.shown_hypotheses(&ctx.hyps);
        self.push(
            ObligationKind::ContractLock,
            lock.lock.text.clone(),
            lock.at,
            Some((lock.entry, "lock")),
            Vec::new(),
            hypotheses,
            assertions,
            ctx,
            place,
            vec![ctx.divisions.to_vec()],
        );
        if unencodable && let Some(obligation) = self.obligations.last_mut() {
            obligation.unencodable = Some(lock.lock.text.clone());
        }
    }

    /// Every condition of the declaration walked, charged at `span` with no premise: for a
    /// site whose effects cannot be bounded to some bindings, such as a call of a `uses of`
    /// parameter, whose argument may run any of them (ADR 0092 rule 3, as amended).
    fn every_condition(&mut self, ctx: &Ctx, span: Span, at: &EffectAt) {
        let all: Vec<(Name, String, &'p Clause)> = self
            .conditions
            .iter()
            .flat_map(|((binding, op), clauses)| {
                clauses
                    .iter()
                    .map(move |clause| (binding.clone(), op.clone(), *clause))
            })
            .collect();
        for (binding, op, clause) in all {
            self.condition_site(ctx, &binding, &op, clause, None, span, at);
        }
    }

    /// A function value passed to a parameter whose effects run through the caller's
    /// bindings, a `uses of` parameter or one of a standard function: it is charged at the
    /// call like a call of it, unless it is a lambda, charged where it is defined (ADR 0092
    /// rule 3, as amended).
    fn passed_function(&mut self, ctx: &Ctx, atom: &Atom, value: &Tv, span: Span) {
        if let Atom::Var(name) = atom {
            if self.lambda_binders.contains(name) {
                return;
            }
            if self.uses_of.contains(name) {
                self.every_condition(ctx, span, &EffectAt::Value);
                return;
            }
        }
        if let Type::Fn { uses, .. } = &value.ty {
            for usage in uses {
                self.effect_sites(
                    ctx,
                    &usage.cap,
                    &usage.ops,
                    &|_, _| None,
                    span,
                    &EffectAt::Value,
                );
            }
        }
    }

    /// The `effect_condition` obligations of a call of the function or handler `key` with
    /// `values` for its parameters `params`: each of its bindings receives the caller's of the
    /// same name, and promises the condition it writes on each operation, `true` when none.
    fn effect_call(
        &mut self,
        ctx: &Ctx,
        key: (&'p str, &'p str),
        params: &'p [(Name, Type)],
        values: &[Tv],
        span: Span,
        at: &EffectAt,
    ) {
        let Some(uses) = self.index.uses.get(&key).copied() else {
            // A standard function has no `uses` of its own. Any other callee missing from the
            // index is charged every condition: never a silent skip.
            if !self.index.library.contains(&key) {
                self.every_condition(ctx, span, at);
            }
            return;
        };
        let by_name: BTreeMap<&str, Tv> = params
            .iter()
            .zip(values)
            .map(|((name, _), value)| (name.as_str(), value.clone()))
            .collect();
        for usage in uses {
            let promised = |walker: &mut Self, op: &str| -> Option<Option<F>> {
                let vars = |name: &str| by_name.get(name).cloned();
                let env = Env {
                    vars: &vars,
                    it: None,
                    result: None,
                };
                let written = usage
                    .conds
                    .iter()
                    .filter(|(o, _)| o == op)
                    .map(|(_, clause)| walker.term(&clause.term, &env).map(|tv| tv.f))
                    .collect();
                promise(written)
            };
            self.effect_sites(ctx, &usage.cap, &usage.ops, &promised, span, at);
        }
    }

    /// [`Walker::site`] for the precondition of the named function `name` passed as a function
    /// value, whose only repair is `repair` (issue #76).
    #[allow(clippy::too_many_arguments)]
    fn function_value_site(
        &mut self,
        ctx: &Ctx,
        goal: Option<F>,
        text: String,
        span: Span,
        related: Option<(Span, &'static str)>,
        name: String,
        repair: String,
    ) {
        let mut assertions: Vec<F> = ctx.hyps.iter().map(|h| h.f.clone()).collect();
        let mut place = self.place(ObligationKind::Precondition, goal.as_ref());
        place.parameter = None;
        place.over_parameters = false;
        place.flow = Some(repair);
        place.function_value = Some(name);
        assertions.push(F::not(goal.unwrap_or(F::Bool(false))));
        let hypotheses = self.shown_hypotheses(&ctx.hyps);
        self.push(
            ObligationKind::Precondition,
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

    /// An obligation over every normal return path: `Π ∧ (path₁ ∨ … ∨ pathₙ) ⊢ goal`, where
    /// each path fixes `result`.
    #[allow(clippy::too_many_arguments)]
    fn returns(
        &mut self,
        kind: ObligationKind,
        entry: &Ctx,
        leaves: &[Leaf],
        result: &Tv,
        goal: Option<Tv>,
        text: String,
        source: Span,
        related: Option<(Span, &'static str)>,
    ) {
        if leaves.is_empty() {
            return;
        }
        let base = entry.hyps.len();
        let mut assertions: Vec<F> = entry.hyps.iter().map(|h| h.f.clone()).collect();
        let mut selectors = Vec::new();
        let mut paths_f = Vec::new();
        for (number, leaf) in leaves.iter().enumerate() {
            let selector = path_selector(number + 1);
            let path = self.path(leaf, base, result);
            assertions.push(F::eq(selector.clone(), path.clone()));
            selectors.push(selector);
            paths_f.push(path);
        }
        assertions.push(F::or(selectors));
        // The goal and `result` are asserted outside the paths: a binder they mention is
        // constrained on every path, as `result` is on a path whose leaf has no value.
        let outside: Vec<&F> = goal
            .iter()
            .map(|g| &g.f)
            .chain(std::iter::once(&result.f))
            .collect();
        self.returned_paths = path_binders(entry, &outside, &paths_f);
        // A single path with an `F64` term is also asserted on its own: its selector is true,
        // so this adds nothing a model does not already satisfy, and the solver bit-blasts
        // the float facts of the path once instead of under the selector's equivalence,
        // which the pinned Z3 does not simplify first (a product's NaN fact costs 2.3M steps
        // so, and 67M under the equivalence). Queries without floats are unchanged.
        if let [path] = paths_f.as_slice()
            && path.mentions_float()
        {
            assertions.push(path.clone());
        }
        let place = self.place(kind, goal.as_ref().map(|g| &g.f));
        assertions.push(F::not(goal.map_or(F::Bool(false), |g| g.f)));
        let hypotheses = self.shown_hypotheses(&entry.hyps);
        let paths = leaves.iter().map(|leaf| leaf.span).collect();
        let mut ctx = entry.clone();
        for leaf in leaves {
            for hyp in leaf.hyps.iter().skip(base) {
                ctx.hyps.push(hyp.clone());
            }
        }
        std::rc::Rc::make_mut(&mut ctx.types).insert("result".to_owned(), result.ty.clone());
        // ADR 0071 D3: a returned value that a loop made fresh, which fixes `result`.
        (self.returned_forgotten, self.returned_unpinned) = self.forgotten(
            leaves
                .iter()
                .filter_map(|leaf| leaf.value.as_ref().map(|v| &v.f)),
        );
        let divisions = leaves.iter().map(|leaf| leaf.divisions.to_vec()).collect();
        self.push(
            kind, text, source, related, paths, hypotheses, assertions, &ctx, place, divisions,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        kind: ObligationKind,
        goal: String,
        source: Span,
        related: Option<(Span, &'static str)>,
        paths: Vec<Span>,
        hypotheses: Vec<String>,
        assertions: Vec<F>,
        ctx: &Ctx,
        site: Site,
        divisions: Vec<Vec<(F, Span)>>,
    ) {
        // Taken first, so that an obligation not pushed leaves nothing for the next one.
        let returned_paths = std::mem::take(&mut self.returned_paths);
        // ADR 0126 rule 8: a reference to a constant elaborates its value as the constant's
        // check does, with the same types, so an obligation at a position of the value is the
        // check's, which has no hypothesis; generating it again at each reference would only
        // repeat it. O(log c) for c constants.
        if !self.in_constant && inside_constant_value(&self.constant_values, source) {
            self.left_out += 1;
            return;
        }
        let bound = |name: &str| ctx.types.contains_key(name);
        // ADR 0114 rule 8.3: an obligation's query keeps the `F64` hypotheses of its cone; the
        // full query decides a refutation that is not final.
        let (assertions, sliced) = slice_floats(assertions, &self.let_defs);
        let mut full = match sliced {
            Some((full, refutation_final)) => {
                let mut full = Query {
                    assertions: full,
                    definitions: BTreeMap::new(),
                };
                let facts = self.ground_facts(&mut full, &bound);
                let mut cone = Query {
                    assertions: assertions.clone(),
                    definitions: BTreeMap::new(),
                };
                let cone_facts = self.ground_facts(&mut cone, &bound);
                // A ground fact of a dropped term counts as a dropped constraint (rule 8.5): the
                // refutation is final only when every fact of the full query is one of the
                // cone query's. The paths need no comparison: the cone keeps the paths of the
                // query whole and leaves out only assertions beside them, so a fact is on the
                // same path in both.
                let everywhere: BTreeSet<&F> = cone_facts.everywhere.iter().collect();
                let refutation_final = refutation_final
                    && facts.everywhere.iter().all(|f| everywhere.contains(f))
                    && facts
                        .inside
                        .iter()
                        .all(|f| everywhere.contains(f) || cone_facts.inside.contains(f));
                let mut all = facts.everywhere;
                all.append(&mut full.assertions);
                full.assertions = all;
                self.add_definitions(&mut full);
                (!refutation_final).then_some(full)
            }
            None => None,
        };
        let mut query = Query {
            assertions,
            definitions: BTreeMap::new(),
        };
        let GroundFacts {
            everywhere, listed, ..
        } = self.ground_facts(&mut query, &bound);
        if !everywhere.is_empty() {
            let mut all = everywhere;
            all.append(&mut query.assertions);
            query.assertions = all;
        }
        // The refinements of record fields are listed first: `spec/13 §2` shows them.
        let mut hypotheses = hypotheses;
        let mut shown_facts: Vec<String> = Vec::new();
        for fact in &listed {
            for part in conjuncts(fact) {
                let text = self.show_formula(part);
                if !shown_facts.contains(&text) && !hypotheses.contains(&text) {
                    shown_facts.push(text);
                }
            }
        }
        shown_facts.append(&mut hypotheses);
        // Edition 0.4: a hypothesis shows its source text without the layout of a wrapped line,
        // as the goal does (ADR 0125, amendment of 2026-10-25). Earlier editions show it as
        // written, as before.
        let hypotheses = match self.layout {
            SourceLayout::Joined => shown_facts,
            SourceLayout::Wrapped => shown_facts.iter().map(|text| unwrap_layout(text)).collect(),
        };
        self.add_definitions(&mut query);
        let (shown, join_paths) = self.shown(&query, ctx, &returned_paths);
        // A shown value of a sum is read through its tag. When no assertion uses that tag, the
        // query would not declare it, and the model could not be read (#902): it is declared
        // here with its range, a fact every model of the query already satisfies.
        let used = query.applications();
        let used_full = full.as_ref().map(Query::applications);
        // The tags that guard a shown field of a variant are read the same way (#2582).
        let tags: BTreeSet<&F> = shown
            .iter()
            .flat_map(|item| {
                let own = match &item.show {
                    Show::Variant { tag, .. } => Some(tag),
                    _ => None,
                };
                own.into_iter()
                    .chain(item.guards.iter().map(|(tag, _)| tag))
            })
            .collect();
        for tag in tags {
            if let F::App {
                    fun:
                        SmtFun {
                            role: FunRole::Tag { variants, .. },
                            ..
                        },
                    ..
                } = tag
                // A sum has at least one variant (`tag` gives no tag otherwise), so the range
                // is never empty and the fact never makes a satisfiable query unsatisfiable.
                && *variants >= 1
            {
                let range = F::and(vec![
                    F::op("<=", vec![F::Int("0".to_owned()), tag.clone()]),
                    F::op("<", vec![tag.clone(), F::Int(variants.to_string())]),
                ]);
                // The full query of `spec/29 §8` reads the same values, so it declares the
                // tag too.
                if let (Some(full), Some(used_full)) = (full.as_mut(), used_full.as_ref())
                    && !used_full.contains(tag)
                {
                    full.assertions.push(range.clone());
                }
                if !used.contains(tag) {
                    query.assertions.push(range);
                }
            }
        }
        let mut forgotten = std::mem::take(&mut self.returned_forgotten);
        let returned_unpinned = std::mem::take(&mut self.returned_unpinned);
        let (shown_forgotten, unpinned) = self.forgotten(shown.iter().map(|item| &item.term));
        // A value from a loop's final value is not fixed by the first iteration, so a model of
        // the second query would be no run either: there is none (ADR 0071 D3).
        let entry = if unpinned || returned_unpinned {
            Vec::new()
        } else {
            ctx.entry.as_ref().clone()
        };
        for name in shown_forgotten {
            if !forgotten.contains(&name) {
                forgotten.push(name);
            }
        }
        let normalized = normalized_goal(&goal, self.layout);
        let id = obligation_id(self.module, &self.declaration, kind, &normalized);
        self.obligations.push(Obligation {
            id,
            kind,
            module: self.module.to_owned(),
            declaration: self.declaration.clone(),
            goal: normalized,
            source,
            related,
            paths,
            hypotheses,
            query,
            shown,
            site,
            forgotten,
            entry,
            divisions,
            unencodable: None,
            full,
            join_paths,
        });
    }

    /// Ties each binder that only some `paths` of a join mention to those paths, as
    /// [`path_binders`] ties a binder to the paths of a return obligation (#3088). A join is a
    /// branch that is not in tail position, or a task of `together`: the context `ctx` before
    /// it holds its paths only as their disjunction, so a binder of a path the model does not
    /// make true is unconstrained, and its value is no value of the run. The binders of a join
    /// inside a path of this one are tied by the inner join first; this one adds a level, so
    /// such a binder shows only when the model makes both paths true. Linear in the size of
    /// the hypotheses of `ctx` and of `paths`, with a logarithmic factor for the maps, as one
    /// query over `ctx` is.
    fn tie_join(&mut self, ctx: &Ctx, paths: &[F]) {
        if paths.len() < 2 {
            return;
        }
        // The number in `join_paths` of each path that ties a binder, stored once.
        let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
        'binders: for (binder, on) in path_binders(ctx, &[], paths) {
            let mut level = Vec::with_capacity(on.len());
            for path in on {
                let number = match numbers.get(&path) {
                    Some(number) => *number,
                    None => {
                        // INVARIANT: `path_binders` numbers the entries of `paths`, so `get`
                        // finds each one; were it to refuse, the binder stays tied to no join,
                        // as a binder of a path the model cannot be asked about does.
                        let Some(formula) = paths.get(path) else {
                            continue 'binders;
                        };
                        self.join_paths.push(formula.clone());
                        let number = self.join_paths.len() - 1;
                        numbers.insert(path, number);
                        number
                    }
                };
                level.push(number);
            }
            self.join_binders.entry(binder).or_default().push(level);
        }
    }

    /// Starts a body: the loops of another one made nothing fresh here (ADR 0071 D3).
    fn forget_loops(&mut self) {
        self.loop_fresh.clear();
        self.loop_collections.clear();
        self.loop_results.clear();
        self.unpinned.clear();
        self.paths.clear();
    }

    /// A binder computed from values a loop made fresh depends on them too (ADR 0071 D3).
    fn taint(&mut self, name: &str, value: &Bound) {
        if self.loop_fresh.is_empty() {
            return;
        }
        let mut used = BTreeSet::new();
        match value {
            Bound::Rhs(rhs) => una_core::rhs_vars(rhs, &mut used),
            Bound::Expr(expr) => una_core::vars(expr, &mut used),
        }
        let sources: BTreeSet<String> = used
            .iter()
            .filter_map(|used| self.loop_fresh.get(used))
            .flatten()
            .cloned()
            .collect();
        if !sources.is_empty() {
            self.loop_fresh.insert(name.to_owned(), sources);
            if used.iter().any(|used| self.unpinned.contains(used)) {
                self.unpinned.insert(name.to_owned());
            }
        }
    }

    /// Whether each state binding of the loop at `span` keeps its length (ADR 0071 D1).
    fn preserved(&mut self, span: Span, state: &[(Name, Type)], body: &Expr) -> Vec<bool> {
        let index = self.index;
        let contract = |path: &Path| {
            index
                .contracts
                .get(&(path.module.as_str(), path.name.as_str()))
                .map(|c| (c.params, c.ensures))
        };
        crate::frame::Frames::new(&contract, &mut self.frames).preserved(span, state, body)
    }

    /// Whether each state binding of the loop at `span` keeps its length after the loop, `on
    /// stop` included (ADR 0071 D2, `spec/26 §5` rule 6).
    fn after(
        &mut self,
        span: Span,
        state: &[(Name, Type)],
        body: &Expr,
        on_stop: Option<&OnStop>,
    ) -> Vec<bool> {
        let index = self.index;
        let contract = |path: &Path| {
            index
                .contracts
                .get(&(path.module.as_str(), path.name.as_str()))
                .map(|c| (c.params, c.ensures))
        };
        crate::frame::Frames::new(&contract, &mut self.frames).after(span, state, body, on_stop)
    }

    /// The source names of the loop-fresh values that the terms a counterexample shows
    /// depend on, through the definitions of temporaries (ADR 0071 D3).
    fn forgotten<'t>(
        &self,
        terms: impl IntoIterator<Item = &'t F>,
    ) -> (Vec<(String, Collection)>, bool) {
        let mut names = Vec::new();
        let mut unpinned = false;
        for term in terms {
            let mut pending: Vec<String> = binders(term).into_iter().collect();
            let mut seen = BTreeSet::new();
            while let Some(name) = pending.pop() {
                if !seen.insert(name.clone()) {
                    continue;
                }
                unpinned |= self.unpinned.contains(&name);
                for source in self.loop_fresh.get(&name).into_iter().flatten() {
                    if !names.iter().any(|(known, _)| known == source) {
                        let collection = self
                            .loop_collections
                            .get(source)
                            .copied()
                            .unwrap_or(Collection::Other);
                        names.push((source.clone(), collection));
                    }
                }
                if let Some(term) = self.defs.get(&name) {
                    pending.extend(binders(term));
                }
            }
        }
        (names, unpinned)
    }

    /// Where an obligation with `goal` arises (R-021). The free binders of the goal are its
    /// program constants; a temporary that stands for a pure term counts as the binders of
    /// that term, since the goal's text shows the term. D-147: a goal outside the
    /// encoding, and the `false` of an exhaustiveness obligation, are never ground, and the
    /// value is a parameter only when the goal's only constant, before any temporary is
    /// expanded, is a parameter of the enclosing function. A `requires` clause can state the
    /// goal only when its free binders are all parameters of that function; a handler's
    /// operation and an opaque predicate are not functions, so neither repair applies there.
    fn place(&self, kind: ObligationKind, goal: Option<&F>) -> Site {
        let Some(goal) = goal.filter(|_| kind != ObligationKind::Exhaustive) else {
            return Site {
                within: self.within,
                parameter: None,
                over_parameters: false,
                ground: false,
                flow: None,
                function_type: false,
                function_value: None,
                guard: None,
                int: false,
                decimal: false,
                unbounded: None,
                unknown: None,
                effect: None,
            };
        };
        let direct = binders(goal);
        let mut free = BTreeSet::new();
        let mut pending: Vec<String> = direct.iter().cloned().collect();
        let mut seen = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            match self.defs.get(&name) {
                Some(term) if name.starts_with('%') => pending.extend(binders(term)),
                _ => {
                    free.insert(name);
                }
            }
        }
        let is_function = matches!(self.within, Within::Function { .. });
        let parameter = match direct.iter().collect::<Vec<_>>().as_slice() {
            [only] if is_function && self.parameters.contains(*only) => Some((*only).clone()),
            _ => None,
        };
        Site {
            within: self.within,
            parameter,
            over_parameters: is_function
                && !free.is_empty()
                && free.iter().all(|name| self.parameters.contains(name)),
            ground: free.is_empty(),
            flow: None,
            function_type: false,
            function_value: None,
            effect: None,
            guard: None,
            int: false,
            decimal: false,
            unbounded: None,
            unknown: None,
        }
    }

    /// The facts about the terms of a query that no quantifier states (`spec/12 §2, §4`):
    /// lengths are at least 0, tags are in range, and fields satisfy their declared refinements.
    ///
    /// Every fact but the last holds of any value of its terms. A field satisfies its refinement
    /// where it has a value: under the conditions of the functions between the field and its
    /// binders ([`has_value`]: the tag of each variant, the range of each element), and on the
    /// paths that have the binders. `bound` says which binders the
    /// context of the obligation has. The facts of a path are put in the assertions of `query`,
    /// beside its hypotheses ([`Facts::place`]); the others are given back.
    fn ground_facts(&mut self, query: &mut Query, bound: &dyn Fn(&str) -> bool) -> GroundFacts {
        // Each fact, with the field term it is a refinement of.
        let mut facts: Vec<(Option<F>, F)> = Vec::new();
        let mut placing = Facts::default();
        // Each fact that a diagnostic lists, with its field term.
        let mut listed: Vec<(F, F)> = Vec::new();
        let mut seen: BTreeSet<F> = BTreeSet::new();
        let mut pending: Vec<F> = query.applications().into_iter().collect();
        // The frames and set relations of ADR 0119 V3 and V4, at the key terms of the query:
        // their `has` and `get` terms get their own ground facts below.
        for fact in instances(query) {
            let probe = Query {
                assertions: vec![fact.clone()],
                definitions: BTreeMap::new(),
            };
            pending.extend(probe.applications());
            facts.push((None, fact));
        }
        // The extensionality of the record kinds that `==` compares (#3036): the field terms
        // it adds get their own ground facts below, which a diagnostic does not list, as they
        // are terms of no hypothesis.
        let mut unlisted: BTreeSet<F> = BTreeSet::new();
        let known = query.applications();
        for fact in self.extensionality(query) {
            let probe = Query {
                assertions: vec![fact.clone()],
                definitions: BTreeMap::new(),
            };
            for term in probe.applications() {
                if !known.contains(&term) && unlisted.insert(term.clone()) {
                    placing.add_under(&term, &known);
                }
                pending.push(term);
            }
            facts.push((None, fact));
        }
        let mut rounds = 0;
        while !pending.is_empty() && rounds < 6 {
            rounds += 1;
            let mut next = Vec::new();
            for term in pending {
                if !seen.insert(term.clone()) {
                    continue;
                }
                let mut new = Vec::new();
                match &term {
                    F::App { fun, args } => match &fun.role {
                        // A rank is from 1 to 8, and a tensor's element count is the product
                        // of its lengths, by its rank: products of terms, which
                        // the model check of `spec/12 §6` and ADR 0054 handle as any other.
                        FunRole::Shape if fun.name.starts_with("i!rank!") => {
                            new.push(F::and(vec![
                                F::op("<=", vec![F::Int("1".to_owned()), term.clone()]),
                                F::op("<=", vec![term.clone(), F::Int(MAX_RANK.to_string())]),
                            ]));
                        }
                        FunRole::Shape if fun.name.starts_with("i!count!") => {
                            new.push(F::op(">=", vec![term.clone(), F::Int("0".to_owned())]));
                            if let Some(tensor) = args.first() {
                                new.extend(count_facts(&term, tensor));
                            }
                        }
                        FunRole::Len | FunRole::Shape => {
                            new.push(F::op(">=", vec![term.clone(), F::Int("0".to_owned())]));
                            // A bit set has at most `size` members (ADR 0119 V2).
                            if fun.role == FunRole::Len
                                && let Some(bits) = args.first()
                                && bits.sort() == BITSET
                            {
                                new.push(F::op("<=", vec![term.clone(), size_of(bits)]));
                            }
                        }
                        // A map that has a key is not empty, so an empty one has none.
                        FunRole::Has => {
                            if let Some(map) = args.first() {
                                new.push(F::op(
                                    "=>",
                                    vec![
                                        term.clone(),
                                        F::op(">=", vec![len_of(map), F::Int("1".to_owned())]),
                                    ],
                                ));
                            }
                            // A member of a bit set is in its range (ADR 0119 V2).
                            if let (Some(bits), Some(item)) = (args.first(), args.get(1))
                                && bits.sort() == BITSET
                            {
                                new.push(F::op(
                                    "=>",
                                    vec![
                                        term.clone(),
                                        F::and(vec![
                                            F::op("<=", vec![F::Int("0".to_owned()), item.clone()]),
                                            F::op("<", vec![item.clone(), size_of(bits)]),
                                        ]),
                                    ],
                                ));
                            }
                        }
                        FunRole::Tag { variants, .. } => new.push(F::and(vec![
                            F::op("<=", vec![F::Int("0".to_owned()), term.clone()]),
                            F::op("<", vec![term.clone(), F::Int(variants.to_string())]),
                        ])),
                        FunRole::Field {
                            module,
                            kind,
                            variant,
                            index,
                            ..
                        } => {
                            let declared = self
                                .index
                                .kinds
                                .get(&(module.as_str(), kind.as_str()))
                                .and_then(|k| k.variants.get(*variant))
                                .and_then(|v| v.fields.get(*index))
                                .map(|(_, ty)| ty.clone());
                            // A term of a function with no known condition keeps its facts
                            // out of the query.
                            if let Some(declared) = declared
                                && let Some(guards) = value_conditions(&term)
                            {
                                let value = Tv {
                                    f: term.clone(),
                                    ty: declared.clone(),
                                };
                                for refinement in refinements(&declared) {
                                    let env = Env {
                                        vars: &|_| None,
                                        it: Some(value.clone()),
                                        result: None,
                                    };
                                    let Some(fact) = self.term(&refinement.clause.term, &env)
                                    else {
                                        continue;
                                    };
                                    let fact = if guards.is_empty() {
                                        // A hypothesis with a condition is not listed as
                                        // one without.
                                        if !unlisted.contains(&term) {
                                            listed.push((term.clone(), fact.f.clone()));
                                        }
                                        fact.f
                                    } else {
                                        F::op("=>", vec![F::and(guards.clone()), fact.f])
                                    };
                                    placing.add(&term, fact.clone());
                                    new.push(fact);
                                }
                            }
                        }
                        // A read of a collection is `None` exactly when the collection is
                        // empty (ADR 0119 V2); `None` is variant 1 of `Option`.
                        FunRole::Peek => {
                            if let Some(collection) = args.first() {
                                let tag = tag_of(&term, una_core::PRELUDE_MODULE, "Option", 2);
                                new.push(F::eq(
                                    F::eq(tag, F::Int("1".to_owned())),
                                    F::eq(len_of(collection), F::Int("0".to_owned())),
                                ));
                            }
                        }
                        FunRole::Predicate
                        | FunRole::Get
                        | FunRole::Element
                        | FunRole::Collection
                        | FunRole::Frame { .. }
                        | FunRole::Combine { .. }
                        // The sign facts of the products follow the rounds, below.
                        | FunRole::Mul
                        | FunRole::Other => {}
                    },
                    F::Const(Const {
                        role: ConstRole::Text(text),
                        ..
                    }) => {
                        new.push(F::eq(
                            len_of(&term),
                            F::Int(text.chars().count().to_string()),
                        ));
                    }
                    _ => {}
                }
                let field = matches!(&term, F::App { fun, .. }
                    if matches!(fun.role, FunRole::Field { .. }));
                for fact in new {
                    let probe = Query {
                        assertions: vec![fact.clone()],
                        definitions: BTreeMap::new(),
                    };
                    next.extend(probe.applications());
                    facts.push((field.then(|| term.clone()), fact));
                }
            }
            pending = next;
        }
        let mut inside = BTreeSet::new();
        if !placing.is_empty() {
            let placed = placing.place(&query.assertions, bound);
            facts.retain(|(field, _)| {
                field
                    .as_ref()
                    .is_none_or(|field| placed.everywhere.contains(field))
            });
            // A fact with no place in the query is no hypothesis of it.
            listed.retain(|(field, fact)| {
                placed.everywhere.contains(field) || placed.inside.contains(fact)
            });
            query.assertions = placed.assertions;
            inside = placed.inside;
        }
        let mut everywhere: Vec<F> = facts.into_iter().map(|(_, fact)| fact).collect();
        // ADR 0033, amendment of 2026-11-28: the sign of each product of two values that the
        // query's assertions apply, these facts included.
        let signs = product_signs(everywhere.iter().chain(&query.assertions));
        everywhere.extend(signs);
        // ADR 0147 rule 4: the tag ranges of the scrutinees of the predicates applied, these
        // facts included. They hold of any value of their terms, so they stand beside every
        // path. They come after the rounds, so their terms get no fact of their own: a path
        // through an arm's binding has a run-time meaning only on values of its variant.
        let assertions = everywhere.iter().chain(&query.assertions);
        let ranges = scrutinee_ranges(assertions, &self.scrutinees, &seen);
        everywhere.extend(ranges);
        GroundFacts {
            everywhere,
            inside,
            listed: listed.into_iter().map(|(_, fact)| fact).collect(),
        }
    }

    /// Adds the definitions of the reflect predicates the query uses, and of those they use.
    fn add_definitions(&self, query: &mut Query) {
        let mut pending: Vec<String> = Vec::new();
        let collect = |f: &F, out: &mut Vec<String>| {
            let probe = Query {
                assertions: vec![f.clone()],
                definitions: BTreeMap::new(),
            };
            for term in probe.applications() {
                if let F::App { fun, .. } = term
                    && fun.role == FunRole::Predicate
                {
                    out.push(fun.name.clone());
                }
            }
        };
        for assertion in &query.assertions {
            collect(assertion, &mut pending);
        }
        while let Some(name) = pending.pop() {
            if query.definitions.contains_key(&name) {
                continue;
            }
            if let Some(definition) = self.definitions.get(&name) {
                collect(&definition.body, &mut pending);
                query.definitions.insert(name, definition.clone());
            }
        }
    }

    /// The terms a counterexample shows: named binders, `result`, and the fields and lengths
    /// over them, by name; and the paths of the joins that tie them (`Shown::joins`).
    fn shown(
        &self,
        query: &Query,
        ctx: &Ctx,
        returned_paths: &BTreeMap<String, Vec<usize>>,
    ) -> (Vec<Shown>, Vec<F>) {
        // By source name, the variants that guard the term and the paths that bind its
        // binder: the fields of two variants that share a name are two terms, and the model's
        // tag picks the one that shows; two binders of one name on different paths of a
        // return obligation, or of a join, are two terms, and the model's path picks the one
        // that shows (#3075, #3088).
        type Key = (String, Vec<usize>, Vec<usize>, Vec<Vec<usize>>);
        let mut out: BTreeMap<Key, Shown> = BTreeMap::new();
        let paths_of = |term: &F| {
            root_binder(term)
                .and_then(|name| returned_paths.get(name))
                .cloned()
                .unwrap_or_default()
        };
        let applications = query.applications();
        // The constants and functions the query declares. The model gives the value of a
        // join's path only when the query declares every name in it, so that asking for it
        // declares nothing new and the query the solver decides is the same (#3088).
        let constants: BTreeSet<&Const> = applications
            .iter()
            .filter_map(|term| match term {
                F::Const(constant) => Some(constant),
                _ => None,
            })
            .collect();
        let functions: BTreeSet<&str> = applications
            .iter()
            .filter_map(|term| match term {
                F::App { fun, .. } => Some(fun.name.as_str()),
                _ => None,
            })
            .collect();
        // Whether the query declares each path, by its number in `join_paths`; and the paths
        // asked for, with their index in the obligation's paths.
        let mut declared: BTreeMap<usize, bool> = BTreeMap::new();
        let mut asked: BTreeMap<usize, usize> = BTreeMap::new();
        let mut join_paths: Vec<F> = Vec::new();
        let mut joins_of = |term: &F| -> Vec<Vec<usize>> {
            let Some(levels) = root_binder(term).and_then(|name| self.join_binders.get(name))
            else {
                return Vec::new();
            };
            // A path the model cannot be asked about leaves the term as it was before #3088:
            // tied to no join, and none of its paths is asked for. `tie_join` records a number
            // only after it pushes its path, so every number names one; a number that did not
            // would leave the term untied too.
            let Some(found) = levels
                .iter()
                .map(|level| {
                    level
                        .iter()
                        .map(|number| self.join_paths.get(*number).map(|path| (*number, path)))
                        .collect::<Option<Vec<_>>>()
                })
                .collect::<Option<Vec<_>>>()
            else {
                return Vec::new();
            };
            let all = found.iter().flatten().all(|(number, path)| {
                *declared
                    .entry(*number)
                    .or_insert_with(|| declares(path, &constants, &functions))
            });
            if !all {
                return Vec::new();
            }
            found
                .iter()
                .map(|level| {
                    level
                        .iter()
                        .map(|(number, path)| {
                            *asked.entry(*number).or_insert_with(|| {
                                join_paths.push((*path).clone());
                                join_paths.len() - 1
                            })
                        })
                        .collect()
                })
                .collect()
        };
        for term in &applications {
            match term {
                F::Const(Const {
                    name,
                    role: ConstRole::Plain,
                    ..
                }) if !name.starts_with('%') => {
                    let Some(ty) = ctx.types.get(name) else {
                        continue;
                    };
                    // A tuple is internal to the desugar of the memory model and has no
                    // source form (`spec/17 §4`).
                    if matches!(
                        ty,
                        Type::Base {
                            base: Base::Tuple(_),
                            ..
                        }
                    ) {
                        continue;
                    }
                    let assigned = self.assigned.as_deref() == Some(name.as_str());
                    let source = if assigned {
                        format!("{} (assigned)", source_name(name))
                    } else {
                        source_name(name)
                    };
                    // Of the binders of one name on the same paths, the latest rebind shows:
                    // the value before the assignment, when the obligation is about the
                    // assigned one.
                    let paths = paths_of(term);
                    let joins = joins_of(term);
                    let key = (source.clone(), Vec::new(), paths.clone(), joins.clone());
                    if out
                        .get(&key)
                        .is_some_and(|shown| rebind_number(&shown.term) > rebind_number(term))
                    {
                        continue;
                    }
                    let value = Tv {
                        f: term.clone(),
                        ty: ty.clone(),
                    };
                    out.insert(
                        key,
                        Shown {
                            name: source,
                            term: term.clone(),
                            show: self.show_kind(&value),
                            label: ty.deep_label(),
                            guards: Vec::new(),
                            paths,
                            joins,
                        },
                    );
                }
                F::App { fun, args }
                    if matches!(fun.role, FunRole::Field { .. } | FunRole::Len) =>
                {
                    let Some(owner) = args.first().and_then(|a| self.term_name(a)) else {
                        continue;
                    };
                    let (name, ty) = match &fun.role {
                        FunRole::Field {
                            module,
                            kind,
                            variant,
                            index,
                            ..
                        } => {
                            let field = source_symbol(fun);
                            let ty = self
                                .index
                                .kinds
                                .get(&(module.as_str(), kind.as_str()))
                                .and_then(|k| k.variants.get(*variant))
                                .and_then(|v| v.fields.get(*index))
                                .map_or_else(|| base_type(Base::Unknown), |(_, t)| t.clone());
                            (format!("{owner}.{field}"), ty)
                        }
                        _ => (format!("{owner}.len"), base_type(Base::Int)),
                    };
                    let label = self.term_label(term, ctx);
                    let value = Tv {
                        f: term.clone(),
                        ty,
                    };
                    let guards = variant_guards(term);
                    let paths = paths_of(term);
                    let joins = joins_of(term);
                    let key = (
                        name.clone(),
                        guards.iter().map(|(_, v)| *v).collect(),
                        paths.clone(),
                        joins.clone(),
                    );
                    out.insert(
                        key,
                        Shown {
                            name,
                            term: term.clone(),
                            show: self.show_kind(&value),
                            label,
                            guards,
                            paths,
                            joins,
                        },
                    );
                }
                _ => {}
            }
        }
        // Of the terms of one name that the model holds, the run shows the latest binder's
        // ([`binder_number`]).
        (out.into_values().collect(), join_paths)
    }

    /// The label of a shown term: its binder's declared type, deeply, and for a field or a
    /// length, its owner's label joined with the field's declared type, deeply.
    fn term_label(&self, f: &F, ctx: &Ctx) -> una_core::Label {
        match f {
            F::Const(Const { name, .. }) => ctx
                .types
                .get(name)
                .map_or_else(una_core::Label::public, Type::deep_label),
            F::App { fun, args } => {
                let owner = args
                    .first()
                    .map_or_else(una_core::Label::public, |a| self.term_label(a, ctx));
                match &fun.role {
                    FunRole::Field {
                        module,
                        kind,
                        variant,
                        index,
                        ..
                    } => self
                        .index
                        .kinds
                        .get(&(module.as_str(), kind.as_str()))
                        .and_then(|k| k.variants.get(*variant))
                        .and_then(|v| v.fields.get(*index))
                        .map_or(owner.clone(), |(_, t)| owner.join(&t.deep_label())),
                    _ => owner,
                }
            }
            _ => una_core::Label::public(),
        }
    }

    /// The source name of a shown term: a named binder or a field of one.
    fn term_name(&self, f: &F) -> Option<String> {
        match f {
            F::Const(Const {
                name,
                role: ConstRole::Plain,
                ..
            }) if !name.starts_with('%') => Some(source_name(name)),
            F::App { fun, args } if matches!(fun.role, FunRole::Field { .. }) => {
                let owner = self.term_name(args.first()?)?;
                Some(format!("{owner}.{}", source_symbol(fun)))
            }
            _ => None,
        }
    }

    fn show_kind(&self, value: &Tv) -> Show {
        if let Type::Base {
            base: Base::Decimal(scale),
            ..
        } = &value.ty
        {
            return Show::Decimal(*scale);
        }
        let sort = value.f.sort();
        if sort == "Int" || sort == "Bool" {
            return Show::Value;
        }
        if let Type::Base {
            base: Base::Named { module, name, .. },
            ..
        } = &value.ty
        {
            if let Some(tag) = self.tag(value) {
                return Show::Variant {
                    tag,
                    names: self.index.variant_names(module, name),
                };
            }
            return Show::Opaque(name.clone());
        }
        Show::Opaque(type_name(&value.ty))
    }

    /// How a binder shows: a temporary through its definition or its source text.
    fn show_name(&self, name: &str) -> String {
        self.show_binder(name).0
    }

    fn show_binder(&self, name: &str) -> (String, u8) {
        if let Some(def) = self.defs.get(name) {
            return self.show(def);
        }
        match self.temps.get(name) {
            Some(text) => (text.clone(), text_level(text)),
            None => (source_name(name), 1),
        }
    }

    fn show_temp(&mut self, name: &str, atom: &Atom) {
        if name.starts_with('%')
            && let Atom::Var(other) = atom
        {
            let shown = self.show_name(other);
            self.temps.insert(name.to_owned(), shown);
        }
    }

    /// The listed hypotheses: those that are not definitions of temporaries, as text.
    fn shown_hypotheses(&self, hyps: &Hyps) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for hyp in hyps.iter().filter(|h| h.shown) {
            for part in conjuncts(&hyp.f) {
                let text = self.show_formula(part);
                if !out.contains(&text) {
                    out.push(text);
                }
            }
        }
        out
    }

    /// A formula in a readable form of the surface syntax.
    fn show_formula(&self, f: &F) -> String {
        self.show(f).0
    }

    /// A formula as surface syntax, and its level in the precedence table of `spec/01 §7`:
    /// 1 binds tightest, 9 is `implies` and 10 an `if`. An operand shows in parentheses when
    /// its level is above the one its position allows.
    fn show(&self, f: &F) -> (String, u8) {
        let operand = |f: &F, max: u8| self.operand(f, max);
        let binary = |a: &F, op: &str, b: &F, level: u8| self.show_binary(a, op, b, level);
        match f {
            F::Int(digits) => (digits.clone(), if digits.starts_with('-') { 2 } else { 1 }),
            F::Bool(value) => (value.to_string(), 1),
            // A float literal shows its rendering (`spec/29 §7`).
            F::Float(bits) => {
                let text = una_core::float::render(f64::from_bits(*bits));
                let level = if text.starts_with('-') { 2 } else { 1 };
                (text, level)
            }
            F::Float32(bits) => {
                let text = una_core::float32::render(f32::from_bits(*bits));
                let level = if text.starts_with('-') { 2 } else { 1 };
                (text, level)
            }
            F::Const(Const { name, role, .. }) => match role {
                ConstRole::Text(text) => (una_core::quote(text), 1),
                _ => self.show_binder(name),
            },
            F::Local { name, .. } => (source_name(name), 1),
            F::App { fun, args } => {
                let first = || args.first().map_or_else(String::new, |a| operand(a, 1));
                let base = source_symbol(fun);
                match &fun.role {
                    FunRole::Field { .. } => (format!("{}.{base}", first()), 1),
                    FunRole::Len => (format!("{}.len", first()), 1),
                    FunRole::Shape if args.len() == 2 => {
                        let axis = args.get(1).map_or_else(String::new, |a| operand(a, 10));
                        (format!("{}.{base}(axis: {axis})", first()), 1)
                    }
                    FunRole::Shape => (format!("{}.{base}", first()), 1),
                    FunRole::Element
                        if args
                            .first()
                            .is_some_and(|value| value.sort().starts_with(TENSOR)) =>
                    {
                        let shown: Vec<String> =
                            args.iter().skip(1).map(|a| operand(a, 10)).collect();
                        (format!("{}.get(at: [{}])", first(), shown.join(", ")), 1)
                    }
                    FunRole::Element => {
                        let labels: &[&str] = if args.len() == 2 {
                            &["index"]
                        } else {
                            &["row", "column"]
                        };
                        let shown: Vec<String> = args
                            .iter()
                            .skip(1)
                            .zip(labels)
                            .map(|(a, label)| format!("{label}: {}", operand(a, 10)))
                            .collect();
                        (format!("{}.get({})", first(), shown.join(", ")), 1)
                    }
                    FunRole::Tag { .. } => (format!("tag({})", first()), 1),
                    FunRole::Has | FunRole::Get => {
                        let key = args.get(1).map_or_else(String::new, |a| operand(a, 10));
                        // A set's argument is an item (`spec/28 §6, §7, §9`), a map's a key.
                        let label = match args.first() {
                            Some(set) if has_items(&set.sort()) => "item",
                            _ => "key",
                        };
                        (format!("{}.{base}({label}: {key})", first()), 1)
                    }
                    // `q.peek()`, `q.peek_back()`, `s.first()` and `s.last()` (ADR 0119 V1).
                    FunRole::Peek => {
                        let read = if base == "peekback" {
                            "peek_back"
                        } else {
                            base
                        };
                        (format!("{}.{read}()", first()), 1)
                    }
                    // `below(s)` and `same(a, b)`, and the records of V3 and V4, as calls.
                    FunRole::Collection | FunRole::Frame { .. } | FunRole::Combine { .. } => {
                        let shown: Vec<String> = args.iter().map(|a| operand(a, 10)).collect();
                        (format!("{base}({})", shown.join(", ")), 1)
                    }
                    FunRole::Predicate => {
                        let shown: Vec<String> = args.iter().map(|a| operand(a, 10)).collect();
                        let short = base.rsplit('.').next().unwrap_or(base);
                        (format!("{short}({})", shown.join(", ")), 1)
                    }
                    FunRole::Other if base == "contains" => {
                        let shown: Vec<String> = args.iter().map(|a| operand(a, 10)).collect();
                        (format!("contains_text({})", shown.join(", ")), 1)
                    }
                    FunRole::Other | FunRole::Mul => {
                        let (op, level) = match base {
                            "mul" => ("*", 3),
                            "div" => ("/", 3),
                            "mod" => ("mod", 3),
                            "lt" => ("<", 5),
                            "le" => ("<=", 5),
                            "gt" => (">", 5),
                            _ => (">=", 5),
                        };
                        match args.as_slice() {
                            [a, b] => binary(a, op, b, level),
                            _ => (format!("{base}(..)"), 1),
                        }
                    }
                }
            }
            F::Op { op, args } => match (*op, self.resolved(args).as_slice()) {
                ("not", [F::Op { op: "=", args }]) if args.len() == 2 => {
                    match self.resolved(args).as_slice() {
                        [a, b] => self.show_equal(a, b, true),
                        _ => (String::new(), 1),
                    }
                }
                ("not", [a]) => (format!("not {}", operand(a, 6)), 6),
                ("-", [a]) => (format!("-{}", operand(a, 1)), 2),
                ("=", [a, b]) => self.show_equal(a, b, false),
                ("=>", [a, b]) => (format!("{} implies {}", operand(a, 8), operand(b, 9)), 9),
                ("ite", [c, a, F::Bool(false)]) | ("and", [c, a])
                    if let Some(range) = self.show_range(c, a) =>
                {
                    range
                }
                ("ite", [c, a, b]) => match (a, b) {
                    (F::Bool(true), F::Bool(false)) => self.show(c),
                    (F::Bool(false), F::Bool(true)) => (format!("not {}", operand(c, 6)), 6),
                    (_, F::Bool(false)) => (format!("{} and {}", operand(c, 7), operand(a, 7)), 7),
                    (F::Bool(true), _) => (format!("{} or {}", operand(c, 8), operand(b, 8)), 8),
                    (_, F::Bool(true)) => {
                        (format!("{} implies {}", operand(c, 8), operand(a, 9)), 9)
                    }
                    _ => (
                        format!(
                            "if {} then {} else {}",
                            operand(c, 10),
                            operand(a, 9),
                            operand(b, 10)
                        ),
                        10,
                    ),
                },
                ("and" | "or", parts) => {
                    let level = if *op == "and" { 7 } else { 8 };
                    let shown: Vec<String> = parts.iter().map(|p| operand(p, level)).collect();
                    (shown.join(&format!(" {op} ")), level)
                }
                ("+" | "-" | "*" | "div" | "mod" | "<" | "<=" | ">" | ">=", [a, b]) => {
                    let (op, level) = match *op {
                        "+" => ("+", 4),
                        "-" => ("-", 4),
                        "*" => ("*", 3),
                        "div" => ("/", 3),
                        "mod" => ("mod", 3),
                        other => (other, 5),
                    };
                    binary(a, op, b, level)
                }
                (op, parts) => {
                    let shown: Vec<String> = parts.iter().map(|p| operand(p, 4)).collect();
                    (shown.join(&format!(" {op} ")), 5)
                }
            },
        }
    }

    /// The formulas, each temporary replaced by its definition.
    fn resolved<'f>(&'f self, fs: &'f [F]) -> Vec<&'f F> {
        fs.iter().map(|f| self.resolve(f)).collect()
    }

    /// A temporary's definition, followed to a formula that is not one.
    fn resolve<'f>(&'f self, f: &'f F) -> &'f F {
        let mut f = f;
        while let F::Const(Const { name, .. }) = f
            && let Some(def) = self.defs.get(name)
        {
            f = def;
        }
        f
    }

    /// `lo <= x and x <= hi` as `x in lo..hi`, and `x in lo..<hi` with `<`.
    fn show_range(&self, low: &F, high: &F) -> Option<(String, u8)> {
        let (
            F::Op {
                op: "<=",
                args: lower,
            },
            F::Op {
                op: upper,
                args: higher,
            },
        ) = (self.resolve(low), self.resolve(high))
        else {
            return None;
        };
        let (lower, higher) = (self.resolved(lower), self.resolved(higher));
        let ([F::Int(lo), x], [y, F::Int(hi)]) = (lower.as_slice(), higher.as_slice()) else {
            return None;
        };
        let range = match *upper {
            "<=" => "..",
            "<" => "..<",
            _ => return None,
        };
        if x != y {
            return None;
        }
        let shown = self.operand(x, 4);
        Some((format!("{shown} in {lo}{range}{hi}"), 5))
    }

    /// `a == b` or `a != b`; the variant of a value against a literal shows as `is`.
    fn show_equal(&self, a: &F, b: &F, negated: bool) -> (String, u8) {
        if let (
            F::App {
                fun:
                    SmtFun {
                        role: FunRole::Tag { module, kind, .. },
                        ..
                    },
                args,
            },
            F::Int(digits),
        ) = (a, b)
            && let [value] = args.as_slice()
            && let Ok(index) = digits.parse::<usize>()
            && let Some(variant) = self.index.variant_names(module, kind).get(index).cloned()
        {
            let is = format!("{} is {variant}", self.operand(value, 4));
            return if negated {
                (format!("not {is}"), 6)
            } else {
                (is, 5)
            };
        }
        self.show_binary(a, if negated { "!=" } else { "==" }, b, 5)
    }

    /// An operand at a position that allows levels up to `max`, in parentheses above it.
    fn operand(&self, f: &F, max: u8) -> String {
        let (text, level) = self.show(f);
        if level > max {
            format!("({text})")
        } else {
            text
        }
    }

    /// `a op b` at `level`: `*`, `/`, `mod`, `+` and `-` associate to the left, and
    /// comparisons do not chain.
    fn show_binary(&self, a: &F, op: &str, b: &F, level: u8) -> (String, u8) {
        let (left, right) = if level == 5 {
            (4, 4)
        } else {
            (level, level - 1)
        };
        (
            format!("{} {op} {}", self.operand(a, left), self.operand(b, right)),
            level,
        )
    }
}

/// The precedence level of a temporary's source text: 1 when it reads as one operand, with
/// no space outside brackets and text literals; 2 for a negation; 10 otherwise.
fn text_level(text: &str) -> u8 {
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for c in text.chars() {
        if quoted {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if c.is_whitespace() && depth == 0 => return 10,
            _ => {}
        }
    }
    if text.starts_with('-') { 2 } else { 1 }
}

/// The value of a binder in scope.
/// The program binders a term mentions: its constants of role `Plain`.
fn binders(term: &F) -> BTreeSet<String> {
    let mut terms = Vec::new();
    term.visit(&mut terms);
    terms
        .into_iter()
        .filter_map(|t| match t {
            F::Const(Const {
                name,
                role: ConstRole::Plain,
                ..
            }) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn own(ctx: &Ctx, name: &str) -> Tv {
    let ty = ctx
        .types
        .get(name)
        .cloned()
        .unwrap_or_else(|| base_type(Base::Unknown));
    Tv {
        f: constant(name, &ty),
        ty,
    }
}

fn constant(name: &str, ty: &Type) -> F {
    F::Const(Const {
        name: name.to_owned(),
        sort: sort(ty),
        role: ConstRole::Plain,
    })
}

/// A text literal: one constant per distinct text, `i!lit!<hex>` by its bytes (`spec/12 §4`).
fn text_literal(text: &str) -> Tv {
    let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
    Tv {
        f: F::Const(Const {
            name: hex,
            sort: TEXT.to_owned(),
            role: ConstRole::Text(text.to_owned()),
        }),
        ty: base_type(Base::Text),
    }
}

/// The tag of `value`, of the sum at (`module`, `kind`) with `variants` variants,
/// `i!tag!<Sort>`.
/// The variant guards of a shown field or length (#2582): for each field application on the
/// path from `term` down to its binder, outermost first, whose kind is a sum, its owner's tag
/// and the variant the field belongs to. Linear in the depth of the term.
fn variant_guards(term: &F) -> Vec<(F, usize)> {
    let mut guards = Vec::new();
    let mut current = term;
    while let F::App { fun, args } = current {
        let Some(owner) = args.first() else {
            break;
        };
        if let FunRole::Field {
            module,
            kind,
            variant,
            variants,
            ..
        } = &fun.role
            && *variants > 1
        {
            guards.push((tag_of(owner, module, kind, *variants), *variant));
        }
        if !matches!(fun.role, FunRole::Field { .. } | FunRole::Len) {
            break;
        }
        current = owner;
    }
    guards
}

/// What a callee promises of an operation with the conditions `written` on it, each `None` when
/// it is outside the encoding (ADR 0092 rule 3): nothing (`None`) where it writes none, and
/// otherwise the conjunction of those within the encoding, `Some(None)` where none is. Its body
/// is held to every one, and a condition left out only strengthens the caller's goal.
fn promise(written: Vec<Option<F>>) -> Option<Option<F>> {
    if written.is_empty() {
        return None;
    }
    let known: Vec<F> = written.into_iter().flatten().collect();
    Some((!known.is_empty()).then(|| F::and(known)))
}

/// The conditions under which `term` has a value, given that its binders have one: those of each
/// function in it ([`has_value`]), innermost first. `None` when one of its functions has no known
/// condition, so that no fact may rest on the term. The functions of the term are read once each,
/// and each condition repeats the arguments of its function.
fn value_conditions(term: &F) -> Option<Vec<F>> {
    let mut terms = Vec::new();
    term.visit(&mut terms);
    let mut conditions = Vec::new();
    for term in terms {
        if let F::App { fun, args } = term {
            conditions.extend(has_value(fun, args)?);
        }
    }
    Some(conditions)
}

/// The conditions under which the function `fun` has a value at `args`, given that they have one;
/// none for a function that always has. The query applies a function at any arguments, so a term
/// can stand for no value of the run: the field of a variant that its owner does not hold, an
/// element outside its range, or the stack under an empty one. A read that gives an `Option`
/// always has a value, and so has a function to integers, truth values or floats, whose every
/// element is one. `None` for a function that this list does not have.
fn has_value(fun: &SmtFun, args: &[F]) -> Option<Vec<F>> {
    let below = |index: &F, bound: F| {
        F::and(vec![
            F::op("<=", vec![F::Int("0".to_owned()), index.clone()]),
            F::op("<", vec![index.clone(), bound]),
        ])
    };
    match &fun.role {
        FunRole::Field {
            module,
            kind,
            variant,
            variants,
            ..
        } => {
            let owner = args.first()?;
            if *variants <= 1 {
                return Some(Vec::new());
            }
            Some(vec![F::eq(
                tag_of(owner, module, kind, *variants),
                F::Int(variant.to_string()),
            )])
        }
        FunRole::Element => {
            let (value, indices) = args.split_first()?;
            let sort = value.sort();
            match indices {
                [index] if sort.starts_with(ARRAY) => Some(vec![below(index, len_of(value))]),
                [row, column] if sort.starts_with(MATRIX) => Some(vec![
                    below(row, shape_of(value, ShapeFun::Rows)),
                    below(column, shape_of(value, ShapeFun::Columns)),
                ]),
                _ if sort.starts_with(TENSOR) => {
                    let rank = F::Int(indices.len().to_string());
                    let mut conditions = vec![F::eq(shape_of(value, ShapeFun::Rank), rank)];
                    for (axis, index) in indices.iter().enumerate() {
                        let axis = F::Int(axis.to_string());
                        conditions.push(below(index, dim_of(value, &axis)));
                    }
                    Some(conditions)
                }
                _ => None,
            }
        }
        FunRole::Collection if fun.name.starts_with("i!below!") => {
            let stack = args.first()?;
            Some(vec![F::op(
                ">=",
                vec![len_of(stack), F::Int("1".to_owned())],
            )])
        }
        FunRole::Get | FunRole::Peek => Some(Vec::new()),
        // A component of a tuple, which every tuple has.
        FunRole::Other if fun.name.starts_with("i!t!") => Some(Vec::new()),
        FunRole::Len
        | FunRole::Shape
        | FunRole::Tag { .. }
        | FunRole::Has
        | FunRole::Collection
        | FunRole::Frame { .. }
        | FunRole::Combine { .. }
        | FunRole::Predicate
        | FunRole::Mul
        | FunRole::Other => {
            let total = fun.result == "Int"
                || fun.result == "Bool"
                || fun.result == Fmt::F64.sort()
                || fun.result == Fmt::F32.sort();
            total.then(Vec::new)
        }
    }
}

/// The rebind number of the binder a shown term reads: `x%3` is 3, `x` 0. Core numbers the
/// binders of one name in source order, so along one path the latest binding has the highest
/// number (`spec/12 §7`: a rebound binding shows its latest value).
pub(crate) fn binder_number(term: &F) -> usize {
    match term {
        F::App { fun, args } if matches!(fun.role, FunRole::Field { .. } | FunRole::Len) => {
            args.first().map_or(0, binder_number)
        }
        _ => rebind_number(term),
    }
}

/// The binder a shown term reads: the term itself, or the owner at the root of a field or a
/// length.
fn root_binder(term: &F) -> Option<&str> {
    let mut current = term;
    loop {
        match current {
            F::Const(Const {
                name,
                role: ConstRole::Plain,
                ..
            }) => return Some(name),
            F::App { fun, args } if matches!(fun.role, FunRole::Field { .. } | FunRole::Len) => {
                current = args.first()?;
            }
            _ => return None,
        }
    }
}

/// Whether the query whose constants and functions are these declares every name in `f`, so
/// that asking the model for the value of `f` declares nothing new (#3088).
fn declares(f: &F, constants: &BTreeSet<&Const>, functions: &BTreeSet<&str>) -> bool {
    let mut terms = Vec::new();
    f.visit(&mut terms);
    terms.iter().all(|term| match term {
        F::Const(constant) => constants.contains(constant),
        F::App { fun, .. } => functions.contains(fun.name.as_str()),
        _ => true,
    })
}

/// The binders that some paths of a return obligation mention and others do not, with the
/// numbers of the paths that mention each, from 0 (#3075). A binder of the context before the
/// paths, a parameter among them, or of a term of `outside`, the formulas asserted outside the
/// paths (the goal, `result`), is constrained on every path and never one of them. The query
/// asserts each path only under its selector, so on the path the model takes, a binder of
/// another path is unconstrained and its value is no value of the run. Linear in the size of
/// the formulas, with a logarithmic factor for the maps.
fn path_binders(entry: &Ctx, outside: &[&F], paths: &[F]) -> BTreeMap<String, Vec<usize>> {
    let mut terms = Vec::new();
    for hyp in entry.hyps.iter() {
        hyp.f.visit(&mut terms);
    }
    for f in outside {
        f.visit(&mut terms);
    }
    let before: BTreeSet<&str> = terms
        .iter()
        .filter_map(|term| match term {
            F::Const(Const { name, .. }) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let mut out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (number, path) in paths.iter().enumerate() {
        let mut terms = Vec::new();
        path.visit(&mut terms);
        for term in terms {
            if let F::Const(Const {
                name,
                role: ConstRole::Plain,
                ..
            }) = term
                && !before.contains(name.as_str())
                && !entry.types.contains_key(name.as_str())
            {
                let numbers = out.entry(name.clone()).or_default();
                if numbers.last() != Some(&number) {
                    numbers.push(number);
                }
            }
        }
    }
    out.retain(|_, numbers| numbers.len() < paths.len());
    out
}

fn tag_of(value: &F, module: &str, kind: &str, variants: usize) -> F {
    let sort = value.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!tag!{sort}"),
            args: vec![sort],
            result: "Int".to_owned(),
            role: FunRole::Tag {
                module: module.to_owned(),
                kind: kind.to_owned(),
                variants,
            },
        },
        args: vec![value.clone()],
    }
}

/// Whether `sort` is the sort of a type parameter, `u!Param_<name>` (`spec/12 §4`).
fn is_param_sort(sort: &str) -> bool {
    sort.starts_with("u!Param_")
}

/// `Option[V]` of the prelude, for a map type `Map[K, V]`.
fn option_of(map: &Type) -> Option<Type> {
    let Type::Base {
        base: Base::Named { args, .. },
        ..
    } = map
    else {
        return None;
    };
    Some(Type::Base {
        base: Base::Named {
            module: una_core::PRELUDE_MODULE.to_owned(),
            name: "Option".to_owned(),
            args: vec![args.get(1)?.clone()],
        },
        refinements: Vec::new(),
        label: una_core::Label::public(),
    })
}

/// `m.has(key: k)`, `i!has!<Sort>`, uninterpreted (`spec/21 §4`).
fn has_of(map: &F, key: &F) -> F {
    let sort = map.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!has!{sort}"),
            args: vec![sort, key.sort()],
            result: "Bool".to_owned(),
            role: FunRole::Has,
        },
        args: vec![map.clone(), key.clone()],
    }
}

/// `b.size` of a bit set, `i!size!i!BitSet`, uninterpreted, at least 0 (ADR 0119 V1).
fn size_of(bits: &F) -> F {
    let sort = bits.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!size!{sort}"),
            args: vec![sort],
            result: "Int".to_owned(),
            role: FunRole::Shape,
        },
        args: vec![bits.clone()],
    }
}

/// `m.get(key: k)`, `i!get!<Sort>`, uninterpreted, of the option sort `option`.
fn get_of(map: &F, key: &F, option: &Sort) -> F {
    let sort = map.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!get!{sort}"),
            args: vec![sort, key.sort()],
            result: option.clone(),
            role: FunRole::Get,
        },
        args: vec![map.clone(), key.clone()],
    }
}

/// `m.rows` or `m.columns`, `i!rows!<Sort>` or `i!columns!<Sort>` (ADR 0120 V4).
fn shape_of(value: &F, fun: ShapeFun) -> F {
    let sort = value.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!{}!{sort}", fun.as_str()),
            args: vec![sort],
            result: "Int".to_owned(),
            role: FunRole::Shape,
        },
        args: vec![value.clone()],
    }
}

/// The element count of `tensor` by its rank (ADR 0120 V4): for each r from 1 to 8, `rank = r`
/// implies `count = dim 0 × ... × dim (r - 1)`. The products of terms stay uninterpreted
/// (`spec/12 §2`), so a refutation that rests on them is model-checked as any other (ADR 0053,
/// ADR 0054). O(1) per tensor: 8 facts.
fn count_facts(count: &F, tensor: &F) -> Vec<F> {
    let rank = shape_of(tensor, ShapeFun::Rank);
    let mut product = dim_of(tensor, &F::Int("0".to_owned()));
    let mut facts = Vec::new();
    for r in 1..=MAX_RANK {
        if r > 1 {
            product = arithmetic(
                BinOp::Mul,
                product,
                dim_of(tensor, &F::Int((r - 1).to_string())),
            );
        }
        facts.push(F::op(
            "=>",
            vec![
                F::eq(rank.clone(), F::Int(r.to_string())),
                F::eq(count.clone(), product.clone()),
            ],
        ));
    }
    facts
}

/// `t.dim(axis: k)`, `i!dim!<Sort>` from the tensor and the axis (ADR 0120 V4).
fn dim_of(value: &F, axis: &F) -> F {
    let sort = value.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!dim!{sort}"),
            args: vec![sort, "Int".to_owned()],
            result: "Int".to_owned(),
            role: FunRole::Shape,
        },
        args: vec![value.clone(), axis.clone()],
    }
}

/// The most axes a tensor has (ADR 0120 rule 27).
const MAX_RANK: usize = 8;

/// The element of a dense value at its indices, `i!get!<Sort>` with the value first, then one
/// `Int` per axis, of the element's sort (ADR 0120 V4). A tensor's is `i!get!<Sort>!<r>` for r
/// indices, one function per rank.
fn element_of(args: &[F], element: &Sort) -> F {
    let sort = args.first().map_or_else(String::new, F::sort);
    let name = if sort.starts_with(TENSOR) {
        format!("i!get!{sort}!{}", args.len().saturating_sub(1))
    } else {
        format!("i!get!{sort}")
    };
    F::App {
        fun: SmtFun {
            name,
            args: args.iter().map(F::sort).collect(),
            result: element.clone(),
            role: FunRole::Element,
        },
        args: args.to_vec(),
    }
}

/// The length of a text, a list or a map, `i!len!<Sort>`.
fn len_of(value: &F) -> F {
    let sort = value.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!len!{sort}"),
            args: vec![sort],
            result: "Int".to_owned(),
            role: FunRole::Len,
        },
        args: vec![value.clone()],
    }
}

/// A read of a collection that gives an `Option` of an item, `i!<read>!<Sort>`, of the option
/// sort `option` (ADR 0119 V1): `peek`, `peekback`, `first` or `last`.
fn read_of(value: &F, read: &str, option: Sort) -> F {
    let sort = value.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!{read}!{sort}"),
            args: vec![sort],
            result: option,
            role: FunRole::Peek,
        },
        args: vec![value.clone()],
    }
}

/// `below(s)`, the stack under the top of the stack `s`, `i!below!<Sort>` (ADR 0119 V1).
fn below_of(stack: &F) -> F {
    let sort = stack.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!below!{sort}"),
            args: vec![sort.clone()],
            result: sort,
            role: FunRole::Collection,
        },
        args: vec![stack.clone()],
    }
}

/// `same(a, b)`, the result of `a.same_entries(as: b)` or `a.same_items(as: b)`,
/// `i!same!<Sort>`, uninterpreted (ADR 0119 rule 11, V1): never the solver's equality.
fn same_of(a: &F, b: &F) -> F {
    let sort = a.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!same!{sort}"),
            args: vec![sort.clone(), b.sort()],
            result: "Bool".to_owned(),
            role: FunRole::Collection,
        },
        args: vec![a.clone(), b.clone()],
    }
}

/// `frame(s, s', x)`: `s'` is `s` updated at the key `x` only (ADR 0119 V3), with `get` the
/// option sort of a map's `get`.
fn frame_of(old: &F, new: &F, key: &F, get: Option<Sort>) -> F {
    let sort = old.sort();
    F::App {
        fun: SmtFun {
            name: format!("i!frame!{sort}"),
            args: vec![sort.clone(), new.sort(), key.sort()],
            result: "Bool".to_owned(),
            role: FunRole::Frame { get },
        },
        args: vec![old.clone(), new.clone(), key.clone()],
    }
}

/// The relation `op` between the sets `args`, over items of the sort `item` (ADR 0119 V4):
/// `union(s, t, r)` and the others, `subset(s, t)`.
fn combine_of(op: Combine, args: &[F], item: Sort) -> F {
    let sort = args.first().map_or_else(String::new, F::sort);
    F::App {
        fun: SmtFun {
            name: format!("i!{}!{sort}", op.as_str()),
            args: args.iter().map(F::sort).collect(),
            result: "Bool".to_owned(),
            role: FunRole::Combine { op, item },
        },
        args: args.to_vec(),
    }
}

/// The facts of the records of ADR 0119 V3 and V4 in `query`, each instantiated at every key
/// term of its key or item sort, other than the updated key itself: for a frame `frame(s, s',
/// x)` and a key term `y`, `frame(s, s', x) and y != x => has(s', y) = has(s, y)`, and the
/// same of `get` for a map; for a set relation, its membership law at `y`. Each fact holds of
/// every run, since a run makes its record true and the law holds of the operation; `y` and
/// `x` may denote the same key, so a frame says nothing at `y` unless the query proves them
/// distinct (V3). No quantifier enters the query.
///
/// The key terms are the keys and items that the query looks up, the second argument of a
/// `has` or a `get`, and the keys of the frames. A term looked up nowhere gains nothing from an
/// instance: every `has` and `get` at it would occur only in the instances, which a model
/// satisfies by making each `has` false and each `get` equal along the frames, so leaving it
/// out loses no proof. They are read from the query before these facts, so a query with k
/// records and t key terms gains O(k · t) facts (V8).
fn instances(query: &Query) -> Vec<F> {
    let applications = query.applications();
    let mut records: Vec<&F> = Vec::new();
    let mut keys: BTreeMap<Sort, BTreeSet<&F>> = BTreeMap::new();
    for term in &applications {
        let F::App { fun, args } = term else {
            continue;
        };
        let key = match fun.role {
            FunRole::Has | FunRole::Get => args.get(1),
            FunRole::Frame { .. } => {
                records.push(term);
                args.get(2)
            }
            FunRole::Combine { .. } => {
                records.push(term);
                None
            }
            _ => None,
        };
        if let Some(key) = key {
            keys.entry(key.sort()).or_default().insert(key);
        }
    }
    let none = BTreeSet::new();
    let mut facts = Vec::new();
    for record in records {
        let F::App { fun, args } = record else {
            continue;
        };
        match (&fun.role, args.as_slice()) {
            (FunRole::Frame { get }, [old, new, key]) => {
                for &y in keys.get(&key.sort()).unwrap_or(&none) {
                    if y == key {
                        continue;
                    }
                    let guard = F::and(vec![record.clone(), F::not(F::eq(y.clone(), key.clone()))]);
                    facts.push(F::op(
                        "=>",
                        vec![guard.clone(), F::eq(has_of(new, y), has_of(old, y))],
                    ));
                    if let Some(option) = get {
                        facts.push(F::op(
                            "=>",
                            vec![guard, F::eq(get_of(new, y, option), get_of(old, y, option))],
                        ));
                    }
                }
            }
            (FunRole::Combine { op, item }, [s, t, rest @ ..]) => {
                for &y in keys.get(item).unwrap_or(&none) {
                    let (in_s, in_t) = (has_of(s, y), has_of(t, y));
                    let law = match (op, rest) {
                        (Combine::Union, [r]) => F::eq(has_of(r, y), F::or(vec![in_s, in_t])),
                        (Combine::Intersection, [r]) => {
                            F::eq(has_of(r, y), F::and(vec![in_s, in_t]))
                        }
                        (Combine::Difference, [r]) => {
                            F::eq(has_of(r, y), F::and(vec![in_s, F::not(in_t)]))
                        }
                        (Combine::Subset, []) => F::op("=>", vec![in_s, in_t]),
                        _ => continue,
                    };
                    facts.push(F::op("=>", vec![record.clone(), law]));
                }
            }
            _ => {}
        }
    }
    facts
}

/// The source name in a function's symbol: the field of `u!f!<field>!...` and
/// `i!f!<field>!...`, the predicate of `u!p!<qualified name>`, and the operation of
/// `i!<op>!<Sort>`.
fn source_symbol(fun: &SmtFun) -> &str {
    let name = fun.name.as_str();
    match fun.role {
        FunRole::Predicate => name.strip_prefix("u!p!").unwrap_or(name),
        FunRole::Field { .. } => name.split('!').nth(2).unwrap_or(name),
        _ => name.split('!').nth(1).unwrap_or(name),
    }
}

/// Whether `f` is an integer literal, or the negation of one.
fn int_literal(f: &F) -> bool {
    match f {
        F::Int(_) => true,
        F::Op { op: "-", args } => matches!(args.as_slice(), [inner] if int_literal(inner)),
        _ => false,
    }
}

/// Whether `f` is a nonzero integer literal, or the negation of one.
fn nonzero_literal(f: &F) -> bool {
    match f {
        F::Int(digits) => digits.trim_start_matches('-') != "0",
        F::Op { op: "-", args } => matches!(args.as_slice(), [inner] if nonzero_literal(inner)),
        _ => false,
    }
}

/// The places of a value of type `ty` that a path gives a type of its own: each component of a
/// tuple, by its index, or the whole value.
fn places(ty: &Type) -> Vec<(Option<usize>, &Type)> {
    match ty {
        Type::Base {
            base: Base::Tuple(components),
            ..
        } => components
            .iter()
            .enumerate()
            .map(|(index, component)| (Some(index), component))
            .collect(),
        Type::Base { .. } | Type::Fn { .. } => vec![(None, ty)],
    }
}

/// Component `index` of a tuple value, `i!t!<index>!<Sort>` (`spec/17 §4`), whose tuple sort
/// has a short name (#333).
fn projection(tuple: &Tv, index: usize) -> Option<Tv> {
    let Type::Base {
        base: Base::Tuple(types),
        ..
    } = &tuple.ty
    else {
        return None;
    };
    let ty = types.get(index)?.clone();
    let sort = tuple.f.sort();
    Some(Tv {
        f: F::App {
            fun: SmtFun {
                name: format!("i!t!{index}!{sort}"),
                args: vec![sort],
                result: self::sort(&ty),
                role: FunRole::Other,
            },
            args: vec![tuple.f.clone()],
        },
        ty,
    })
}

/// `least <= value <= greatest` of a fixed-width type (`spec/18 §6`).
fn in_range(value: F, int: IntType) -> F {
    within(value, int.least(), int.greatest())
}

/// `least <= value <= greatest`.
fn within(value: F, least: i128, greatest: i128) -> F {
    F::and(vec![
        F::op("<=", vec![F::Int(least.to_string()), value.clone()]),
        F::op("<=", vec![value, F::Int(greatest.to_string())]),
    ])
}

/// The least value of `Int` that stays in a machine word, `-2^62`: in a `systems` package, no
/// result of `Int` arithmetic leaves the tagged range (ADR 0109 rule 3, `spec/18 §3`).
const INT_LEAST: i128 = -(1 << 62);

/// The greatest value of `Int` that stays in a machine word, `2^62 - 1` (ADR 0109 rule 3).
const INT_GREATEST: i128 = (1 << 62) - 1;

/// Whether the integer literal `digits`, in decimal with an optional `-`, lies in the tagged
/// range of `Int`. A literal too long for 128 bits lies outside it.
fn fits_word(digits: &str) -> bool {
    fits(digits, INT_LEAST, INT_GREATEST)
}

/// Whether the integer literal `digits`, with an optional leading `-`, lies in
/// `least..greatest`; a literal too large for `i128` lies in no range of a type.
fn fits(digits: &str, least: i128, greatest: i128) -> bool {
    digits
        .parse::<i128>()
        .is_ok_and(|value| (least..=greatest).contains(&value))
}

/// The literal of the negation of the integer literal `digits`, with an optional leading
/// `-`: `5` gives `-5`, `-5` gives `5`, and `0` stays `0`. Linear in the digits.
fn negated(digits: &str) -> String {
    match digits.strip_prefix('-') {
        Some(magnitude) => magnitude.to_owned(),
        None if digits.trim_start_matches('0').is_empty() => digits.to_owned(),
        None => format!("-{digits}"),
    }
}

/// What an `overflow` obligation is on, which decides its repairs (`spec/18 §3`).
#[derive(Clone, Copy, Debug)]
enum OverflowOf<'a> {
    /// A fixed-width type.
    Fixed,
    /// `Int` in a `systems` package (ADR 0109 rule 3).
    Int,
    /// A coefficient that an operation of decimals computes in a `systems` package (ADR 0120
    /// rule 19).
    Decimal {
        /// The scale of the coefficient; 0 for the `Int` of `to_int()`.
        scale: u8,
        /// What the coefficient is when it is not the operation's result.
        step: Option<&'a str>,
    },
    /// The result of the named prelude function in a `systems` package, which states no bound
    /// on it.
    Unbounded(&'a str),
}

/// Whether `text` is a float literal, inside parentheses or not, and, when `signed`, negated or
/// not. Linear in `text`.
fn float_text(text: &str, signed: bool) -> bool {
    let mut written = text.trim();
    loop {
        if let Some(inner) = written
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'))
        {
            written = inner.trim();
        } else if let Some(positive) = written.strip_prefix('-').filter(|_| signed) {
            written = positive.trim_start();
        } else {
            break;
        }
    }
    let mut before = ' ';
    written.starts_with(|c: char| c.is_ascii_digit())
        && written.chars().all(|c| {
            // A sign belongs to the literal only right after the exponent's letter.
            let part = c.is_ascii_digit()
                || matches!(c, '_' | '.' | 'e' | 'E')
                || (matches!(c, '-' | '+') && matches!(before, 'e' | 'E'));
            before = c;
            part
        })
}

/// Whether `f` holds a product, a quotient or a remainder of two terms that are not literals,
/// which the encoding leaves uninterpreted (`spec/12 §2`). Linear in `f`.
fn uninterpreted(f: &F) -> bool {
    match f {
        F::App { fun, args } => {
            matches!(fun.name.as_str(), "i!mul!Int" | "i!div!Int" | "i!mod!Int")
                || args.iter().any(uninterpreted)
        }
        F::Op { args, .. } => args.iter().any(uninterpreted),
        _ => false,
    }
}

/// What to do about an `overflow` obligation on a product, a quotient or a remainder of two
/// decimals, which no bound on them proves (`spec/29 §16` rule 18).
const TWO_VALUES: &str = "no guard and no refined kind proves the range of a product, a quotient or a remainder of two values: write one factor, or the divisor, as a literal, or compute it in a package whose profile is `app`, used as a dependency";

/// A coefficient that an operation of decimals computes before its result.
struct CoefficientStep {
    /// The coefficient, over those of the operands.
    exact: F,
    /// Its scale; 0 for one that is no value of a decimal, shown as an integer.
    scale: u8,
    /// What it is, for the goal's text, as `a aligned to scale 4`.
    what: String,
}

/// The step that doubles the remainder of `dividend` by `divisor`, two magnitudes, to compare it
/// with the divisor (ADR 0120 V2), in the operation `whole`. Only the `Half` modes compare it
/// (rule 14), so it is 0 under any other `mode`, the tag of a `Rounding`, and doubled when the
/// tag is not known. `None` when the divisor is a literal of at most 2^61: the remainder is less
/// than it, so its double fits.
fn doubled_remainder(
    dividend: F,
    divisor: F,
    mode: Option<F>,
    whole: &str,
) -> Option<CoefficientStep> {
    if matches!(&divisor, F::Int(digits) if fits(digits, 0, 1 << 61)) {
        return None;
    }
    let r = arithmetic(BinOp::Mod, dividend, divisor);
    let twice = F::op("*", vec![F::Int("2".to_owned()), r]);
    let exact = match mode {
        Some(mode) => {
            let half = una_core::decimal::Rounding::ALL
                .iter()
                .enumerate()
                .filter(|(_, rounding)| rounding.compares_half())
                .map(|(tag, _)| F::eq(mode.clone(), F::Int(tag.to_string())))
                .collect();
            F::op("ite", vec![F::or(half), twice, F::Int("0".to_owned())])
        }
        None => twice,
    };
    Some(CoefficientStep {
        exact,
        scale: 0,
        what: format!("twice the remainder of the division in {whole}"),
    })
}

/// The scale of `ty` when it is a `Decimal[s]`.
fn decimal_scale(ty: &Type) -> Option<u8> {
    match ty {
        Type::Base {
            base: Base::Decimal(scale),
            ..
        } => Some(*scale),
        _ => None,
    }
}

/// The value of the coefficient `bound` at scale `scale`, as a decimal is written.
fn coefficient_text(bound: i128, scale: u8) -> String {
    let digits = bound.to_string();
    una_core::decimal::render_digits(&digits, scale).unwrap_or(digits)
}

/// The guard that states the `overflow` goal of the arithmetic primitive `prim` with its
/// operands as `operand` writes them, as in `a + b in -128..127` (`spec/18 §3`).
fn operation_guard(prim: Prim, operand: &dyn Fn(usize) -> String, range: &str) -> Option<String> {
    let symbol = match prim {
        Prim::Neg => return Some(format!("-{} in {range}", operand(0))),
        Prim::Add => "+",
        Prim::Sub => "-",
        Prim::Mul => "*",
        Prim::Div => "/",
        Prim::Mod => "mod",
        _ => return None,
    };
    Some(format!("{} {symbol} {} in {range}", operand(0), operand(1)))
}

/// The guard of an `Int` operation of a `systems` package, with its operands as `operand`
/// writes them (ADR 0109 rule 3): it bounds the operands, never the result, since a test on
/// the exact result is itself an `Int` operation whose obligation could not be proven. For `+`
/// and `-`, each operand in -2^61..2^61 - 1; for `*`, each in -(2^31 - 1)..2^31 - 1; for `/`,
/// the dividend in -(2^62 - 1)..2^62 - 1, the divisor unbounded; for `mod`, both operands in
/// that range, since the result is bounded by the divisor; for unary `-`, the operand in
/// -(2^62 - 1)..2^62 - 1. An operand that is a
/// literal within its bound needs no test; `None` when no operand does.
fn int_guard(
    prim: Prim,
    operand: &dyn Fn(usize) -> String,
    literal: &dyn Fn(usize) -> Option<i128>,
) -> Option<String> {
    let bounded = |bound: i128| -> Option<String> {
        let tests: Vec<String> = (0..2)
            .filter(|i| literal(*i).is_none_or(|value| value.abs() > bound))
            .map(|i| format!("{} in {}..{}", operand(i), -bound - 1, bound))
            .collect();
        (!tests.is_empty()).then(|| tests.join(" and "))
    };
    match prim {
        Prim::Add | Prim::Sub => {
            // -2^61..2^61 - 1.
            let half = (1i128 << 61) - 1;
            bounded(half)
        }
        Prim::Mul => {
            let bound = (1i128 << 31) - 1;
            let tests: Vec<String> = (0..2)
                .filter(|i| literal(*i).is_none_or(|value| value.abs() > bound))
                .map(|i| format!("{} in -{bound}..{bound}", operand(i)))
                .collect();
            (!tests.is_empty()).then(|| tests.join(" and "))
        }
        // The dividend, or the operand of `-`, off the least value; the divisor of `/` needs
        // no bound, since the quotient's magnitude never exceeds the dividend's.
        Prim::Div | Prim::Neg => Some(off_least(&operand(0))),
        // `a mod b` is bounded by `|b|`, not by `a` (`-1 mod (2^62 + 5)` is `2^62 + 4`), so both
        // operands are bounded.
        Prim::Mod => Some(format!(
            "{} and {}",
            off_least(&operand(0)),
            off_least(&operand(1))
        )),
        _ => None,
    }
}

/// The guard that keeps `operand` in the tagged range but off its least value, -2^62, where
/// `-`, `abs` and a division by -1 leave it (ADR 0109 rule 3).
fn off_least(operand: &str) -> String {
    format!("{operand} in {}..{INT_GREATEST}", INT_LEAST + 1)
}

/// `value` reduced into the range of `int` modulo `2^width`: `((value - least) mod 2^w) +
/// least`, linear since `2^w` is a numeral (`spec/18 §5`, `§6`).
fn wrapped(value: F, int: IntType) -> F {
    let least = F::Int(int.least().to_string());
    let modulus = F::Int((1u128 << int.bits()).to_string());
    F::op(
        "+",
        vec![
            F::op("mod", vec![F::op("-", vec![value, least.clone()]), modulus]),
            least,
        ],
    )
}

/// `value` clamped to the range of `int` (`spec/18 §5`).
fn clamped(value: F, int: IntType) -> F {
    let (least, greatest) = (
        F::Int(int.least().to_string()),
        F::Int(int.greatest().to_string()),
    );
    F::op(
        "ite",
        vec![
            F::op("<", vec![value.clone(), least.clone()]),
            least,
            F::op(
                "ite",
                vec![
                    F::op(">", vec![value.clone(), greatest.clone()]),
                    greatest,
                    value,
                ],
            ),
        ],
    )
}

/// The sign lemma of ADR 0033's amendment of 2026-11-28, one ground fact for each distinct
/// application `i!mul!Int(a, b)` in `assertions`, in the order the applications first occur
/// when the assertions are read in order, left to right, an application before its arguments:
/// `(=> (and (>= a 0) (>= b 0)) (>= (i!mul!Int a b) 0))`, with `a` and `b` the application's own
/// argument terms. It is an implication, true of every pair of integers when `i!mul!Int` is the
/// integer product, so it holds in every run and never contradicts a model that agrees with
/// real arithmetic (ADR 0053). The assertions only: a product inside a definition's body applies
/// bound variables, which a ground fact cannot name (decision 3). Nothing else is added: no
/// rule for negative factors, zero or monotonicity (decision 2). Cost: one walk of the
/// assertions, O(n) in their size, and for each application met an insertion into the set of
/// the k distinct ones, O(log k) comparisons of terms, each linear in the size of the terms it
/// compares. Each fact copies its application and both arguments, so where products nest, the
/// facts have a total size quadratic in the nesting depth of the products in one clause, which
/// the clause bounds.
fn product_signs<'a>(assertions: impl IntoIterator<Item = &'a F>) -> Vec<F> {
    fn walk<'a>(term: &'a F, seen: &mut BTreeSet<&'a F>, out: &mut Vec<&'a F>) {
        // Iterative, an application before its arguments, so that a deep term cannot exhaust
        // the stack.
        let mut stack = vec![term];
        while let Some(term) = stack.pop() {
            match term {
                F::App { fun, args } => {
                    if fun.role == FunRole::Mul && args.len() == 2 && seen.insert(term) {
                        out.push(term);
                    }
                    stack.extend(args.iter().rev());
                }
                F::Op { args, .. } => stack.extend(args.iter().rev()),
                _ => {}
            }
        }
    }
    // A bound variable outside a definition would make the fact name what it cannot; the
    // encoder binds none in an assertion, and an assertion that held one would get no fact.
    let bound = |term: &F| {
        let mut stack = vec![term];
        while let Some(term) = stack.pop() {
            match term {
                F::Local { .. } => return true,
                F::App { args, .. } | F::Op { args, .. } => stack.extend(args),
                _ => {}
            }
        }
        false
    };
    let mut seen = BTreeSet::new();
    let mut products = Vec::new();
    for assertion in assertions {
        if !bound(assertion) {
            walk(assertion, &mut seen, &mut products);
        }
    }
    let zero = || F::Int("0".to_owned());
    products
        .into_iter()
        .filter_map(|product| match product {
            F::App { args, .. } => match args.as_slice() {
                [a, b] => Some(F::op(
                    "=>",
                    vec![
                        F::and(vec![
                            F::op(">=", vec![a.clone(), zero()]),
                            F::op(">=", vec![b.clone(), zero()]),
                        ]),
                        F::op(">=", vec![product.clone(), zero()]),
                    ],
                )),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The tag ranges of ADR 0147 rule 4: for each distinct application `u!p!p(t)` in `assertions`
/// of a predicate of `scrutinees`, one ground fact `0 <= tag < n` for each scrutinee of p's
/// body, with p's parameters replaced by the arguments t. The applications go in the order they
/// first occur when the assertions are read in order, left to right, an application before its
/// arguments, and the scrutinees of one in the order of its body. A fact is stated once: not
/// again for another application, nor for a tag of `ranged`, whose range is stated already.
///
/// Each fact is true of every value of a run: a tag is the index of one of the n variants, and
/// an accessor of a variant that the value does not have may stand for any value of its sort.
/// Without it, the untested last arm of a definition could take a tag no value has. Only
/// assertions are read: an application inside a definition is over bound variables, which a
/// ground fact cannot name.
///
/// Nothing is walked when no predicate has a scrutinee. Otherwise one walk, O(n) in the size
/// of the assertions, and for each of the k distinct applications one fact per scrutinee.
fn scrutinee_ranges<'a>(
    assertions: impl IntoIterator<Item = &'a F>,
    scrutinees: &BTreeMap<String, (Vec<String>, Vec<F>)>,
    ranged: &BTreeSet<F>,
) -> Vec<F> {
    let mut out = Vec::new();
    if scrutinees.is_empty() {
        return out;
    }
    let mut applied: BTreeSet<&F> = BTreeSet::new();
    let mut stated: BTreeSet<F> = BTreeSet::new();
    for assertion in assertions {
        // Iterative, as in `product_signs`: a deep term cannot exhaust the stack.
        let mut stack = vec![assertion];
        while let Some(term) = stack.pop() {
            let (F::App { args, .. } | F::Op { args, .. }) = term else {
                continue;
            };
            stack.extend(args.iter().rev());
            let F::App { fun, .. } = term else {
                continue;
            };
            let Some((params, tags)) = scrutinees.get(&fun.name) else {
                continue;
            };
            if !applied.insert(term) {
                continue;
            }
            let bound: BTreeMap<&str, &F> = params.iter().map(String::as_str).zip(args).collect();
            for tag in tags {
                let tag = crate::run::substitute(tag, &bound);
                let F::App {
                    fun:
                        SmtFun {
                            role: FunRole::Tag { variants, .. },
                            ..
                        },
                    ..
                } = &tag
                else {
                    continue;
                };
                let high = F::Int(variants.to_string());
                if !ranged.contains(&tag) && stated.insert(tag.clone()) {
                    out.push(F::and(vec![
                        F::op("<=", vec![F::Int("0".to_owned()), tag.clone()]),
                        F::op("<", vec![tag, high]),
                    ]));
                }
            }
        }
    }
    out
}

/// Arithmetic in QF_UFLIA: multiplication, division and remainder stay linear only with a
/// literal operand (a nonzero divisor); otherwise they are uninterpreted functions, since the
/// logic has no nonlinear terms (`spec/12 §2`).
fn arithmetic(op: BinOp, left: F, right: F) -> F {
    let (symbol, name, linear) = match op {
        BinOp::Add => ("+", "add", true),
        BinOp::Sub => ("-", "sub", true),
        // A literal, negated or not, keeps a product, a quotient or a remainder linear (#188).
        BinOp::Mul => ("*", "mul", int_literal(&left) || int_literal(&right)),
        BinOp::Div => ("div", "div", nonzero_literal(&right)),
        _ => ("mod", "mod", nonzero_literal(&right)),
    };
    if linear {
        F::op(symbol, vec![left, right])
    } else {
        F::App {
            fun: SmtFun {
                name: format!("i!{name}!Int"),
                args: vec!["Int".to_owned(), "Int".to_owned()],
                result: "Int".to_owned(),
                role: if op == BinOp::Mul {
                    FunRole::Mul
                } else {
                    FunRole::Other
                },
            },
            args: vec![left, right],
        }
    }
}

/// The cone of `spec/29 §8` (ADR 0114 rule 8.3) over `assertions`, `Π` and the negated goal
/// last: every hypothesis is split into its conjuncts; an `F64` conjunct is kept when it is
/// connected to the goal's `F64` terms through shared `F64` binders, transitively; a dropped
/// constraint is kept with each float atom replaced by a fresh `Bool`, and a dropped definition
/// (a selfified `let` of `let_defs`) is left out. `None` when nothing is dropped, so the query
/// is unchanged; otherwise the full assertions, and whether a refutation of the cone query is
/// final: no constraint was abstracted, and no dropped definition's binder occurs in a kept
/// hypothesis or the goal. The union-find makes it O(|Π| α(|Π|)) in the terms of `Π`.
fn slice_floats(assertions: Vec<F>, let_defs: &BTreeSet<F>) -> (Vec<F>, Option<(Vec<F>, bool)>) {
    if !assertions.iter().any(F::mentions_float) {
        return (assertions, None);
    }
    let Some((goal, hyps)) = assertions.split_last() else {
        return (assertions, None);
    };
    let parts: Vec<&F> = hyps.iter().flat_map(conjuncts).collect();
    // The `F64`-sorted binders of a term: constants and applications, by their text.
    fn float_binders(f: &F, out: &mut Vec<String>) {
        let mut terms = Vec::new();
        f.visit(&mut terms);
        for term in terms {
            if matches!(term, F::Const(_) | F::App { .. })
                && crate::smt::is_float_sort(&term.sort())
            {
                out.push(term.text());
            }
        }
    }
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut parent: Vec<usize> = Vec::new();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while let Some(&p) = parent.get(x) {
            if p == x {
                break;
            }
            let grand = parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = parent.get_mut(x) {
                *slot = grand;
            }
            x = p;
        }
        x
    }
    let id = |name: String, ids: &mut BTreeMap<String, usize>, parent: &mut Vec<usize>| {
        *ids.entry(name).or_insert_with(|| {
            parent.push(parent.len());
            parent.len() - 1
        })
    };
    let mut part_ids: Vec<Vec<usize>> = Vec::with_capacity(parts.len());
    for part in &parts {
        let mut names = Vec::new();
        if part.mentions_float() {
            float_binders(part, &mut names);
        }
        let mine: Vec<usize> = names
            .into_iter()
            .map(|name| id(name, &mut ids, &mut parent))
            .collect();
        if let Some((&first, rest)) = mine.split_first() {
            for &other in rest {
                let (a, b) = (find(&mut parent, first), find(&mut parent, other));
                if let Some(slot) = parent.get_mut(a) {
                    *slot = b;
                }
            }
        }
        part_ids.push(mine);
    }
    let mut goal_names = Vec::new();
    float_binders(goal, &mut goal_names);
    let roots: BTreeSet<usize> = goal_names
        .into_iter()
        .filter_map(|name| ids.get(&name).copied())
        .map(|i| find(&mut parent, i))
        .collect();
    let mut kept: Vec<F> = Vec::new();
    let mut dropped_definitions: Vec<&F> = Vec::new();
    let mut abstracted = false;
    let mut dropped = false;
    let mut atoms: BTreeMap<F, F> = BTreeMap::new();
    for (part, mine) in parts.iter().zip(&part_ids) {
        if !part.mentions_float() {
            kept.push((*part).clone());
            continue;
        }
        let in_cone = mine.iter().any(|&i| roots.contains(&find(&mut parent, i)));
        if in_cone {
            kept.push((*part).clone());
            continue;
        }
        dropped = true;
        if let_defs.contains(*part) {
            dropped_definitions.push(*part);
        } else {
            abstracted = true;
            kept.push(abstract_atoms(part, &mut atoms));
        }
    }
    if !dropped {
        return (assertions, None);
    }
    let mut used: Vec<&F> = Vec::new();
    for f in kept.iter().chain(std::iter::once(goal)) {
        f.visit(&mut used);
    }
    let used: BTreeSet<String> = used
        .into_iter()
        .filter(|t| matches!(t, F::Const(_)))
        .map(F::text)
        .collect();
    let definitions_unused = dropped_definitions
        .iter()
        .all(|definition| match definition {
            F::Op { op: "=", args } => args
                .first()
                .is_some_and(|binder| !used.contains(&binder.text())),
            _ => false,
        });
    let refutation_final = !abstracted && definitions_unused;
    kept.push(goal.clone());
    (kept, Some((assertions, refutation_final)))
}

/// `f` with each float atom, a maximal `Bool` subterm with an `F64` term, replaced by a fresh
/// `Bool` binder `i!v!fa!<n>`, one per distinct atom, numbered in order of first occurrence
/// across a query (ADR 0114 rule 8.3). The Boolean structure stays: `and`, `or`, `not`,
/// `=>`, and `=` and `ite` over `Bool`.
fn abstract_atoms(f: &F, atoms: &mut BTreeMap<F, F>) -> F {
    if !f.mentions_float() {
        return f.clone();
    }
    if let F::Op { op, args } = f
        && matches!(*op, "and" | "or" | "not" | "=>" | "=" | "ite")
        && args.iter().all(|a| a.sort() == "Bool")
    {
        return F::Op {
            op,
            args: args.iter().map(|a| abstract_atoms(a, atoms)).collect(),
        };
    }
    let next = atoms.len();
    atoms
        .entry(f.clone())
        .or_insert_with(|| {
            F::Const(Const {
                name: format!("fa!{next}"),
                sort: "Bool".to_owned(),
                role: ConstRole::Internal,
            })
        })
        .clone()
}

/// The conjuncts of a formula, for listing.
fn conjuncts(f: &F) -> Vec<&F> {
    match f {
        F::Op { op: "and", args } => args.iter().flat_map(conjuncts).collect(),
        other => vec![other],
    }
}

/// The refinements of `ty` that the value of some path of `leaves`, or its component `index`,
/// does not carry by its own type, so that a binder at `ty` has to prove them (`spec/12 §3`). A
/// path with no value carries only what its [`Cover`] checked. O(leaves × refinements).
fn uncarried(leaves: &[Leaf], index: Option<usize>, ty: &Type) -> Vec<Refinement> {
    if refinements(ty).is_empty() {
        return Vec::new();
    }
    let at = |held: &Type| match (index, held) {
        (None, _) => Some(held.clone()),
        (
            Some(index),
            Type::Base {
                base: Base::Tuple(components),
                ..
            },
        ) => components.get(index).cloned(),
        (Some(_), Type::Base { .. } | Type::Fn { .. }) => None,
    };
    let held: Vec<Option<Type>> = leaves
        .iter()
        .filter_map(|leaf| match (&leaf.value, &leaf.cover) {
            (Some(value), _) => Some(at(&value.ty)),
            (None, Cover::Typed(held)) => Some(at(held)),
            (None, Cover::Checked) => None,
            (None, Cover::Value | Cover::Attempt | Cover::Unchecked) => Some(None),
        })
        .collect();
    refinements(ty)
        .iter()
        .filter(|goal| {
            held.iter().any(|held| {
                held.as_ref().is_none_or(|held| {
                    !refinements(held)
                        .iter()
                        .any(|own| own.clause.term == goal.clause.term)
                })
            })
        })
        .cloned()
        .collect()
}

/// The binders of the tuples `(params..., result)` that `fun` returns at the end of its paths
/// (`spec/17 §4`), empty when its result is no tuple. A tuple that is also taken apart is left
/// out, since its components' refinements are then assumed before the return. Any path not
/// followed here only adds an obligation. Linear in the body.
fn returned_tuples(fun: &Fun) -> BTreeSet<&str> {
    let mut returned = BTreeSet::new();
    if !matches!(
        &fun.result,
        Type::Base {
            base: Base::Tuple(_),
            ..
        }
    ) {
        return returned;
    }
    let mut taken = BTreeSet::new();
    let mut pending = vec![&fun.body];
    while let Some(expr) = pending.pop() {
        match expr {
            Expr::Atom {
                atom: Atom::Var(name),
                ..
            } => {
                returned.insert(name.as_str());
            }
            Expr::LetTuple { value, body, .. } => {
                if let Atom::Var(name) = value {
                    taken.insert(name.as_str());
                }
                pending.push(body);
            }
            Expr::Let { body, .. } | Expr::With { body, .. } | Expr::Quiet { body, .. } => {
                pending.push(body);
            }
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
            Expr::Atom { .. }
            | Expr::Loop { .. }
            | Expr::Exit { .. }
            | Expr::Together { .. }
            | Expr::TogetherFor { .. }
            | Expr::FirstOf { .. }
            | Expr::Tasks { .. }
            | Expr::Start { .. }
            | Expr::Fail { .. }
            | Expr::Attempt { .. }
            | Expr::Within { .. }
            | Expr::Unreachable { .. } => {}
        }
    }
    returned.retain(|name| !taken.contains(name));
    returned
}

/// A type as Una writes it, for repairs: a refined position by its kind or range.
/// The label at the top of `ty`.
fn type_label(ty: &Type) -> &una_core::Label {
    match ty {
        Type::Fn { label, .. } | Type::Base { label, .. } => label,
    }
}

/// `ty` as a header writes it: [`show_type`] with the label of each position that has one
/// above `public`, as `secret Int` or `List[secret[PII] Text]`. A type parameter's symbolic
/// label `ℓ_T` is not written (`spec/07 §7` rule 8).
fn written_type(ty: &Type) -> String {
    let (label, shown) = match ty {
        Type::Fn {
            params,
            result,
            label,
            ..
        } => {
            let params: Vec<String> = params.iter().map(written_type).collect();
            (
                label,
                format!("fn({}) -> {}", params.join(", "), written_type(result)),
            )
        }
        Type::Base {
            base,
            refinements,
            label,
        } => {
            let shown = match (base, refinements.last()) {
                (_, Some(refinement)) if !refinement.name.starts_with("in ") => {
                    refinement.name.clone()
                }
                (Base::Named { name, args, .. }, refinement) if !args.is_empty() => {
                    let args: Vec<String> = args.iter().map(written_type).collect();
                    let plain = format!("{name}[{}]", args.join(", "));
                    match refinement {
                        Some(range) => format!("{plain} {}", range.name),
                        None => plain,
                    }
                }
                _ => show_type(ty),
            };
            (label, shown)
        }
    };
    let concrete = label.concrete();
    if concrete.is_public() {
        shown
    } else {
        format!("{concrete} {shown}")
    }
}

/// The position `own` inside the position `path` of a type, as `nested_positions` names it.
fn position(path: &str, own: &str) -> String {
    if path.is_empty() {
        own.to_owned()
    } else {
        format!("{path}.{own}")
    }
}

fn show_type(ty: &Type) -> String {
    match ty {
        Type::Fn { params, result, .. } => {
            let params: Vec<String> = params.iter().map(show_type).collect();
            format!("fn({}) -> {}", params.join(", "), show_type(result))
        }
        Type::Base {
            base, refinements, ..
        } => {
            let plain = match base {
                Base::Named { name, args, .. } if !args.is_empty() => {
                    let args: Vec<String> = args.iter().map(show_type).collect();
                    format!("{name}[{}]", args.join(", "))
                }
                _ => type_name(ty),
            };
            match refinements.last() {
                Some(refinement) if refinement.name.starts_with("in ") => {
                    format!("{plain} {}", refinement.name)
                }
                Some(refinement) => refinement.name.clone(),
                None => plain,
            }
        }
    }
}

/// The rebind number of a binder's constant: 0 for `x`, 2 for `x%2`.
fn rebind_number(term: &F) -> usize {
    match term {
        F::Const(Const { name, .. }) => name
            .split_once('%')
            .and_then(|(_, number)| number.parse().ok())
            .unwrap_or(0),
        _ => 0,
    }
}

/// A binder's source name: `x%2` is `x`.
fn source_name(name: &str) -> String {
    match name.split_once('%') {
        Some((source, _)) if !source.is_empty() => source.to_owned(),
        _ => name.to_owned(),
    }
}

/// A refinement's term with `it` written as `value`.
fn instantiate(clause: &Clause, value: &str) -> String {
    written_text(clause, &|t| matches!(t, Term::It).then(|| value.to_owned()))
}

/// What declares a refinement, for the related span.
fn clause_role(refinement: &Refinement) -> &'static str {
    if refinement.name.starts_with("in ") {
        "range"
    } else {
        "where clause"
    }
}

/// How a primitive's result shows, from its operands' texts.
fn prim_text(prim: Prim, args: &[String], whole: &str) -> String {
    match (prim, args) {
        (Prim::Len, [a]) => format!("{a}.len"),
        _ => whole.to_owned(),
    }
}

/// The normalized goal of `spec/12 §8`, from which an obligation's id is computed. Editions 0.1
/// to 0.3 ([`SourceLayout::Joined`]) collapse its white space, exactly as before soft wrapping,
/// so their ids are unchanged by construction; edition 0.4 also erases the layout of a wrapped
/// line ([`unwrap_layout`]).
fn normalized_goal(goal: &str, layout: SourceLayout) -> String {
    match layout {
        SourceLayout::Joined => goal.split_whitespace().collect::<Vec<_>>().join(" "),
        SourceLayout::Wrapped => unwrap_layout(goal),
    }
}

/// Edition 0.4's normalization of source text in an obligation (`spec/12 §8`, ADR 0125,
/// amendment of 2026-10-25): white space that holds a line break right before a closing `)` or
/// `]` token is erased, which is where the canonical form puts the closer of a wrapped group,
/// and then every run of white space collapses to one space. Text literals hold no line break,
/// and a closer inside one is no token, so their text is kept but for the collapse, which also joins runs of spaces inside a text literal
/// shown in a hypothesis or contract: the text is for display and comparison, never evaluated
/// (#1175, kept as it is). One lexing
/// pass and one pass over the closers: O(n) time and space.
pub fn unwrap_layout(text: &str) -> String {
    let mut sources = SourceDb::new();
    let file = sources.add("<obligation-text>", text.as_bytes());
    let source = sources.file(file);
    let mut interner = Interner::new();
    let lexed = lex_in(source, file, &mut interner, KeywordSet::V0_5);
    let closers = lexed
        .tokens
        .iter()
        .filter(|token| matches!(token.kind, TokenKind::RParen | TokenKind::RBracket))
        .map(|token| token.span.start);
    let text = source.text();
    let mut unwrapped = String::with_capacity(text.len());
    let mut previous = 0;
    for closer in closers {
        // INVARIANT: token starts ascend and fall on character boundaries of `text`, so `get`
        // never refuses; were it to, `previous` stays and the text is copied with a later range.
        let Some(prefix) = text.get(previous..closer) else {
            continue;
        };
        let kept = prefix.trim_end_matches(char::is_whitespace);
        let trailing = prefix.get(kept.len()..).unwrap_or_default();
        unwrapped.push_str(if trailing.contains('\n') {
            kept
        } else {
            prefix
        });
        previous = closer;
    }
    unwrapped.push_str(text.get(previous..).unwrap_or_default());
    unwrapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `ob-` and the first 12 hex digits of SHA-256 over the module path, the declaration, the
/// kind and the normalized goal (`spec/12 §8`).
fn obligation_id(module: &str, declaration: &str, kind: ObligationKind, goal: &str) -> String {
    let digest =
        Sha256::digest(format!("{module}\n{declaration}\n{}\n{goal}", kind.as_str()).as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("ob-{}", hex.get(..12).unwrap_or(&hex))
}

/// ADR 0092, amendment of 2026-10-15, condition (c): whether the edit that restores a lock is
/// kept, given whether the lock's condition is within the encoding and, when the header
/// writes a condition, whether that one is. A header condition outside it is dropped from the
/// premise, so a conjunction with it would be dropped too, and the obligation stay refuted.
fn restorable(locked: bool, header: Option<bool>) -> bool {
    locked && header.unwrap_or(true)
}

/// A negated integer literal, `(- 2)`, as the literal `-2`, so that alignment and division by
/// it stay literal; any other term as it is.
fn literal_int(f: F) -> F {
    if let F::Op { op: "-", args } = &f
        && let [F::Int(digits)] = args.as_slice()
    {
        return match digits.strip_prefix('-') {
            Some(positive) => F::Int(positive.to_owned()),
            None if digits == "0" => F::Int("0".to_owned()),
            None => F::Int(format!("-{digits}")),
        };
    }
    f
}

/// The position of `TowardZero` among the variants of `Rounding`.
const TOWARD_ZERO: usize = 3;

/// `f` times the literal 10^k, a coefficient aligned to a scale k larger (ADR 0120 V2); a
/// literal coefficient stays a literal.
fn decimal_aligned(f: F, k: u8) -> F {
    if k == 0 {
        return f;
    }
    if let F::Int(text) = &f {
        // Ten to the k appends k zeros to the digits of a nonzero literal.
        if text
            .trim_start_matches('-')
            .trim_start_matches('0')
            .is_empty()
        {
            return f;
        }
        return F::Int(format!("{text}{}", "0".repeat(usize::from(k))));
    }
    F::op("*", vec![F::Int(pow10(k)), f])
}

/// 10^k in decimal digits, a literal of a decimal alignment (ADR 0120 V2).
fn pow10(k: u8) -> String {
    una_core::decimal::pow10(u32::from(k)).to_string()
}

/// The magnitude of `x` (ADR 0120 V2); that of a literal is a literal, so a quotient by it stays
/// linear.
fn magnitude(x: F) -> F {
    if let F::Int(text) = &x {
        return F::Int(text.trim_start_matches('-').to_owned());
    }
    F::op(
        "ite",
        vec![
            F::op(">=", vec![x.clone(), F::Int("0".to_owned())]),
            x.clone(),
            F::op("-", vec![x]),
        ],
    )
}

/// The magnitude form of ADR 0120 V2: the exact quotient `n / d` rounded to an integer by the
/// `Rounding` whose tag is `mode`, for `d` not zero. The magnitudes are divided, which floor,
/// truncating and Euclidean division agree on, so SMT-LIB's `div` and `mod` (or `i!div!Int`
/// and `i!mod!Int` for a divisor that is no literal) give the quotient q and the remainder r;
/// the rounded magnitude is q or q + 1 by the mode's case on r, written linearly, and the sign
/// is negative exactly when one of `n` and `d` is negative and `n` is not zero. The run time
/// of `una_core::decimal::round_div` computes the same value.
fn rounded_quotient(n: F, d: F, mode: &F) -> F {
    let zero = || F::Int("0".to_owned());
    let magnitude = |x: F| {
        F::op(
            "ite",
            vec![
                F::op(">=", vec![x.clone(), zero()]),
                x.clone(),
                F::op("-", vec![x]),
            ],
        )
    };
    let an = magnitude(n.clone());
    // A literal divisor's magnitude is a literal, so its quotient stays linear.
    let ad = match &d {
        F::Int(text) => F::Int(text.trim_start_matches('-').to_owned()),
        _ => magnitude(d.clone()),
    };
    let negative = F::and(vec![
        F::not(F::eq(n.clone(), zero())),
        F::not(F::eq(
            F::op("<", vec![n, zero()]),
            F::op("<", vec![d, zero()]),
        )),
    ]);
    let q = arithmetic(BinOp::Div, an.clone(), ad.clone());
    let r = arithmetic(BinOp::Mod, an, ad.clone());
    let nonzero = F::op(">", vec![r.clone(), zero()]);
    let twice = F::op("*", vec![F::Int("2".to_owned()), r]);
    let above = F::op(">", vec![twice.clone(), ad.clone()]);
    let tie = F::eq(twice, ad);
    let odd = F::eq(
        F::op("mod", vec![q.clone(), F::Int("2".to_owned())]),
        F::Int("1".to_owned()),
    );
    // In the order of `Rounding::ALL`.
    let ups = [
        F::or(vec![above.clone(), F::and(vec![tie.clone(), odd])]),
        F::or(vec![above.clone(), tie]),
        above,
        F::Bool(false),
        nonzero.clone(),
        F::and(vec![nonzero.clone(), F::not(negative.clone())]),
        F::and(vec![nonzero, negative.clone()]),
    ];
    let mut up = F::Bool(false);
    for (index, case) in ups.into_iter().enumerate().rev() {
        up = F::op(
            "ite",
            vec![F::eq(mode.clone(), F::Int(index.to_string())), case, up],
        );
    }
    let rounded = F::op(
        "ite",
        vec![up, F::op("+", vec![q.clone(), F::Int("1".to_owned())]), q],
    );
    F::op(
        "ite",
        vec![negative, F::op("-", vec![rounded.clone()]), rounded],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(base: Base) -> Type {
        Type::Base {
            base,
            refinements: Vec::new(),
            label: una_core::Label::public(),
        }
    }

    #[test]
    fn the_walks_of_a_type_reach_the_components_of_a_tuple() {
        // `spec/17 §4`: `(params..., result)` holds the declared result's nested positions.
        let list = |element: Type| {
            base(Base::Named {
                module: una_core::PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![element],
            })
        };
        let pos = Type::Base {
            base: Base::Int,
            refinements: vec![Refinement {
                name: "Pos".to_owned(),
                clause: Clause {
                    term: Term::Bool(true),
                    text: "true".to_owned(),
                    span: None,
                },
            }],
            label: una_core::Label::public(),
        };
        let function = Type::Fn {
            params: vec![base(Base::Int)],
            result: Box::new(base(Base::Int)),
            uses: Vec::new(),
            fails: None,
            label: una_core::Label::public(),
        };
        let held = |ty: Type| base(Base::Tuple(vec![base(Base::Int), ty]));
        assert!(states_refinement(&held(list(pos.clone()))));
        assert!(!states_refinement(&held(list(base(Base::Int)))));
        assert!(!states_refinement(&held(list(function))));
        assert_eq!(
            unrefined(&held(list(pos.clone()))),
            held(list(base(Base::Int)))
        );
        assert_eq!(
            substitute(
                &held(list(base(Base::Param("T".to_owned())))),
                &["T".to_owned()],
                std::slice::from_ref(&pos),
            ),
            held(list(pos.clone()))
        );
    }

    #[test]
    fn a_callee_promises_every_condition_that_it_writes_on_an_operation() {
        let (a, b) = (F::Bool(false), F::Bool(true));
        assert_eq!(promise(Vec::new()), None);
        assert_eq!(promise(vec![None]), Some(None));
        assert_eq!(promise(vec![Some(a.clone())]), Some(Some(a.clone())));
        assert_eq!(promise(vec![Some(a.clone()), None]), Some(Some(a.clone())));
        assert_eq!(
            promise(vec![Some(a.clone()), Some(b.clone())]),
            Some(Some(F::op("and", vec![a, b])))
        );
    }

    #[test]
    fn a_negated_literal_is_the_literal_of_the_opposite_value() {
        // #2862: a negative folded constant negates to its magnitude, never to `--5`, and a
        // value too large for `i128` fits no range.
        assert_eq!(negated("5"), "-5");
        assert_eq!(negated("-5"), "5");
        assert_eq!(negated("0"), "0");
        assert_eq!(negated("-128"), "128");
        assert!(fits(&negated("-127"), -128, 127));
        assert!(!fits(&negated("-128"), -128, 127));
        assert!(!fits(&negated("5"), 0, 255));
        assert!(fits(&negated("0"), 0, 255));
        assert!(!fits("-340282366920938463463374607431768211457", -128, 127));
        assert!(fits_word(&negated("-4611686018427387903")));
        assert!(!fits_word(&negated("-4611686018427387904")));
    }

    #[test]
    fn a_binder_of_some_paths_is_tied_to_them_and_one_bound_before_them_to_none() {
        // #3075: two branches bind `rest`, as `rest` and `rest%2`. Each is tied to the path
        // that binds it; a parameter, a binder of the hypotheses before the paths and
        // `result`, which every path mentions, are tied to none and show on every path.
        let load = "u!Kind_m_Load";
        let weight = |owner: F| F::App {
            fun: SmtFun {
                name: "u!f!m!Load!weight".to_owned(),
                args: vec![load.to_owned()],
                result: "Int".to_owned(),
                role: FunRole::Field {
                    module: "m".to_owned(),
                    kind: "Load".to_owned(),
                    variant: 0,
                    index: 0,
                    variants: 1,
                },
            },
            args: vec![owner],
        };
        let n = var("n", "Int");
        let limit = var("limit", "Int");
        let result = var("result", "Int");
        let mut entry = Ctx::default();
        std::rc::Rc::make_mut(&mut entry.types).insert("n".to_owned(), base(Base::Int));
        entry.assume(F::op(">=", vec![limit.clone(), int("0")]));
        let paths = [
            F::and(vec![
                F::op(">", vec![n.clone(), limit.clone()]),
                F::eq(result.clone(), weight(var("rest", load))),
            ]),
            F::and(vec![
                F::op("<=", vec![n, limit]),
                F::eq(result, weight(var("rest%2", load))),
            ]),
        ];
        assert_eq!(
            path_binders(&entry, &[], &paths),
            BTreeMap::from([("rest".to_owned(), vec![0]), ("rest%2".to_owned(), vec![1])])
        );
        assert_eq!(root_binder(&weight(var("rest%2", load))), Some("rest%2"));
        assert_eq!(root_binder(&int("1")), None);
        // One path ties nothing: its binders are on the only path there is.
        assert!(path_binders(&entry, &[], &paths[..1]).is_empty());
        // Review F1: a path whose leaf has no value, as a tail loop's, does not mention
        // `result`; the goal and `result` are outside the paths, so it stays on every path.
        let goal = F::not(F::op(">=", vec![var("result", "Int"), int("3")]));
        let result = var("result", "Int");
        let mixed = [
            F::eq(var("result", "Int"), weight(var("rest", load))),
            F::op(">", vec![var("n", "Int"), int("0")]),
        ];
        assert_eq!(
            path_binders(&entry, &[], &mixed).get("result"),
            Some(&vec![0])
        );
        assert_eq!(
            path_binders(&entry, &[&goal, &result], &mixed).get("result"),
            None
        );
        assert_eq!(binder_number(&weight(var("rest%2", load))), 2);
        assert_eq!(binder_number(&var("rest", load)), 0);
    }

    #[test]
    fn a_binder_of_some_paths_of_a_join_is_tied_to_them_at_each_join() {
        // #3088: `const weight = if compact` with `1`, else `const inner = if fragile` with
        // `const rest = large()` and `rest.weight`, else `4`, then `inner`. Neither branch is
        // in tail position: the joins hold their paths only as a disjunction. `rest` is tied
        // to the inner join's first path and to the outer join's second; `inner` to the outer
        // join's second; a binder in scope before a join, to none.
        let program = Program::default();
        let index = Index::new(&program);
        let sources = SourceDb::new();
        let mut walker = Walker::new(&index, &sources, "m", SourceLayout::Joined);
        let load = "u!Kind_m_Load";
        let rest_weight = F::App {
            fun: SmtFun {
                name: "u!f!m!Load!weight".to_owned(),
                args: vec![load.to_owned()],
                result: "Int".to_owned(),
                role: FunRole::Field {
                    module: "m".to_owned(),
                    kind: "Load".to_owned(),
                    variant: 0,
                    index: 0,
                    variants: 1,
                },
            },
            args: vec![var("rest", load)],
        };
        let compact = var("compact", "Bool");
        let fragile = var("fragile", "Bool");
        let inner = var("inner", "Int");
        let weight = var("weight", "Int");
        let mut ctx = Ctx::default();
        for name in ["compact", "fragile"] {
            std::rc::Rc::make_mut(&mut ctx.types).insert(name.to_owned(), base(Base::Bool));
        }
        // The inner join, in the outer join's second branch, once `inner` is bound.
        let mut inner_ctx = ctx.clone();
        inner_ctx.assume(F::not(compact.clone()));
        std::rc::Rc::make_mut(&mut inner_ctx.types).insert("inner".to_owned(), base(Base::Int));
        let inner_paths = vec![
            F::and(vec![
                fragile.clone(),
                F::eq(rest_weight.clone(), int("5")),
                F::eq(inner.clone(), rest_weight.clone()),
            ]),
            F::and(vec![F::not(fragile), F::eq(inner.clone(), int("4"))]),
        ];
        walker.tie_join(&inner_ctx, &inner_paths);
        assert_eq!(
            walker.join_binders,
            BTreeMap::from([("rest".to_owned(), vec![vec![0]])])
        );
        assert_eq!(walker.join_paths, [inner_paths[0].clone()]);
        // The outer join. Its second path holds the inner join, so it mentions `rest` too.
        let mut outer_ctx = ctx.clone();
        std::rc::Rc::make_mut(&mut outer_ctx.types).insert("weight".to_owned(), base(Base::Int));
        let outer_paths = vec![
            F::and(vec![compact.clone(), F::eq(weight.clone(), int("1"))]),
            F::and(vec![
                F::not(compact.clone()),
                F::or(inner_paths.clone()),
                F::eq(weight.clone(), inner.clone()),
            ]),
        ];
        walker.tie_join(&outer_ctx, &outer_paths);
        assert_eq!(
            walker.join_binders,
            BTreeMap::from([
                ("inner".to_owned(), vec![vec![1]]),
                ("rest".to_owned(), vec![vec![0], vec![1]]),
            ])
        );
        assert_eq!(
            walker.join_paths,
            [inner_paths[0].clone(), outer_paths[1].clone()]
        );
        // A join of one path ties nothing.
        walker.tie_join(&outer_ctx, &outer_paths[..1]);
        assert_eq!(walker.join_paths.len(), 2);
        // The shown `rest.weight` carries both levels, and the obligation asks for both paths,
        // which its query declares.
        let query = Query {
            assertions: vec![
                F::or(outer_paths.clone()),
                F::not(F::op(">=", vec![weight.clone(), int("3")])),
            ],
            ..Query::default()
        };
        let (shown, join_paths) = walker.shown(&query, &outer_ctx, &BTreeMap::new());
        let joins_of = |term: &F| {
            shown
                .iter()
                .find(|shown| &shown.term == term)
                .map(|shown| shown.joins.clone())
        };
        assert_eq!(joins_of(&rest_weight), Some(vec![vec![0], vec![1]]));
        assert_eq!(joins_of(&compact), Some(Vec::new()));
        assert_eq!(joins_of(&weight), Some(Vec::new()));
        assert_eq!(join_paths, [inner_paths[0].clone(), outer_paths[1].clone()]);
        // A query that does not declare every name of a path does not ask for it: the term is
        // tied to no join, as before #3088, and the query's declarations stay the same.
        let query = Query {
            assertions: vec![F::not(F::op(">=", vec![rest_weight.clone(), int("3")]))],
            ..Query::default()
        };
        let (shown, join_paths) = walker.shown(&query, &outer_ctx, &BTreeMap::new());
        assert!(join_paths.is_empty());
        assert!(shown.iter().all(|shown| shown.joins.is_empty()));
        assert!(!declares(
            &inner_paths[0],
            &BTreeSet::from([&Const {
                name: "rest".to_owned(),
                sort: load.to_owned(),
                role: ConstRole::Plain,
            }]),
            &BTreeSet::from(["u!f!m!Load!weight"]),
        ));
    }

    #[test]
    fn a_tuple_sort_has_a_short_name_that_tells_its_components_apart() {
        // #333: the same components give the same name, any difference gives another, and the
        // length does not grow with the number of components.
        let ints = |n: usize| base(Base::Tuple(vec![base(Base::Int); n]));
        let mixed = base(Base::Tuple(vec![base(Base::Int), base(Base::Bool)]));
        let swapped = base(Base::Tuple(vec![base(Base::Bool), base(Base::Int)]));
        assert_eq!(sort(&ints(2)), sort(&ints(2)));
        assert_ne!(sort(&ints(2)), sort(&mixed));
        assert_ne!(sort(&mixed), sort(&swapped));
        assert_ne!(sort(&ints(2)), sort(&ints(3)));
        assert!(sort(&ints(2)).starts_with("i!Tuple2!"));
        assert_eq!(sort(&ints(1000)).len(), "i!Tuple1000!".len() + 32);
        let nested = base(Base::Tuple(vec![ints(2), base(Base::Int)]));
        let flat = base(Base::Tuple(vec![
            base(Base::Int),
            base(Base::Int),
            base(Base::Int),
        ]));
        assert_ne!(sort(&nested), sort(&flat));
    }

    fn int(digits: &str) -> F {
        F::Int(digits.to_owned())
    }

    fn var(name: &str, sort: &str) -> F {
        F::Const(Const {
            name: name.to_owned(),
            sort: sort.to_owned(),
            role: ConstRole::Plain,
        })
    }

    /// A package whose user names include `names`: parameters of `f`, fields of its record
    /// kind and kinds of their own, all of them in its clauses, next to a sum whose variants
    /// share a field name with different types and have a field named `tag`.
    fn namespace_program(names: &[String], span: Span) -> Program {
        let int = || base_type(Base::Int);
        let text = || base_type(Base::Text);
        let named = |name: &str| {
            base_type(Base::Named {
                module: "m".to_owned(),
                name: name.to_owned(),
                args: Vec::new(),
            })
        };
        let option = base_type(Base::Named {
            module: una_core::PRELUDE_MODULE.to_owned(),
            name: "Option".to_owned(),
            args: vec![int()],
        });
        let kind = |name: &str| una_core::Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        };
        let var = |name: &str| Term::Var(name.to_owned());
        let eq = |left: Term, right: Term| Term::Binary {
            op: BinOp::Eq,
            left: Box::new(left),
            right: Box::new(right),
        };
        let clause = |term: Term| Clause {
            term,
            text: String::new(),
            span: Some(span),
        };
        // User names that equal the encoder's names, with and without their prefixes.
        let mut user: Vec<String> = [
            "tag",
            "len",
            "lit",
            "path!1",
            "unit",
            "value",
            "failure",
            "div",
            "mod",
            "mul",
            "lt",
            "result",
            "Text",
            "Unit",
            "Hashed",
            "Fn",
            "Unknown",
            "List_Int",
            "Option_Int",
        ]
        .iter()
        .map(|n| (*n).to_owned())
        .collect();
        user.extend(names.iter().cloned());
        let record_fields: Vec<(String, Type)> = user.iter().map(|n| (n.clone(), int())).collect();
        let mut decls = vec![
            Decl::Data {
                name: "K".to_owned(),
                params: Vec::new(),
                variants: vec![
                    DataVariant {
                        name: "Stamp".to_owned(),
                        fields: vec![("tag".to_owned(), int())],
                    },
                    DataVariant {
                        name: "Label".to_owned(),
                        fields: vec![("size".to_owned(), text())],
                    },
                    DataVariant {
                        name: "Circle".to_owned(),
                        fields: vec![("size".to_owned(), int())],
                    },
                ],
                record: false,
            },
            Decl::Data {
                name: "Rec".to_owned(),
                params: Vec::new(),
                variants: vec![DataVariant {
                    name: "Rec".to_owned(),
                    fields: record_fields,
                }],
                record: true,
            },
        ];
        // Predicates named like the encoder's functions, one opaque and one reflect.
        for (name, formula) in [("tag", None), ("len", Some(eq(var("unit"), var("unit"))))] {
            decls.push(Decl::Pred {
                name: name.to_owned(),
                reflect: formula.is_some(),
                params: vec![("unit".to_owned(), int())],
                body: Expr::Atom {
                    atom: Atom::Bool(true),
                    span,
                },
                formula,
                span,
            });
        }
        // Kinds named like the encoder's sorts.
        for name in ["Text", "Unit", "Hashed", "Fn", "Unknown", "Option"] {
            decls.push(Decl::Data {
                name: name.to_owned(),
                params: Vec::new(),
                variants: vec![DataVariant {
                    name: name.to_owned(),
                    fields: Vec::new(),
                }],
                record: false,
            });
        }
        let mut params: Vec<(Name, Type)> = user.iter().map(|n| (n.clone(), int())).collect();
        params.push(("r".to_owned(), named("Rec")));
        params.push(("k".to_owned(), named("K")));
        params.push(("o".to_owned(), option));
        params.push(("s".to_owned(), text()));
        params.push(("h".to_owned(), base_type(Base::Hashed)));
        for name in ["Text", "Unit", "Hashed", "Fn", "Unknown", "Option"] {
            params.push((format!("v{name}"), named(name)));
        }
        let mut requires: Vec<Term> = user.iter().map(|n| eq(var(n), var(n))).collect();
        for (index, name) in user.iter().enumerate() {
            let field = Term::Field {
                value: Box::new(var("r")),
                kind: kind("Rec"),
                field: name.clone(),
                index,
            };
            requires.push(eq(field.clone(), field));
        }
        for name in ["Text", "Unit", "Hashed", "Fn", "Unknown", "Option"] {
            let value = var(&format!("v{name}"));
            requires.push(Term::Is {
                value: Box::new(value),
                ctor: Ctor {
                    kind: kind(name),
                    name: name.to_owned(),
                    index: 0,
                },
            });
        }
        requires.push(eq(Term::Len(Box::new(var("s"))), Term::Int("3".to_owned())));
        requires.push(eq(var("s"), Term::Text("tag".to_owned())));
        requires.push(Term::Binary {
            op: BinOp::Lt,
            left: Box::new(var("s")),
            right: Box::new(Term::Text("lit".to_owned())),
        });
        requires.push(eq(
            Term::Binary {
                op: BinOp::Mul,
                left: Box::new(var("mul")),
                right: Box::new(var("lt")),
            },
            var("mod"),
        ));
        let some = Ctor {
            kind: una_core::Path {
                module: una_core::PRELUDE_MODULE.to_owned(),
                name: "Option".to_owned(),
            },
            name: "Some".to_owned(),
            index: 0,
        };
        let payload = Term::Field {
            value: Box::new(var("o")),
            kind: some.kind.clone(),
            field: "value".to_owned(),
            index: 0,
        };
        requires.push(Term::Is {
            value: Box::new(var("o")),
            ctor: some,
        });
        requires.push(eq(payload.clone(), payload));
        requires.push(eq(var("h"), var("h")));
        for predicate in ["tag", "len"] {
            requires.push(Term::Call {
                predicate: kind(predicate),
                args: vec![var("unit")],
            });
        }
        let arm = |index: usize, bind: &str, body: Expr| una_core::Arm {
            ctor: Ctor {
                kind: kind("K"),
                name: String::new(),
                index,
            },
            binds: vec![Some(bind.to_owned())],
            body,
        };
        let returned = |atom: Atom| Expr::Atom { atom, span };
        let divide = Expr::Let {
            name: "q".to_owned(),
            ty: int(),
            value: Box::new(Bound::Rhs(Rhs::Prim {
                prim: Prim::Div,
                args: vec![Atom::Var("div".to_owned()), Atom::Var("mod".to_owned())],
                arg_spans: vec![span, span],
                span,
            })),
            body: Box::new(Expr::Let {
                name: "u".to_owned(),
                ty: base_type(Base::Unit),
                value: Box::new(Bound::Rhs(Rhs::Atom(Atom::Unit))),
                body: Box::new(returned(Atom::Var("q".to_owned()))),
                span,
                written: false,
            }),
            span,
            written: false,
        };
        let body = Expr::Case {
            scrutinee: Atom::Var("k".to_owned()),
            arms: vec![
                arm(0, "tag%2", returned(Atom::Var("tag%2".to_owned()))),
                arm(1, "size", returned(Atom::Int("1".to_owned()))),
                arm(2, "size%2", divide),
            ],
            otherwise: None,
        };
        let positive = Term::Binary {
            op: BinOp::Gt,
            left: Box::new(Term::Result),
            right: Box::new(Term::Int("0".to_owned())),
        };
        decls.push(Decl::Fun(Box::new(Fun {
            name: "f".to_owned(),
            type_params: Vec::new(),
            constraints: Vec::new(),
            params,
            result: int(),
            edits: 0,
            uses: Vec::new(),
            uses_of: Vec::new(),
            locks: Vec::new(),
            fails: None,
            error: None,
            requires: requires.into_iter().map(clause).collect(),
            ensures: vec![clause(positive)],
            body,
            span,
            public: true,
        })));
        Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls,
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        }
    }

    /// A program whose function `f` returns `result` from a `together for` that no `let`
    /// binds, so that no binder's type checks its values (#2858).
    fn unbound_together_program(result: Type, span: Span) -> Program {
        let int = || base_type(Base::Int);
        let task = Expr::Atom {
            atom: Atom::Int("0".to_owned()),
            span,
        };
        let body = Expr::TogetherFor {
            source: Box::new(LoopSource::Range {
                low: Atom::Int("1".to_owned()),
                high: Atom::Int("3".to_owned()),
                inclusive: true,
            }),
            var: Box::new(("i".to_owned(), int())),
            task: Box::new(task),
            span,
        };
        Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls: vec![Decl::Fun(Box::new(Fun {
                    name: "f".to_owned(),
                    type_params: Vec::new(),
                    constraints: Vec::new(),
                    params: Vec::new(),
                    result,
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
                }))],
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        }
    }

    #[test]
    fn a_path_with_no_value_that_no_rule_checks_is_refused_at_a_refined_position() {
        // #2858: a leaf with no value whose values nothing checked is never skipped. Into a
        // refined element it gives an obligation outside the encoding, which is never proven;
        // into a type with no refinement, function type or type argument it gives none.
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let list = |element: Type| {
            base_type(Base::Named {
                module: una_core::PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![element],
            })
        };
        let positive = Type::Base {
            base: Base::Int,
            refinements: vec![Refinement {
                name: "Pos".to_owned(),
                clause: Clause {
                    term: Term::Binary {
                        op: BinOp::Gt,
                        left: Box::new(Term::It),
                        right: Box::new(Term::Int("0".to_owned())),
                    },
                    text: "it > 0".to_owned(),
                    span: Some(span),
                },
            }],
            label: una_core::Label::public(),
        };
        let refined = unbound_together_program(list(positive), span);
        let obligations = super::obligations(&refined, &sources, SourceLayout::Joined).unwrap();
        let unchecked: Vec<&Obligation> = obligations
            .iter()
            .filter(|o| o.site.unknown.is_some())
            .collect();
        assert_eq!(unchecked.len(), 1, "{obligations:?}");
        assert_eq!(unchecked[0].kind, ObligationKind::Refinement);
        assert!(
            unchecked[0]
                .site
                .unknown
                .as_deref()
                .is_some_and(|reason| reason.starts_with("tier 1 cannot follow")),
            "{obligations:?}"
        );
        let plain = unbound_together_program(base_type(Base::Int), span);
        let obligations = super::obligations(&plain, &sources, SourceLayout::Joined).unwrap();
        assert!(
            obligations.iter().all(|o| o.site.unknown.is_none()),
            "{obligations:?}"
        );
    }

    /// `Int` with the refinement `it > 0`.
    fn positive_int(span: Span) -> Type {
        Type::Base {
            base: Base::Int,
            refinements: vec![Refinement {
                name: "Pos".to_owned(),
                clause: Clause {
                    term: Term::Binary {
                        op: BinOp::Gt,
                        left: Box::new(Term::It),
                        right: Box::new(Term::Int("0".to_owned())),
                    },
                    text: "it > 0".to_owned(),
                    span: Some(span),
                },
            }],
            label: una_core::Label::public(),
        }
    }

    /// The kind `name` of the module `m` at `args`.
    fn kind_at(name: &str, args: Vec<Type>) -> Type {
        base_type(Base::Named {
            module: "m".to_owned(),
            name: name.to_owned(),
            args,
        })
    }

    /// A program whose function `f` binds the result of `called(<atom>)`. With `declared`,
    /// `called` has one parameter of that type, and the call is the handler of a failure, so
    /// that `error` is a value with no type; without it, no declaration is called `called`.
    /// Its kinds are `Tree[T]`, which holds a list of itself, `Sink[T]`, whose field is a
    /// function of `T`, and `Holder`, whose field is a function.
    fn call_program(declared: Option<Type>, atom: Atom, span: Span) -> Program {
        let int = || base_type(Base::Int);
        let param = || base_type(Base::Param("T".to_owned()));
        let function = |of: Type| Type::Fn {
            params: vec![of],
            result: Box::new(int()),
            uses: Vec::new(),
            fails: None,
            label: una_core::Label::public(),
        };
        let data = |name: &str, params: Vec<String>, fields: Vec<(String, Type)>| Decl::Data {
            name: name.to_owned(),
            params,
            variants: vec![DataVariant {
                name: name.to_owned(),
                fields,
            }],
            record: true,
        };
        let t = || vec!["T".to_owned()];
        let trees = base_type(Base::Named {
            module: una_core::PRELUDE_MODULE.to_owned(),
            name: "List".to_owned(),
            args: vec![kind_at("Tree", vec![param()])],
        });
        let mut decls = vec![
            data(
                "Tree",
                t(),
                vec![("item".to_owned(), param()), ("kids".to_owned(), trees)],
            ),
            data("Sink", t(), vec![("take".to_owned(), function(param()))]),
            data(
                "Holder",
                Vec::new(),
                vec![("take".to_owned(), function(int()))],
            ),
        ];
        let returned = |atom: Atom| Expr::Atom { atom, span };
        let call = Expr::Let {
            name: "r".to_owned(),
            ty: int(),
            value: Box::new(Bound::Rhs(Rhs::Call {
                function: una_core::Path {
                    module: "m".to_owned(),
                    name: "called".to_owned(),
                },
                type_args: Vec::new(),
                args: vec![atom],
                arg_spans: vec![span],
                span,
            })),
            body: Box::new(returned(Atom::Var("r".to_owned()))),
            span,
            written: false,
        };
        let fun = |name: &str, params: Vec<(String, Type)>, body: Expr| {
            Decl::Fun(Box::new(Fun {
                name: name.to_owned(),
                type_params: Vec::new(),
                constraints: Vec::new(),
                params,
                result: int(),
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
        };
        let one = || returned(Atom::Int("1".to_owned()));
        let body = match declared {
            Some(ty) => {
                decls.push(fun("called", vec![("e".to_owned(), ty)], one()));
                Expr::Handle {
                    body: Box::new(one()),
                    error: "error".to_owned(),
                    handler: Box::new(call),
                }
            }
            None => call,
        };
        decls.push(fun("f", Vec::new(), body));
        Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls,
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        }
    }

    /// A program whose function `f(n, each)`, with `uses of each`, writes the conditions `n > 10`
    /// and `n > 0` on the operation `write` of `@log`, and performs it, calls `g(n)`, which
    /// writes the same two, and calls `each(n)`, at `places` in that order.
    fn two_condition_program(places: [Span; 3]) -> Program {
        let int = || base_type(Base::Int);
        let [performed, called, applied] = places;
        let path = |name: &str| una_core::Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        };
        let above = |least: &str| Clause {
            term: Term::Binary {
                op: BinOp::Gt,
                left: Box::new(Term::Var("n".to_owned())),
                right: Box::new(Term::Int(least.to_owned())),
            },
            text: format!("n > {least}"),
            span: None,
        };
        let uses = || {
            vec![Use {
                cap: "log".to_owned(),
                capability: "Log".to_owned(),
                ops: vec!["write".to_owned()],
                gives: Vec::new(),
                conds: vec![
                    ("write".to_owned(), above("10")),
                    ("write".to_owned(), above("0")),
                ],
            }]
        };
        let n = || vec![Atom::Var("n".to_owned())];
        let bind = |name: &str, value: Rhs, span: Span, body: Expr| Expr::Let {
            name: name.to_owned(),
            ty: int(),
            value: Box::new(Bound::Rhs(value)),
            body: Box::new(body),
            span,
            written: false,
        };
        let one = || Expr::Atom {
            atom: Atom::Int("1".to_owned()),
            span: performed,
        };
        let body = bind(
            "a",
            Rhs::Op {
                cap: "log".to_owned(),
                capability: "Log".to_owned(),
                capability_path: path("Log"),
                op: "write".to_owned(),
                args: n(),
                arg_spans: vec![performed],
                labels: vec![una_core::Label::public()],
                outcome: una_core::Label::public(),
                span: performed,
            },
            performed,
            bind(
                "b",
                Rhs::Call {
                    function: path("g"),
                    type_args: Vec::new(),
                    args: n(),
                    arg_spans: vec![called],
                    span: called,
                },
                called,
                bind(
                    "c",
                    Rhs::Apply {
                        callee: Atom::Var("each".to_owned()),
                        args: n(),
                        arg_spans: vec![applied],
                        span: applied,
                    },
                    applied,
                    one(),
                ),
            ),
        );
        let each = Type::Fn {
            params: vec![int()],
            result: Box::new(int()),
            uses: Vec::new(),
            fails: None,
            label: una_core::Label::public(),
        };
        let fun = |name: &str, params: Vec<(String, Type)>, uses_of: Vec<String>, body: Expr| {
            Decl::Fun(Box::new(Fun {
                name: name.to_owned(),
                type_params: Vec::new(),
                constraints: Vec::new(),
                params,
                result: int(),
                edits: 0,
                uses: uses(),
                uses_of,
                locks: Vec::new(),
                fails: None,
                error: None,
                requires: Vec::new(),
                ensures: Vec::new(),
                body,
                span: performed,
                public: true,
            }))
        };
        let count = || ("n".to_owned(), int());
        let write = una_core::CapOp {
            name: "write".to_owned(),
            params: vec![("n".to_owned(), int())],
            result: int(),
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            accepts: None,
        };
        let decls = vec![
            Decl::Cap {
                name: "Log".to_owned(),
                ops: vec![write],
            },
            fun("g", vec![count()], Vec::new(), one()),
            fun(
                "f",
                vec![count(), ("each".to_owned(), each)],
                vec!["each".to_owned()],
                body,
            ),
        ];
        Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls,
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        }
    }

    #[test]
    fn a_body_is_held_to_every_condition_that_its_header_writes_on_an_operation() {
        // The checker refuses such a header (U1002, `spec/05 §9` rule 8). The verifier reads
        // every condition all the same: at the operation, at a call and at a call of a
        // `uses of` parameter; and the callee promises both.
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", b"module m\n");
        let places = [0, 1, 2].map(|at| Span::new(file, at, at + 1));
        let program = two_condition_program(places);
        let all = super::obligations(&program, &sources, SourceLayout::Joined).unwrap();
        let charged: Vec<_> = all
            .iter()
            .filter(|o| o.kind == ObligationKind::EffectCondition)
            .collect();
        for place in places {
            let mut goals: Vec<&str> = charged
                .iter()
                .filter(|o| o.source == place)
                .map(|o| o.goal.as_str())
                .collect();
            goals.sort_unstable();
            assert_eq!(goals, ["n > 0", "n > 10"], "{place:?}");
        }
        assert_eq!(charged.len(), 6);
        // Each goal at the call follows from the callee's two conditions, so the query of each
        // holds the other one, which only the premise writes.
        let [_, called, _] = places;
        for obligation in charged.iter().filter(|o| o.source == called) {
            let query = obligation.query.text();
            for least in ["10", "0"] {
                assert!(query.contains(&format!(" {least})")), "{least}: {query}");
            }
        }
    }

    /// How many obligations of `program` say that tier 1 cannot follow a value.
    fn not_followed(program: &Program, sources: &SourceDb) -> usize {
        super::obligations(program, sources, SourceLayout::Joined)
            .unwrap()
            .iter()
            .filter(|o| {
                o.site
                    .unknown
                    .as_deref()
                    .is_some_and(|reason| reason.starts_with("tier 1 cannot follow"))
            })
            .count()
    }

    #[test]
    fn a_value_with_no_type_is_refused_only_where_its_refinements_count() {
        // `error` has no type in Core. It enters a type whose arguments state nothing, a
        // recursive kind's and a kind's that holds a function included, and is refused where a
        // refinement, a function type, an argument that is not covariant or one that is not
        // known is, at any depth.
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let int = || base_type(Base::Int);
        let tree = |of: Type| kind_at("Tree", vec![of]);
        let into = |target: Type| {
            let program = call_program(Some(target), Atom::Var("error".to_owned()), span);
            not_followed(&program, &sources)
        };
        for target in [
            int(),
            tree(int()),
            tree(tree(int())),
            tree(kind_at("Holder", Vec::new())),
            base_type(Base::Param("E".to_owned())),
        ] {
            assert_eq!(into(target.clone()), 0, "{target:?}");
        }
        for target in [
            tree(positive_int(span)),
            tree(tree(positive_int(span))),
            tree(Type::Fn {
                params: vec![int()],
                result: Box::new(int()),
                uses: Vec::new(),
                fails: None,
                label: una_core::Label::public(),
            }),
            kind_at("Sink", vec![int()]),
            tree(kind_at("Sink", vec![int()])),
            // A type parameter or an open type says nothing of what it stands for.
            tree(base_type(Base::Param("E".to_owned()))),
            tree(tree(base_type(Base::Unknown))),
            // A kind that no declaration describes may hold its argument anywhere.
            kind_at("Missing", vec![int()]),
        ] {
            assert_eq!(into(target.clone()), 1, "{target:?}");
        }
    }

    #[test]
    fn a_call_of_a_function_that_is_not_found_stops_the_verification() {
        // A call whose function no declaration of Core describes: nothing says which types its
        // arguments enter, nor what it requires, so nothing is reported as verified (U8001).
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let program = call_program(None, Atom::Int("1".to_owned()), span);
        assert_eq!(
            super::obligations(&program, &sources, SourceLayout::Joined).map(|all| all.len()),
            Err(Problem::UnresolvedCallee {
                name: "m.called".to_owned(),
                what: "function",
            })
        );
    }

    /// The symbols a query declares or defines, in order.
    fn declared(query: &str) -> Vec<String> {
        query
            .lines()
            .filter_map(|line| {
                let rest = line
                    .strip_prefix("(declare-sort ")
                    .or_else(|| line.strip_prefix("(declare-fun "))
                    .or_else(|| line.strip_prefix("(define-fun "))?;
                rest.split(' ')
                    .next()
                    .map(|s| s.trim_matches('|').to_owned())
            })
            .collect()
    }

    #[test]
    fn user_names_never_share_a_symbol_with_the_encoder() {
        // ADR 0038 D8 and `spec/12 §4`: user symbols start with `u!` and the encoder's with
        // `i!`. The first program collects the encoder's symbols; the second declares user
        // names equal to every one of them, and no query declares one symbol twice.
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let first = namespace_program(&[], span);
        let mut internal: BTreeSet<String> = BTreeSet::new();
        let obligations = super::obligations(&first, &sources, SourceLayout::Joined).unwrap();
        assert!(obligations.len() >= 2, "{}", obligations.len());
        for obligation in &obligations {
            for symbol in declared(&obligation.query.text()) {
                if symbol.starts_with("i!") {
                    internal.insert(symbol);
                }
            }
        }
        for expected in [
            "i!Text",
            "i!Hashed",
            "i!Unit",
            "i!Option_Int",
            "i!tag!u!Kind_m_K",
            "i!tag!i!Option_Int",
            "i!f!value!i!Option_Int",
            "i!len!i!Text",
            "i!lt!Text",
            "i!mul!Int",
            "i!div!Int",
            "i!lit!746167",
            "i!v!path!1",
            "i!v!unit",
        ] {
            assert!(internal.contains(expected), "{expected} in {internal:?}");
        }
        let names: Vec<String> = internal.iter().cloned().collect();
        let second = namespace_program(&names, span);
        let obligations = super::obligations(&second, &sources, SourceLayout::Joined).unwrap();
        let mut users = 0;
        for obligation in &obligations {
            // No symbol stands for two things: a declaration is emitted once per symbol, so two
            // functions or constants sharing one would be merged silently (R-009, R-019).
            let mut meaning: BTreeMap<String, String> = BTreeMap::new();
            for term in obligation.query.applications() {
                let (symbol, what) = match &term {
                    F::App { fun, .. } => (
                        fun.name.clone(),
                        format!("fun {:?} {:?} {:?}", fun.args, fun.result, fun.role),
                    ),
                    F::Const(c) => (c.symbol(), format!("const {} {:?}", c.sort, c.role)),
                    _ => continue,
                };
                if let Some(first) = meaning.insert(symbol.clone(), what.clone()) {
                    assert_eq!(first, what, "{symbol} stands for two things");
                }
            }
            let text = obligation.query.text();
            let symbols = declared(&text);
            let unique: BTreeSet<&String> = symbols.iter().collect();
            assert_eq!(unique.len(), symbols.len(), "{text}");
            for symbol in &symbols {
                assert!(
                    symbol.starts_with("u!") || symbol.starts_with("i!"),
                    "{symbol} has no namespace in {text}"
                );
            }
            users += symbols
                .iter()
                .filter(|s| {
                    names
                        .iter()
                        .any(|n| s.ends_with(n.as_str()) && s.starts_with("u!"))
                })
                .count();
        }
        // Every internal symbol reappears as a user binder or field, in the user namespace.
        assert!(users >= names.len(), "{users} < {}", names.len());
        // Variants sharing the field `size` with two types have two functions (R-019).
        let all: String = obligations.iter().map(|o| o.query.text()).collect();
        assert!(all.contains("u!f!size!Label!u!Kind_m_K"), "{all}");
        assert!(all.contains("u!f!size!Circle!u!Kind_m_K"), "{all}");
        assert!(all.contains("u!f!tag!Stamp!u!Kind_m_K"), "{all}");
    }

    /// `f(a: Int, b: Int) -> Int` whose body computes `a + b`, binds the literal
    /// `4611686018427387904`, negates `a` where the source writes `-x` and the literal `5`
    /// where it writes `-5`, and returns `a + b`, in a package of `profile`.
    fn int_program(text: &str, file: una_syntax::FileId, profile: Profile) -> Program {
        let at = |part: &str| {
            let start = text.find(part).unwrap();
            Span::new(file, start, start + part.len())
        };
        let int = || base(Base::Int);
        let sum = at("a + b");
        let (a, b) = (
            Span::new(file, sum.start, sum.start + 1),
            Span::new(file, sum.end - 1, sum.end),
        );
        let neg = at("-x");
        let x = Span::new(file, neg.start + 1, neg.end);
        let small = at("-5");
        let five = Span::new(file, small.start + 1, small.end);
        let var = |name: &str| Atom::Var(name.to_owned());
        let bind = |name: &str, value: Rhs, span: Span, body: Expr| Expr::Let {
            name: name.to_owned(),
            ty: int(),
            value: Box::new(Bound::Rhs(value)),
            body: Box::new(body),
            span,
            written: false,
        };
        let body = bind(
            "%1",
            Rhs::Prim {
                prim: Prim::Add,
                args: vec![var("a"), var("b")],
                arg_spans: vec![a, b],
                span: sum,
            },
            sum,
            bind(
                "%2",
                Rhs::Atom(Atom::Int("4611686018427387904".to_owned())),
                at("4611686018427387904"),
                bind(
                    "%3",
                    Rhs::Prim {
                        prim: Prim::Neg,
                        args: vec![var("a")],
                        arg_spans: vec![x],
                        span: neg,
                    },
                    neg,
                    bind(
                        "%4",
                        Rhs::Prim {
                            prim: Prim::Neg,
                            args: vec![Atom::Int("5".to_owned())],
                            arg_spans: vec![five],
                            span: small,
                        },
                        small,
                        Expr::Atom {
                            atom: var("%1"),
                            span: sum,
                        },
                    ),
                ),
            ),
        );
        Program {
            profile,
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls: vec![Decl::Fun(Box::new(Fun {
                    name: "f".to_owned(),
                    type_params: Vec::new(),
                    constraints: Vec::new(),
                    params: vec![("a".to_owned(), int()), ("b".to_owned(), int())],
                    result: int(),
                    edits: 0,
                    uses: Vec::new(),
                    uses_of: Vec::new(),
                    locks: Vec::new(),
                    fails: None,
                    error: None,
                    requires: Vec::new(),
                    ensures: Vec::new(),
                    body,
                    span: Span::new(file, 0, 1),
                    public: false,
                }))],
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        }
    }

    #[test]
    fn int_arithmetic_of_a_systems_package_has_overflow_obligations() {
        // ADR 0109 rule 3, `spec/18 §3`: in `systems`, `a + b`, `-x` and a literal outside the
        // tagged range each carry an `overflow` obligation, with the goal `<exact> in
        // -4611686018427387904..4611686018427387903` and a guard that bounds the operands;
        // the literal's goal is ground, and `-5` is a literal in range, with none. In `app`,
        // none of them carries one (rule 2.1).
        let text = "a + b\n4611686018427387904\n-x\n-5\n";
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", text.as_bytes());
        let range = "-4611686018427387904..4611686018427387903";
        let systems = int_program(text, file, Profile::Systems);
        let obligations = super::obligations(&systems, &sources, SourceLayout::Joined).unwrap();
        let overflow: Vec<(&str, Option<&str>, bool, bool)> = obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::Overflow)
            .map(|o| {
                (
                    o.goal.as_str(),
                    o.site.guard.as_deref(),
                    o.site.int,
                    o.site.ground,
                )
            })
            .collect();
        let sum_goal = format!("a + b in {range}");
        let literal_goal = format!("4611686018427387904 in {range}");
        let neg_goal = format!("-x in {range}");
        // The guards bound the operands, never the result (ADR 0109 rule 3).
        let half = "-2305843009213693952..2305843009213693951";
        let sum_guard = format!("a in {half} and b in {half}");
        let neg_guard = "x in -4611686018427387903..4611686018427387903";
        assert_eq!(
            overflow,
            [
                (sum_goal.as_str(), Some(sum_guard.as_str()), true, false),
                (literal_goal.as_str(), None, true, true),
                (neg_goal.as_str(), Some(neg_guard), true, false),
            ]
        );
        // The literal's query is `not (least <= 2^62 <= greatest)`, refuted by any model.
        let literal = obligations.iter().find(|o| o.goal == literal_goal).unwrap();
        assert!(
            literal.query.text().contains("4611686018427387904"),
            "{}",
            literal.query.text()
        );
        // The repairs of an `Int` site are rule 3's, the guard first.
        let refuted = crate::run::Outcome {
            status: una_diag::ObligationStatus::Refuted,
            reason: None,
            cached: false,
            path: None,
            bindings: Vec::new(),
            division: None,
            values_error: None,
        };
        let sum = obligations.iter().find(|o| o.goal == sum_goal).unwrap();
        let diagnostics = crate::report::diagnostics(
            std::slice::from_ref(sum),
            std::slice::from_ref(&refuted),
            &sources,
            una_diag::ManifestKind::Toml,
        );
        let repairs: Vec<&str> = diagnostics[0]
            .repairs
            .iter()
            .map(|r| r.description.as_str())
            .collect();
        let guard = format!("guard the operation with `if {sum_guard}`");
        assert_eq!(
            repairs,
            [
                guard.as_str(),
                "bound the operands with a refined kind, as `kind Small = Int where it >= 0 and it <= 1000` for a parameter or a field, so that the exact result stays in the range",
                "give the values a fixed-width type, as `I64`, converting them explicitly",
                "if wrapping or saturating is meant, give the values a fixed-width type and use its `wrapping_add`, `saturating_add` or their siblings",
            ]
        );
        // A ground goal has no repair (R-021) and no counterexample.
        let diagnostics = crate::report::diagnostics(
            std::slice::from_ref(literal),
            std::slice::from_ref(&refuted),
            &sources,
            una_diag::ManifestKind::Toml,
        );
        assert_eq!(diagnostics[0].code, una_diag::Code::U5001);
        assert!(diagnostics[0].repairs.is_empty());
        assert!(diagnostics[0].counterexample.is_none());
        let app = int_program(text, file, Profile::App);
        let obligations = super::obligations(&app, &sources, SourceLayout::Joined).unwrap();
        assert!(
            obligations
                .iter()
                .all(|o| o.kind != ObligationKind::Overflow),
            "{:?}",
            obligations.iter().map(|o| &o.goal).collect::<Vec<_>>()
        );
    }

    #[test]
    fn decimal_operations_of_a_systems_package_have_overflow_obligations() {
        // ADR 0120 rule 19: in `systems`, each coefficient that an operation computes, an
        // aligned operand before the result, carries an `overflow` obligation whose goal is the
        // tagged range, written by value at the coefficient's scale, with a guard that bounds
        // the operands by value. A comparison of one scale, or with a literal that fits once
        // aligned, `coefficient()`, a negated literal and `to_decimal()` of an `Int` carry
        // none. In `app`, no operation does.
        let text = "x + z\nx * y\nx * 100.0\n-x\n-2.5\nx.abs()\nx.widen(scale: 4)\nz.rescale_exact(scale: 2)\nx == y\nx < z\nx > 0.5\nx.coefficient()\nu.to_decimal()\ni.to_decimal()\nx.widen(scale: 38)\n";
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", text.as_bytes());
        let decimal = |scale: u8| base(Base::Decimal(scale));
        let var = |name: &str| Atom::Var(name.to_owned());
        let literal = |coefficient: &str, scale: u8| Atom::Decimal {
            coefficient: coefficient.to_owned(),
            scale,
        };
        // Each operation as it is written, with its operands' texts.
        let operations = [
            (
                "x + z",
                DecimalOp::Add(2, 4),
                decimal(4),
                vec![("x", var("x")), ("z", var("z"))],
            ),
            (
                "x * y",
                DecimalOp::Mul,
                decimal(4),
                vec![("x", var("x")), ("y", var("y"))],
            ),
            (
                "x * 100.0",
                DecimalOp::Mul,
                decimal(3),
                vec![("x", var("x")), ("100.0", literal("1000", 1))],
            ),
            ("-x", DecimalOp::Neg, decimal(2), vec![("x", var("x"))]),
            (
                "-2.5",
                DecimalOp::Neg,
                decimal(1),
                vec![("2.5", literal("25", 1))],
            ),
            ("x.abs()", DecimalOp::Abs, decimal(2), vec![("x", var("x"))]),
            (
                "x.widen(scale: 4)",
                DecimalOp::Widen(2, 4),
                decimal(4),
                vec![("x", var("x"))],
            ),
            (
                "z.rescale_exact(scale: 2)",
                DecimalOp::RescaleExact(4, 2),
                decimal(2),
                vec![("z", var("z"))],
            ),
            (
                "x == y",
                DecimalOp::Eq(2, 2),
                base(Base::Bool),
                vec![("x", var("x")), ("y", var("y"))],
            ),
            (
                "x < z",
                DecimalOp::Lt(2, 4),
                base(Base::Bool),
                vec![("x", var("x")), ("z", var("z"))],
            ),
            (
                "x > 0.5",
                DecimalOp::Gt(2, 1),
                base(Base::Bool),
                vec![("x", var("x")), ("0.5", literal("5", 1))],
            ),
            (
                "x.coefficient()",
                DecimalOp::Coefficient,
                base(Base::Int),
                vec![("x", var("x"))],
            ),
            (
                "u.to_decimal()",
                DecimalOp::FromInt,
                decimal(0),
                vec![("u", var("u"))],
            ),
            (
                "i.to_decimal()",
                DecimalOp::FromInt,
                decimal(0),
                vec![("i", var("i"))],
            ),
            (
                "x.widen(scale: 38)",
                DecimalOp::Widen(2, 38),
                decimal(38),
                vec![("x", var("x"))],
            ),
        ];
        let whole = Span::new(file, 0, 1);
        let mut body = Expr::Atom {
            atom: Atom::Unit,
            span: whole,
        };
        for (index, (written, op, ty, operands)) in operations.iter().enumerate().rev() {
            let start = text.find(written).unwrap();
            let span = Span::new(file, start, start + written.len());
            let arg_spans = operands
                .iter()
                .map(|(operand, _)| {
                    let at = start + written.find(operand).unwrap();
                    Span::new(file, at, at + operand.len())
                })
                .collect();
            body = Expr::Let {
                name: format!("%{index}"),
                ty: ty.clone(),
                value: Box::new(Bound::Rhs(Rhs::Prim {
                    prim: Prim::Decimal(*op),
                    args: operands.iter().map(|(_, atom)| atom.clone()).collect(),
                    arg_spans,
                    span,
                })),
                body: Box::new(body),
                span,
                written: false,
            };
        }
        let program = |profile: Profile| Program {
            profile,
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls: vec![Decl::Fun(Box::new(Fun {
                    name: "f".to_owned(),
                    type_params: Vec::new(),
                    constraints: Vec::new(),
                    params: vec![
                        ("x".to_owned(), decimal(2)),
                        ("y".to_owned(), decimal(2)),
                        ("z".to_owned(), decimal(4)),
                        ("u".to_owned(), base(Base::Fixed(IntType::U64))),
                        ("i".to_owned(), base(Base::Int)),
                    ],
                    result: base(Base::Unit),
                    edits: 0,
                    uses: Vec::new(),
                    uses_of: Vec::new(),
                    locks: Vec::new(),
                    fails: None,
                    error: None,
                    requires: Vec::new(),
                    ensures: Vec::new(),
                    body: body.clone(),
                    span: whole,
                    public: false,
                }))],
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        };
        let systems = program(Profile::Systems);
        let obligations = super::obligations(&systems, &sources, SourceLayout::Joined).unwrap();
        let overflow: Vec<(&str, Option<&str>)> = obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::Overflow)
            .map(|o| {
                assert!(o.site.decimal && !o.site.int, "{}", o.goal);
                (o.goal.as_str(), o.site.guard.as_deref())
            })
            .collect();
        // 2^62 is 4611686018427387904, and 2^61 - 1 is 2305843009213693951.
        assert_eq!(
            overflow,
            [
                (
                    "x aligned to scale 4 in -461168601842738.7904..461168601842738.7903",
                    Some(
                        "x >= -230584300921369.39 and x <= 230584300921369.39 and z >= -230584300921369.3951 and z <= 230584300921369.3951"
                    ),
                ),
                (
                    "x + z in -461168601842738.7904..461168601842738.7903",
                    Some(
                        "x >= -230584300921369.39 and x <= 230584300921369.39 and z >= -230584300921369.3951 and z <= 230584300921369.3951"
                    ),
                ),
                ("x * y in -461168601842738.7904..461168601842738.7903", None),
                (
                    "x * 100.0 in -4611686018427387.904..4611686018427387.903",
                    Some("x >= -46116860184273.87 and x <= 46116860184273.87"),
                ),
                (
                    "-x in -46116860184273879.04..46116860184273879.03",
                    Some("x >= -46116860184273879.03 and x <= 46116860184273879.03"),
                ),
                (
                    "x.abs() in -46116860184273879.04..46116860184273879.03",
                    Some("x >= -46116860184273879.03 and x <= 46116860184273879.03"),
                ),
                (
                    "x.widen(scale: 4) in -461168601842738.7904..461168601842738.7903",
                    Some("x >= -461168601842738.79 and x <= 461168601842738.79"),
                ),
                (
                    "z.rescale_exact(scale: 2) in -46116860184273879.04..46116860184273879.03",
                    Some("z >= -461168601842738.7903 and z <= 461168601842738.7903"),
                ),
                (
                    "x aligned to scale 4 in -461168601842738.7904..461168601842738.7903",
                    Some("x >= -461168601842738.79 and x <= 461168601842738.79"),
                ),
                (
                    "u.to_decimal() in -4611686018427387904..4611686018427387903",
                    Some("u in -4611686018427387904..4611686018427387903"),
                ),
                (
                    "x.widen(scale: 38) in -0.00000000000000000004611686018427387904..0.00000000000000000004611686018427387903",
                    None,
                ),
            ]
        );
        // The repairs name no fixed-width type and no wrapping, which a decimal has not.
        let refuted = crate::run::Outcome {
            status: una_diag::ObligationStatus::Refuted,
            reason: None,
            cached: false,
            path: None,
            bindings: Vec::new(),
            division: None,
            values_error: None,
        };
        let negation = obligations
            .iter()
            .find(|o| o.goal.starts_with("-x in"))
            .unwrap();
        let diagnostics = crate::report::diagnostics(
            std::slice::from_ref(negation),
            std::slice::from_ref(&refuted),
            &sources,
            una_diag::ManifestKind::Toml,
        );
        let repairs: Vec<&str> = diagnostics[0]
            .repairs
            .iter()
            .map(|r| r.description.as_str())
            .collect();
        assert_eq!(
            repairs,
            [
                "guard the operation with `if x >= -46116860184273879.03 and x <= 46116860184273879.03`",
                "bound the operands with a refined kind, as `kind Amount = Decimal[2] in -999_999.99..999_999.99` for a parameter or a field, so that the exact result stays in the range",
            ]
        );
        let app = program(Profile::App);
        let obligations = super::obligations(&app, &sources, SourceLayout::Joined).unwrap();
        assert!(
            obligations
                .iter()
                .all(|o| o.kind != ObligationKind::Overflow)
        );
    }

    #[test]
    fn a_dependency_module_is_verified_under_its_own_profile() {
        // ADR 0122 rule 50, ADR 0109 amendment of 2026-10-19: each package is checked under
        // its own profile. A `systems` dependency's module under an `app` root keeps its
        // `overflow` obligations, and an `app` dependency's module under a `systems` root has
        // none; a module without a profile of its own has the root's.
        let text = "a + b\n4611686018427387904\n-x\n-5\n";
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", text.as_bytes());
        let overflows = |root: Profile, own: Option<Profile>| {
            let mut program = int_program(text, file, root);
            for module in &mut program.modules {
                module.profile = own;
            }
            super::obligations(&program, &sources, SourceLayout::Joined)
                .unwrap()
                .iter()
                .filter(|o| o.kind == ObligationKind::Overflow)
                .count()
        };
        // `a + b`, the literal and `-x`, as in the root of a `systems` package.
        assert_eq!(overflows(Profile::App, Some(Profile::Systems)), 3);
        assert_eq!(overflows(Profile::Systems, None), 3);
        assert_eq!(overflows(Profile::Systems, Some(Profile::Systems)), 3);
        assert_eq!(overflows(Profile::Systems, Some(Profile::App)), 0);
        assert_eq!(overflows(Profile::App, None), 0);
    }

    #[test]
    fn abs_as_a_function_value_is_unknown_with_no_query() {
        // ADR 0109 rule 3: `abs` used as a value in a `systems` package, the lambda that stands
        // for it at the reference, has an `overflow` obligation unknown by construction: its
        // reason and its one repair are fixed, and `verify` sends no query, so a solver that
        // does not exist is never started. In `app` there is none.
        let text = "xs.map(each: abs)\n";
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", text.as_bytes());
        let start = text.find("abs").unwrap();
        let at = Span::new(file, start, start + 3);
        let int = || base(Base::Int);
        let program = |profile: Profile| Program {
            profile,
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls: vec![Decl::Fun(Box::new(Fun {
                    name: "f".to_owned(),
                    type_params: Vec::new(),
                    constraints: Vec::new(),
                    params: Vec::new(),
                    result: base(Base::Unit),
                    edits: 0,
                    uses: Vec::new(),
                    uses_of: Vec::new(),
                    locks: Vec::new(),
                    fails: None,
                    error: None,
                    requires: Vec::new(),
                    ensures: Vec::new(),
                    body: Expr::Let {
                        name: "%1".to_owned(),
                        ty: base(Base::Unit),
                        value: Box::new(Bound::Rhs(Rhs::Lambda {
                            params: vec![("x".to_owned(), int())],
                            body: Box::new(Expr::Atom {
                                atom: Atom::Var("x".to_owned()),
                                span: at,
                            }),
                            function: Some(una_core::Path {
                                module: una_core::PRELUDE_MODULE.to_owned(),
                                name: "abs".to_owned(),
                            }),
                        })),
                        body: Box::new(Expr::Atom {
                            atom: Atom::Unit,
                            span: at,
                        }),
                        span: at,
                        written: false,
                    },
                    span: Span::new(file, 0, 1),
                    public: false,
                }))],
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        };
        let systems = program(Profile::Systems);
        let obligations = super::obligations(&systems, &sources, SourceLayout::Joined).unwrap();
        let reason = "the operands of `abs` have no bounds at this use";
        let repair =
            "write the call inside a lambda, `fn(x) -> abs(x)`, so its operand's bounds apply";
        let overflow: Vec<&Obligation> = obligations
            .iter()
            .filter(|o| o.kind == ObligationKind::Overflow)
            .collect();
        assert_eq!(overflow.len(), 1, "{obligations:?}");
        assert_eq!(overflow[0].source, at);
        assert_eq!(overflow[0].site.unknown.as_deref(), Some(reason));
        assert_eq!(overflow[0].site.flow.as_deref(), Some(repair));
        // No solver can run: the obligation unknown by construction must send no query.
        #[derive(Debug)]
        struct Unavailable;
        impl crate::solver::Solver for Unavailable {
            fn version(&self) -> Result<String, String> {
                Err("no solver in this test".to_owned())
            }
            fn describe(&self) -> String {
                "no solver".to_owned()
            }
            fn library_digest(&self) -> String {
                String::new()
            }
            fn run(
                &self,
                _: &str,
                _: std::time::Duration,
                _: Option<&std::sync::atomic::AtomicBool>,
            ) -> Result<crate::solver::Raw, String> {
                Err("no solver in this test".to_owned())
            }
        }
        let settings = crate::run::Settings {
            solver: std::sync::Arc::new(Unavailable),
            lock: crate::run::Lock {
                text: String::new(),
                solver_version: "0.0.0".to_owned(),
                step_budget: 1,
                random_seed: 0,
            },
            wallclock: std::time::Duration::from_secs(1),
            cache: None,
            cancel: None,
        };
        let outcomes = crate::run::verify(&obligations, &settings).unwrap();
        assert_eq!(outcomes.len(), obligations.len());
        assert!(outcomes.iter().all(|o| !o.cached));
        let index = obligations
            .iter()
            .position(|o| o.kind == ObligationKind::Overflow)
            .unwrap();
        assert_eq!(outcomes[index].status, una_diag::ObligationStatus::Unknown);
        assert_eq!(outcomes[index].reason.as_deref(), Some(reason));
        let diagnostics = crate::report::diagnostics(
            std::slice::from_ref(overflow[0]),
            std::slice::from_ref(&outcomes[index]),
            &sources,
            una_diag::ManifestKind::Toml,
        );
        assert_eq!(diagnostics[0].code, una_diag::Code::U5002);
        assert_eq!(
            diagnostics[0].message,
            format!(
                "overflow obligation `abs in -4611686018427387904..4611686018427387903` could not be proven ({reason})"
            )
        );
        let repairs: Vec<&str> = diagnostics[0]
            .repairs
            .iter()
            .map(|r| r.description.as_str())
            .collect();
        assert_eq!(repairs, [repair]);
        let app = program(Profile::App);
        let obligations = super::obligations(&app, &sources, SourceLayout::Joined).unwrap();
        assert!(
            obligations
                .iter()
                .all(|o| o.kind != ObligationKind::Overflow)
        );
    }

    #[test]
    fn a_kind_the_package_declares_is_never_a_prelude_kind() {
        // R-010: tier 0 rejects a module named `prelude` (U1009); the verifier still takes the
        // variants of a kind the package declares from the declaration.
        let variant = |name: &str| DataVariant {
            name: name.to_owned(),
            fields: Vec::new(),
        };
        let program = Program {
            modules: vec![una_core::Module {
                path: una_core::PRELUDE_MODULE.to_owned(),
                decls: vec![Decl::Data {
                    name: "KeyError".to_owned(),
                    params: Vec::new(),
                    variants: vec![
                        variant("UnknownKey"),
                        variant("Revoked"),
                        variant("Expired"),
                    ],
                    record: false,
                }],
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        };
        let index = Index::new(&program);
        assert_eq!(index.variant_names("prelude", "KeyError").len(), 3);
        assert_eq!(index.variant_names("prelude", "FileError").len(), 3);
        let empty = Program::default();
        let index = Index::new(&empty);
        assert_eq!(
            index.variant_names("prelude", "KeyError"),
            vec!["UnknownKey"]
        );
    }

    #[test]
    fn every_field_of_the_prelude_s_kinds_has_its_type() {
        // The verifier reads Core's table of the prelude's kinds, which `una-check` compares
        // with the prelude's declarations: each field that the table names has a type here.
        let program = Program::default();
        let index = Index::new(&program);
        let argument = |position: usize| match position {
            0 => base_type(Base::Bool),
            _ => base_type(Base::Text),
        };
        let mut data = Vec::new();
        for kind in una_core::PRELUDE_ENGINE_KINDS {
            let ty = Type::Base {
                base: Base::Named {
                    module: una_core::PRELUDE_MODULE.to_owned(),
                    name: kind.to_owned(),
                    args: vec![argument(0), argument(1)],
                },
                refinements: Vec::new(),
                label: una_core::Label::public(),
            };
            let Some(variants) = una_core::prelude_variants(kind) else {
                assert_eq!(index.field_type(&ty, 0, 0), None, "{kind}");
                continue;
            };
            data.push(kind);
            for (variant, (name, fields)) in variants.iter().enumerate() {
                for (position, (field, held)) in fields.iter().enumerate() {
                    let expected = match held {
                        una_core::PreludeField::Arg(of) => argument(*of),
                        una_core::PreludeField::Int => base_type(Base::Int),
                    };
                    assert_eq!(
                        index.field_type(&ty, variant, position),
                        Some(expected),
                        "{kind}.{name}.{field}"
                    );
                }
                assert_eq!(
                    index.field_type(&ty, variant, fields.len()),
                    None,
                    "{kind}.{name}"
                );
            }
            assert_eq!(index.is_record("prelude", kind), kind == "Entry", "{kind}");
        }
        assert_eq!(
            data,
            [
                "Entry",
                "Option",
                "Result",
                "FileError",
                "KeyError",
                "ParseError"
            ]
        );
    }

    #[test]
    fn a_kind_core_does_not_declare_is_recorded_at_every_lookup() {
        // #407: a `Named` that resolves to no declaration, no table of the prelude and no
        // opaque kind of the prelude is recorded at each lookup, never skipped silently.
        let program = Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls: vec![Decl::Data {
                    name: "Here".to_owned(),
                    params: Vec::new(),
                    variants: vec![DataVariant {
                        name: "Only".to_owned(),
                        fields: Vec::new(),
                    }],
                    record: false,
                }],
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        };
        let named = |module: &str, name: &str| Type::Base {
            base: Base::Named {
                module: module.to_owned(),
                name: name.to_owned(),
                args: Vec::new(),
            },
            refinements: Vec::new(),
            label: una_core::Label::public(),
        };
        type Lookup<'l> = &'l dyn Fn(&Index<'_>, &str, &str);
        let lookups: [Lookup<'_>; 4] = [
            &|index, module, name| {
                index.prelude_kind(module, name);
            },
            &|index, module, name| {
                index.variant_names(module, name);
            },
            &|index, module, name| {
                index.payload_free(module, name);
            },
            &|index, module, name| {
                index.field_type(&named(module, name), 0, 0);
            },
        ];
        for lookup in lookups {
            let index = Index::new(&program);
            lookup(&index, "m", "Gone");
            lookup(&index, "prelude", "Gone");
            lookup(&index, "", "Here");
            assert_eq!(
                index.unresolved(),
                vec![
                    ("".to_owned(), "Here".to_owned()),
                    ("m".to_owned(), "Gone".to_owned()),
                    ("prelude".to_owned(), "Gone".to_owned()),
                ]
            );
            let index = Index::new(&program);
            lookup(&index, "m", "Here");
            for prelude in [
                "Option",
                "Result",
                "FileError",
                "KeyError",
                "List",
                "Map",
                "Entry",
                "ParseError",
            ] {
                lookup(&index, "prelude", prelude);
            }
            assert_eq!(index.unresolved(), Vec::<(String, String)>::new());
        }
    }

    #[test]
    fn the_type_parameters_in_a_tuple_are_replaced() {
        // The result of a generic function with `edit` parameters is a tuple (`spec/17 §4`).
        let list = |of: Type| {
            base_type(Base::Named {
                module: una_core::PRELUDE_MODULE.to_owned(),
                name: "List".to_owned(),
                args: vec![of],
            })
        };
        let tuple = |types: Vec<Type>| base_type(Base::Tuple(types));
        let param = base_type(Base::Param("T".to_owned()));
        assert_eq!(
            substitute(
                &tuple(vec![list(param)]),
                &["T".to_owned()],
                &[base_type(Base::Int)]
            ),
            tuple(vec![list(base_type(Base::Int))])
        );
    }

    #[test]
    fn every_field_of_a_prelude_kind_has_its_type() {
        // One table, `una_core::prelude_variants`, gives the fields of the kinds that Core IR
        // does not declare: each field has a type, and one past the last has none.
        let program = Program::default();
        let index = Index::new(&program);
        let args = vec![base_type(Base::Text), base_type(Base::Bool)];
        for name in una_core::PRELUDE_ENGINE_KINDS {
            let ty = Type::Base {
                base: Base::Named {
                    module: una_core::PRELUDE_MODULE.to_owned(),
                    name: name.to_owned(),
                    args: args.clone(),
                },
                refinements: Vec::new(),
                label: una_core::Label::public(),
            };
            let variants = una_core::prelude_variants(name).unwrap_or_default();
            let names: Vec<&str> = variants.iter().map(|(variant, _)| *variant).collect();
            assert_eq!(index.variant_names("prelude", name), names, "{name}");
            for (variant, (_, fields)) in variants.iter().enumerate() {
                for (position, (field, held)) in fields.iter().enumerate() {
                    let expected = match held {
                        PreludeField::Arg(argument) => args[*argument].clone(),
                        PreludeField::Int => base_type(Base::Int),
                    };
                    let found = index.held_type(&ty, variant, position);
                    assert_eq!(found, Some(expected), "{name}.{field}");
                }
                assert_eq!(index.field_type(&ty, variant, fields.len()), None);
            }
        }
        assert!(index.untyped.borrow().is_empty());
        // The encoding does not look into two of them, whatever the table holds.
        let unread: Vec<&str> = una_core::PRELUDE_ENGINE_KINDS
            .into_iter()
            .filter(|name| !index.looks_into("prelude", name))
            .collect();
        assert_eq!(unread, ["Entry", "ParseError"]);
        // A field that is held and has no type is recorded, whatever its owner.
        assert_eq!(index.held_type(&base_type(Base::Int), 0, 1), None);
        assert_eq!(
            index.untyped.take(),
            BTreeSet::from([("Int".to_owned(), 0, 1)])
        );
    }

    #[test]
    fn capabilities_are_looked_up_by_qualified_identity() {
        // ADR 0038 D6: a user capability `Files` is not `std.host.Files`, and two capabilities
        // of one name in two modules keep their own contracts.
        let read = |ensures: Vec<Clause>| CapOp {
            name: "read".to_owned(),
            params: vec![("path".to_owned(), base_type(Base::Text))],
            result: base_type(Base::Text),
            fails: None,
            error: None,
            requires: Vec::new(),
            ensures,
            accepts: None,
        };
        let nonempty = Clause {
            term: Term::Bool(true),
            text: "result.len > 0".to_owned(),
            span: None,
        };
        let files = |ensures| Decl::Cap {
            name: "Files".to_owned(),
            ops: vec![read(ensures)],
        };
        let program = Program {
            modules: vec![
                una_core::Module {
                    path: "aaa".to_owned(),
                    decls: vec![files(vec![nonempty])],
                    examples: Vec::new(),
                    constants: Vec::new(),
                    ..una_core::Module::default()
                },
                una_core::Module {
                    path: "bbb".to_owned(),
                    decls: vec![files(Vec::new())],
                    examples: Vec::new(),
                    constants: Vec::new(),
                    ..una_core::Module::default()
                },
            ],
            library: Vec::new(),
            host: vec![files(Vec::new())],
            condition_edits: Vec::new(),
            ..Program::default()
        };
        let index = Index::new(&program);
        let ensures = |module: &str| {
            let path = una_core::Path {
                module: module.to_owned(),
                name: "Files".to_owned(),
            };
            index.operation(&path, "read").map(|op| op.ensures.len())
        };
        assert_eq!(ensures(una_core::HOST_MODULE), Some(0));
        assert_eq!(ensures("aaa"), Some(1));
        assert_eq!(ensures("bbb"), Some(0));
        assert_eq!(ensures("ccc"), None);
    }

    #[test]
    fn formulas_show_as_source_with_the_parentheses_of_the_precedence_table() {
        // `spec/01 §7`: the hypotheses of `una obligations` read as Una.
        let program = Program::default();
        let index = Index::new(&program);
        let sources = SourceDb::new();
        let mut walker = Walker::new(&index, &sources, "m", SourceLayout::Joined);
        let (a, b, c) = (var("a", "Int"), var("b", "Int"), var("c", "Int"));
        let low = F::op("<=", vec![int("0"), a.clone()]);
        let high = F::op("<", vec![a.clone(), int("20")]);
        walker
            .defs
            .insert("%t0".to_owned(), F::op("+", vec![a.clone(), int("1")]));
        walker
            .temps
            .insert("%t1".to_owned(), "f(x, \"a b\")".to_owned());
        walker.temps.insert("%t2".to_owned(), "g(x) + 1".to_owned());
        let option = kind_sort("prelude", "Option", &["Int".to_owned()]);
        let tag = F::App {
            fun: SmtFun {
                name: format!("tag!{option}"),
                args: vec![option.clone()],
                result: "Int".to_owned(),
                role: FunRole::Tag {
                    module: "prelude".to_owned(),
                    kind: "Option".to_owned(),
                    variants: 2,
                },
            },
            args: vec![var("o", &option)],
        };
        let cases = [
            (
                F::op("*", vec![F::op("+", vec![a.clone(), b.clone()]), int("2")]),
                "(a + b) * 2",
            ),
            (
                F::op("-", vec![a.clone(), F::op("-", vec![b.clone(), c.clone()])]),
                "a - (b - c)",
            ),
            (
                F::op("-", vec![F::op("-", vec![a.clone(), b.clone()]), c.clone()]),
                "a - b - c",
            ),
            (F::op("-", vec![int("-1")]), "-(-1)"),
            (F::not(F::eq(a.clone(), b.clone())), "a != b"),
            (
                F::not(F::op(
                    "ite",
                    vec![low.clone(), high.clone(), F::Bool(false)],
                )),
                "not a in 0..<20",
            ),
            (
                F::op("ite", vec![low.clone(), F::Bool(true), high.clone()]),
                "0 <= a or a < 20",
            ),
            (
                F::not(F::op("ite", vec![low.clone(), F::Bool(true), high.clone()])),
                "not (0 <= a or a < 20)",
            ),
            (
                F::op(
                    "=>",
                    vec![F::op("=>", vec![low.clone(), high.clone()]), low.clone()],
                ),
                "(0 <= a implies a < 20) implies 0 <= a",
            ),
            (
                F::op(
                    "ite",
                    vec![
                        low.clone(),
                        F::op("+", vec![a.clone(), b.clone()]),
                        c.clone(),
                    ],
                ),
                "if 0 <= a then a + b else c",
            ),
            (F::eq(tag.clone(), int("1")), "o is None"),
            (F::not(F::eq(tag, int("0"))), "not o is Some"),
            (F::op("*", vec![var("%t0", "Int"), int("2")]), "(a + 1) * 2"),
            (
                F::op("*", vec![var("%t1", "Int"), var("%t2", "Int")]),
                "f(x, \"a b\") * (g(x) + 1)",
            ),
        ];
        for (formula, shown) in cases {
            assert_eq!(walker.show_formula(&formula), shown);
        }
    }

    /// The goal of the toolshelf example's obligation on one line, and the same goal as the
    /// canonical form of edition 0.4 wraps it.
    const INLINE_GOAL: &str = "Checkout(tool: Tool(name: \"saw\", deposit: 15), member: Member(name: \"Bo\", holding: 3), due: 10).member.holding > 0";
    const WRAPPED_GOAL: &str = "Checkout(tool: Tool(name: \"saw\", deposit: 15), member: Member(name: \"Bo\", holding: 3\n  ), due: 10).member.holding > 0";

    fn toolshelf_id(goal: &str) -> String {
        obligation_id(
            "toolshelf.tools",
            "toolshelf.tools.example \"bringing a tool back frees a place\"",
            ObligationKind::Precondition,
            goal,
        )
    }

    #[test]
    fn editions_0_1_to_0_3_keep_their_goal_normalization_and_ids() {
        // `spec/12 §8`, ADR 0125 amendment of 2026-10-25: the goal of editions 0.1 to 0.3
        // collapses white space, exactly as before soft wrapping, so the ids of the same
        // sources are the ids they had: these are the ids of the rule before it.
        for goal in [
            INLINE_GOAL,
            WRAPPED_GOAL,
            "f(\"a  b\")",
            "f(value )",
            "f(value,\n  1\n)",
            "f(value) -- a  comment",
        ] {
            assert_eq!(
                normalized_goal(goal, SourceLayout::Joined),
                goal.split_whitespace().collect::<Vec<_>>().join(" "),
                "{goal}"
            );
        }
        assert_eq!(
            toolshelf_id(&normalized_goal(INLINE_GOAL, SourceLayout::Joined)),
            "ob-436d76f3dbf7"
        );
        // A line break before a closer, which a comment inside a line may keep in these
        // editions, still counts as a space there, as it always did.
        assert_eq!(
            toolshelf_id(&normalized_goal(WRAPPED_GOAL, SourceLayout::Joined)),
            "ob-4b9498c40ba5"
        );
    }

    #[test]
    fn edition_0_4_erases_the_layout_of_a_wrapped_line() {
        // The closer of a wrapped group changes neither the goal nor the id in edition 0.4.
        assert_eq!(
            normalized_goal(WRAPPED_GOAL, SourceLayout::Wrapped),
            normalized_goal(INLINE_GOAL, SourceLayout::Joined)
        );
        assert_eq!(
            toolshelf_id(&normalized_goal(WRAPPED_GOAL, SourceLayout::Wrapped)),
            "ob-436d76f3dbf7"
        );
        // A closer inside a text literal is no token: its space stays.
        assert_ne!(unwrap_layout("f(\"x )\")"), unwrap_layout("f(\"x)\")"));
        assert_ne!(unwrap_layout("f(\"x ]\")"), unwrap_layout("f(\"x]\")"));
        for unchanged in [
            "f(\"a  b\")",
            "f(\"a \\\"b\")",
            "f(\"{value}  )\")",
            r#"f("outer {g("inner ) ]")}  )")"#,
            "f(value )",
            "f(value) -- a  comment",
        ] {
            assert_eq!(
                unwrap_layout(unchanged),
                unchanged.split_whitespace().collect::<Vec<_>>().join(" "),
                "{unchanged}"
            );
        }
        for size in [16, 256, 4096] {
            let wrapped = (0..size)
                .map(|index| format!("f(value,\n  {index}\n)"))
                .collect::<Vec<_>>()
                .join(" + ");
            let inline = (0..size)
                .map(|index| format!("f(value, {index})"))
                .collect::<Vec<_>>()
                .join(" + ");
            assert_eq!(unwrap_layout(&wrapped), inline);
        }
    }

    #[test]
    fn c_a_restoration_needs_both_conditions_within_the_encoding() {
        // ADR 0092, amendment of 2026-10-15, condition (c). The checker rejects a condition
        // outside the encoding first (U2014 in a header, U7002 in a lock), so this is pinned
        // here rather than by a program.
        assert!(restorable(true, None));
        assert!(restorable(true, Some(true)));
        assert!(!restorable(true, Some(false)));
        assert!(!restorable(false, None));
        assert!(!restorable(false, Some(true)));
    }

    #[test]
    fn the_tags_of_a_field_term_name_each_variant_between_it_and_its_binder() {
        let field = |name: &str, owner: F, variant: usize, variants: usize| F::App {
            fun: SmtFun {
                name: name.to_owned(),
                args: vec![owner.sort()],
                result: "Rec".to_owned(),
                role: FunRole::Field {
                    module: "m".to_owned(),
                    kind: name.to_owned(),
                    variant,
                    index: 0,
                    variants,
                },
            },
            args: vec![owner],
        };
        let o = var("o", "Opt");
        let some = field("Opt", o.clone(), 0, 2);
        let rec = field("Pair", some.clone(), 0, 1);
        let left = field("Side", rec.clone(), 1, 3);
        // A field of a record adds no test of its own, and keeps the ones of its owners.
        let of_o = F::eq(tag_of(&o, "m", "Opt", 2), int("0"));
        let of_rec = F::eq(tag_of(&rec, "m", "Side", 3), int("1"));
        assert_eq!(value_conditions(&o), Some(Vec::new()));
        assert_eq!(value_conditions(&some), Some(vec![of_o.clone()]));
        assert_eq!(value_conditions(&rec), Some(vec![of_o.clone()]));
        assert_eq!(value_conditions(&left), Some(vec![of_o, of_rec]));
    }

    /// Every place of this module that builds a function of a query, by its name and its role.
    /// A new one is added here with its condition in [`has_value`]: whether it has a value at
    /// every argument, and, if not, where it has one.
    #[test]
    fn every_function_of_a_query_has_its_condition_stated() {
        let source = include_str!("generate.rs");
        let code = source.split("\n#[cfg(test)]\nmod tests").next().unwrap();
        let mut lines = code.lines().map(str::trim);
        let mut built = Vec::new();
        while let Some(line) = lines.next() {
            if line == "fun: SmtFun {" {
                let name = lines.next().unwrap();
                let role = lines.find_map(|line| line.strip_prefix("role: ")).unwrap();
                built.push((name.trim_end_matches(','), role.trim_end_matches(',')));
            }
        }
        let expected = [
            (r#"name: name.to_owned()"#, "FunRole::Predicate"),
            (r#"name: fmt.beyond().to_owned()"#, "FunRole::Other"),
            (r#"name: symbol"#, "FunRole::Field {"),
            (r#"name: "i!contains!i!Text".to_owned()"#, "FunRole::Other"),
            (r#"name: format!("i!to_int!{sort}")"#, "FunRole::Other"),
            (r#"name"#, "FunRole::Other"),
            (r#"name"#, "FunRole::Predicate"),
            (r#"name: format!("i!tag!{sort}")"#, "FunRole::Tag {"),
            (r#"name: format!("i!has!{sort}")"#, "FunRole::Has"),
            (r#"name: format!("i!size!{sort}")"#, "FunRole::Shape"),
            (r#"name: format!("i!get!{sort}")"#, "FunRole::Get"),
            (
                r#"name: format!("i!{}!{sort}", fun.as_str())"#,
                "FunRole::Shape",
            ),
            (r#"name: format!("i!dim!{sort}")"#, "FunRole::Shape"),
            (r#"name"#, "FunRole::Element"),
            (r#"name: format!("i!len!{sort}")"#, "FunRole::Len"),
            (r#"name: format!("i!{read}!{sort}")"#, "FunRole::Peek"),
            (r#"name: format!("i!below!{sort}")"#, "FunRole::Collection"),
            (r#"name: format!("i!same!{sort}")"#, "FunRole::Collection"),
            (
                r#"name: format!("i!frame!{sort}")"#,
                "FunRole::Frame { get }",
            ),
            (
                r#"name: format!("i!{}!{sort}", op.as_str())"#,
                "FunRole::Combine { op, item }",
            ),
            (r#"name: format!("i!t!{index}!{sort}")"#, "FunRole::Other"),
            (r#"name: format!("i!{name}!Int")"#, "if op == BinOp::Mul {"),
        ];
        assert_eq!(built, expected);
        assert_eq!(code.matches("fun: SmtFun {").count(), expected.len());
    }

    #[test]
    fn a_function_without_a_value_at_every_argument_states_where_it_has_one() {
        let apply = |name: &str, role: FunRole, args: Vec<F>, result: &str| F::App {
            fun: SmtFun {
                name: name.to_owned(),
                args: args.iter().map(F::sort).collect(),
                result: result.to_owned(),
                role,
            },
            args,
        };
        let range = |index: &F, bound: F| {
            F::and(vec![
                F::op("<=", vec![int("0"), index.clone()]),
                F::op("<", vec![index.clone(), bound]),
            ])
        };
        let rec = "u!Kind_m_Rec".to_owned();
        let (i, j) = (var("i", "Int"), var("j", "Int"));
        // An element has a value in the range of its indices.
        let array = var("a", &format!("{ARRAY}Rec"));
        let element = element_of(&[array.clone(), i.clone()], &rec);
        assert_eq!(
            value_conditions(&element),
            Some(vec![range(&i, len_of(&array))])
        );
        let matrix = var("m", &format!("{MATRIX}Int"));
        assert_eq!(
            value_conditions(&element_of(&[matrix.clone(), i.clone(), j.clone()], &rec)),
            Some(vec![
                range(&i, shape_of(&matrix, ShapeFun::Rows)),
                range(&j, shape_of(&matrix, ShapeFun::Columns)),
            ])
        );
        let tensor = var("t", &format!("{TENSOR}Int"));
        assert_eq!(
            value_conditions(&element_of(&[tensor.clone(), i.clone()], &rec)),
            Some(vec![
                F::eq(shape_of(&tensor, ShapeFun::Rank), int("1")),
                range(&i, dim_of(&tensor, &int("0"))),
            ])
        );
        // An element of a value of no dense sort has no known condition.
        let other = var("o", "u!Kind_m_Other");
        assert_eq!(
            value_conditions(&element_of(&[other, i.clone()], &rec)),
            None
        );
        // The stack under another has a value where that one has an item.
        let stack = var("s", &format!("{STACK}Rec"));
        assert_eq!(
            value_conditions(&below_of(&stack)),
            Some(vec![F::op(">=", vec![len_of(&stack), int("1")])])
        );
        // A read that gives an `Option`, and a function to integers, have one everywhere.
        let option = "u!Option_Rec".to_owned();
        for total in [
            get_of(&array, &i, &option),
            read_of(&stack, "peek", option.clone()),
            len_of(&array),
            same_of(&stack, &stack),
        ] {
            assert_eq!(value_conditions(&total), Some(Vec::new()));
        }
        // A function that the list does not have keeps the facts of its terms out.
        for role in [FunRole::Other, FunRole::Collection, FunRole::Predicate] {
            let unknown = apply("i!unknown!Rec", role, vec![array.clone()], &rec);
            assert_eq!(value_conditions(&unknown), None);
        }
        // The condition of an owner is a condition of its field.
        let field = apply(
            "n",
            FunRole::Field {
                module: "m".to_owned(),
                kind: "Rec".to_owned(),
                variant: 0,
                index: 0,
                variants: 1,
            },
            vec![element.clone()],
            "Int",
        );
        assert_eq!(value_conditions(&field), value_conditions(&element));
    }

    fn mul(a: F, b: F) -> F {
        arithmetic(BinOp::Mul, a, b)
    }

    /// The sign fact of ADR 0033's amendment of 2026-11-28 for the product `product`.
    fn sign_fact(product: &F) -> F {
        let F::App { args, .. } = product else {
            panic!("not an application: {product:?}");
        };
        F::op(
            "=>",
            vec![
                F::and(vec![
                    F::op(">=", vec![args[0].clone(), int("0")]),
                    F::op(">=", vec![args[1].clone(), int("0")]),
                ]),
                F::op(">=", vec![product.clone(), int("0")]),
            ],
        )
    }

    #[test]
    fn a_product_of_two_values_gets_one_sign_fact_in_the_order_of_first_occurrence() {
        // ADR 0033, amendment of 2026-11-28, decision 1: one ground fact per distinct
        // application of `i!mul!Int`, in the order the applications first occur, an application
        // before its arguments, with the application's own argument terms.
        let (a, b, c) = (var("a", "Int"), var("b", "Int"), var("c", "Int"));
        let ab = mul(a.clone(), b.clone());
        let abc = mul(ab.clone(), c.clone());
        let ca = mul(c.clone(), a.clone());
        let assertions = vec![
            F::op(">=", vec![abc.clone(), int("0")]),
            F::not(F::op("=", vec![ab.clone(), ca.clone()])),
            F::op("<", vec![ab.clone(), int("7")]),
        ];
        let facts = product_signs(&assertions);
        assert_eq!(facts, [sign_fact(&abc), sign_fact(&ab), sign_fact(&ca)]);
        let text = facts[0].text();
        assert_eq!(
            text,
            "(=> (and (>= (i!mul!Int |u!v!a| |u!v!b|) 0) (>= |u!v!c| 0)) \
             (>= (i!mul!Int (i!mul!Int |u!v!a| |u!v!b|) |u!v!c|) 0))"
        );
        // Two equal applications give one fact.
        let twice = vec![
            F::op(">=", vec![ab.clone(), int("0")]),
            F::op("<=", vec![ab.clone(), mul(a.clone(), b.clone())]),
        ];
        assert_eq!(product_signs(&twice), [sign_fact(&ab)]);
    }

    #[test]
    fn only_a_product_of_two_values_gets_a_sign_fact() {
        // Decision 2: nothing for a linear product (a literal factor), a quotient, a remainder
        // or a float product; decision 3: nothing for an assertion with a bound variable,
        // which only a definition's body has.
        let (a, b) = (var("a", "Int"), var("b", "Int"));
        let linear = arithmetic(BinOp::Mul, a.clone(), int("3"));
        assert!(matches!(&linear, F::Op { op: "*", .. }), "{linear:?}");
        let quotient = arithmetic(BinOp::Div, a.clone(), b.clone());
        let remainder = arithmetic(BinOp::Mod, a.clone(), b.clone());
        let float = F::op("fp.mul", vec![var("x", "Float64"), var("y", "Float64")]);
        let assertions = vec![
            F::op(">=", vec![linear, int("0")]),
            F::op(">=", vec![quotient, remainder]),
            F::op("fp.isNegative", vec![float]),
        ];
        assert_eq!(product_signs(&assertions), Vec::<F>::new());
        let local = F::Local {
            name: "x".to_owned(),
            sort: "Int".to_owned(),
        };
        let bound = vec![F::op(">=", vec![mul(local, b.clone()), int("0")])];
        assert_eq!(product_signs(&bound), Vec::<F>::new());
    }

    #[test]
    fn the_sign_facts_grow_linearly_with_the_products() {
        // O(1) per application: n distinct products give n facts, and n repetitions of one
        // give one.
        for n in [1_000usize, 10_000] {
            let a = var("a", "Int");
            let products: Vec<F> = (0..n)
                .map(|i| mul(a.clone(), var(&format!("b{i}"), "Int")))
                .collect();
            let assertions: Vec<F> = products
                .iter()
                .map(|p| F::op(">=", vec![p.clone(), int("0")]))
                .collect();
            let facts = product_signs(&assertions);
            assert_eq!(facts.len(), n);
            let implications = facts
                .iter()
                .filter(|f| matches!(f, F::Op { op: "=>", .. }))
                .count();
            assert_eq!(implications, n);
            let repeated = vec![F::op(">=", vec![products[0].clone(), int("0")]); n];
            assert_eq!(product_signs(&repeated).len(), 1);
        }
    }

    /// A kind of the module `m`, and a variant of one by its place.
    fn of_m(name: &str) -> una_core::Path {
        una_core::Path {
            module: "m".to_owned(),
            name: name.to_owned(),
        }
    }

    fn kind_of_m(name: &str) -> Type {
        base_type(Base::Named {
            module: "m".to_owned(),
            name: name.to_owned(),
            args: Vec::new(),
        })
    }

    fn term_arm(kind: &str, variant: &str, index: usize, bind: &[&str], body: Term) -> TermArm {
        TermArm {
            ctor: Ctor {
                kind: of_m(kind),
                name: variant.to_owned(),
                index,
            },
            binds: bind.iter().map(|name| Some((*name).to_owned())).collect(),
            body,
        }
    }

    fn sum_of_m(name: &str, variants: Vec<(String, Vec<(String, Type)>)>) -> Decl {
        Decl::Data {
            name: name.to_owned(),
            params: Vec::new(),
            variants: variants
                .into_iter()
                .map(|(name, fields)| DataVariant { name, fields })
                .collect(),
            record: false,
        }
    }

    fn reflect(name: &str, params: Vec<(Name, Type)>, formula: Term, span: Span) -> Decl {
        Decl::Pred {
            name: name.to_owned(),
            reflect: true,
            params,
            body: Expr::Atom {
                atom: Atom::Bool(true),
                span,
            },
            formula: Some(formula),
            span,
        }
    }

    /// The query of the `ensures result > 0` of `f(x: <of>) -> Int = 1` in the module `m`,
    /// with `decls` and the clauses `requires`.
    fn query_of(mut decls: Vec<Decl>, of: &str, requires: Vec<Term>) -> Query {
        let mut sources = SourceDb::new();
        let file = sources.add("m.una", b"module m\n");
        let span = Span::new(file, 0, 6);
        let clause = |term: Term| Clause {
            term,
            text: "clause".to_owned(),
            span: Some(span),
        };
        decls.push(Decl::Fun(Box::new(Fun {
            name: "f".to_owned(),
            type_params: Vec::new(),
            constraints: Vec::new(),
            params: vec![("x".to_owned(), kind_of_m(of))],
            result: base_type(Base::Int),
            edits: 0,
            uses: Vec::new(),
            uses_of: Vec::new(),
            locks: Vec::new(),
            fails: None,
            error: None,
            requires: requires.into_iter().map(clause).collect(),
            ensures: vec![clause(Term::Binary {
                op: BinOp::Gt,
                left: Box::new(Term::Result),
                right: Box::new(Term::Int("0".to_owned())),
            })],
            body: Expr::Atom {
                atom: Atom::Int("1".to_owned()),
                span,
            },
            span,
            public: true,
        })));
        let program = Program {
            modules: vec![una_core::Module {
                path: "m".to_owned(),
                decls,
                examples: Vec::new(),
                constants: Vec::new(),
                ..una_core::Module::default()
            }],
            ..Program::default()
        };
        let obligations = super::obligations(&program, &sources, SourceLayout::Joined).unwrap();
        assert_eq!(obligations.len(), 1, "{obligations:?}");
        obligations[0].query.clone()
    }

    /// `kind Verdict = Meets | BelowFloor(shortfall: Int)`, `kind Outer = Plain |
    /// Wrapped(inner: Verdict)`, and `short_by(v: Outer, n: Int)`, a `when` nested on an arm's
    /// binding.
    fn nested_when() -> Vec<Decl> {
        let mut sources = SourceDb::new();
        let span = Span::new(sources.add("m.una", b"module m\n"), 0, 6);
        let var = |name: &str| Box::new(Term::Var(name.to_owned()));
        let int = || base_type(Base::Int);
        let enough = Term::Binary {
            op: BinOp::Ge,
            left: var("shortfall"),
            right: var("n"),
        };
        let inner = Term::Case {
            value: var("inner"),
            arms: vec![
                term_arm("Verdict", "Meets", 0, &[], Term::Bool(false)),
                term_arm("Verdict", "BelowFloor", 1, &["shortfall"], enough),
            ],
            otherwise: None,
        };
        let body = Term::Case {
            value: var("v"),
            arms: vec![term_arm("Outer", "Wrapped", 1, &["inner"], inner)],
            otherwise: Some(Box::new(Term::Bool(false))),
        };
        vec![
            sum_of_m(
                "Verdict",
                vec![
                    ("Meets".to_owned(), Vec::new()),
                    (
                        "BelowFloor".to_owned(),
                        vec![("shortfall".to_owned(), int())],
                    ),
                ],
            ),
            sum_of_m(
                "Outer",
                vec![
                    ("Plain".to_owned(), Vec::new()),
                    (
                        "Wrapped".to_owned(),
                        vec![("inner".to_owned(), kind_of_m("Verdict"))],
                    ),
                ],
            ),
            reflect(
                "short_by",
                vec![
                    ("v".to_owned(), kind_of_m("Outer")),
                    ("n".to_owned(), int()),
                ],
                body,
                span,
            ),
        ]
    }

    fn call_of_m(predicate: &str, args: Vec<Term>) -> Term {
        Term::Call {
            predicate: of_m(predicate),
            args,
        }
    }

    #[test]
    fn a_when_in_a_reflect_body_is_a_chain_with_an_untested_last_branch() {
        // ADR 0147 rule 3: each arm but the last tests its tag, a binding is the accessor of
        // its variant applied to the scrutinee, and a nested scrutinee is that accessor's term.
        let x = || Term::Var("x".to_owned());
        let one = || Term::Int("1".to_owned());
        let query = query_of(
            nested_when(),
            "Outer",
            vec![call_of_m("short_by", vec![x(), one()])],
        );
        let outer = kind_sort("m", "Outer", &[]);
        let verdict = kind_sort("m", "Verdict", &[]);
        let inner = format!("(u!f!inner!Wrapped!{outer} |u!v!v|)");
        let nested = format!(
            "(ite (= (i!tag!{verdict} {inner}) 0) false (>= (u!f!shortfall!BelowFloor!{verdict} {inner}) |u!v!n|))"
        );
        let definition = query.definitions.get("u!p!m.short_by").unwrap();
        assert_eq!(
            definition.body.text(),
            format!("(ite (= (i!tag!{outer} |u!v!v|) 1) {nested} false)")
        );
    }

    #[test]
    fn each_scrutinee_of_an_applied_predicate_has_one_tag_range() {
        // ADR 0147 rule 4: over the arguments, once however often a predicate is applied to
        // them, the enclosing scrutinee first. A predicate that only calls one has none.
        let x = || Term::Var("x".to_owned());
        let number = |n: &str| Term::Int(n.to_owned());
        let applied = |n: &str| call_of_m("short_by", vec![x(), number(n)]);
        let query = query_of(
            nested_when(),
            "Outer",
            vec![applied("1"), applied("1"), applied("2")],
        );
        let text = query.text();
        let outer = kind_sort("m", "Outer", &[]);
        let verdict = kind_sort("m", "Verdict", &[]);
        let range = |tag: &str| format!("(assert (and (<= 0 {tag}) (< {tag} 2)))");
        let first = range(&format!("(i!tag!{outer} |u!v!x|)"));
        let second = range(&format!(
            "(i!tag!{verdict} (u!f!inner!Wrapped!{outer} |u!v!x|))"
        ));
        assert_eq!(text.matches(&first).count(), 1, "{text}");
        assert_eq!(text.matches(&second).count(), 1, "{text}");
        assert!(text.find(&first) < text.find(&second), "{text}");
    }

    #[test]
    fn an_arm_with_no_encoding_leaves_the_whole_definition_out() {
        // A chain never leaves an arm out: a `unit` has no term, so neither has the `when`,
        // and the clause is no hypothesis.
        let mut decls = nested_when();
        let Some(Decl::Pred {
            formula: Some(Term::Case { otherwise, .. }),
            ..
        }) = decls.last_mut()
        else {
            panic!("the predicate is the last declaration");
        };
        *otherwise = Some(Box::new(Term::Unit));
        let x = Term::Var("x".to_owned());
        let query = query_of(
            decls,
            "Outer",
            vec![call_of_m("short_by", vec![x, Term::Int("1".to_owned())])],
        );
        assert!(query.definitions.is_empty(), "{query:?}");
        assert!(!query.text().contains("u!p!"), "{query:?}");
    }

    /// The steps to write the definition of a predicate whose body has a nested `when` in each
    /// of `arms` arms, after checking that each of its `arms + 1` scrutinees has one range.
    fn nested_scrutinees(arms: usize) -> usize {
        let mut sources = SourceDb::new();
        let span = Span::new(sources.add("m.una", b"module m\n"), 0, 6);
        let variants = (0..arms)
            .map(|i| {
                let field = ("leaf".to_owned(), kind_of_m("Leaf"));
                (format!("V{i}"), vec![field])
            })
            .collect();
        let nested = || Term::Case {
            value: Box::new(Term::Var("leaf".to_owned())),
            arms: vec![term_arm("Leaf", "Bare", 0, &[], Term::Bool(false))],
            otherwise: Some(Box::new(Term::Bool(true))),
        };
        let body = Term::Case {
            value: Box::new(Term::Var("v".to_owned())),
            arms: (0..arms)
                .map(|i| term_arm("Wide", &format!("V{i}"), i, &["leaf"], nested()))
                .collect(),
            otherwise: None,
        };
        let leaves = vec![
            ("Bare".to_owned(), Vec::new()),
            ("Green".to_owned(), Vec::new()),
        ];
        let decls = vec![
            sum_of_m("Leaf", leaves),
            sum_of_m("Wide", variants),
            reflect(
                "green",
                vec![("v".to_owned(), kind_of_m("Wide"))],
                body,
                span,
            ),
        ];
        let x = Term::Var("x".to_owned());
        let query = query_of(decls, "Wide", vec![call_of_m("green", vec![x])]);
        let text = query.text();
        let (wide, leaf) = (kind_sort("m", "Wide", &[]), kind_sort("m", "Leaf", &[]));
        let outer = format!("(i!tag!{wide} |u!v!x|)");
        let range = format!("(assert (and (<= 0 {outer}) (< {outer} {arms})))");
        assert_eq!(text.matches(&range).count(), 1, "{text}");
        for i in 0..arms {
            let tag = format!("(i!tag!{leaf} (u!f!leaf!V{i}!{wide} |u!v!x|))");
            let range = format!("(assert (and (<= 0 {tag}) (< {tag} 2)))");
            assert_eq!(text.matches(&range).count(), 1, "{text}");
        }
        let definition = query.definitions.get("u!p!m.green").unwrap();
        crate::smt::reset_steps();
        assert!(!definition.body.text().is_empty());
        crate::smt::steps()
    }

    #[test]
    fn the_definition_and_its_tag_ranges_grow_linearly() {
        // The terms of a definition of v arms are linear in v, and the k distinct applications
        // of a predicate with d scrutinees give k * d facts: counted, not timed.
        let terms = |arms: usize| {
            let mut sources = SourceDb::new();
            let span = Span::new(sources.add("m.una", b"module m\n"), 0, 6);
            let variants = (0..arms)
                .map(|i| {
                    let field = ("size".to_owned(), base_type(Base::Int));
                    (format!("V{i}"), vec![field])
                })
                .collect();
            let positive = || Term::Binary {
                op: BinOp::Gt,
                left: Box::new(Term::Var("size".to_owned())),
                right: Box::new(Term::Int("0".to_owned())),
            };
            let body = Term::Case {
                value: Box::new(Term::Var("v".to_owned())),
                arms: (0..arms)
                    .map(|i| term_arm("Wide", &format!("V{i}"), i, &["size"], positive()))
                    .collect(),
                otherwise: None,
            };
            let decls = vec![
                sum_of_m("Wide", variants),
                reflect(
                    "sized",
                    vec![("v".to_owned(), kind_of_m("Wide"))],
                    body,
                    span,
                ),
            ];
            let x = Term::Var("x".to_owned());
            let query = query_of(decls, "Wide", vec![call_of_m("sized", vec![x])]);
            let definition = query.definitions.get("u!p!m.sized").unwrap();
            crate::smt::reset_steps();
            let text = definition.body.text();
            assert_eq!(text.matches("(ite ").count(), arms - 1);
            crate::smt::steps()
        };
        let (small, large) = (terms(50), terms(100));
        assert!(large <= 2 * small + 10, "{small} then {large}");
        let (small, large) = (nested_scrutinees(50), nested_scrutinees(100));
        assert!(large <= 2 * small + 10, "{small} then {large}");

        let sort = kind_sort("m", "Wide", &[]);
        let local = F::Local {
            name: "v".to_owned(),
            sort: sort.clone(),
        };
        let tag = tag_of(&local, "m", "Wide", 3);
        let scrutinees =
            BTreeMap::from([("u!p!m.sized".to_owned(), (vec!["v".to_owned()], vec![tag]))]);
        let applied = |name: &str| F::App {
            fun: SmtFun {
                name: "u!p!m.sized".to_owned(),
                args: vec![sort.clone()],
                result: "Bool".to_owned(),
                role: FunRole::Predicate,
            },
            args: vec![var(name, &sort)],
        };
        for n in [1_000usize, 10_000] {
            let assertions: Vec<F> = (0..n).map(|i| applied(&format!("x{i}"))).collect();
            let ranges = scrutinee_ranges(&assertions, &scrutinees, &BTreeSet::new());
            assert_eq!(ranges.len(), n);
            let repeated = vec![applied("x"); n];
            let ranges = scrutinee_ranges(&repeated, &scrutinees, &BTreeSet::new());
            assert_eq!(ranges.len(), 1);
            assert!(scrutinee_ranges(&assertions, &BTreeMap::new(), &BTreeSet::new()).is_empty());
        }
    }
}
