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
//! related location).
//!
//! The call graph is that of ADR 0116 P1 ([`super::timing::GraphEdge`]), resolved (B.1):
//! - a call of a function value goes to every function of the package named as a value and to
//!   every lambda's code, a superset of the values whose type matches; it counts as reaching
//!   unseen code when the package calls a dependency not checked with it, whose values the
//!   checker does not see, and when it calls a `uses of` parameter;
//! - an operation goes to the operation bodies of each handler of the package for its
//!   capability, and an installation to the handler's;
//! - a policy goes to its `via`;
//! - a function of a standard module is host code. It enters Una code only through a function
//!   argument, and the engines check the depth and the stack only on entry to Una code
//!   (`Machine::enter`, `una_rt_enter`). The ones that apply a function argument are listed in
//!   [`BOUNDED_HOST`], each stated in `docs/security/tcb.md` to call it at one fixed nesting
//!   level; a call of one goes to every function value and lambda, as a call of a value does.
//!   One that applies a function argument and is not listed reaches unseen code.
//!
//! O(V + E) for the graph and its components (Tarjan), O(V + E) label joins for `δ` and `δ_out`
//! in the order of the components, and O(L · k) for the L loops of the k calls they hold.

use std::collections::{BTreeMap, BTreeSet};

use una_diag::Code;
use una_syntax::Span;

use super::Findings;
use super::Report;
use super::check::Checker;
use super::env::{Env, FnKind};
use super::label::Label;
use super::timing::{Caller, Target};

/// The functions of the standard modules that apply a function argument and are stated to call
/// it at one fixed nesting level, with no Una frame of their own on the data and a native stack
/// independent of the data (`docs/security/tcb.md`, "Depth of standard functions"). By module
/// path and name.
pub(crate) const BOUNDED_HOST: &[(&str, &str)] = &[
    ("prelude", "map"),
    ("prelude", "filter"),
    ("prelude", "first_where"),
    ("prelude", "fold"),
    ("prelude", "dense_array_map"),
    ("prelude", "dense_array_zip_map"),
    ("prelude", "dense_array_update"),
    ("prelude", "dense_array_fold"),
    ("prelude", "dense_matrix_map"),
    ("prelude", "dense_matrix_zip_map"),
    ("prelude", "dense_matrix_update"),
    ("prelude", "dense_matrix_fold"),
    ("prelude", "dense_tensor_map"),
    ("prelude", "dense_tensor_zip_map"),
    ("prelude", "dense_tensor_update"),
    ("prelude", "dense_tensor_fold"),
    ("std.collections", "update"),
    ("std.map", "update"),
];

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
    /// Whether it lies in the expression of a `start`.
    pub(crate) in_start: bool,
}

/// The floor after a call, or from a loop's entry: its label and the call that raises it.
pub(crate) type Floor = (Label, Span);

/// The nodes of the resolved graph: each function's body, each handler's operations, and the
/// lambdas written in each, then one node for code the checker does not see.
struct Nodes {
    functions: usize,
    handlers: usize,
}

impl Nodes {
    fn count(&self) -> usize {
        2 * (self.functions + self.handlers) + 1
    }

    fn unseen(&self) -> usize {
        2 * (self.functions + self.handlers)
    }

    fn holder(&self, caller: Caller) -> Option<usize> {
        match caller {
            Caller::Function(f) if f < self.functions => Some(f),
            Caller::Handler(h) if h < self.handlers => Some(self.functions + h),
            _ => None,
        }
    }

    /// The node of code at `from`, in `home`: a lambda's code has a node per home.
    fn of(&self, from: Option<Caller>, home: Option<Caller>) -> Option<usize> {
        match from? {
            Caller::Lambda => self
                .holder(home?)
                .map(|h| h + self.functions + self.handlers),
            other => self.holder(other),
        }
    }
}

/// Whether the standard function `def` is stated to apply its function argument at one fixed
/// nesting level ([`BOUNDED_HOST`]).
fn bounded_host(env: &Env<'_>, def: &super::env::FnDef<'_>) -> bool {
    let module = env.modules.get(def.module).map_or("", |m| m.path.as_str());
    BOUNDED_HOST
        .iter()
        .any(|&(path, name)| path == module && name == def.name)
}

