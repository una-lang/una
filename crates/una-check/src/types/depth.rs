//! The depth floor of a started task (ADR 0117, amendment of 2026-12-11, section B; #1677).
//!
//! A started task that runs past `--task-depth`, or short of its stack, ends alone, and the run
//! goes on (`spec/27 §7` rule 4). Whether its later effects happen then depends on what decided
//! its depth. So, in code a started task runs, after a call `c` whose code reaches a cycle of
//! the call graph, or code the checker does not see (B.1), the rest of the task runs under the
//! depth floor `δ(c)` (B.2, B.3): the join of the labels of the check points that decide calls
//! in that code ([`super::switch`] records them), of the call's own check point and of the deep
//! labels of the arguments of a call of a function value. A call of a function whose own code
//! raises the floor raises it in its caller too, through `δ_out` (B.3). Every effect after the
//! call is checked as under a branch at that label (B.4, U4002 at the effect, with the call as a
//! related location). A `start` inside a started task inherits the floor: whether it runs
//! depends on the same depth.
//!
//! A lambda's body starts under the floor of the place where the lambda is written (amendment of
//! 2026-12-24): it never runs before that place. Its effects are checked again at the call that
//! takes it, under what the call's receiver and all its arguments raise, whatever the order the
//! checker takes them in ([`Checker::depth_lambda_end`]). A standard function may call its argument again, so an argument of one
//! also starts under the floor that its own calls raise, as a loop's body does
//! ([`Depth::entries`]), unless the function is stated to call it once ([`calls_once`]). A
//! function of the package needs no entry: its call of a `uses of` parameter raises the floor in
//! its own body.
//!
//! In a generic function, a call that data of a type parameter decide raises the floor to the
//! symbolic label of that parameter, which admits no effect (`spec/07 §7` rule 8), as a branch
//! on them does not. The label is a name of its function: it holds at the calls written there,
//! lambdas included, and a caller's own call carries what it gives to the parameter
//! ([`Symbols`]). A lambda written there may run in another function, which does not know the
//! name, so its node has the join of the labels that the calls of the package, and the names of
//! the function used as a value, give to the type parameters (amendment of 2026-12-24, item 2).
//! A generic function named as a value brings the labels of its type arguments to the hub of
//! function values, or to the call of a standard function that it is named at.
//!
//! The floor is flow-insensitive within a body: raised in one side of a branch, it holds in the
//! other side and after the join too. That is sound, and coarser than a branch needs.
//!
//! The call graph is that of ADR 0116 P1 ([`super::timing::GraphEdge`]), resolved (B.1). Each
//! function body, each handler's operations and each lambda is a node. Besides them:
//! - one node for code the checker does not see;
//! - one hub for function values, with an edge to every function of the package named as a
//!   value and to every lambda. A call of a function value goes to the hub. It also goes to
//!   unseen code when it calls a `uses of` parameter, or when the package calls a dependency
//!   not checked with it, whose values the checker does not see;
//! - one hub per capability, with an edge to the operation bodies of each handler of the
//!   package for it, which an operation of the capability goes to. An installation goes to its
//!   handler, and a policy to its `via`.
//!
//! A function of a standard module is host code. It enters Una code only through a function
//! argument, and the engines check the depth and the stack only on entry to Una code
//! (`Machine::enter`, `una_rt_enter`). The ones that apply a function argument are stated, in
//! `docs/security/tcb.md`, to call it at one fixed nesting level ([`bounded_host`]). A call of
//! one goes to its function arguments: the lambda written there, found by its exact span, the
//! function named there by a bare name, or the hub for any other value, a call that returns a
//! function included. One that applies a function argument and is not stated
//! reaches unseen code.
//!
//! When the package calls a dependency not checked with it, that code may start tasks that run
//! any function value of the package, or perform operations served by any handler of it, so the
//! hub and every handler count as code a started task runs (review 3, H2). In this checker a
//! dependency is mounted as source and checked with the package, so a module "not checked with
//! it" is one whose declarations are broken (`reports` is `!broken`): the package is already
//! refused. The rule only keeps the analysis closed should that change.
//!
//! Outside its lambdas, no label rule checks the body of a policy's `via`, so its check points
//! may say less than its data. So a call of a policy whose depth no chain bounds, because of its
//! `via` or because a cycle reaches the code that makes it, has all that the `via` can hold in its label
//! ([`super::timing::policies_hold`]): the caller's own label joins it, and the floor after the
//! call. When that label does not flow to `internal`, the call itself is refused instead
//! ([`Depth::refused`]). A call of a policy with a bounded depth adds nothing.
//!
//! O((V + E) log(V + E)) to build the resolved graph, with the hubs: the ordered maps that find
//! a span's labels, names, arguments and `via`s, and the sort of each node's targets. Then
//! O(V + E) for its components (Tarjan) and for the label joins of `δ` and `δ_out`, in the order
//! of the components. Last, each floored call is visited once for each loop that holds it,
//! O(k · n + L log k), where k is the number of floored calls, n the deepest nesting of loops,
//! and L the number of loops. The entries of the arguments of standard functions look at each
//! call of a lambda's own body once, since a lambda is written at one call: O(E log V), nested
//! lambdas included. In all, O((V + E) log(V + E) + k · n + L log k), and O(h · E) more for the
//! labels given to the type parameters, where h, the steps from `public` to the top label, is 3
//! and the number of the package's categories ([`Symbols::given`]).
//!
//! Section C, static chains: over the same resolved graph, the checker computes `D`, the
//! longest chain of calls (frames) a started task can make in code rule B does not cover, which
//! `una run` and the executable refuse a `--task-depth` below ([`Depth::chain`]). A node on a
//! chain longer than the default `--task-depth` ([`DEFAULT_TASK_DEPTH`]) counts as unbounded
//! instead, so that rule B applies to its calls and every program keeps a legal default run.
//! O(V + E) more, in the order of the components.
//!
//! The checker also computes `E`, the longest chain that ends in such code, counted from the start
//! of the run: a started task may go no deeper than `--max-depth`, which also counts the frames
//! above its `start`, so `una run` and the executable refuse a `--max-depth` below `E`
//! ([`Depth::run_chain`]). Code of a started task on a chain that is longer, counted this way, than
//! the default `--max-depth` ([`DEFAULT_MAX_DEPTH`]) counts as unbounded too. One more pass of the
//! same kind, O(V + E).
//!
//! Section D, the trace and the line on standard error: each call that stands under a program
//! counter above `public`, the depth floor included, is recorded ([`Checker::depth_mark`]) and
//! marked in Core IR (`Program::raised_calls`); the engines count the frames of a task entered
//! at such a call, and a task that ends alone under one writes no `aborted` event and no line.

use std::collections::BTreeMap;

use una_diag::Code;
use una_syntax::Span;

use super::Findings;
use super::Report;
use super::check::Checker;
use super::env::{Env, FnKind};
use super::label::Label;
use super::pc::{PcMark, Why};
use super::timing::{Caller, Target};

/// The prelude functions that apply a function argument and are stated to call it at one
/// fixed nesting level, with no Una frame of their own on the data and a native stack
/// independent of the data (`docs/security/tcb.md`, "Depth of standard functions"). By name.
/// `update` of `std.collections` and of `Map` (`prelude.map`) are matched by their ids
/// ([`bounded_host`]).
pub(crate) const BOUNDED_HOST: &[&str] = &[
    "map",
    "filter",
    "first_where",
    "fold",
    "dense_array_map",
    "dense_array_zip_map",
    "dense_array_update",
    "dense_array_fold",
    "dense_matrix_map",
    "dense_matrix_zip_map",
    "dense_matrix_update",
    "dense_matrix_fold",
    "dense_tensor_map",
    "dense_tensor_zip_map",
    "dense_tensor_update",
    "dense_tensor_fold",
];

/// The default `--task-depth` (`una_interp::concurrency::DEFAULT_TASK_DEPTH`), within the
/// default `--max-depth` (`una_interp::DEFAULT_MAX_DEPTH`, 10,000): a chain of calls longer than
/// this counts as unbounded (ADR 0117 amendment of 2026-12-11, C), so that the default run of
/// every program is legal. The checker does not depend on the interpreter, so the value is
/// repeated here, and `una_check::types::DEFAULT_TASK_CHAIN` exports it for the test of
/// `una-cli` that holds the two equal.
pub const DEFAULT_TASK_DEPTH: usize = 1000;

/// The default `--max-depth` (`una_interp::DEFAULT_MAX_DEPTH`): code of a started task on a chain
/// of calls that is longer than this, counted from the start of the run, counts as unbounded, so
/// that the default run of every program is legal. Repeated here as [`DEFAULT_TASK_DEPTH`] is, and
/// exported as `una_check::types::DEFAULT_RUN_CHAIN` for the same test.
pub const DEFAULT_MAX_DEPTH: usize = 10_000;

/// What the depth analysis of a package finds (ADR 0117 amendment of 2026-12-11, B and C).
#[derive(Clone, Debug, Default)]
pub(crate) struct Depth {
    /// The floor after each call of code a started task runs, by the call's span, and from the
    /// entry of each loop that holds one, by the loop's span (B.3).
    pub(crate) floors: BTreeMap<Span, Floor>,
    /// The floor from the entry of each function argument, by its span, that a standard function
    /// may call again: that of the calls its own code makes (amendment of 2026-12-24).
    pub(crate) entries: BTreeMap<Span, Floor>,
    /// The floor of each `start` of a `tasks` statement, by the span of its block: that of the
    /// calls the block makes outside its started expressions, which end the task that waits for
    /// the tasks it started (amendment of 2026-12-24, T).
    pub(crate) blocks: BTreeMap<Span, Floor>,
    /// `D`: the longest chain of calls, in frames, that a started task can make in code rule B
    /// does not cover, at most [`DEFAULT_TASK_DEPTH`]; 0 when the package runs no started task
    /// (C).
    pub(crate) chain: usize,
    /// `E`: the longest chain of calls, in frames, that ends in code of a started task that rule B
    /// does not cover, counted from the start of the run, at most [`DEFAULT_MAX_DEPTH`]; 0 when the
    /// package runs no started task (C).
    pub(crate) run_chain: usize,
    /// Each policy call of unbounded depth in code a started task runs whose `via` can hold data
    /// that do not flow to `internal`, by its span.
    pub(crate) refused: BTreeMap<Span, HeldCall>,
    /// What the `via` of each policy call of unbounded depth in code a started task runs can
    /// hold, by the call's span; the report reads it too ([`super::switch::switch_points`]).
    pub(crate) held: BTreeMap<Span, Label>,
    /// The floor after a call of the `handle` of the `serve` section, whose driver starts a task
    /// for it per request, when it is above `public` (amendment of 2026-12-24).
    pub(crate) silent_handle: Option<Label>,
}

