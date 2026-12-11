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
//! O((V + E) log(V + E)) to build the resolved graph, with the hubs: the ordered maps that find
//! a span's labels, names, arguments and `via`s, and the sort of each node's targets. Then
//! O(V + E) for its components (Tarjan) and for the label joins of `δ` and `δ_out`, in the order
//! of the components. Last, each floored call is visited once for each loop that holds it,
//! O(k · n + L log k), where k is the number of floored calls, n the deepest nesting of loops,
//! and L the number of loops. In all, O((V + E) log(V + E) + k · n + L log k).
//!
//! Section C, static chains: over the same resolved graph, the checker computes `D`, the
//! longest chain of calls (frames) a started task can make in code rule B does not cover, which
//! `una run` and the executable refuse a `--task-depth` below ([`Depth::chain`]). A node on a
//! chain longer than the default `--task-depth` ([`DEFAULT_TASK_DEPTH`]) counts as unbounded
//! instead, so that rule B applies to its calls and every program keeps a legal default run.
//! O(V + E) more, in the order of the components.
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

/// What the depth analysis of a package finds (ADR 0117 amendment of 2026-12-11, B and C).
#[derive(Clone, Debug, Default)]
pub(crate) struct Depth {
    /// The floor after each call of code a started task runs, by the call's span, and from the
    /// entry of each loop that holds one, by the loop's span (B.3).
    pub(crate) floors: BTreeMap<Span, Floor>,
    /// `D`: the longest chain of calls, in frames, that a started task can make in code rule B
    /// does not cover, at most [`DEFAULT_TASK_DEPTH`]; 0 when the package runs no started task
    /// (C).
    pub(crate) chain: usize,
}

/// A loop of code a started task may run, recorded while checking: the floor of a call in its
/// body holds from the loop's entry, since the next iteration runs the body's start after it.
#[derive(Clone, Debug)]
pub(crate) struct DepthLoop {
    /// The loop statement.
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
    /// Whether it is a lambda written at the call.
    pub(crate) lambda: bool,
}