/// The floor after each call of code a started task runs, by the call's span, and from the
/// entry of each loop that holds one, by the loop's span (B.1 to B.3). Empty when the program of
/// the package runs no started task. O(V + E + L · k).
pub(crate) fn floors(env: &Env<'_>, findings: &Findings, serves: bool) -> BTreeMap<Span, Floor> {
    let mut out: BTreeMap<Span, Floor> = BTreeMap::new();
    if !super::switch::runs_tasks(env, findings, serves) {
        return out;
    }
    let nodes = Nodes {
        functions: env.functions.len(),
        handlers: env.handlers.len(),
    };
    let unseen = nodes.unseen();
    let count = nodes.count();
    // Values that the checker cannot see: a dependency not checked with the package may pass
    // any function value in.
    let foreign_values = env
        .functions
        .iter()
        .any(|def| def.module < env.prelude && !env.reports(def.module));
    // Every function value and lambda of the package.
    let mut values: BTreeSet<usize> = BTreeSet::new();
    for &f in &findings.function_values {
        match env.functions.get(f) {
            Some(def) if def.module < env.prelude && env.reports(def.module) => {
                values.insert(f);
            }
            Some(def) if def.module < env.prelude => {
                values.insert(unseen);
            }
            _ => {}
        }
    }
    for edge in &findings.graph_edges {
        if edge.from == Some(Caller::Lambda)
            && let Some(node) = nodes.of(edge.from, edge.home)
        {
            values.insert(node);
        }
    }
    let vias: BTreeMap<usize, usize> = findings.policy_vias.iter().copied().collect();
    // The targets of each edge, resolved.
    let targets = |edge: &super::timing::GraphEdge| -> Vec<usize> {
        match &edge.to {
            Target::Function(g) => {
                let Some(def) = env.functions.get(*g) else {
                    return vec![unseen];
                };
                if def.module >= env.prelude {
                    if !super::timing::applies_function(env, def) {
                        Vec::new()
                    } else if bounded_host(env, def) {
                        if foreign_values {
                            vec![unseen]
                        } else {
                            values.iter().copied().collect()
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
                if foreign_values || findings.depth_unresolved.contains(&edge.span) {
                    vec![unseen]
                } else {
                    values.iter().copied().collect()
                }
            }
            Target::Op(cap, _) => env
                .handlers
                .iter()
                .enumerate()
                .filter(|(_, h)| h.capability == Some(*cap) && h.module < env.prelude)
                .map(|(id, h)| {
                    if env.reports(h.module) {
                        nodes.functions + id
                    } else {
                        unseen
                    }
                })
                .collect(),
            Target::Install(h) => match env.handlers.get(*h) {
                Some(def) if def.module >= env.prelude => Vec::new(),
                Some(def) if env.reports(def.module) => vec![nodes.functions + *h],
                _ => vec![unseen],
            },
        }
    };
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); count];
    // Each edge: its node, its resolved targets, and its index.
    let mut calls: Vec<(Option<usize>, Vec<usize>, usize)> = Vec::new();
    for (index, edge) in findings.graph_edges.iter().enumerate() {
        let from = nodes.of(edge.from, edge.home);
        let to = targets(edge);
        if let Some(from) = from
            && let Some(out) = succ.get_mut(from)
        {
            out.extend(to.iter().copied());
        }
        calls.push((from, to, index));
    }
    for out in &mut succ {
        out.sort_unstable();
        out.dedup();
    }
    // The label of the check points each node's code records.
    let mut own = vec![Label::public(); count];
    let add = |own: &mut Vec<Label>, home: usize, label: &Label| {
        for node in [home, home + nodes.functions + nodes.handlers] {
            if let Some(slot) = own.get_mut(node) {
                *slot = slot.join(label);
            }
        }
    };
    let mut at_span: BTreeMap<Span, Label> = BTreeMap::new();
    for site in &findings.switch_sites {
        let concrete = site.label.concrete();
        let home = match (site.handler, site.function) {
            (Some(h), _) => nodes.holder(Caller::Handler(h)),
            (None, Some(f)) => nodes.holder(Caller::Function(f)),
            (None, None) => None,
        };
        if let Some(home) = home {
            add(&mut own, home, &concrete);
        }
        let slot = at_span.entry(site.span).or_insert_with(Label::public);
        *slot = slot.join(&concrete);
    }
    for call in &findings.switch_calls {
        let concrete = call.label.concrete();
        if let Some(home) = call.caller.and_then(|f| nodes.holder(Caller::Function(f))) {
            add(&mut own, home, &concrete);
        }
        let slot = at_span.entry(call.span).or_insert_with(Label::public);
        *slot = slot.join(&concrete);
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
        for &m in members {
            if let Some(slot) = bad.get_mut(m) {
                *slot = is_bad;
            }
            if let Some(slot) = reach.get_mut(m) {
                *slot = label.clone();
            }
        }
    }
    // The code a started task runs: what a `start`'s expression calls, and `handle`, along the
    // resolved edges.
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
    for (_, to, index) in &calls {
        if findings.graph_edges.get(*index).is_some_and(|e| e.in_start) {
            for &t in to {
                seed(t, &mut task, &mut work);
            }
        }
    }
    if let Some(handle) = env.serve_handle {
        seed(handle, &mut task, &mut work);
    }
    while let Some(node) = work.pop() {
        for &t in succ.get(node).into_iter().flatten() {
            seed(t, &mut task, &mut work);
        }
    }
    // `δ_out` of each node, in the order of the components, callees first: the join of the
    // floor after each of its calls. A call whose code reaches a cycle or unseen code has the
    // floor `δ(c)`; another has the join of `δ_out` of its targets, all in earlier components.
    let mut by_node: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (position, (from, _, _)) in calls.iter().enumerate() {
        if let Some(node) = from
            && let Some(list) = by_node.get_mut(*node)
        {
            list.push(position);
        }
    }
    let mut floor_of = vec![Label::public(); calls.len()];
    let mut delta_out = vec![Label::public(); count];
    for (members, _) in &components {
        for &m in members {
            for &position in by_node.get(m).into_iter().flatten() {
                let Some((_, to, index)) = calls.get(position) else {
                    continue;
                };
                let Some(edge) = findings.graph_edges.get(*index) else {
                    continue;
                };
                let unbounded = to.iter().any(|t| bad.get(*t).copied().unwrap_or(true));
                let floor = if unbounded {
                    to.iter().fold(
                        at_span
                            .get(&edge.span)
                            .cloned()
                            .unwrap_or_else(Label::public),
                        |label, t| label.join(reach.get(*t).unwrap_or(&Label::public())),
                    )
                } else {
                    to.iter().fold(Label::public(), |label, t| {
                        let same = component.get(*t) == component.get(m);
                        if same {
                            label
                        } else {
                            label.join(delta_out.get(*t).unwrap_or(&Label::public()))
                        }
                    })
                };
                if let Some(slot) = floor_of.get_mut(position) {
                    *slot = floor.clone();
                }
            }
        }
        let mut joined = Label::public();
        for &m in members {
            for &position in by_node.get(m).into_iter().flatten() {
                joined = joined.join(floor_of.get(position).unwrap_or(&Label::public()));
            }
        }
        for &m in members {
            if let Some(slot) = delta_out.get_mut(m) {
                *slot = joined.clone();
            }
        }
    }
    // Calls outside every node, in the expression of a `start`: their floor from their targets.
    for (position, (from, to, index)) in calls.iter().enumerate() {
        if from.is_some() {
            continue;
        }
        let Some(edge) = findings.graph_edges.get(*index) else {
            continue;
        };
        let unbounded = to.iter().any(|t| bad.get(*t).copied().unwrap_or(true));
        let floor = if unbounded {
            to.iter().fold(
                at_span
                    .get(&edge.span)
                    .cloned()
                    .unwrap_or_else(Label::public),
                |label, t| label.join(reach.get(*t).unwrap_or(&Label::public())),
            )
        } else {
            to.iter().fold(Label::public(), |label, t| {
                label.join(delta_out.get(*t).unwrap_or(&Label::public()))
            })
        };
        if let Some(slot) = floor_of.get_mut(position) {
            *slot = floor;
        }
    }
    // The floors of the calls of code a started task runs.
    for (position, (from, _, index)) in calls.iter().enumerate() {
        let Some(edge) = findings.graph_edges.get(*index) else {
            continue;
        };
        let in_task = edge.in_start || from.is_some_and(|n| task.get(n).copied().unwrap_or(false));
        let Some(floor) = floor_of.get(position) else {
            continue;
        };
        if !in_task || floor.is_public() {
            continue;
        }
        let slot = out
            .entry(edge.span)
            .or_insert_with(|| (Label::public(), edge.span));
        slot.0 = slot.0.join(floor);
    }
    // A loop of code a started task runs holds the floors of the calls in its body from its
    // entry.
    let mut loops: Vec<(Span, Floor)> = Vec::new();
    for looped in &findings.depth_loops {
        let from = nodes.of(looped.from, looped.home);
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
    out
}

/// After pass 2: every floor that pass 2 found was read by its checks, at a label at least as
/// high; an internal error (U8001) otherwise, never an effect that a missing floor let pass.
pub(crate) fn confirm(env: &Env<'_>, findings: &Findings, serves: bool, report: &mut Report<'_>) {
    let found = floors(env, findings, serves);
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
            Some((before, at)) => (before.join(&label), at),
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
                in_start: self.in_start,
            };
            self.findings.depth_loops.push(looped);
        }
        self.depth_after(span);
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