/// A policy call that a started task may not make ([`Depth::refused`]).
#[derive(Clone, Debug)]
pub(crate) struct HeldCall {
    /// The policy.
    policy: usize,
    /// What its `via` can hold.
    label: Label,
    /// Why no chain bounds the depth of the call.
    why: Unbounded,
    /// The function value that makes what the `via` can hold unknown, if any.
    value: Option<super::timing::ValueWords>,
    /// Whether `handle` of a `serve` section can make the call, where no `start` is written.
    handled: bool,
}

/// Why no chain bounds the depth of a policy call, the first that applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unbounded {
    /// The code of the `via` reaches a cycle of calls.
    Cycle,
    /// It reaches code that the checker does not see.
    Unseen,
    /// A chain through it, or through code that it reaches, is longer than [`DEFAULT_TASK_DEPTH`].
    Long,
    /// A chain through it, or through code that it reaches, is longer than [`DEFAULT_MAX_DEPTH`],
    /// counted from the start of the run.
    LongRun,
    /// A cycle of calls reaches the code that makes the call.
    Caller,
}

/// A loop of code a started task may run, recorded while checking: the floor of a call in its
/// body holds from the loop's entry, since the next iteration runs the body's start after it. The
/// block of a `tasks` statement is recorded the same way, for the floor of its `start`s.
#[derive(Clone, Debug)]
pub(crate) struct DepthLoop {
    /// The loop statement, or the block of the `tasks` statement.
    pub(crate) span: Span,
    /// The node whose code holds it.
    pub(crate) from: Option<Caller>,
    /// The function or handler whose code holds it.
    pub(crate) home: Option<Caller>,
    /// The innermost lambda whose body holds it.
    pub(crate) lambda: Option<Span>,
    /// Whether it lies in the expression of a `start`.
    pub(crate) in_start: bool,
}

/// A function argument of a call of a standard function that applies it (B.1): where it is,
/// and whether its text is a plain name, which names a function when an edge of the graph to a
/// function starts there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HostArgument {
    /// The argument.
    pub(crate) span: Span,
    /// Whether its text is a plain name, which can name a function.
    pub(crate) named: bool,
    /// Whether it is a lambda written at the call, in parentheses or not.
    pub(crate) lambda: bool,
}

/// The floor after a call, or from a loop's entry: its label and the call that raises it.
pub(crate) type Floor = (Label, Span);

/// What the depth floor's checks held at the place where a lambda is written, while its body is
/// checked: the floor, and the effects waiting in the call and in the lambda around it.
pub(crate) struct Outside {
    floor: Option<Floor>,
    waiting: Option<Vec<(Span, Label)>>,
    held: Option<BTreeMap<Label, Span>>,
}

/// Whether the standard function `id` is stated to apply its function argument at one fixed
/// nesting level (`docs/security/tcb.md`).
fn bounded_host(env: &Env<'_>, id: usize, def: &super::env::FnDef<'_>) -> bool {
    let prelude = env
        .modules
        .get(def.module)
        .is_some_and(|m| m.path == "prelude");
    (prelude && BOUNDED_HOST.contains(&def.name))
        || Some(id) == env.map_update
        || Some(id) == env.hash_map_update
}

/// Whether the standard function `id` is stated to call its function argument once
/// (`docs/security/tcb.md`, "Depth of standard functions"): `update` of `HashMap` and of `Map`.
/// Any other may call it again, so a function added later does until it is stated here.
fn calls_once(env: &Env<'_>, id: usize) -> bool {
    Some(id) == env.map_update || Some(id) == env.hash_map_update
}

/// What the symbolic labels of type parameters decide, each a name of the generic function that
/// declares the parameter (`spec/07 §7` rule 8).
struct Symbols {
    /// The generic functions with a check point, or a call of a function value, that data of a
    /// type parameter decide, their own or that of a generic function they pass such data to: a
    /// call of any other generic function only carries the data.
    decided: Vec<bool>,
    /// For each generic function, the join of the labels that the calls and the names of the
    /// package give to its type parameters. A caller that gives its own type parameter gives
    /// what its callers give to that one.
    given: Vec<Label>,
    /// The label that the type arguments of each function of `decided` have where it is named as
    /// a value, by the span of the name.
    names: BTreeMap<Span, Label>,
    /// The symbolic labels of the check points and calls written in each function's lambdas.
    lambdas: BTreeMap<usize, Label>,
}

/// `label` with the symbolic labels of type parameters, without those of the variables that the
/// checker had not settled (`?`), which `spec/27 §8` rule 5 does not count either.
fn settled(label: &Label) -> Label {
    let mut label = label.clone();
    label.symbols.retain(|symbol| !symbol.starts_with('?'));
    label
}

/// The symbolic labels of `label` alone.
fn symbols_of(label: &Label) -> Label {
    let mut symbols = Label::public();
    symbols.symbols = settled(label).symbols;
    symbols
}

/// For each function, the join of the labels that the package gives to its type parameters
/// ([`Symbols::given`]), for the labels that leave the function ([`super::timing::Outside`]).
///
/// **It is complete, or `⊤`.** Code runs only from a package that is checked whole, with every
/// caller in it, and what gives a type argument is one of these:
/// - a call, or the name of a function used as a value, wherever it is written: a function, a
///   lambda, a handler's operation or the expression of a `start`. Each has an edge in the
///   graph of ADR 0116 P1, which `una-cli/tests/timing_graph.rs` holds to Core IR, and its
///   record ([`Checker::settle_gives`]), where a type argument that is not known is `⊤`. A
///   function value has the type arguments of the name it was made from. An edge without a
///   record, or of a name, in code that no label rule checks gives `⊤` here, but not one in the
///   body of a policy's `via`: what the `via` functions give, there and in all the code they
///   reach, is joined to this by [`super::timing::Outside`];
/// - a call or a name in the `expect` line of a test, recorded with the labels its arguments
///   have, as one in a `do` line is. No label rule holds in the line, so a call in it may pass on
///   data above what its type says, but only within the line, whose outcome shows what the test
///   itself computes; a test runs alone, beside no code of the program;
/// - a call in a generic function, which passes on what its own callers give, transitively, and
///   one in a handler's operation that passes on a carried parameter, which gives `⊤`;
/// - a caller in another package: a dependency is mounted as source and checked with the
///   package that needs it, so a `pub` function of a library is read again, with those calls,
///   in each package that can run it;
/// - a caller that is not known: a `pub` generic function of the package itself gets `⊤` here
///   when nothing in it but itself calls or names it, or when only generic functions do that
///   nothing else reaches, as two that call only each other. A private one that nothing calls
///   never runs.
///
/// **What "given" means.** It is what a call gives by the types at it, as if the function were
/// written for those types, with two places where a value's label is not in its type:
/// - in the body of a `via`, and so in all the code it reaches, a type may say less than the
///   data: [`super::timing::Outside`] counts what that code computes with instead;
/// - a decision given to a function value, as `x == y` in `k(x == y)`, comes to `k` without its
///   label: the result, the failure and the effects of the call carry it instead.
///
/// A floor counts the label of a policy call's argument.
///
/// O((V + E) log E) and O(h · E), as `Symbols::given`.
pub(crate) fn given(env: &Env<'_>, findings: &Findings) -> Vec<Label> {
    let recorded: std::collections::BTreeSet<(Span, usize)> = package_gives(findings)
        .filter(|give| !findings.unlabeled_names.contains(&give.span))
        .map(|give| (give.span, give.callee))
        .collect();
    let in_via = |home| matches!(home, Some(Caller::Function(f)) if env.vias.contains_key(&f));
    let calls = findings
        .graph_edges
        .iter()
        .filter(|edge| !in_via(edge.home))
        .filter_map(|edge| match edge.to {
            Target::Function(callee) if !recorded.contains(&(edge.span, callee)) => {
                Some((edge.span, callee))
            }
            _ => None,
        });
    let functions = env.functions.len();
    let generic = |f: usize| {
        env.functions
            .get(f)
            .is_some_and(|def| !def.type_params.is_empty())
    };
    let mut callees: Vec<Vec<usize>> = vec![Vec::new(); functions];
    let mut called = vec![false; functions];
    // What gives type arguments of its own: code with no type parameters, and below the generic
    // functions whose callers are not known.
    let mut roots: Vec<usize> = (0..functions).filter(|&f| !generic(f)).collect();
    for edge in &findings.graph_edges {
        let Target::Function(callee) = edge.to else {
            continue;
        };
        match edge.home {
            // A call of a function in its own body is no caller of it.
            Some(Caller::Function(f)) if f == callee => continue,
            Some(Caller::Function(f)) => {
                if let Some(slot) = callees.get_mut(f) {
                    slot.push(callee);
                }
            }
            _ => roots.push(callee),
        }
        if let Some(slot) = called.get_mut(callee) {
            *slot = true;
        }
    }
    let holds = |set: &[bool], f: usize| set.get(f).copied().unwrap_or(false);
    let open: Vec<usize> = (0..functions)
        .filter(|&f| {
            generic(f)
                && env.functions.get(f).is_some_and(|def| {
                    def.public
                        && def.module < env.prelude
                        && env
                            .modules
                            .get(def.module)
                            .is_some_and(|m| m.mount.is_none())
                })
        })
        .collect();
    roots.extend(open.iter().copied().filter(|&f| !holds(&called, f)));
    let reached = super::timing::reached_from(&callees, roots);
    let uncalled = open
        .into_iter()
        .filter(|&f| !(holds(&called, f) && holds(&reached, f)))
        .filter_map(|f| env.functions.get(f).map(|def| (def.result_span, f)));
    let unknown: Vec<super::switch::GenericCall> = calls
        .chain(uncalled)
        .filter(|&(_, callee)| generic(callee))
        .map(|(span, callee)| super::switch::GenericCall {
            span,
            caller: None,
            callee,
            label: Label::top(&env.categories),
        })
        .collect();
    Symbols::given(env, package_gives(findings).chain(&unknown))
}

