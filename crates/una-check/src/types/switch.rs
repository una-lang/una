//! The check points that labeled data can decide, in a package whose program can run started
//! tasks (`spec/27 §8` rule 5, #1684, #1708).
//!
//! The interpreter, and native code under `--virtual-time`, switch from the task that runs to
//! the next ready one after 1024 check points in its turn: each call of Una code, each
//! operation, each loop iteration and each element of a prelude function that applies a
//! function argument (`spec/27 §8` rule 2). So the order of the tasks' effects is a function of
//! how many check points each task passed, the root task included, which counts its turn from
//! the start of the run. Control flow diverges only at a decision, and every check point
//! between a decision and its join runs under a program counter that the decision's label
//! raises; `stop` and failures on labeled data already need a program counter that the loop or
//! the caller starts with (U4002). So when no check point runs under a program counter above
//! `internal`, the count of every task depends on data at most `internal`.
//!
//! While a body is checked, [`Checker::switch_site`] records each check point whose program
//! counter, joined with the effect floor and the label of what decides it, is above `public`,
//! and [`Checker::switch_call`] each call of a generic function, whose labels
//! [`Checker::settle_gives`] reads once the declaration is typed. Once the package is checked,
//! [`switch_points`] reports those above `internal`, U4002, when its program can run started
//! tasks, and returns those above `public` but at most `internal`, the open residual of #1708,
//! for the report's `information.timing` list as `task switch`.
//!
//! **A policy call** is one step for the other tasks (`spec/27 §8` rule 2): what its `via` does
//! moves no switch. Data above `internal` that the call gives it is refused all the same, since
//! the depth of the `via`'s calls could end the task. In the list, the label of its argument
//! alone makes no entry: the program counter does, and what [`policy_calls`] adds.
//!
//! A site above the bound only
//! through a type parameter's label `ℓ_T` is reported at the calls that instantiate its
//! function with data above the bound instead, through the generic calls that pass `ℓ_T` on,
//! and at the site itself when its function is used as a value, whose instances the checker
//! does not follow. A generic call outside every function, in a handler's operation body, has
//! no caller that instantiates a symbol it carries: that symbol, the `data*` of `Keys.hmac`,
//! counts as `⊤` there (#2865).
//!
//! O(1) per check point and per call while checking, then O((sites + calls) log n) after the
//! package for each of the two bounds, one pass over a worklist with ordered sets and maps:
//! near linear in the size of the package.

use std::collections::{BTreeMap, BTreeSet};

use una_diag::Code;
use una_syntax::Span;

use super::Findings;
use super::Report;
use super::call::Checked;
use super::check::Checker;
use super::env::{Env, FnDef, FnKind};
use super::label::Label;
use super::pc::{PcMark, Why};
use super::ty::Ty;

/// A check point that data above `public` can decide (#1684).
#[derive(Clone, Debug)]
pub(crate) struct SwitchSite {
    /// The construct.
    pub(crate) span: Span,
    /// What decides whether it runs: the program counter, joined with the effect floor and the
    /// label of what chooses it, symbolic labels included.
    pub(crate) label: Label,
    /// How a message names it.
    pub(crate) what: String,
    /// The function whose body holds it, lambdas written in it included.
    pub(crate) function: Option<usize>,
    /// The handler whose operation body holds it, outside every function.
    pub(crate) handler: Option<usize>,
    /// For the call of a policy, what `label` is without the call's argument.
    pub(crate) policy: Option<PolicySite>,
}

/// The call of a policy as a check point.
#[derive(Clone, Debug)]
pub(crate) struct PolicySite {
    /// The policy's name.
    pub(crate) name: String,
    /// What decides whether the call runs: the program counter, joined with the effect floor.
    pub(crate) place: Label,
}

impl SwitchSite {
    /// The label that counts against `bound`: for the call of a policy under the bound `public`,
    /// the one of the report's list, that of its place alone, since the work of a `via` is one
    /// step for the other tasks; else the whole label. O(1).
    fn counted(&self, bound: &Label) -> &Label {
        match &self.policy {
            Some(policy) if bound.is_public() => &policy.place,
            _ => &self.label,
        }
    }
}