/// The floor after a call, or from a loop's entry: its label and the call that raises it.
pub(crate) type Floor = (Label, Span);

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
/// chain `D` (C). Empty when the program of the package runs no started task. O((V + E) log(V
/// + E) + k · n + L log k), as the module states.
pub(crate) fn floors(env: &Env<'_>, findings: &Findings, serves: bool) -> Depth {
    let mut out: BTreeMap<Span, Floor> = BTreeMap::new();
    if !super::switch::runs_tasks(env, findings, serves) {
        return Depth::default();
    }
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
                        vec![unseen]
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
    let mut at_span: BTreeMap<Span, Label> = BTreeMap::new();
    for site in &findings.switch_sites {
        let concrete = site.label.concrete();
        let home = match (site.handler, site.function) {
            (Some(h), _) => nodes.holder(Caller::Handler(h)),
            (None, Some(f)) => nodes.holder(Caller::Function(f)),
            (None, None) => None,
        };
        if let Some(slot) = home.and_then(|h| own.get_mut(h)) {
            *slot = slot.join(&concrete);
        }
        let slot = at_span.entry(site.span).or_insert_with(Label::public);
        *slot = slot.join(&concrete);
    }
    for call in &findings.switch_calls {
        let concrete = call.label.concrete();
        let home = call.caller.and_then(|f| nodes.holder(Caller::Function(f)));
        if let Some(slot) = home.and_then(|h| own.get_mut(h)) {
            *slot = slot.join(&concrete);
        }
        let slot = at_span.entry(call.span).or_insert_with(Label::public);
        *slot = slot.join(&concrete);
    }
    for (i, home) in nodes.lambda_homes.iter().enumerate() {
        let label = home
            .and_then(|h| own.get(h).cloned())
            .unwrap_or_else(Label::public);
        if let Some(slot) = own.get_mut(nodes.lambda_base() + i) {
            *slot = label;
        }
    }
    for (span, label) in &findings.depth_inputs {
        let slot = at_span.entry(*span).or_insert_with(Label::public);
        *slot = slot.join(label);
    }
    // The components, callees first: whether each node reaches a cycle or unseen code, and the
    // join of the labels of what it reaches.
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
    let mut reach = vec![Label::public(); count];
    // C: the longest chain of frames from entering each node whose code reaches no cycle and no
    // unseen code, its own frame included; 0 for the others.
    let mut longest = vec![0usize; count];
    for (members, cyclic) in &components {
        let mut is_bad = *cyclic || members.contains(&unseen);
        let mut label = Label::public();
        for &m in members {
            label = label.join(own.get(m).unwrap_or(&Label::public()));
            for &t in succ.get(m).into_iter().flatten() {
                if component.get(t) == component.get(m) {
                    continue;
                }
                is_bad |= bad.get(t).copied().unwrap_or(true);
                label = label.join(reach.get(t).unwrap_or(&Label::public()));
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
            if let Some(slot) = reach.get_mut(m) {
                *slot = label.clone();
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
    // B and C: the nodes that a cycle or unseen code reaches, callers first, with the join of
    // the labels of what those cycles reach (`cycles`). Such a node runs at a depth that the
    // cycle's decisions choose, so every call its code makes counts as unbounded below, with
    // these labels in its floor (review 1 of C, H1).
    let mut under = vec![false; count];
    let mut cycles = vec![Label::public(); count];
    for (members, _) in components.iter().rev() {
        for &m in members {
            let free = cyclic_node.get(m).copied().unwrap_or(true);
            if !free && !under.get(m).copied().unwrap_or(false) {
                continue;
            }
            let mut label = cycles.get(m).cloned().unwrap_or_else(Label::public);
            if free {
                label = label.join(reach.get(m).unwrap_or(&Label::public()));
            }
            for &t in succ.get(m).into_iter().flatten() {
                if component.get(t) == component.get(m) {
                    continue;
                }
                if let Some(slot) = under.get_mut(t) {
                    *slot = true;
                }
                if let Some(slot) = cycles.get_mut(t) {
                    *slot = slot.join(&label);
                }
            }
        }
    }
    // Whether the code of `m` runs at a depth no chain bounds, and the labels that choose it.
    let unbounded_at = |m: usize| -> Option<Label> {
        let free = cyclic_node.get(m).copied().unwrap_or(true);
        if !free && !under.get(m).copied().unwrap_or(false) {
            return None;
        }
        let mut label = cycles.get(m).cloned().unwrap_or_else(Label::public);
        if free {
            label = label.join(reach.get(m).unwrap_or(&Label::public()));
        }
        Some(label)
    };
    // C: the frames above each node of bounded depth, from the start of a started task along
    // the nodes in no cycle, the node's own frame included, callers first: a chain through a
    // node is `above + longest - frame` frames long. A node that reaches a cycle without being
    // in one still has a frame of its own, counted here (H1). The seeds are what a `start`'s
    // expression calls and `handle`; with a dependency not checked with the package, also the
    // hub and every handler, as for the code a started task runs below.
    let mut above = vec![0usize; count];
    let mut seeds: Vec<(usize, usize)> = Vec::new();
    for (position, (edge, (_, to))) in findings.graph_edges.iter().zip(&calls).enumerate() {
        if edge.in_start {
            for &t in to {
                seeds.push((t, host_frame(position).saturating_add(frame(t))));
            }
        }
    }
    if let Some(handle) = env.serve_handle {
        seeds.push((handle, frame(handle)));
    }
    if foreign {
        seeds.push((hub, 0));
        for h in 0..handlers {
            seeds.push((functions + h, 1));
        }
    }
    for &(seed, frames) in &seeds {
        if unbounded_at(seed).is_none()
            && let Some(slot) = above.get_mut(seed)
        {
            *slot = (*slot).max(frames.max(1));
        }
    }
    for (members, _) in components.iter().rev() {
        for &m in members {
            let from = above.get(m).copied().unwrap_or(0);
            if from == 0 {
                continue;
            }
            for &position in by_node.get(m).into_iter().flatten() {
                let Some((_, to)) = calls.get(position) else {
                    continue;
                };
                for &t in to {
                    let frames = from
                        .saturating_add(host_frame(position))
                        .saturating_add(frame(t));
                    if unbounded_at(t).is_none()
                        && let Some(slot) = above.get_mut(t)
                    {
                        *slot = (*slot).max(frames);
                    }
                }
            }
            // A hub passes its frames on to the code it dispatches to (H2).
            if m >= hub {
                for &t in succ.get(m).into_iter().flatten() {
                    let frames = from.saturating_add(frame(t));
                    if unbounded_at(t).is_none()
                        && let Some(slot) = above.get_mut(t)
                    {
                        *slot = (*slot).max(frames);
                    }
                }
            }
        }
    }
    // The chain through each node of bounded depth.
    let through = |m: usize, above: &[usize]| -> usize {
        let deep = longest.get(m).copied().unwrap_or(0);
        let own = frame(m);
        above
            .get(m)
            .copied()
            .unwrap_or(0)
            .max(own)
            .saturating_add(deep)
            .saturating_sub(own)
    };
    // C: a node on a chain longer than the default `--task-depth` counts as unbounded, and so
    // does every node that reaches it, callees first: rule B then applies to their calls.
    let mut long = false;
    for m in 0..count {
        if !bad.get(m).copied().unwrap_or(true)
            && through(m, &above) > DEFAULT_TASK_DEPTH
            && let Some(slot) = bad.get_mut(m)
        {
            *slot = true;
            long = true;
        }
    }
    if long {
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
    }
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
    let chain = (0..count)
        .filter(|&m| {
            task.get(m).copied().unwrap_or(false)
                && !bad.get(m).copied().unwrap_or(true)
                && unbounded_at(m).is_none()
        })
        .map(|m| through(m, &above))
        .max()
        .unwrap_or(0);
    // The floor after a call: `δ(c)` when its code reaches a cycle or unseen code, or when the
    // code that makes it runs at a depth that a cycle chooses (H1), with that cycle's labels;
    // and the join of `δ_out` of its targets otherwise, all in earlier components.
    let floor_of =
        |edge: &super::timing::GraphEdge, to: &[usize], m: Option<usize>, delta_out: &[Label]| {
            let depth = m.and_then(unbounded_at);
            let unbounded =
                depth.is_some() || to.iter().any(|t| bad.get(*t).copied().unwrap_or(true));
            if unbounded {
                to.iter().fold(
                    at_span
                        .get(&edge.span)
                        .cloned()
                        .unwrap_or_else(Label::public)
                        .join(&depth.unwrap_or_else(Label::public)),
                    |label, t| label.join(reach.get(*t).unwrap_or(&Label::public())),
                )
            } else {
                to.iter().fold(Label::public(), |label, t| {
                    let same = m.is_some_and(|m| component.get(*t) == component.get(m));
                    if same {
                        label
                    } else {
                        label.join(delta_out.get(*t).unwrap_or(&Label::public()))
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
                *slot = joined.clone();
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
    for (span, (label, at)) in loops {
        let slot = out.entry(span).or_insert_with(|| (Label::public(), at));
        slot.0 = slot.0.join(&label);
    }
    Depth { floors: out, chain }
}

/// After pass 2: every floor that pass 2 found was read by its checks, at a label at least as
/// high; an internal error (U8001) otherwise, never an effect that a missing floor let pass.
pub(crate) fn confirm(env: &Env<'_>, findings: &Findings, serves: bool, report: &mut Report<'_>) {
    let found = floors(env, findings, serves).floors;
    for (span, (label, _)) in &found {
        let used = env.depth_floor.get(span).map(|(l, _)| l.clone());
        let read = findings.depth_applied.contains(span);
        if !read || used.is_none_or(|used| !label.flows_to(&used)) {
            report.error(
                Code::U8001,
                *span,
                format!(
                    "internal error: the depth floor after this call is `{label}`, and the checks did not read it (ADR 0117 amendment of 2026-12-11, B)"
                ),
            );
        }
    }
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
            let looped = DepthLoop {
                span,
                from: self.caller(),
                home: self.home(),
                lambda: self.depth_lambdas.last().copied(),
                in_start: self.in_start,
            };
            self.findings.depth_loops.push(looped);
        }
        self.depth_after(span);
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
        let mut label = self.ctx.pc.join(raise);
        if let Some(floor) = &self.ctx.floor {
            label = label.join(floor);
        }
        if let Some((depth, _)) = &self.depth_floor {
            label = label.join(depth);
        }
        if !label.is_public() {
            self.findings.raised_calls.insert(span);
        }
    }

    /// [`Checker::depth_mark`] for each of `spans`, the spans at which the engines enter the
    /// frames of one call (H3). O(k log n).
    pub(crate) fn depth_mark_all(&mut self, spans: &[Span], raise: &Label) {
        for &span in spans {
            self.depth_mark(span, raise);
        }
    }

    /// U4002 for an effect at `span`, named `what`, that accepts at most `bound` and stands
    /// under `pc` with the depth floor raising it above `bound` (B.4, B.5). Returns whether it
    /// reported.
    pub(crate) fn depth_effect(&mut self, span: Span, pc: &Label, bound: &Label) -> bool {
        if !self.labels() {
            return false;
        }
        let Some((depth, call)) = self.depth_floor.clone() else {
            return false;
        };
        if !pc.flows_to(bound) || pc.join(&depth).flows_to(bound) {
            return false;
        }
        let at = self.report.location(call);
        let mut diagnostic = self.report.make(
            Code::U4002,
            span,
            format!(
                "this effect runs only if the started task did not end alone in the call at {}:{}:{}, whose depth `{depth}` data decide; a task past `--task-depth` ends alone",
                at.file, at.start.line, at.start.col
            ),
        );
        diagnostic.related.push(
            self.report
                .related(call, "the call whose depth the data decide"),
        );
        self.report.push(diagnostic);
        true
    }
}