/// Every place of the package that gives type arguments to a generic function, the `expect`
/// lines of its tests included.
fn package_gives(findings: &Findings) -> impl Iterator<Item = &super::switch::GenericCall> {
    super::switch::gives(findings).chain(&findings.expect_calls)
}

impl Symbols {
    /// O((V + E) log V) for the sites, the calls and the edges once each, and a worklist over the
    /// generic calls that pass a symbolic label on. Then O(h · E) for `given`, whose worklist
    /// looks at a call again only when the label of its caller rose, at most `h` times for the
    /// `h` steps from `public` to the top label, 3 levels and the package's categories.
    fn of(env: &Env<'_>, findings: &Findings) -> Symbols {
        let mut decided = vec![false; env.functions.len()];
        let mut work: Vec<usize> = Vec::new();
        let add = |f: usize, decided: &mut Vec<bool>, work: &mut Vec<usize>| {
            if let Some(slot) = decided.get_mut(f)
                && !*slot
            {
                *slot = true;
                work.push(f);
            }
        };
        for site in &findings.switch_sites {
            if super::flow::symbolic(&site.label)
                && let Some(f) = site.function
            {
                add(f, &mut decided, &mut work);
            }
        }
        for edge in &findings.graph_edges {
            if let Some(Caller::Function(f)) = edge.home
                && let Some(label) = findings.depth_inputs.get(&edge.span)
                && super::flow::symbolic(label)
            {
                add(f, &mut decided, &mut work);
            }
        }
        let mut callers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let gives = || super::switch::gives(findings);
        for call in gives() {
            if super::flow::symbolic(&call.label)
                && let Some(caller) = call.caller
            {
                callers.entry(call.callee).or_default().push(caller);
            }
        }
        while let Some(callee) = work.pop() {
            for &caller in callers.get(&callee).into_iter().flatten() {
                add(caller, &mut decided, &mut work);
            }
        }
        let given = Symbols::given(env, gives());
        let mut names: BTreeMap<Span, Label> = BTreeMap::new();
        for name in &findings.generic_names {
            if decided.get(name.callee).copied().unwrap_or(true) {
                names.insert(name.span, settled(&name.label));
            }
        }
        Symbols {
            decided,
            given,
            names,
            lambdas: BTreeMap::new(),
        }
    }

    /// [`Symbols::given`], from every call and name in `gives`.
    fn given<'f>(
        env: &Env<'_>,
        gives: impl Iterator<Item = &'f super::switch::GenericCall>,
    ) -> Vec<Label> {
        let mut given = vec![Label::public(); env.functions.len()];
        let mut passes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for call in gives {
            let symbolic = super::flow::symbolic(&call.label);
            // Outside every function, a symbolic label is that of a parameter that a handler's
            // operation carries, which may have any label (ADR 0039 rule 3).
            let label = match call.caller {
                Some(caller) if symbolic => {
                    passes.entry(caller).or_default().push(call.callee);
                    call.label.concrete()
                }
                None if symbolic => Label::top(&env.categories),
                _ => call.label.concrete(),
            };
            if let Some(slot) = given.get_mut(call.callee) {
                *slot = slot.join(&label);
            }
        }
        let mut work: Vec<usize> = passes
            .keys()
            .copied()
            .filter(|f| given.get(*f).is_some_and(|label| !label.is_public()))
            .collect();
        while let Some(caller) = work.pop() {
            let Some(label) = given.get(caller).cloned() else {
                continue;
            };
            for &callee in passes.get(&caller).into_iter().flatten() {
                if let Some(slot) = given.get_mut(callee)
                    && !label.flows_to(slot)
                {
                    *slot = slot.join(&label);
                    work.push(callee);
                }
            }
        }
        given
    }

    /// The label that `give` gives to a function of `decided`, as code outside the function
    /// that holds it sees it: a label of that function's type parameters is what the package
    /// gives to them, and one that a handler's operation carries may be any label.
    fn outside(&self, give: &super::switch::GenericCall) -> Label {
        let concrete = give.label.concrete();
        if !super::flow::symbolic(&give.label) {
            return concrete;
        }
        match self.given.get(give.caller.unwrap_or(give.callee)) {
            Some(given) => concrete.join(given),
            None => concrete,
        }
    }

    /// Whether data of a type parameter of `callee` decide a check point in the code it runs.
    fn is_decided(&self, callee: usize) -> bool {
        self.decided.get(callee).copied().unwrap_or(true)
    }

    /// What a call of `callee` with the label `label` raises: its symbolic labels only when
    /// data of a type parameter decide a check point there.
    fn call(&self, callee: usize, label: &Label) -> Label {
        if self.is_decided(callee) {
            settled(label)
        } else {
            label.concrete()
        }
    }
}

/// The nodes of the resolved graph.
struct Nodes {
    functions: usize,
    handlers: usize,
    /// Each lambda that holds code of the graph, by its span, and the function or handler
    /// whose code holds it.
    lambdas: BTreeMap<Span, usize>,
    lambda_homes: Vec<Option<usize>>,
    /// The hub of each capability whose operations are performed.
    capabilities: BTreeMap<usize, usize>,
}

impl Nodes {
    fn lambda_base(&self) -> usize {
        self.functions + self.handlers
    }

    fn unseen(&self) -> usize {
        self.lambda_base() + self.lambda_homes.len()
    }

    fn hub(&self) -> usize {
        self.unseen() + 1
    }

    fn capability(&self, cap: usize) -> Option<usize> {
        self.capabilities.get(&cap).map(|j| self.hub() + 1 + j)
    }

    fn count(&self) -> usize {
        self.hub() + 1 + self.capabilities.len()
    }

    fn holder(&self, caller: Caller) -> Option<usize> {
        match caller {
            Caller::Function(f) if f < self.functions => Some(f),
            Caller::Handler(h) if h < self.handlers => Some(self.functions + h),
            _ => None,
        }
    }

    fn is_lambda(&self, node: usize) -> bool {
        (self.lambda_base()..self.unseen()).contains(&node)
    }

    fn lambda(&self, span: Span) -> Option<usize> {
        self.lambdas.get(&span).map(|i| self.lambda_base() + i)
    }

    /// The node of code at `from`: a lambda's code has the node of its innermost lambda.
    fn of(&self, from: Option<Caller>, lambda: Option<Span>) -> Option<usize> {
        match from? {
            Caller::Lambda => self.lambda(lambda?),
            other => self.holder(other),
        }
    }
}