/// A call of a generic function, for the sites that its type arguments decide (#1684), or such
/// a function named as a value.
#[derive(Clone, Debug)]
pub(crate) struct GenericCall {
    /// The call.
    pub(crate) span: Span,
    /// The function whose body holds it, and the callee.
    pub(crate) caller: Option<usize>,
    pub(crate) callee: usize,
    /// What the callee's type parameters can carry: every label of its type arguments, joined at
    /// a call with those of its arguments and the program counter.
    pub(crate) label: Label,
}

/// A call of a generic function, or the name of one used as a value, whose label is read once the
/// declaration ends ([`Checker::settle_gives`]): what its type parameters carry may be known only
/// by the type that its result flows into, after the call.
#[derive(Clone, Debug)]
pub(crate) struct UnsettledGive {
    /// The call or the name, and the function.
    pub(crate) span: Span,
    pub(crate) callee: usize,
    /// Its type arguments, and at a call the types of its arguments.
    pub(crate) types: Vec<Ty>,
    /// The program counter joined with the floor at the call; `None` at a name.
    pub(crate) base: Option<Label>,
    /// Whether it is a call in an `expect` line ([`Checker::in_expect`]), kept apart
    /// ([`Findings::expect_calls`]).
    pub(crate) expect: bool,
}

impl Checker<'_, '_, '_> {
    /// Records each call of a generic function, and each name of one used as a value, with what
    /// its type parameters carry: the join of every label of its type arguments and, at a call,
    /// of its arguments and the program counter (ADR 0117 amendment of 2026-12-24, item 2).
    ///
    /// The one place that writes these records, for calls and names alike. It runs once the
    /// declaration is typed, and seals its variables first, so that none can change after its
    /// label is read ([`super::unify::Vars::seal`]). A type that still holds an unsolved variable
    /// has no label to read and counts as `⊤`: the record is never `public` because nothing was
    /// known. O(G × S) for `G` calls and names with types of size `S`.
    pub(crate) fn settle_gives(&mut self) {
        self.vars.seal();
        for give in std::mem::take(&mut self.unsettled_gives) {
            let mut label = Label::public();
            // A program counter may name the label of a variable, as a type does.
            let base = give.base.as_ref().map(|base| Ty::Bool.with_label(base));
            for ty in give.types.iter().chain(&base) {
                label = label.join(&match self.vars.settled(ty) {
                    // A type parameter of this declaration carries its own symbolic label, also
                    // where a declared type names it without one.
                    Some(ty) => self
                        .symbolic(&ty)
                        .every_label(&self.env.kind_labels, self.vars.reader()),
                    None => self.top(),
                });
            }
            if give.base.is_some() && self.current == Some(give.callee) {
                // A call checked twice counts as one with its own only when it is both times.
                let own = self.gives_its_own(&give.types);
                let known = self.findings.own_instances.entry(give.span).or_insert(own);
                *known &= own;
            }
            let call = GenericCall {
                span: give.span,
                caller: self.current,
                callee: give.callee,
                label,
            };
            if give.expect {
                self.findings.expect_calls.push(call);
            } else if give.base.is_some() {
                self.findings.switch_calls.push(call);
            } else {
                self.findings.generic_names.push(call);
            }
        }
    }
}

impl Checker<'_, '_, '_> {
    /// Whether `types`, which start with the type arguments of a call of the function being
    /// checked in its own body, give it its own type parameters, each in its place and with no
    /// label but its own: then a symbolic label means the same in the call as at it. `false`
    /// for a type argument that is not known. O(P) for `P` type parameters.
    fn gives_its_own(&self, types: &[Ty]) -> bool {
        self.type_params.iter().enumerate().all(|(index, name)| {
            let Some(ty) = types.get(index).and_then(|ty| self.vars.settled(ty)) else {
                return false;
            };
            let label = ty.top_label(self.vars.reader());
            matches!(ty.unlabeled(), Ty::Param(at) if *at == index)
                && label.concrete().is_public()
                && label
                    .symbols
                    .iter()
                    .all(|symbol| symbol.trim_end_matches('*') == *name)
        })
    }
}