/// The floor after each call of code a started task runs, by the call's span, and from the
/// entry of each loop that holds one, by the loop's span (B.1 to B.3), and the longest static
/// chains `D` and `E` (C). Empty when the program of the package runs no started task. O((V + E) log(V
/// + E) + k · n + L log k), as the module states.
pub(crate) fn floors(env: &Env<'_>, findings: &Findings, serves: bool) -> Depth {
    let mut out: BTreeMap<Span, Floor> = BTreeMap::new();
    if !super::switch::runs_tasks(env, findings, serves) {
        return Depth::default();
    }
    // The label of a node that a table lacks: it fails closed.
    let top = Label::top(&env.categories);
    let mut lambdas: BTreeMap<Span, usize> = BTreeMap::new();
    let mut lambda_homes: Vec<Option<usize>> = Vec::new();
    let mut capabilities: BTreeMap<usize, usize> = BTreeMap::new();
    let functions = env.functions.len();
    let handlers = env.handlers.len();
    let holder = |caller: Option<Caller>| match caller {
        Some(Caller::Function(f)) if f < functions => Some(f),
        Some(Caller::Handler(h)) if h < handlers => Some(functions + h),
        _ => None,
    };
    let lambda_sites = findings
        .graph_edges
        .iter()
        .filter(|e| e.from == Some(Caller::Lambda))
        .map(|e| (e.lambda, e.home))
        .chain(
            findings
                .depth_loops
                .iter()
                .filter(|l| l.from == Some(Caller::Lambda))
                .map(|l| (l.lambda, l.home)),
        );
    for (lambda, home) in lambda_sites {
        if let Some(span) = lambda
            && !lambdas.contains_key(&span)
        {
            lambdas.insert(span, lambda_homes.len());
            lambda_homes.push(holder(home));
        }
    }
    for edge in &findings.graph_edges {
        if let Target::Op(cap, _) = &edge.to {
            let next = capabilities.len();
            capabilities.entry(*cap).or_insert(next);
        }
    }
    let nodes = Nodes {
        functions,
        handlers,
        lambdas,
        lambda_homes,
        capabilities,
    };
    let unseen = nodes.unseen();
    let hub = nodes.hub();
    let count = nodes.count();
    // Values that the checker cannot see: a dependency not checked with the package may pass
    // any function value in, and may start tasks of its own.
    let foreign = env
        .functions
        .iter()
        .any(|def| def.module < env.prelude && !env.reports(def.module));
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); count];
    // The hub: every function of the package named as a value, and every lambda.
    let mut hub_out: Vec<usize> = Vec::new();
    for &f in &findings.function_values {
        match env.functions.get(f) {
            Some(def) if def.module < env.prelude && env.reports(def.module) => hub_out.push(f),
            Some(def) if def.module < env.prelude => hub_out.push(unseen),
            _ => {}
        }
    }
    hub_out.extend((0..nodes.lambda_homes.len()).map(|i| nodes.lambda_base() + i));
    if foreign {
        hub_out.push(unseen);
    }
    if let Some(slot) = succ.get_mut(hub) {
        *slot = hub_out;
    }
    // The hub of each capability: the handlers of the package for it. O(H).
    for (id, h) in env.handlers.iter().enumerate() {
        let Some(node) = h.capability.and_then(|cap| nodes.capability(cap)) else {
            continue;
        };
        if h.module >= env.prelude {
            continue;
        }
        let to = if env.reports(h.module) {
            functions + id
        } else {
            unseen
        };
        if let Some(slot) = succ.get_mut(node) {
            slot.push(to);
        }
    }
    let vias: BTreeMap<usize, usize> = findings.policy_vias.iter().copied().collect();
    // A function named at a span: the edge of a name that refers to it.
    let named: BTreeMap<Span, usize> = findings
        .graph_edges
        .iter()
        .filter_map(|e| match e.to {
            Target::Function(f) => Some((e.span, f)),
            _ => None,
        })
        .collect();
    let argument = |arg: &HostArgument| -> Vec<usize> {
        // A lambda written at the call, found by its exact span, which is the argument's value
        // span (review 4, N2): its own node, or none when its body holds no call and no loop,
        // so it pushes no frame of its own.
        if arg.lambda {
            return nodes.lambda(arg.span).into_iter().collect();
        }
        // A function named at the call: a bare name (no `.`, so not a call `e.f` of a function
        // of one parameter, review 4, N1), for a function the package uses as a value, whose
        // result is not a function, so that the name cannot be a call that returns one.
        if arg.named
            && let Some(&f) = named.get(&arg.span)
            && findings.function_values.contains(&f)
            && let Some(def) = env.functions.get(f)
            && def.module < env.prelude
            && !matches!(def.result.base.unlabeled(), super::ty::Ty::Fn(_))
        {
            return vec![if env.reports(def.module) { f } else { unseen }];
        }
        // Any other value, a call that returns a function included: the hub.
        vec![if foreign { unseen } else { hub }]
    };
    // The targets of each edge, resolved: O(1), or O(a) for the a function arguments of a call
    // of a standard function that applies them.
    let targets = |edge: &super::timing::GraphEdge| -> Vec<usize> {
        match &edge.to {
            Target::Function(g) => {
                let Some(def) = env.functions.get(*g) else {
                    return vec![unseen];
                };
                if def.module >= env.prelude {
                    if !super::timing::applies_function(env, def) {
                        Vec::new()
                    } else if bounded_host(env, *g, def) {
                        match findings.depth_host_args.get(&edge.span) {
                            Some(args) => args.iter().flat_map(argument).collect(),
                            None if foreign => vec![unseen],
                            None => vec![hub],
                        }
                    } else {
                        // Not stated: it may run its argument at any depth, and the labels of
                        // that argument's calls count.
                        vec![unseen, hub]
                    }
                } else if !env.reports(def.module) {
                    vec![unseen]
                } else if def.kind == FnKind::Policy {
                    match vias.get(g) {
                        Some(&via) => vec![via],
                        None => vec![unseen],
                    }
                } else {
                    vec![*g]
                }
            }
            Target::Lambda => {
                // A `uses of` parameter runs code the checker does not see from here, and the
                // lambda its caller passed, which the hub reaches: so that lambda is code a
                // started task runs when the call is (review 4, N3).
                if foreign || findings.depth_unresolved.contains(&edge.span) {
                    vec![unseen, hub]
                } else {
                    vec![hub]
                }
            }
            Target::Op(cap, _) => nodes.capability(*cap).into_iter().collect(),
            Target::Install(h) => match env.handlers.get(*h) {
                Some(def) if def.module >= env.prelude => Vec::new(),
                Some(def) if env.reports(def.module) => vec![functions + *h],
                _ => vec![unseen],
            },
        }
    };
    // Each edge: its node and its resolved targets.
    let mut calls: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
    for edge in &findings.graph_edges {
        let from = nodes.of(edge.from, edge.lambda);
        let to = targets(edge);
        if let Some(from) = from
            && let Some(out) = succ.get_mut(from)
        {
            out.extend(to.iter().copied());
        }
        calls.push((from, to));
    }
    for out in &mut succ {
        out.sort_unstable();
        out.dedup();
    }
    // The calls each node's code makes, by their position in `calls`, which is that of their
    // edge in `findings.graph_edges`.
    let mut by_node: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (position, (from, _)) in calls.iter().enumerate() {
        if let Some(list) = from.and_then(|node| by_node.get_mut(node)) {
            list.push(position);
        }
    }
    // C: the frames a call adds before the code it reaches, beyond that code's own: one for a
    // call of a standard function, counted whether or not an engine enters a frame for it, so
    // that `D` stays an upper bound.
    let host_frame = |position: usize| -> usize {
        let standard = match findings.graph_edges.get(position).map(|edge| &edge.to) {
            Some(Target::Function(g)) => env
                .functions
                .get(*g)
                .is_some_and(|def| def.module >= env.prelude),
            _ => false,
        };
        usize::from(standard)
    };
    // C: the frame of a node's own code. The hub of function values and the hubs of
    // capabilities only dispatch to the code they reach, which has its own frame.
    // The hub of function values counts one: a function named as a value is elaborated as a
    // lambda that calls it, so its call enters the lambda's frame and then the function's
    // (review 1 of C, H2); a lambda's call is then counted one frame too deep, which keeps `D`
    // an upper bound.
    let frame = |node: usize| usize::from(node <= hub);
    // The label of the check points each node's code records; a lambda's are those of its
    // function or handler.
    let mut own = vec![Label::public(); count];
    // The label of the check points at each span, with the symbolic labels of the function that
    // holds it. `own`, which goes to the callers, has none: a caller's call carries its own.
    let mut symbols = Symbols::of(env, findings);
    // The function or handler whose code holds each call, which a call in a handler's operation
    // records only at its edge.
    let homes: BTreeMap<Span, usize> = findings
        .graph_edges
        .iter()
        .filter_map(|e| Some((e.span, holder(e.home)?)))
        .collect();
    let mut at_span: BTreeMap<Span, Label> = BTreeMap::new();
    for site in &findings.switch_sites {
        // No caller gives another name to a label that the data of a handler's operation carry.
        let concrete = if site.handler.is_some() && !symbols_of(&site.label).symbols.is_empty() {
            Label::top(&env.categories)
        } else {
            site.label.concrete()
        };
        let home = match (site.handler, site.function) {
            (Some(h), _) => nodes.holder(Caller::Handler(h)),
            (None, Some(f)) => nodes.holder(Caller::Function(f)),
            (None, None) => None,
        };
        if let Some(slot) = home.and_then(|h| own.get_mut(h)) {
            *slot = slot.join(&concrete);
        }
        let slot = at_span.entry(site.span).or_insert_with(Label::public);
        *slot = slot.join(&settled(&site.label));
    }
    for call in &findings.switch_calls {
        // A label that a handler's operation carries has no caller that gives it another name.
        let concrete = if call.caller.is_none() && symbols.is_decided(call.callee) {
            symbols.outside(call)
        } else {
            call.label.concrete()
        };
        let home = homes
            .get(&call.span)
            .copied()
            .or_else(|| holder(call.caller.map(Caller::Function)));
        if let Some(slot) = home.and_then(|h| own.get_mut(h)) {
            *slot = slot.join(&concrete);
        }
        let slot = at_span.entry(call.span).or_insert_with(Label::public);
        *slot = slot.join(&symbols.call(call.callee, &call.label));
    }
    // A generic function named as a value gets its type arguments at the name. A call of a
    // function value may run it, with their labels; one named at a call of a standard function
    // is run there.
    for name in &findings.generic_names {
        if symbols.names.contains_key(&name.span)
            && let Some(slot) = own.get_mut(hub)
        {
            *slot = slot.join(&symbols.outside(name));
        }
    }
    for edge in &findings.graph_edges {
        let Some(args) = findings.depth_host_args.get(&edge.span) else {
            continue;
        };
        for label in args.iter().filter_map(|arg| symbols.names.get(&arg.span)) {
            let slot = at_span.entry(edge.span).or_insert_with(Label::public);
            *slot = slot.join(label);
            if let Some(slot) = holder(edge.home).and_then(|h| own.get_mut(h)) {
                *slot = slot.join(&label.concrete());
            }
        }
    }
    for (span, label) in &findings.depth_inputs {
        let slot = at_span.entry(*span).or_insert_with(Label::public);
        *slot = slot.join(label);
    }
    // A lambda's check points carry the symbolic labels of the function it is written in, which
    // a call there that runs a function value may run.
    let in_lambdas = findings
        .graph_edges
        .iter()
        .map(|e| (e.from, e.home, e.span))
        .chain(
            findings
                .depth_loops
                .iter()
                .map(|l| (l.from, l.home, l.span)),
        );
    for (from, home, span) in in_lambdas {
        if from == Some(Caller::Lambda)
            && let Some(home) = holder(home)
            && let Some(label) = at_span.get(&span)
            && super::flow::symbolic(label)
        {
            let slot = symbols.lambdas.entry(home).or_insert_with(Label::public);
            *slot = slot.join(&symbols_of(label));
        }
    }
    // A lambda's node has the labels of the function it is written in, and, when a label of a
    // type parameter decides a call in one of that function's lambdas, what the package gives to
    // the type parameters: the function that runs the lambda does not know their names.
    for (i, home) in nodes.lambda_homes.iter().enumerate() {
        let Some(home) = *home else {
            continue;
        };
        let mut label = own.get(home).cloned().unwrap_or_else(|| top.clone());
        if symbols.lambdas.contains_key(&home)
            && let Some(given) = symbols.given.get(home)
        {
            label = label.join(given);
        }
        if let Some(slot) = own.get_mut(nodes.lambda_base() + i) {
            *slot = label;
        }
    }
    // The components, callees first: whether each node reaches a cycle or unseen code.
    let components = super::between::components(&succ);
    let mut component = vec![0usize; count];
    for (id, (members, _)) in components.iter().enumerate() {
        for &m in members {
            if let Some(slot) = component.get_mut(m) {
                *slot = id;
            }
        }
    }
    let mut bad = vec![false; count];
    // Whether each node's code runs a function value: a lambda, the hub or unseen code.
    let mut values = vec![false; count];
    // C: the longest chain of frames from entering each node whose code reaches no cycle and no
    // unseen code, its own frame included; 0 for the others.
    let mut longest = vec![0usize; count];
    for (members, cyclic) in &components {
        let mut is_bad = *cyclic || members.contains(&unseen);
        let mut runs = members
            .iter()
            .any(|&m| m == hub || m == unseen || nodes.is_lambda(m));
        for &m in members {
            for &t in succ.get(m).into_iter().flatten() {
                if component.get(t) == component.get(m) {
                    continue;
                }
                is_bad |= bad.get(t).copied().unwrap_or(true);
                runs |= values.get(t).copied().unwrap_or(true);
            }
        }
        // A component that reaches no cycle is one node: its chain is its own frame and the
        // deepest chain of its calls, each in an earlier component.
        let mut chain = 0usize;
        if !is_bad {
            for &m in members {
                for &position in by_node.get(m).into_iter().flatten() {
                    let Some((_, to)) = calls.get(position) else {
                        continue;
                    };
                    let deepest = to
                        .iter()
                        .map(|t| longest.get(*t).copied().unwrap_or(0))
                        .max()
                        .unwrap_or(0);
                    chain = chain.max(deepest.saturating_add(host_frame(position)));
                }
                // A hub makes no call of its own: its edges go to the code it dispatches to,
                // the function values and lambdas, or a capability's handlers (review 2, H2).
                if m >= hub {
                    for &t in succ.get(m).into_iter().flatten() {
                        chain = chain.max(longest.get(t).copied().unwrap_or(0));
                    }
                }
                chain = chain.saturating_add(frame(m));
            }
        }
        for &m in members {
            if let Some(slot) = bad.get_mut(m) {
                *slot = is_bad;
            }
            if let Some(slot) = values.get_mut(m) {
                *slot = runs;
            }
            if let Some(slot) = longest.get_mut(m) {
                *slot = chain;
            }
        }
    }
    // Which nodes are in a cycle, or are the unseen code: their depth is not bounded.
    let mut cyclic_node = vec![false; count];
    for (members, cyclic) in &components {
        for &m in members {
            if let Some(slot) = cyclic_node.get_mut(m) {
                *slot = *cyclic || m == unseen;
            }
        }
    }
    // B and C: the nodes that a cycle or unseen code reaches, callers first. Such a node runs at a
    // depth that the cycle's decisions choose, so every call its code makes counts as unbounded
    // below, with the labels of those cycles (`cycles`) in its floor (review 1 of C, H1).
    let mut under = vec![false; count];
    for (members, _) in components.iter().rev() {
        for &m in members {
            let free = cyclic_node.get(m).copied().unwrap_or(true);
            if !free && !under.get(m).copied().unwrap_or(false) {
                continue;
            }
            for &t in succ.get(m).into_iter().flatten() {
                if component.get(t) != component.get(m)
                    && let Some(slot) = under.get_mut(t)
                {
                    *slot = true;
                }
            }
        }
    }
    // Whether the code of `m` runs at a depth no chain bounds.
    let free_at = |m: usize| -> bool {
        cyclic_node.get(m).copied().unwrap_or(true) || under.get(m).copied().unwrap_or(true)
    };
    // C: the frames above each node of bounded depth, from the start of a started task along
    // the nodes in no cycle, the node's own frame included, callers first: a chain through a
    // node is `above + longest - frame` frames long. A node that reaches a cycle without being
    // in one still has a frame of its own, counted here (H1). The seeds are what a `start`'s
    // expression calls and `handle`; with a dependency not checked with the package, also the
    // hub and every handler, as for the code a started task runs below.
    let mut seeds: Vec<(usize, usize)> = Vec::new();
    for (position, (edge, (_, to))) in findings.graph_edges.iter().zip(&calls).enumerate() {
        if edge.in_start {
            for &t in to {
                seeds.push((t, host_frame(position).saturating_add(frame(t)).max(1)));
            }
        }
    }
    if let Some(handle) = env.serve_handle {
        seeds.push((handle, frame(handle).max(1)));
    }
    if foreign {
        seeds.push((hub, 1));
        for h in 0..handlers {
            seeds.push((functions + h, 1));
        }
    }
    // The most frames at each node of bounded depth on a chain from one of `seeds`, each with the
    // frames it starts at; `None` for a node that no such chain reaches. O(V + E).
    let frames_from = |seeds: &[(usize, usize)]| -> Vec<Option<usize>> {
        let mut above: Vec<Option<usize>> = vec![None; count];
        let raise = |above: &mut [Option<usize>], node: usize, frames: usize| {
            if !free_at(node)
                && let Some(slot) = above.get_mut(node)
            {
                *slot = Some(slot.map_or(frames, |before| before.max(frames)));
            }
        };
        for &(seed, frames) in seeds {
            raise(&mut above, seed, frames);
        }
        for (members, _) in components.iter().rev() {
            for &m in members {
                let Some(from) = above.get(m).copied().flatten() else {
                    continue;
                };
                for &position in by_node.get(m).into_iter().flatten() {
                    let Some((_, to)) = calls.get(position) else {
                        continue;
                    };
                    for &t in to {
                        let frames = from
                            .saturating_add(host_frame(position))
                            .saturating_add(frame(t));
                        raise(&mut above, t, frames);
                    }
                }
                // A hub passes its frames on to the code it dispatches to (H2).
                if m >= hub {
                    for &t in succ.get(m).into_iter().flatten() {
                        raise(&mut above, t, from.saturating_add(frame(t)));
                    }
                }
            }
        }
        above
    };
    let above = frames_from(&seeds);
    // The chain through each node of bounded depth.
    let through = |m: usize, above: &[Option<usize>]| -> usize {
        let deep = longest.get(m).copied().unwrap_or(0);
        let own = frame(m);
        above
            .get(m)
            .copied()
            .flatten()
            .unwrap_or(0)
            .max(own)
            .saturating_add(deep)
            .saturating_sub(own)
    };
    // C: a node on a chain longer than the default `--task-depth` counts as unbounded, and so
    // does every node that reaches it, callees first: rule B then applies to their calls.
    let spread = |long: &[usize], bad: &mut [bool]| {
        if long.is_empty() {
            return;
        }
        for &m in long {
            if let Some(slot) = bad.get_mut(m) {
                *slot = true;
            }
        }
        for (members, _) in &components {
            let reaches = members.iter().any(|&m| {
                bad.get(m).copied().unwrap_or(true)
                    || succ
                        .get(m)
                        .into_iter()
                        .flatten()
                        .any(|&t| bad.get(t).copied().unwrap_or(true))
            });
            if reaches {
                for &m in members {
                    if let Some(slot) = bad.get_mut(m) {
                        *slot = true;
                    }
                }
            }
        }
    };
    let bounded = |m: usize, bad: &[bool]| !bad.get(m).copied().unwrap_or(true);
    let long: Vec<usize> = (0..count)
        .filter(|&m| bounded(m, &bad) && through(m, &above) > DEFAULT_TASK_DEPTH)
        .collect();
    spread(&long, &mut bad);
    // The code a started task runs: what a `start`'s expression calls, and `handle`, along the
    // resolved edges; with a dependency not checked with the package, also every function
    // value and lambda and every handler (H2).
    let mut task = vec![false; count];
    let mut work: Vec<usize> = Vec::new();
    let seed = |node: usize, task: &mut Vec<bool>, work: &mut Vec<usize>| {
        if let Some(slot) = task.get_mut(node)
            && !*slot
        {
            *slot = true;
            work.push(node);
        }
    };
    for (edge, (_, to)) in findings.graph_edges.iter().zip(&calls) {
        if edge.in_start {
            for &t in to {
                seed(t, &mut task, &mut work);
            }
        }
    }
    if let Some(handle) = env.serve_handle {
        seed(handle, &mut task, &mut work);
    }
    if foreign {
        seed(hub, &mut task, &mut work);
        for h in 0..handlers {
            seed(functions + h, &mut task, &mut work);
        }
    }
    while let Some(node) = work.pop() {
        for &t in succ.get(node).into_iter().flatten() {
            seed(t, &mut task, &mut work);
        }
    }
    // `D`: the deepest chain through code a started task runs that reaches no cycle, no unseen
    // code and no chain past the default, and that no cycle reaches (C). Code that a cycle
    // reaches runs at a depth no chain bounds, and every call it makes is floored instead.
    let covered = |m: usize, bad: &[bool]| {
        task.get(m).copied().unwrap_or(false) && bounded(m, bad) && !free_at(m)
    };
    let chain = (0..count)
        .filter(|&m| covered(m, &bad))
        .map(|m| through(m, &above))
        .max()
        .unwrap_or(0);
    // `E`: the same chains, counted from the start of the run (C). Each function, handler and
    // lambda is a source with its own frame, whether or not the program calls it, so `E` stays an
    // upper bound; the engines enter `main` at depth 0, so it adds no frame unless code calls it.
    // The edge of a call in a started expression comes from the code that holds the `start`, so
    // the chain goes on through it. No cycle reaches a node that `D` covers, so none reaches the
    // code above it, and every chain counted here is finite.
    let sources: Vec<(usize, usize)> = (0..unseen)
        .map(|m| {
            let main = env
                .functions
                .get(m)
                .is_some_and(|def| def.name == "main" && def.module < env.prelude);
            (m, if main { 0 } else { frame(m) })
        })
        .collect();
    let above_run = frames_from(&sources);
    // Code of a started task on a chain longer than the default `--max-depth` counts as unbounded,
    // as code on one longer than the default `--task-depth` does. `D` keeps its value.
    let over_task = bad.clone();
    let long: Vec<usize> = (0..count)
        .filter(|&m| covered(m, &bad) && through(m, &above_run) > DEFAULT_MAX_DEPTH)
        .collect();
    spread(&long, &mut bad);
    let run_chain = (0..count)
        .filter(|&m| covered(m, &bad))
        .map(|m| through(m, &above_run))
        .max()
        .unwrap_or(0);
    // The policy calls of unbounded depth in code a started task runs, the expression of a
    // `start` included: all that the `via` can hold counts in the label of the call and of the
    // code that makes it, or the call is refused. A call of bounded depth adds nothing.
    let mut refused: BTreeMap<Span, HeldCall> = BTreeMap::new();
    let mut held: BTreeMap<Span, Label> = BTreeMap::new();
    let policy_calls: Vec<(usize, usize)> = findings
        .graph_edges
        .iter()
        .enumerate()
        .filter_map(|(position, edge)| match edge.to {
            Target::Function(g) => env
                .functions
                .get(g)
                .is_some_and(|def| def.kind == FnKind::Policy && def.module < env.prelude)
                .then_some((position, g)),
            _ => None,
        })
        .filter(|&(position, _)| {
            let (Some(edge), Some((from, to))) =
                (findings.graph_edges.get(position), calls.get(position))
            else {
                return true;
            };
            let in_task =
                edge.in_start || from.is_some_and(|m| task.get(m).copied().unwrap_or(false));
            in_task
                && (from.is_some_and(free_at)
                    || to.iter().any(|&t| bad.get(t).copied().unwrap_or(true)))
        })
        .collect();
    if !policy_calls.is_empty() {
        let holds = super::timing::policies_hold(env, findings);
        let internal = Label {
            level: una_syntax::ast::Level::Internal,
            ..Label::public()
        };
        // The nodes whose code reaches a cycle, and those whose code reaches unseen code.
        let mut pred: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (from, out) in succ.iter().enumerate() {
            for &t in out {
                if let Some(slot) = pred.get_mut(t) {
                    slot.push(from);
                }
            }
        }
        let in_cycle =
            (0..count).filter(|&m| m != unseen && cyclic_node.get(m).copied().unwrap_or(true));
        let to_cycle = super::timing::reached_from(&pred, in_cycle);
        let to_unseen = super::timing::reached_from(&pred, [unseen]);
        let handled = super::timing::reached_from(&succ, env.serve_handle);
        for (position, policy) in policy_calls {
            let (Some(edge), Some((from, to))) =
                (findings.graph_edges.get(position), calls.get(position))
            else {
                continue;
            };
            let known = holds.get(&policy);
            let label = known.map_or(&top, |(label, _)| label);
            let slot = held.entry(edge.span).or_insert_with(Label::public);
            *slot = slot.join(label);
            if !label.flows_to(&internal) {
                let any = |set: &[bool]| to.iter().any(|&t| set.get(t).copied().unwrap_or(true));
                let why = if any(&to_cycle) {
                    Unbounded::Cycle
                } else if any(&to_unseen) {
                    Unbounded::Unseen
                } else if any(&over_task) {
                    Unbounded::Long
                } else if any(&bad) {
                    Unbounded::LongRun
                } else {
                    Unbounded::Caller
                };
                refused.entry(edge.span).or_insert_with(|| HeldCall {
                    policy,
                    label: label.clone(),
                    why,
                    value: known.and_then(|(_, value)| value.clone()),
                    handled: from.is_some_and(|m| handled.get(m).copied().unwrap_or(false)),
                });
                continue;
            }
            if let Some(slot) = from.and_then(|m| own.get_mut(m)) {
                *slot = slot.join(label);
            }
            let slot = at_span.entry(edge.span).or_insert_with(Label::public);
            *slot = slot.join(label);
        }
    }
    // The join of the labels of what each node reaches, callees first.
    let mut reach = vec![Label::public(); count];
    for (members, _) in &components {
        let mut label = Label::public();
        for &m in members {
            label = label.join(own.get(m).unwrap_or(&top));
            for &t in succ.get(m).into_iter().flatten() {
                if component.get(t) != component.get(m) {
                    label = label.join(reach.get(t).unwrap_or(&top));
                }
            }
        }
        for &m in members {
            if let Some(slot) = reach.get_mut(m) {
                *slot = label.clone();
            }
        }
    }
    // The join of the labels of what the cycles that reach each node reach, callers first.
    let mut cycles = vec![Label::public(); count];
    for (members, _) in components.iter().rev() {
        for &m in members {
            if !free_at(m) {
                continue;
            }
            let mut label = cycles.get(m).cloned().unwrap_or_else(|| top.clone());
            if cyclic_node.get(m).copied().unwrap_or(true) {
                label = label.join(reach.get(m).unwrap_or(&top));
            }
            for &t in succ.get(m).into_iter().flatten() {
                if component.get(t) != component.get(m)
                    && let Some(slot) = cycles.get_mut(t)
                {
                    *slot = slot.join(&label);
                }
            }
        }
    }
    // The labels that choose the depth the code of `m` runs at, when no chain bounds it.
    let unbounded_at = |m: usize| -> Option<Label> {
        if !free_at(m) {
            return None;
        }
        let mut label = cycles.get(m).cloned().unwrap_or_else(|| top.clone());
        if cyclic_node.get(m).copied().unwrap_or(true) {
            label = label.join(reach.get(m).unwrap_or(&top));
        }
        Some(label)
    };
    // The floor after a call: `δ(c)` when its code reaches a cycle or unseen code, or when the
    // code that makes it runs at a depth that a cycle chooses (H1), with that cycle's labels;
    // and the join of `δ_out` of its targets otherwise, all in earlier components.
    let floor_of =
        |edge: &super::timing::GraphEdge, to: &[usize], m: Option<usize>, delta_out: &[Label]| {
            let depth = m.and_then(unbounded_at);
            let unbounded =
                depth.is_some() || to.iter().any(|t| bad.get(*t).copied().unwrap_or(true));
            if unbounded {
                // The lambdas of this function that the call may run, with its own symbolic
                // labels.
                let written = to
                    .iter()
                    .any(|t| values.get(*t).copied().unwrap_or(true))
                    .then(|| holder(edge.home).and_then(|h| symbols.lambdas.get(&h)))
                    .flatten()
                    .cloned()
                    .unwrap_or_else(Label::public);
                to.iter().fold(
                    at_span
                        .get(&edge.span)
                        .cloned()
                        .unwrap_or_else(Label::public)
                        .join(&depth.unwrap_or_else(Label::public))
                        .join(&written),
                    |label, t| label.join(reach.get(*t).unwrap_or(&top)),
                )
            } else {
                to.iter().fold(Label::public(), |label, t| {
                    let same = m.is_some_and(|m| component.get(*t) == component.get(m));
                    if same {
                        label
                    } else {
                        label.join(delta_out.get(*t).unwrap_or(&top))
                    }
                })
            }
        };
    let mut floors_at = vec![Label::public(); calls.len()];
    let mut delta_out = vec![Label::public(); count];
    // An installation runs none of its handler's code: its edge makes that code code a started
    // task runs (B.1), and an operation of the capability runs it, through the capability's
    // hub, where its floor is raised. So an installation raises no floor of its own.
    let installs = |edge: &super::timing::GraphEdge| matches!(edge.to, Target::Install(_));
    for (members, _) in &components {
        let mut joined = Label::public();
        for &m in members {
            for &position in by_node.get(m).into_iter().flatten() {
                let (Some(edge), Some((_, to))) =
                    (findings.graph_edges.get(position), calls.get(position))
                else {
                    continue;
                };
                if installs(edge) {
                    continue;
                }
                let floor = floor_of(edge, to, Some(m), &delta_out);
                joined = joined.join(&floor);
                if let Some(slot) = floors_at.get_mut(position) {
                    *slot = floor;
                }
            }
        }
        for &m in members {
            if let Some(slot) = delta_out.get_mut(m) {
                *slot = joined.concrete();
            }
        }
    }
    // Calls outside every node, in the expression of a `start`.
    for (position, (edge, (from, to))) in findings.graph_edges.iter().zip(&calls).enumerate() {
        if from.is_none()
            && !installs(edge)
            && let Some(slot) = floors_at.get_mut(position)
        {
            *slot = floor_of(edge, to, None, &delta_out);
        }
    }
    // The floors of the calls of code a started task runs.
    for ((edge, (from, _)), floor) in findings.graph_edges.iter().zip(&calls).zip(&floors_at) {
        let in_task = edge.in_start || from.is_some_and(|n| task.get(n).copied().unwrap_or(false));
        if !in_task || floor.is_public() {
            continue;
        }
        let slot = out
            .entry(edge.span)
            .or_insert_with(|| (Label::public(), edge.span));
        slot.0 = slot.0.join(floor);
    }
    // An argument that a standard function may call again starts under the floor its own calls
    // raise: a lambda written there, that of the calls of its body; any other value, that of the
    // whole call. Each lambda is written at one call, so each call of its body is seen once.
    let mut entries: BTreeMap<Span, Floor> = BTreeMap::new();
    for ((edge, (from, _)), whole) in findings.graph_edges.iter().zip(&calls).zip(&floors_at) {
        let Target::Function(g) = edge.to else {
            continue;
        };
        let again = env.functions.get(g).is_some_and(|def| {
            def.module >= env.prelude
                && super::timing::applies_function(env, def)
                && !calls_once(env, g)
        });
        let in_task = edge.in_start || from.is_some_and(|n| task.get(n).copied().unwrap_or(false));
        if !again || !in_task {
            continue;
        }
        for arg in findings
            .depth_host_args
            .get(&edge.span)
            .into_iter()
            .flatten()
        {
            let raised = if arg.lambda {
                let Some(node) = nodes.lambda(arg.span) else {
                    continue;
                };
                let mut raised: Option<Floor> = None;
                for &position in by_node.get(node).into_iter().flatten() {
                    let (Some(call), Some(label)) =
                        (findings.graph_edges.get(position), floors_at.get(position))
                    else {
                        continue;
                    };
                    if label.is_public() {
                        continue;
                    }
                    raised = Some(match raised {
                        Some((before, at)) => (before.join(label), at.min(call.span)),
                        None => (label.clone(), call.span),
                    });
                }
                raised
            } else {
                (!whole.is_public()).then(|| (whole.clone(), edge.span))
            };
            let Some((label, at)) = raised else {
                continue;
            };
            let slot = entries
                .entry(arg.span)
                .or_insert_with(|| (Label::public(), at));
            slot.0 = slot.0.join(&label);
        }
    }
    // A loop of code a started task runs holds the floors of the calls in its body from its
    // entry: each floored call once per loop that holds it.
    let mut loops: Vec<(Span, Floor)> = Vec::new();
    for looped in &findings.depth_loops {
        let from = nodes.of(looped.from, looped.lambda);
        let in_task =
            looped.in_start || from.is_some_and(|n| task.get(n).copied().unwrap_or(false));
        if !in_task {
            continue;
        }
        let span = looped.span;
        let mut joined: Option<Floor> = None;
        for (call, (label, _)) in out.range(Span::new(span.file, span.start, span.start)..) {
            if call.file != span.file || call.start >= span.end {
                break;
            }
            if call.end > span.end {
                continue;
            }
            joined = Some(match joined {
                Some((before, at)) => (before.join(label), at),
                None => (label.clone(), *call),
            });
        }
        if let Some(floor) = joined {
            loops.push((span, floor));
        }
    }
    let blocks = block_floors(&out, findings, |looped| {
        looped.in_start
            || nodes
                .of(looped.from, looped.lambda)
                .is_some_and(|n| task.get(n).copied().unwrap_or(false))
    });
    for (span, (label, at)) in loops {
        let slot = out.entry(span).or_insert_with(|| (Label::public(), at));
        slot.0 = slot.0.join(&label);
    }
    // The driver of a `serve` section starts a task for `handle` per request.
    let silent_handle = env
        .serve_handle
        .map(|handle| {
            let floor = if bad.get(handle).copied().unwrap_or(true) {
                reach.get(handle)
            } else {
                delta_out.get(handle)
            };
            floor
                .cloned()
                .unwrap_or_else(|| Label::top(&env.categories))
        })
        .filter(|label| !label.is_public());
    Depth {
        floors: out,
        entries,
        blocks,
        chain,
        run_chain,
        refused,
        held,
        silent_handle,
    }
}

/// The U4002 of each policy call that a started task may not make ([`Depth::refused`]), in source
/// order.
fn refuse(env: &Env<'_>, found: &Depth, report: &mut Report<'_>) {
    for (span, call) in &found.refused {
        let named = |f: Option<usize>| f.and_then(|f| env.functions.get(f)).map_or("", |d| d.name);
        let policy = named(Some(call.policy));
        let via = named(env.via_of(call.policy));
        // It comes first: with its edit, the checker knows what the `via` can hold.
        if let Some(value) = &call.value {
            report.error(
                Code::U4002,
                *span,
                format!(
                    "the checker does not know how deep this call of `{policy}` goes, nor all that its `via` function `{via}` can hold, since {}; a started task past `--task-depth` ends alone, so whether the task's later effects happen could reveal data; {}",
                    value.why, value.edit
                ),
            );
            continue;
        }
        let why = match call.why {
            Unbounded::Cycle => format!("`{via}`, or code that it reaches, can call itself"),
            Unbounded::Unseen => format!("`{via}` reaches code that the checker does not see"),
            Unbounded::Long => format!(
                "a chain of calls through `{via}`, or through code that it reaches, can be longer than the default `--task-depth`, {DEFAULT_TASK_DEPTH}"
            ),
            Unbounded::LongRun => format!(
                "a chain of calls through `{via}`, or through code that it reaches, counted from the start of the run, can be longer than the default `--max-depth`, {DEFAULT_MAX_DEPTH}"
            ),
            Unbounded::Caller => "a recursion may reach the code that makes this call".to_owned(),
        };
        let before = format!(
            "call `{policy}` on a line of its own before the first `start`, and give the task the value that it releases"
        );
        // The edit stands in the message, which is what the author of a policy reads first.
        let steps = format!(
            "write `{via}` with a fixed number of steps over a `public` range, as `for i in 0..<4`, whose body only picks values, as `same = if a == b then same else false`"
        );
        let edit = match call.why {
            Unbounded::Cycle => steps,
            Unbounded::Caller => format!(
                "call `{policy}` in the task's own code outside that recursion, once for each item from a `for` loop there, and give the recursion the values that it releases"
            ),
            // `handle` runs in a task that no `start` of the program begins.
            Unbounded::Unseen | Unbounded::Long | Unbounded::LongRun if call.handled => steps,
            Unbounded::Unseen | Unbounded::Long | Unbounded::LongRun => before.clone(),
        };
        let mut diagnostic = report.make(
            Code::U4002,
            *span,
            format!(
                "how deep this call of `{policy}` goes can depend on all that its `via` function `{via}` can hold, `{}` data included, and a started task past `--task-depth` ends alone, so whether the task's later effects happen would reveal that data; {why}; {edit}",
                call.label
            ),
        );
        if !call.handled && matches!(call.why, Unbounded::Cycle | Unbounded::Caller) {
            diagnostic.repairs.push(Report::advice(before));
        }
        report.push(diagnostic);
    }
}