/// `internal`, the most that the count of check points may depend on (#1684); a count that
/// data above `public` decide is the residual of #1708, which the report lists.
fn internal() -> Label {
    Label {
        level: una_syntax::ast::Level::Internal,
        ..Label::public()
    }
}

/// A check point whose count data above `public`, at most `internal`, decide, for the report's
/// `information.timing` list: the construct `task switch`, the qualified name of the function
/// that holds it, where it is, and its label (#1708).
pub(crate) type SwitchEntry = (&'static str, String, Span, Label);

impl Checker<'_, '_, '_> {
    /// Records the check point at `span`, named `what`, when the program counter, joined with
    /// the effect floor and `raise`, what chooses it, is above `public`. The timing floor of
    /// a `within` does not count: a deadline cuts at a check point when the clock passes it,
    /// and under the interpreter's virtual clock only the run moves the clock, never a count
    /// of check points; under the real clock the order is out of model (`spec/27 §8` rule 4).
    /// O(1).
    pub(crate) fn switch_site(&mut self, span: Span, raise: &Label, what: impl FnOnce() -> String) {
        self.switch_site_of(span, raise, None, what);
    }

    /// [`Checker::switch_site`]; with `policy`, for the call of the policy of that name, whose
    /// argument has the label `raise`. O(1).
    fn switch_site_of(
        &mut self,
        span: Span,
        raise: &Label,
        policy: Option<&str>,
        what: impl FnOnce() -> String,
    ) {
        if !self.labels() {
            return;
        }
        let mut place = self.ctx.pc.now(Why::Mark).clone();
        if let Some(floor) = &self.ctx.floor {
            place = place.join(floor);
        }
        let label = place.join(raise);
        let raised = !label.is_public();
        let open = self.pc_is_open();
        if !raised && !open {
            return;
        }
        let site = SwitchSite {
            span,
            label,
            what: what(),
            function: self.current,
            handler: self.handler,
            policy: policy.map(|name| PolicySite {
                name: name.to_owned(),
                place,
            }),
        };
        let at = raised.then_some(self.findings.switch_sites.len());
        if open {
            self.keep_mark(PcMark::Switch(Box::new(site.clone()), at));
        }
        if raised {
            self.findings.switch_sites.push(site);
        }
    }

    /// Records the call at `span` of `def` with the arguments `checked` as a check point:
    /// - a prelude function passes none, as host code, unless it applies a function argument,
    ///   once per element: then the top labels of its arguments decide how many, the deep ones
    ///   for `first_where`, whose predicate decides where it stops;
    /// - a function whose code the label rules do not check, in a standard module other than
    ///   the prelude, in a dependency not checked with the package, or a policy's `via`, may run
    ///   any number of check points on its arguments, so their deep labels count;
    /// - any other function is a check point at the program counter, and a generic one is
    ///   recorded with its type arguments and its arguments, whose labels its type parameters
    ///   carry.
    pub(crate) fn switch_call(
        &mut self,
        span: Span,
        id: usize,
        def: &FnDef<'_>,
        type_args: &[Ty],
        checked: &[Checked<'_>],
    ) {
        // ADR 0117 amendment of 2026-12-11 (B.1): a call of a standard function that applies a
        // function argument goes to that argument in the resolved graph of the depth floor.
        if self.pass == super::authority::Pass::Check
            && def.module >= self.env.prelude
            && super::timing::applies_function(self.env, def)
        {
            let args: Vec<super::depth::HostArgument> = checked
                .iter()
                .filter(|(_, _, param, _)| matches!(param.unlabeled(), super::ty::Ty::Fn(_)))
                .map(|(span, _, _, _)| {
                    // A lambda in parentheses is the lambda: the parentheses run nothing.
                    let span = self.findings.depth_parens.get(span).unwrap_or(span);
                    let text = self.report.text(*span);
                    let named =
                        !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_');
                    let lambda = text.starts_with("fn(") || text.starts_with("fn ");
                    super::depth::HostArgument {
                        span: *span,
                        named: named && !lambda,
                        lambda,
                    }
                })
                .collect();
            self.findings.depth_host_args.insert(span, args);
        }
        // ADR 0117 amendment of 2026-12-11 (D): the spans at which the engines enter a frame for
        // this call: its own, and for a standard function that applies a function argument,
        // that argument's too, since elaboration may apply it there (`update`'s `change`,
        // review 1 of C and D, H3).
        let mut marks = vec![span];
        if def.module >= self.env.prelude && super::timing::applies_function(self.env, def) {
            marks.extend(
                checked
                    .iter()
                    .filter(|(_, _, param, _)| matches!(param.unlabeled(), super::ty::Ty::Fn(_)))
                    .map(|(arg, _, _, _)| *arg),
            );
        }
        if !self.labels() {
            // A body no label rule checks, as a `checked` predicate's, counts as `⊤` (M1).
            self.depth_mark_all(&marks, &Label::public());
            // An `expect` line decides no check point that the rules count, but its arguments
            // have labels, which say what the test gives to a generic function.
            if self.in_expect() && !def.type_params.is_empty() {
                self.give_types(span, id, type_args, checked, true);
            }
            return;
        }
        let prelude = self
            .env
            .modules
            .get(def.module)
            .is_some_and(|m| m.path == "prelude");
        let standard = def.module >= self.env.prelude;
        let unseen = (standard && !prelude)
            || (!standard && !self.env.reports(def.module))
            || def.kind == FnKind::Policy;
        let name = def.name;
        let deep = |checker: &Self, top: bool| {
            checked
                .iter()
                .fold(Label::public(), |label, (_, found, _, _)| {
                    // Every label, those of a function value's parameters and result
                    // included: what a called function value returns can decide the count,
                    // as a predicate's result does for `first_where` (review H1, H2).
                    let own = if top {
                        checker.top_of(found)
                    } else {
                        checker
                            .labeled(found)
                            .every_label(&checker.env.kind_labels, checker.vars.reader())
                    };
                    label.join(&own)
                })
        };
        if prelude {
            if !super::timing::applies_function(self.env, def) {
                // ADR 0117 amendment of 2026-12-11 (D): the engines count the call as a frame.
                self.depth_mark_all(&marks, &Label::public());
                return;
            }
            let raise = deep(self, name != "first_where");
            self.depth_mark_all(&marks, &raise);
            self.switch_site(span, &raise, || {
                format!("how many times this call of `{name}` applies its function")
            });
        } else if unseen {
            let raise = deep(self, false);
            self.depth_mark_all(&marks, &raise);
            let policy = (def.kind == FnKind::Policy).then_some(name);
            self.switch_site_of(span, &raise, policy, || {
                format!("what this call of `{name}` runs, whose code the label rules do not check,")
            });
        } else {
            self.depth_mark_all(&marks, &Label::public());
            self.switch_site(span, &Label::public(), || {
                format!("whether this call of `{name}` runs")
            });
            if !def.type_params.is_empty() {
                self.give_types(span, id, type_args, checked, false);
            }
        }
    }

    /// Keeps the call at `span` of the generic function `callee` for [`Checker::settle_gives`].
    fn give_types(
        &mut self,
        span: Span,
        callee: usize,
        type_args: &[Ty],
        checked: &[Checked<'_>],
        expect: bool,
    ) {
        let mut base = self.ctx.pc.now(Why::Mark).clone();
        if let Some(floor) = &self.ctx.floor {
            base = base.join(floor);
        }
        self.keep_mark(PcMark::Give(self.unsettled_gives.len()));
        self.unsettled_gives.push(UnsettledGive {
            span,
            callee,
            types: type_args
                .iter()
                .chain(checked.iter().map(|(_, found, _, _)| found))
                .cloned()
                .collect(),
            base: Some(base),
            expect,
        });
    }

    /// Whether the code being checked is an `expect` line of a test, a lambda in it included, in
    /// pass 2: no label rule holds there, but its bindings and calls have their labels. It is told
    /// by having no label rules where `std.testing` may be used, which is not that line alone:
    /// the predicate of a `checked` and the measure of a `for until`, in a test or in the
    /// operation of any handler, count as one too. Their types keep their labels as well, so a
    /// call there is recorded with those of its arguments.
    pub(crate) fn in_expect(&self) -> bool {
        self.pass == super::authority::Pass::Check && self.ctx.testing && !self.ctx.labels
    }
}

/// Whether the program of the package can run started tasks: its code holds a `tasks`
/// statement, it has a `serve` section, whose driver runs each request's `handle` as a started
/// task (`spec/31 §7` rule 4), or it calls a dependency not checked with it, whose code may
/// hold one.
pub(crate) fn runs_tasks(env: &Env<'_>, findings: &Findings, serves: bool) -> bool {
    serves
        || !findings.tasks_sites.is_empty()
        || env
            .functions
            .iter()
            .any(|def| def.module < env.prelude && !env.reports(def.module))
}

/// Which functions a run of the program can call (#1707), by the call graph of ADR 0116 P1: from
/// every function a run may call without a call the graph shows, along the calls of functions.
/// The roots are each `pub` function, which a run of a dependent package or the host can call
/// (an entry, `handle`, `on_stop`, a `[drive]` step); each predicate and policy, and each `via`
/// of a policy, which the language calls on its own; each function used as a value, whose
/// calls the graph does not follow; and each function that a handler's operation, a lambda, or
/// code outside every function but a test calls, since handlers and lambdas are not followed
/// from their callers here. Of these roots, function values, `via`s, predicates and policies,
/// standard functions and calls from outside functions are defensive: a function named as a
/// value, a `via` and a policy call each have a call edge already, so they add nothing in
/// deployed code, and they keep the rule from refusing less should an edge be missing. What is
/// left is a private function that only other such functions, or `test` declarations
/// (`example` declarations in editions 0.1 and 0.2), call: `una test` runs them, a run of the
/// program never does. A function of the standard modules is never left
/// out. O(F + E log X) for the X tests and examples.
fn run_reach(env: &Env<'_>, findings: &Findings) -> Vec<bool> {
    use super::timing::{Caller, Target};
    let count = env.functions.len();
    let mut examples: Vec<Span> = Vec::new();
    for module in env.modules.iter().take(env.prelude) {
        for decl in &module.tree.decls {
            if matches!(decl.kind, una_syntax::ast::DeclKind::Example(_)) {
                examples.push(decl.span);
            }
        }
    }
    // Declarations do not overlap, so the one that can hold a span is the last that starts at
    // or before it: O(log X) a lookup.
    examples.sort_by_key(|e| (e.file, e.start));
    let in_example = |span: Span| {
        let at = examples.partition_point(|e| (e.file, e.start) <= (span.file, span.start));
        at.checked_sub(1)
            .and_then(|i| examples.get(i))
            .is_some_and(|e| e.file == span.file && e.start <= span.start && span.end <= e.end)
    };
    let mut ran = vec![false; count];
    let mut work: Vec<usize> = Vec::new();
    let root = |f: usize, ran: &mut Vec<bool>, work: &mut Vec<usize>| {
        if let Some(slot) = ran.get_mut(f)
            && !*slot
        {
            *slot = true;
            work.push(f);
        }
    };
    for (f, def) in env.functions.iter().enumerate() {
        if def.public
            || def.kind != FnKind::Function
            || def.module >= env.prelude
            || findings.function_values.contains(&f)
        {
            root(f, &mut ran, &mut work);
        }
    }
    for &(_, via) in &findings.policy_vias {
        root(via, &mut ran, &mut work);
    }
    let mut calls: Vec<Vec<usize>> = vec![Vec::new(); count];
    for edge in &findings.graph_edges {
        let Target::Function(to) = edge.to else {
            continue;
        };
        match edge.from {
            Some(Caller::Function(from)) => {
                if let Some(out) = calls.get_mut(from) {
                    out.push(to);
                }
            }
            Some(Caller::Handler(_) | Caller::Lambda) => root(to, &mut ran, &mut work),
            None if !in_example(edge.span) => root(to, &mut ran, &mut work),
            None => {}
        }
    }
    while let Some(f) = work.pop() {
        for &to in calls.get(f).into_iter().flatten() {
            root(to, &mut ran, &mut work);
        }
    }
    ran
}

/// Every place that gives type arguments to a generic function: its calls, and the names of it
/// used as a value, whose calls do not know them.
pub(crate) fn gives(findings: &Findings) -> impl Iterator<Item = &GenericCall> {
    findings.switch_calls.iter().chain(&findings.generic_names)
}

/// The functions whose check points a type argument above `bound` can decide: those with a
/// site above `bound` only through a symbolic label, and, through a worklist over the generic
/// calls and the names of generic functions used as values, each generic function that passes a
/// symbolic label to one of them.
/// O((sites + calls) log n).
pub(crate) fn decided_by_type(findings: &Findings, bound: &Label) -> BTreeSet<usize> {
    let mut decided: BTreeSet<usize> = BTreeSet::new();
    let mut work: Vec<usize> = Vec::new();
    for site in &findings.switch_sites {
        let label = site.counted(bound);
        if !label.flows_to(bound)
            && label.concrete().flows_to(bound)
            && let Some(function) = site.function
            && decided.insert(function)
        {
            work.push(function);
        }
    }
    let mut callers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for call in gives(findings) {
        if !call.label.symbols.is_empty()
            && let Some(caller) = call.caller
        {
            callers.entry(call.callee).or_default().push(caller);
        }
    }
    while let Some(callee) = work.pop() {
        for &caller in callers.get(&callee).into_iter().flatten() {
            if decided.insert(caller) {
                work.push(caller);
            }
        }
    }
    decided
}

/// Where a check point is: the function whose body holds it, or the handler whose operation
/// body holds it.
pub(crate) type Holder = (Option<usize>, Option<usize>);

/// A check point that [`above`] found.
struct FoundSite {
    /// How a message names it.
    what: String,
    /// Its label.
    label: Label,
    holder: Holder,
    /// The policy that the site calls, when its argument alone puts it above the bound.
    argument_of: Option<String>,
}

/// The check points found, by where they are.
type Found = BTreeMap<Span, FoundSite>;

/// The check points whose count data above `bound` can decide: the sites whose label is above
/// it, and the calls and names of generic functions that instantiate a site above it only
/// through a type parameter. O((sites + calls) log n).
fn above(env: &Env<'_>, findings: &Findings, bound: &Label) -> Found {
    let decided = decided_by_type(findings, bound);
    // Code that no run of the program reaches, as a private function only a test calls, passes
    // no check point of a run (#1707): neither refused nor reported.
    let ran = run_reach(env, findings);
    let runs =
        |function: Option<usize>| function.is_none_or(|f| ran.get(f).copied().unwrap_or(true));
    let mut found = Found::new();
    for site in &findings.switch_sites {
        let label = site.counted(bound);
        if label.flows_to(bound) || !runs(site.function) {
            continue;
        }
        let concrete = label.concrete();
        // A site that only a type parameter decides counts at the instances of its function,
        // unless the function is used as a value, or lies outside every function.
        let symbolic = concrete.flows_to(bound);
        let followed = site
            .function
            .is_some_and(|f| !findings.function_values.contains(&f));
        if symbolic && followed {
            continue;
        }
        found.entry(site.span).or_insert_with(|| FoundSite {
            what: site.what.clone(),
            label: label.clone(),
            holder: (site.function, site.handler),
            argument_of: site
                .policy
                .as_ref()
                .filter(|policy| policy.place.flows_to(bound))
                .map(|policy| policy.name.clone()),
        });
    }
    let named: BTreeSet<Span> = findings.generic_names.iter().map(|n| n.span).collect();
    for call in gives(findings) {
        if !runs(call.caller) {
            continue;
        }
        // A symbolic label stands for what each caller of the function that holds the call
        // passes, and those callers count it (`decided_by_type`). A call outside every function
        // has no caller to count it: there the symbol is that of a parameter a handler's
        // operation carries, `data*` of `Keys.hmac`, which stands for every label a caller of
        // the operation may pass (ADR 0039 rule 3, #2865), so it counts as `⊤`.
        let concrete = if call.caller.is_none() && super::flow::symbolic(&call.label) {
            Label::top(&env.categories)
        } else {
            call.label.concrete()
        };
        if !decided.contains(&call.callee) || concrete.flows_to(bound) {
            continue;
        }
        let name = env.functions.get(call.callee).map_or("", |def| def.name);
        found.entry(call.span).or_insert_with(|| {
            // A function named as a value runs wherever that value is called, with the type
            // arguments it has at the name.
            let what = if named.contains(&call.span) {
                format!("what `{name}`, used as a value here, runs, whose type arguments decide how many check points it passes,")
            } else {
                format!("what this call of `{name}` runs, whose type arguments decide how many check points it passes,")
            };
            FoundSite {
                what,
                label: concrete,
                holder: (call.caller, None),
                argument_of: None,
            }
        });
    }
    found
}

/// What the `via` of each policy that can make a request of the host's `Http` can hold
/// ([`super::timing::policies_hold`]), `⊤` where that is not known. A `via` can make one only
/// when its `uses`, declared or inferred, name the capability: no code has it otherwise.
/// O(V + U) for the `V` policies called and the `U` names of their `uses`, and the cost of
/// `policies_hold` when there is one.
fn asking(env: &Env<'_>, findings: &Findings) -> BTreeMap<usize, Label> {
    let asks = |via: usize| {
        env.functions.get(via).is_none_or(|def| {
            def.uses.iter().any(|need| {
                need.usage
                    .capability
                    .and_then(|cap| env.capabilities.get(cap))
                    .is_some_and(|cap| cap.module == env.prelude && cap.name == "Http")
            })
        })
    };
    let policies: BTreeSet<usize> = findings
        .policy_vias
        .iter()
        .filter(|(_, via)| asks(*via))
        .map(|&(policy, _)| policy)
        .collect();
    if policies.is_empty() {
        return BTreeMap::new();
    }
    let mut holds = super::timing::policies_hold(env, findings);
    policies
        .into_iter()
        .map(|policy| {
            let label = holds
                .remove(&policy)
                .map_or_else(|| Label::top(&env.categories), |(label, _)| label);
            (policy, label)
        })
        .collect()
}

/// Adds to `found` each policy call that a run can reach and that the report lists for what its
/// `via` can hold, above `public`, joined with the entry that the call already has:
/// - a call of unbounded depth in code a started task runs ([`super::depth`]), whose `via` holds
///   data at most `internal`; the rule on depth refuses the others;
/// - in a program that serves, a call of a policy of `asks` ([`asking`]): while its request
///   waits, other tasks run, so whether and how many requests it makes can order their effects.
///
/// O(E log n).
fn policy_calls(
    env: &Env<'_>,
    findings: &Findings,
    asks: &BTreeMap<usize, Label>,
    found: &mut Found,
) {
    if env.depth_held.is_empty() && asks.is_empty() {
        return;
    }
    let ran = run_reach(env, findings);
    for edge in &findings.graph_edges {
        let super::timing::Target::Function(policy) = edge.to else {
            continue;
        };
        let deep = env
            .depth_held
            .get(&edge.span)
            .filter(|label| label.flows_to(&internal()));
        // Code outside every node is that of a test, which no run reaches.
        let asked = asks.get(&policy).filter(|_| edge.home.is_some());
        let label = deep
            .into_iter()
            .chain(asked)
            .fold(Label::public(), |label, more| label.join(more));
        if label.is_public() {
            continue;
        }
        let holder = match edge.home {
            Some(super::timing::Caller::Function(f)) => (Some(f), None),
            Some(super::timing::Caller::Handler(h)) => (None, Some(h)),
            _ => (None, None),
        };
        if holder
            .0
            .is_some_and(|f| !ran.get(f).copied().unwrap_or(true))
        {
            continue;
        }
        let name = env.functions.get(policy).map_or("", |def| def.name);
        found
            .entry(edge.span)
            .and_modify(|site| site.label = site.label.join(&label))
            .or_insert_with(|| FoundSite {
                what: format!(
                    "what this call of `{name}` runs, whose code the label rules do not check,"
                ),
                label,
                holder,
                argument_of: None,
            });
    }
}

/// `spec/27 §8` rule 5 after pass 2 (#1684): in a package whose program can run started tasks,
/// each check point that data above `internal` can decide is U4002. Returns, for the report,
/// each other check point that data above `public` can decide, in source order: their count
/// may still order the tasks' public effects, the open residual of #1708. The label of an entry
/// is at most `internal`, but for a policy call that makes requests in a program that serves
/// ([`policy_calls`]).
/// O((sites + calls) log n).
pub(crate) fn switch_points(
    env: &Env<'_>,
    findings: &Findings,
    serves: bool,
    report: &mut Report<'_>,
) -> Vec<SwitchEntry> {
    if !runs_tasks(env, findings, serves) {
        return Vec::new();
    }
    let asks = if serves || env.http_server_imported {
        asking(env, findings)
    } else {
        BTreeMap::new()
    };
    if findings.switch_sites.is_empty() && env.depth_held.is_empty() && asks.is_empty() {
        return Vec::new();
    }
    let refused = above(env, findings, &internal());
    let mut residual = above(env, findings, &Label::public());
    policy_calls(env, findings, &asks, &mut residual);
    for (span, site) in &refused {
        let label = &site.label;
        let (message, advice) = if let Some(policy) = &site.argument_of {
            (
                format!(
                    "the `via` of `{policy}` works on `{label}` data that this call gives it, in a program that starts tasks; how deep its calls go could decide whether the task's later effects happen"
                ),
                "give the policy data at most `internal`, or call it in a program without `tasks`",
            )
        } else {
            (
                format!(
                    "{} depends on `{label}` data, in a program that starts tasks; the schedule switches tasks after a count of calls, operations and loop iterations, so the order of the tasks' later effects would reveal that data",
                    site.what
                ),
                "compute on data above `internal` without calls, operations or loops that it decides: a loop over a `public` range whose body only assigns, a branch that only picks a value; or do that work in a program without `tasks`",
            )
        };
        let mut diagnostic = report.make(Code::U4002, *span, message);
        diagnostic.repairs.push(Report::advice(advice));
        report.push(diagnostic);
    }
    residual
        .into_iter()
        .filter(|(span, _)| !refused.contains_key(span))
        .map(|(span, site)| {
            (
                "task switch",
                holder_name(env, site.holder),
                span,
                site.label.concrete(),
            )
        })
        .collect()
}

/// The qualified name of a check point's holder for the report (`spec/13 §6`): `m.f` for a
/// function, `m.h` for a handler's operation body, and empty outside both, as for the other
/// constructs of `information.timing`.
pub(crate) fn holder_name(env: &Env<'_>, (function, handler): Holder) -> String {
    let module = |id: usize| env.modules.get(id).map_or("", |m| m.path.as_str());
    if let Some(def) = function.and_then(|id| env.functions.get(id)) {
        return format!("{}.{}", module(def.module), def.name);
    }
    if let Some(def) = handler.and_then(|id| env.handlers.get(id)) {
        return format!(
            "{}.{}",
            module(def.module),
            env.text(def.module, def.ast.name.name)
        );
    }
    String::new()
}