/// The floor of the `start`s of each `tasks` statement that a started task may run, by the span
/// of its block: the join of the floors in `calls` of the calls that the block makes outside
/// every started expression, those of a branch of `together` in it included, since such a call
/// ends the task that runs the statement, and with it the tasks the statement started
/// (`spec/27 §7` rule 4). A call in a started expression ends its own task only. `calls` holds
/// the floors of calls alone, not yet those of loops. Each call and each `start` is read once for
/// each block around it: O(L log n + k · d) for L statements, k calls and `start`s, and d blocks
/// around one of them.
fn block_floors(
    calls: &BTreeMap<Span, Floor>,
    findings: &Findings,
    in_task: impl Fn(&DepthLoop) -> bool,
) -> BTreeMap<Span, Floor> {
    let mut blocks: BTreeMap<Span, Floor> = BTreeMap::new();
    for block in &findings.depth_blocks {
        if !in_task(block) {
            continue;
        }
        let span = block.span;
        let from = Span::new(span.file, span.start, span.start);
        let mut starts = findings.depth_starts.range(from..).peekable();
        // Where the started expressions met so far end: spans nest, so a call that begins
        // before that is in one of them.
        let mut started = span.start;
        for (call, (label, _)) in calls.range(from..) {
            if call.file != span.file || call.start >= span.end {
                break;
            }
            while let Some(start) = starts.next_if(|s| s.file == span.file && s.start <= call.start)
            {
                started = started.max(start.end);
            }
            if call.start < started {
                continue;
            }
            let slot = blocks
                .entry(span)
                .or_insert_with(|| (Label::public(), *call));
            slot.0 = slot.0.join(label);
        }
    }
    blocks
}

/// After pass 2: the policy calls that a started task may not make, U4002; and every floor that pass 2 found was read by its checks, at a label at least as
/// high; an internal error (U8001) otherwise, never an effect that a missing floor let pass.
/// Returns [`Depth::silent_handle`], of the final labels.
pub(crate) fn confirm(
    env: &Env<'_>,
    findings: &Findings,
    serves: bool,
    report: &mut Report<'_>,
) -> Option<Label> {
    let found = floors(env, findings, serves);
    refuse(env, &found, report);
    // The floors raise only the checks of effects, never a label that a `via` can hold.
    debug_assert!(
        found.held == env.depth_held,
        "what a `via` can hold changed between the probe and pass 2"
    );
    let after = found
        .floors
        .iter()
        .map(|entry| (entry, &env.depth_floor, &findings.depth_applied));
    let from = found
        .entries
        .iter()
        .map(|entry| (entry, &env.depth_entry, &findings.depth_entered));
    let blocks = found
        .blocks
        .iter()
        .map(|entry| (entry, &env.depth_block, &findings.depth_blocked));
    for ((span, (label, _)), floors, applied) in after.chain(from).chain(blocks) {
        let used = floors.get(span).map(|(l, _)| l.clone());
        let read = applied.contains(span);
        if !read || used.is_none_or(|used| !label.flows_to(&used)) {
            report.error(
                Code::U8001,
                *span,
                format!(
                    "internal error: the depth floor at this call, argument or block is `{label}`, and the checks did not read it (ADR 0117 amendment of 2026-12-11, B)"
                ),
            );
        }
    }
    found.silent_handle
}

impl Checker<'_, '_, '_> {
    /// After the call or loop at `span`: raises the depth floor of the rest of the started task
    /// to what the probe of pass 2 found there (B.3). O(log n).
    pub(crate) fn depth_after(&mut self, span: Span) {
        if self.env.depth_floor.is_empty() {
            return;
        }
        let Some((label, call)) = self.env.depth_floor.get(&span).cloned() else {
            return;
        };
        self.findings.depth_applied.insert(span);
        self.depth_raise(label, call);
    }

    /// Before the expression at `span` is checked: when it is an argument that a standard
    /// function may call again, raises the depth floor to that of the calls its own code makes
    /// (ADR 0117 amendment of 2026-12-24). O(log n).
    pub(crate) fn depth_enter(&mut self, span: Span) {
        if self.env.depth_entry.is_empty() {
            return;
        }
        let Some((label, call)) = self.env.depth_entry.get(&span).cloned() else {
            return;
        };
        self.findings.depth_entered.insert(span);
        self.depth_raise(label, call);
    }

    /// Raises the depth floor to `label`, which the call at `call` raises.
    fn depth_raise(&mut self, label: Label, call: Span) {
        self.depth_floor = Some(match self.depth_floor.take() {
            // The diagnostic names the call whose depth the floor's label is from: a call that
            // raises it names itself.
            Some((before, at)) if label.flows_to(&before) => (before, at),
            Some((before, _)) => (before.join(&label), call),
            None => (label, call),
        });
    }

    /// Records the loop at `span`, and raises the depth floor from its entry to the floors of
    /// the calls in its body (B.3).
    pub(crate) fn depth_loop(&mut self, span: Span) {
        if self.pass == super::authority::Pass::Check {
            let looped = self.depth_site(span);
            self.findings.depth_loops.push(looped);
        }
        self.depth_after(span);
    }

    /// The loop or block at `span`, with the code that holds it. O(1).
    fn depth_site(&self, span: Span) -> DepthLoop {
        DepthLoop {
            span,
            from: self.caller(),
            home: self.home(),
            lambda: self.depth_lambdas.last().copied(),
            in_start: self.in_start,
        }
    }

    /// Opens the block at `span` of a `tasks` statement, whose `start`s run under the floor of
    /// the calls the block makes outside them (ADR 0117 amendment of 2026-12-24, T). The code of
    /// the block itself keeps its own floor. O(log n).
    pub(crate) fn depth_block_open(&mut self, span: Span) {
        if self.pass == super::authority::Pass::Check {
            let block = self.depth_site(span);
            self.findings.depth_blocks.push(block);
        }
        let floor = self.env.depth_block.get(&span).cloned();
        if floor.is_some() {
            self.findings.depth_blocked.insert(span);
        }
        self.depth_blocks.push(floor);
    }

    /// Closes the block that [`Checker::depth_block_open`] opened.
    pub(crate) fn depth_block_close(&mut self) {
        self.depth_blocks.pop();
    }

    /// Enters the `start` at `span`: raises the depth floor of its expression to that of the
    /// block of its statement. The caller restores the floor after it. O(log n).
    pub(crate) fn depth_start(&mut self, span: Span) {
        if self.pass == super::authority::Pass::Check {
            self.findings.depth_starts.insert(span);
        }
        if let Some((label, call)) = self.depth_blocks.last().cloned().flatten() {
            self.depth_raise(label, call);
        }
    }

    /// Records the call at `span`, whose choice or count `raise` also decides, when it stands
    /// under a program counter above `public`: the program counter, the floor of a failure or a
    /// loop, `raise` and the depth floor of the started task (ADR 0117 amendment of 2026-12-11,
    /// D). A symbolic label counts as above `public`, since a caller may instantiate it so: a
    /// call marked that need not be only hushes more aborts, each under a frame whose entry the
    /// checker cannot show `public`. O(log n).
    pub(crate) fn depth_mark(&mut self, span: Span, raise: &Label) {
        if self.pass != super::authority::Pass::Check {
            return;
        }
        // A body that no label rule checks, as a `checked` predicate's, counts as `⊤`, as for
        // the trace (review 1 of C and D, M1).
        if !self.ctx.labels {
            self.findings.raised_calls.insert(span);
            return;
        }
        let mut label = self.ctx.pc.now(Why::Mark).join(raise);
        if let Some(floor) = &self.ctx.floor {
            label = label.join(floor);
        }
        if let Some((depth, _)) = &self.depth_floor {
            label = label.join(depth);
        }
        if label.is_public() {
            self.keep_mark(PcMark::Depth(span));
        } else {
            self.findings.raised_calls.insert(span);
        }
    }

    /// After the expression of the `start` at `span`: records it when the depth floor there is
    /// above `public`, the floor of the task that starts it included, so that the engines write
    /// no event of its task (ADR 0117 amendment of 2026-12-24, D). The floor is that of this
    /// `start`'s own calls: what another caller gives to the same function does not count. A
    /// symbolic label, and a body that no label rule checks, count as above `public`, as in
    /// [`Checker::depth_mark`]. O(log n).
    pub(crate) fn depth_silent(&mut self, span: Span) {
        if self.pass != super::authority::Pass::Check {
            return;
        }
        let label = if self.ctx.labels {
            match &self.depth_floor {
                Some((depth, _)) if !depth.is_public() => depth.clone(),
                _ => return,
            }
        } else {
            Label::top(&self.env.categories)
        };
        self.findings
            .silent_starts
            .insert(span, ((self.current, self.handler), label));
    }

    /// [`Checker::depth_mark`] for each of `spans`, the spans at which the engines enter the
    /// frames of one call (H3). O(k log n).
    pub(crate) fn depth_mark_all(&mut self, spans: &[Span], raise: &Label) {
        for &span in spans {
            self.depth_mark(span, raise);
        }
    }

    /// Starts the check of a call's effects and arguments: from here, each effect of the call
    /// that the depth floor allows waits for [`Checker::depth_arguments`]. Returns what waits in
    /// the enclosing call, to be given back there. O(1).
    pub(crate) fn depth_call(&mut self) -> Option<Vec<(Span, Label)>> {
        self.depth_waiting.replace(Vec::new())
    }

    /// Once the receiver and every argument of a call are checked: its own effects, and those of
    /// the functions given to it, run after all of them (`spec/04 §4` rule 5), so each stands
    /// under the depth floor that they raised (ADR 0117 amendment of 2026-12-11, B.3). `outer`
    /// is what [`Checker::depth_call`] returned. Each effect is looked at once here, at the one
    /// call that performs it: O(e log e) for the e effects of the call.
    pub(crate) fn depth_arguments(&mut self, outer: Option<Vec<(Span, Label)>>) {
        let waiting = std::mem::replace(&mut self.depth_waiting, outer);
        let Some((depth, call)) = self.depth_floor.clone() else {
            return;
        };
        let mut refused = std::collections::BTreeSet::new();
        for (span, bound) in waiting.into_iter().flatten() {
            // Its program counter is below `bound`, so only the floor decides. One diagnostic
            // for each effect.
            if !depth.flows_to(&bound) && refused.insert(span) {
                self.depth_refused(span, &depth, call);
                // Reported here, so not again at the call that takes the lambda around it.
                if let Some(held) = &mut self.depth_held {
                    held.retain(|_, at| *at != span);
                }
            }
        }
    }

    /// Starts the body of a lambda, which keeps the depth floor of the place where it is
    /// written (ADR 0117 amendment of 2026-12-24). Returns what [`Checker::depth_lambda_end`]
    /// restores after it.
    pub(crate) fn depth_lambda(&mut self) -> Outside {
        Outside {
            floor: self.depth_floor.clone(),
            waiting: self.depth_waiting.take(),
            held: self.depth_held.replace(BTreeMap::new()),
        }
    }

    /// Ends the body of a lambda. Its effects run when the call that takes it does, so they wait
    /// there as that call's own do: an argument checked after the lambda may still raise the
    /// floor. A call of a named function checks its lambdas after its other arguments, so most
    /// floors stand before the body is checked. A floor is raised later in three orders. An
    /// argument for another `of` parameter chooses a lambda with `if`: its condition raises it,
    /// or a branch that makes the function. A lambda in parentheses, for a parameter that no `of`
    /// clause names, as one whose type writes its `uses`, is checked where it is written, so any
    /// later argument may raise it. And a call of a function value checks all its arguments in
    /// the order they are written. The effects also run in the body of the lambda around this
    /// one, when there is one. One effect for each distinct bound goes on, the first, so a lambda
    /// costs O(b log b) for the b bounds of its effects, however deep it is nested.
    pub(crate) fn depth_lambda_end(&mut self, outside: Outside) {
        self.depth_floor = outside.floor;
        self.depth_waiting = outside.waiting;
        let held = std::mem::replace(&mut self.depth_held, outside.held);
        for (bound, span) in held.into_iter().flatten() {
            una_core::label_counters::pass_step();
            if let Some(waiting) = &mut self.depth_waiting {
                waiting.push((span, bound.clone()));
            }
            if let Some(around) = &mut self.depth_held {
                around.entry(bound).or_insert(span);
            }
        }
    }

    /// U4002 for an effect at `span` that accepts at most `bound` and stands under `pc` with the
    /// depth floor raising it above `bound` (B.4, B.5). Returns whether it reported. An effect
    /// that passes waits for the arguments of its call ([`Checker::depth_arguments`]), and in a
    /// lambda's body for those of the call that takes the lambda.
    pub(crate) fn depth_effect(&mut self, span: Span, pc: &Label, bound: &Label) -> bool {
        if !self.labels() || !pc.flows_to(bound) {
            return false;
        }
        if let Some((depth, call)) = self.depth_floor.clone()
            && !depth.flows_to(bound)
        {
            self.depth_refused(span, &depth, call);
            return true;
        }
        if !self.env.depth_floor.is_empty() {
            if let Some(waiting) = &mut self.depth_waiting {
                waiting.push((span, bound.clone()));
            }
            if let Some(held) = &mut self.depth_held {
                held.entry(bound.clone()).or_insert(span);
            }
        }
        false
    }

    /// The U4002 of an effect at `span` under the depth floor `depth`, which the call at `call`
    /// raised.
    fn depth_refused(&mut self, span: Span, depth: &Label, call: Span) {
        let at = self.report.location(call);
        let place = format!("{}:{}:{}", at.file, at.start.line, at.start.col);
        let message = if super::flow::symbolic(depth) {
            format!(
                "this effect runs only if the started task did not end alone in the call at {place}, whose depth depends on a value of a type parameter, whose label is known only at each call, so no effect may follow the call in this generic function, whatever the effect accepts; do the effect before that call, or write this function for the concrete type in place of the type parameter"
            )
        } else {
            format!(
                "this effect runs only if the started task did not end alone in the call at {place}, whose depth `{depth}` data decide; a task past `--task-depth` ends alone"
            )
        };
        let mut diagnostic = self.report.make(Code::U4002, span, message);
        diagnostic.related.push(
            self.report
                .related(call, "the call whose depth the data decide"),
        );
        self.report.push(diagnostic);
    }
}
