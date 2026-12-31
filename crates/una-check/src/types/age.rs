//! How long a request has been left running (ADR 0116 P9): the label of the code that can run
//! after a construct that leaves a request behind and before a later timing site. That code
//! decides whether the request still holds its thread there, so its label joins `L_res`.
//!
//! **The trail.** While a body is checked, [`Trail`] keeps its steps in order: one for each
//! statement, the statements of nested blocks included, with the labels of the values it
//! computes and what it calls. A site and a source have a step of their own, so what a deadline
//! or a race measures is apart from what runs before it. The order of the steps is that of the
//! text, and a run takes a subsequence of it, except in two places, where one step holds
//! everything and has no order inside:
//! - a loop, whose body comes after itself;
//! - the parts of a task construct, which run beside each other.
//!
//! The parts of one statement have no order either: checking does not always visit them as they
//! run. A lambda counts in the step where it is written, as code that can run again, and as `⊤`
//! where a function value is called.
//!
//! **The labels.** For each node of the graph of ADR 0116 P1, `before` is the code from its entry
//! to its last site, and `after` the code from its first source to its exit. A step takes them
//! from what it calls, and whatever a call runs in any other way counts whole: `τ⁰` of all it
//! reaches, with all that a policy can hold where it runs a `via`. So does every node on a cycle
//! of calls.
//!
//! **Type parameters.** The closure of `τ⁰` over the graph drops the label `ℓ_T` of a type
//! parameter: the values of `T` come from the callers. That is never too low for a caller, whose
//! own step holds the values it gives, so `before` and `after` are concrete. Inside the function
//! no caller's step lies between its source and its site, so an age found in a body keeps the
//! symbols of the steps, in order or on a cycle ([`unordered`]), with the function they belong
//! to, and [`super::residue::Residue::add`] gives each what the package gives to it.
//!
//! **Sources** are the constructs that [`super::timing::residue`] counts: a `tasks` statement or a
//! `first of` that can reach an operation of `Http`, and, in code that a `via` reaches and that
//! can hold data above `internal`, each operation of `Http`.
//!
//! **Sites** are each `within`, `first of`, `for ever within`, statement that an installation of
//! `limiter` scopes over, and the tick of a driven `step`. The two other readers of `L_res`
//! count this code themselves, so they are none: a request on a limited grant by `Gap`, the code
//! between two requests ([`super::between`]), and a reading of `Clock` by the bodies of every
//! caller.
//!
//! **Cost.** O(1) for each expression checked. The analysis is two closures and one search over
//! the graph and one walk over the steps, O(V + E + N) joins for `N` steps and calls in them, and
//! nothing in a package without a source or without a site.

use una_core::{Label, label_counters};

use super::Findings;
use super::authority::Pass;
use super::check::Checker;
use super::env::Env;
use super::timing::{
    Caller, Concurrency, Graph, TimingFrame, close, is_http, on_cycle, reached_from,
};
use super::ty::CapId;

/// What a step runs, beside the values it computes.
#[derive(Clone, Debug)]
pub(crate) enum Run {
    /// A function called or named.
    Function(usize),
    /// An operation performed.
    Op(CapId, String),
    /// A function value, called or given to a function such as `map`.
    Value,
}

/// One step of a body.
#[derive(Clone, Debug)]
struct Step {
    /// Whether what it holds has no order and can run again: a loop, the parts of a task
    /// construct, or a lambda's body.
    whole: bool,
    /// Whether it holds an expression, whatever its label.
    code: bool,
    /// The join of the labels of the values it computes, symbolic ones included.
    work: Label,
    runs: Vec<Run>,
    /// The sites that begin here.
    sites: usize,
    /// The constructs that end here and can leave a request running, by their frames.
    sources: Vec<TimingFrame>,
}

impl Step {
    fn empty() -> Step {
        Step {
            whole: false,
            code: false,
            work: Label::public(),
            runs: Vec::new(),
            sites: 0,
            sources: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        !self.code && self.runs.is_empty() && self.sites == 0 && self.sources.is_empty()
    }
}

/// The steps of one body: a function's, one operation's of a handler, or a test's `do` line.
#[derive(Clone, Debug)]
struct Body {
    home: Option<Caller>,
    steps: Vec<Step>,
}

/// The steps of every body that pass 2 checked, in the order of the text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trail {
    bodies: Vec<Body>,
    /// Whether a body is being checked.
    open: bool,
    /// How many loops and task constructs hold the code being checked.
    whole: usize,
}

impl Trail {
    fn open(&mut self, home: Option<Caller>) {
        self.bodies.push(Body {
            home,
            steps: vec![Step::empty()],
        });
        self.open = true;
        self.whole = 0;
    }

    fn step(&mut self) -> Option<&mut Step> {
        if !self.open {
            return None;
        }
        self.bodies.last_mut()?.steps.last_mut()
    }

    /// Ends the step here, unless a loop or a task construct holds it.
    fn cut(&mut self) {
        if self.whole > 0 || self.step().is_none_or(|step| step.is_empty()) {
            return;
        }
        if let Some(body) = self.bodies.last_mut() {
            body.steps.push(Step::empty());
        }
    }

    fn enter(&mut self) {
        self.cut();
        self.whole += 1;
        if let Some(step) = self.step() {
            step.whole = true;
        }
    }

    fn leave(&mut self) {
        self.whole = self.whole.saturating_sub(1);
        self.cut();
    }

    /// Joins `label` into the step, and returns its place.
    pub(crate) fn value(&mut self, label: &Label) -> Option<(usize, usize)> {
        let step = self.step()?;
        step.code = true;
        if !label.is_public() {
            step.work = step.work.join(label);
        }
        let body = self.bodies.len().checked_sub(1)?;
        Some((body, self.bodies.last()?.steps.len().checked_sub(1)?))
    }

    /// Joins `label` into the step at `at`, once the labels of a declaration are final.
    pub(crate) fn raise(&mut self, at: (usize, usize), label: &Label) {
        if let Some(step) = self
            .bodies
            .get_mut(at.0)
            .and_then(|body| body.steps.get_mut(at.1))
        {
            step.work = step.work.join(label);
        }
    }

    /// Records `run`, written in a lambda when `lambda`.
    pub(crate) fn run(&mut self, run: Run, lambda: bool) {
        if let Some(step) = self.step() {
            step.runs.push(run);
            step.whole |= lambda;
        }
    }
}

impl Checker<'_, '_, '_> {
    /// Starts the steps of the body about to be checked.
    #[inline(never)]
    pub(crate) fn trail_open(&mut self) {
        if self.pass == Pass::Check {
            let home = self.home();
            self.findings.trail.open(home);
        }
    }

    /// Ends the steps of the body.
    pub(crate) fn trail_close(&mut self) {
        self.findings.trail.open = false;
    }

    /// A statement begins.
    pub(crate) fn trail_statement(&mut self) {
        self.findings.trail.cut();
    }

    /// A loop, or the parts of a task construct, begin.
    pub(crate) fn trail_enter(&mut self) {
        self.findings.trail.enter();
    }

    /// They end.
    pub(crate) fn trail_leave(&mut self) {
        self.findings.trail.leave();
    }

    /// A timing site begins: what is checked from here on is what it measures.
    #[inline(never)]
    pub(crate) fn trail_site(&mut self) {
        let trail = &mut self.findings.trail;
        trail.cut();
        if let Some(step) = trail.step() {
            step.sites += 1;
        }
        trail.cut();
    }

    /// The `tasks` statement or the `first of` of `frame` has ended.
    #[inline(never)]
    pub(crate) fn trail_source(&mut self, frame: TimingFrame) {
        let trail = &mut self.findings.trail;
        trail.cut();
        if let Some(step) = trail.step() {
            step.sources.push(frame);
        }
        trail.cut();
    }
}

/// The label of the code between a source and a later site, with how a message names it.
#[derive(Clone, Debug)]
pub(crate) struct Age {
    /// The body whose symbolic labels it has.
    pub(crate) home: Option<Caller>,
    pub(crate) label: Label,
    pub(crate) source: String,
}

/// What [`ages`] finds.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ages {
    pub(crate) found: Vec<Age>,
    /// How many steps are sources, for the rounds of the probe ([`super::residue::Settling`]).
    pub(crate) origins: usize,
    /// For each node, when `entries` was asked for, the label of what can be left running when
    /// it is entered, with that of the code since: `None` where nothing can.
    pub(crate) entered: Vec<Option<Label>>,
}

/// A step, or a call in it, as the code around it sees it.
#[derive(Clone, Debug)]
struct Passage {
    /// Whether a source is in it.
    source: bool,
    /// Whether a site is in it.
    site: bool,
    /// All that it runs.
    work: Label,
    /// What it runs before its last site.
    before: Label,
    /// What it runs after its first source.
    after: Label,
}

/// The graph as this analysis follows it, and what each node has.
struct Walk<'a, 'e> {
    env: &'a Env<'e>,
    graph: &'a Graph,
    concurrency: &'a Concurrency,
    top: Label,
    /// The node of each policy leads to its `via` too.
    succ: Vec<Vec<usize>>,
    work: Vec<Label>,
    source: Vec<bool>,
    site: Vec<bool>,
    before: Vec<Label>,
    after: Vec<Label>,
}

impl Walk<'_, '_> {
    fn node(&self, run: &Run) -> Option<usize> {
        match run {
            Run::Function(f) => (*f < self.graph.functions).then_some(*f),
            Run::Op(cap, op) => self.graph.ops.get(&(*cap, op.clone())).copied(),
            Run::Value => Some(self.graph.lambda),
        }
    }

    /// What `node` has, `⊤` with a source and a site for one that the graph lacks.
    fn passage(&self, node: Option<usize>) -> Passage {
        let label = |labels: &[Label]| {
            node.and_then(|node| labels.get(node))
                .unwrap_or(&self.top)
                .clone()
        };
        let flag = |flags: &[bool]| node.and_then(|n| flags.get(n)).copied().unwrap_or(true);
        Passage {
            source: flag(&self.source),
            site: flag(&self.site),
            work: label(&self.work),
            before: label(&self.before),
            after: label(&self.after),
        }
    }

    /// Whether the request `run`, in code that what `held` labels can reach, is a source itself.
    fn request(&self, run: &Run, held: Option<&Label>) -> bool {
        let Run::Op(cap, _) = run else {
            return false;
        };
        held.is_some_and(|held| !held.flows_to(&internal())) && is_http(self.env, *cap)
    }

    /// Whether `step` itself holds a source.
    fn is_source(&self, step: &Step, held: Option<&Label>) -> bool {
        step.sources
            .iter()
            .any(|&frame| self.concurrency.coarse(frame).1)
            || step.runs.iter().any(|run| self.request(run, held))
    }

    /// `step`, in code that a `via` holding `held` reaches, and whether a source and a later site
    /// of it lie in different parts of it, so that all it runs is between them.
    fn step(&self, step: &Step, held: Option<&Label>) -> (Passage, bool) {
        let mut all = Passage {
            source: self.is_source(step, held),
            site: step.sites > 0,
            work: step.work.clone(),
            before: Label::public(),
            after: Label::public(),
        };
        // No label rule checks the code that a `via` reaches: it counts at all it can hold.
        if let Some(held) = held
            && !(step.runs.is_empty() && !step.code)
        {
            all.work = all.work.join(held);
        }
        let own = all.work.clone();
        let (mut sources, mut sites) = (usize::from(all.source), usize::from(all.site));
        // The one call with a source or a site, when there is no other.
        let mut only: Option<Passage> = None;
        let mut others = own;
        let mut several = false;
        for run in &step.runs {
            label_counters::pass_step();
            let part = self.passage(self.node(run));
            all.work = all.work.join(&part.work);
            sources += usize::from(part.source);
            sites += usize::from(part.site);
            if part.source || part.site {
                several |= only.is_some();
                only = Some(part);
            } else {
                others = others.join(&part.work);
            }
        }
        let alone = !step.whole && !several && !all.source && !all.site;
        all.source = sources > 0;
        all.site = sites > 0;
        match only {
            Some(part) if alone => {
                all.before = others.join(&part.before);
                all.after = others.join(&part.after);
                // What lies between its own source and site counts in its own body.
                (all, false)
            }
            _ if step.whole || !step.runs.is_empty() => {
                all.before = all.work.clone();
                all.after = all.work.clone();
                let both = all.source && all.site;
                (all, both)
            }
            // The step of a site or of a source alone.
            _ => (all, false),
        }
    }
}

fn internal() -> Label {
    Label {
        level: una_core::Level::Internal,
        ..Label::public()
    }
}

/// `m.f`, as messages name a function.
fn named(env: &Env<'_>, function: usize) -> String {
    env.functions.get(function).map_or_else(
        || "a function".to_owned(),
        |def| match env.modules.get(def.module).map(|m| m.path.as_str()) {
            Some(path) if !path.is_empty() => format!("`{path}.{}`", def.name),
            _ => format!("`{}`", def.name),
        },
    )
}

/// The bodies of the code that the host runs in turn (`spec/26 §2`, `spec/31 §2`): `init`, then
/// `step` again and again, each after its tick, then `on_stop`; and `handle`, for each request,
/// then `on_stop`. They are in no node of the graph.
fn drivers(env: &Env<'_>) -> Vec<Body> {
    let call = |f: Option<usize>, whole: bool, sites: usize| Step {
        whole,
        sites,
        runs: f.map(Run::Function).into_iter().collect(),
        ..Step::empty()
    };
    let mut out = Vec::new();
    if let Some(drive) = &env.drive_functions {
        out.push(Body {
            home: None,
            steps: vec![
                call(drive.init, false, 0),
                call(drive.step, true, 1),
                call(drive.on_stop, false, 0),
            ],
        });
    }
    if env.serve_driver.is_some() {
        out.push(Body {
            home: None,
            steps: vec![
                call(env.serve_handle, true, 0),
                call(env.serve_on_stop, false, 0),
            ],
        });
    }
    out
}

/// The nodes in an order in which each comes after every node it leads to, cycles apart: O(V + E).
fn callees_first(succ: &[Vec<usize>]) -> Vec<usize> {
    let mut seen = vec![false; succ.len()];
    let mut order = Vec::with_capacity(succ.len());
    for root in 0..succ.len() {
        let mut stack = vec![(root, 0usize)];
        while let Some((node, at)) = stack.last_mut() {
            if *at == 0 {
                match seen.get_mut(*node) {
                    Some(slot) if !*slot => *slot = true,
                    _ => {
                        stack.pop();
                        continue;
                    }
                }
            }
            label_counters::pass_step();
            let next = succ.get(*node).and_then(|tos| tos.get(*at)).copied();
            *at += 1;
            match next {
                Some(to) => {
                    if !seen.get(to).copied().unwrap_or(true) {
                        stack.push((to, 0));
                    }
                }
                None => {
                    order.push(*node);
                    stack.pop();
                }
            }
        }
    }
    order
}

/// The labels that how long a request has been left running adds to `L_res` (the module's
/// documentation), and with `entries` what can be left running when each node is entered, which
/// the rule of a `via`'s timing sites reads ([`super::via_site`]): one more walk over the steps
/// and one closure, at the same cost.
pub(crate) fn ages(
    env: &Env<'_>,
    findings: &Findings,
    graph: &Graph,
    concurrency: &Concurrency,
    entries: bool,
) -> Ages {
    let driven = drivers(env);
    let bodies: Vec<&Body> = findings.trail.bodies.iter().chain(&driven).collect();
    let nodes = graph.succ.len();
    let mut succ = graph.calls.clone();
    for &(policy, via) in &findings.policy_vias {
        if let Some(edges) = succ.get_mut(policy) {
            edges.push(via);
        }
    }
    let outside = concurrency.outside();
    let home = |body: &Body| body.home.and_then(|home| graph.node_of(home));
    let held = |body: &Body| home(body).and_then(|node| outside.held_label(node));
    let mut walk = Walk {
        env,
        graph,
        concurrency,
        top: Label::top(&env.categories),
        succ,
        work: Vec::new(),
        source: vec![false; nodes],
        site: vec![false; nodes],
        before: vec![Label::public(); nodes],
        after: vec![Label::public(); nodes],
    };
    let mut origins = 0;
    let mut sites = false;
    // Whether a function value is called: only then does `Λ` run.
    let mut called = false;
    let mut own: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for (at, body) in bodies.iter().enumerate() {
        let node = home(body);
        if let Some(slot) = node.and_then(|node| own.get_mut(node)) {
            slot.push(at);
        }
        for step in &body.steps {
            label_counters::pass_step();
            let source = walk.is_source(step, held(body));
            origins += usize::from(source);
            sites |= step.sites > 0;
            called |= step.runs.iter().any(|run| matches!(run, Run::Value));
            if let Some(slot) = node.and_then(|node| walk.source.get_mut(node)) {
                *slot |= source;
            }
            if let Some(slot) = node.and_then(|node| walk.site.get_mut(node)) {
                *slot |= step.sites > 0;
            }
        }
    }
    if origins == 0 || !sites {
        return Ages {
            origins,
            ..Ages::default()
        };
    }
    let either = |a: &bool, b: &bool| *a || *b;
    walk.source = close(&walk.succ, &walk.source, either);
    walk.site = close(&walk.succ, &walk.site, either);
    // A `via` runs on all that its policy can hold, whatever the types in it say.
    let local: Vec<Label> = graph
        .local
        .iter()
        .enumerate()
        .map(|(node, label)| match outside.own_held(node) {
            Some(held) => label.concrete().join(held),
            None => label.concrete(),
        })
        .collect();
    walk.work = close(&walk.succ, &local, |a: &Label, b: &Label| a.join(b));

    let mut found: Vec<Age> = Vec::new();
    let cyclic = on_cycle(&walk.succ);
    for node in callees_first(&walk.succ) {
        let (source, site) = (
            walk.source.get(node).copied().unwrap_or(true),
            walk.site.get(node).copied().unwrap_or(true),
        );
        if !source && !site {
            continue;
        }
        let whole = walk.work.get(node).unwrap_or(&walk.top).clone();
        let mine = own.get(node).map_or(&[][..], Vec::as_slice);
        // A node that runs one of those it leads to, and no code of its own.
        let one_of = (node >= graph.functions + graph.handlers && node != graph.lambda)
            || env.via_of(node).is_some();
        let (mut before, mut after) = (Label::public(), Label::public());
        if cyclic.get(node).copied().unwrap_or(true) || (mine.is_empty() && !one_of) {
            (before, after) = (whole.clone(), whole.clone());
            // A cycle of calls has no order; code that no trail holds, `Λ` included, has none.
            let runs = node != graph.lambda || called;
            let label = if source && site && runs {
                unordered(
                    &whole,
                    mine.iter().filter_map(|&at| bodies.get(at).copied()),
                )
            } else {
                Label::public()
            };
            if !label.is_public() {
                let place = if node < graph.functions {
                    named(env, node)
                } else {
                    "a function value or a handler's operation".to_owned()
                };
                let home = (node < graph.functions).then_some(Caller::Function(node));
                found.push(Age {
                    home,
                    label,
                    source: words("this package", "all the work", &place),
                });
            }
        } else if one_of {
            for &to in walk.succ.get(node).into_iter().flatten() {
                label_counters::pass_step();
                let part = walk.passage(Some(to));
                if part.site {
                    before = before.join(&part.before);
                }
                if part.source {
                    after = after.join(&part.after);
                }
            }
        } else {
            for &at in mine {
                if let Some(body) = bodies.get(at) {
                    let (b, a) = walk.body(body, held(body), &mut found);
                    before = before.join(&b.concrete());
                    after = after.join(&a.concrete());
                }
            }
        }
        if let Some(slot) = walk.before.get_mut(node) {
            *slot = before;
        }
        if let Some(slot) = walk.after.get_mut(node) {
            *slot = after;
        }
    }
    // The code of no node: a test's `do` line, and what the host runs in turn.
    for body in bodies.iter().filter(|body| home(body).is_none()) {
        walk.body(body, None, &mut found);
    }
    let entered = if entries {
        let mut calls = Vec::new();
        for body in &bodies {
            walk.entries(body, home(body), held(body), &mut calls);
        }
        walk.entered(&calls)
    } else {
        Vec::new()
    };
    Ages {
        found,
        origins,
        entered,
    }
}

/// The label of all the work of a node on a cycle of calls: `whole`, the closure of `τ⁰` over
/// what it reaches, with the values that the steps of its own `bodies` compute, whose symbolic
/// labels the closure drops. Every other node of the cycle has an age of its own, with its own
/// symbols; what the rest of the code it reaches does with them, its steps hold when they call
/// it. One join for each step, and each body is in one node, so O(N) for the package.
fn unordered<'b>(whole: &Label, bodies: impl Iterator<Item = &'b Body>) -> Label {
    bodies
        .flat_map(|body| &body.steps)
        .fold(whole.clone(), |label, step| {
            label_counters::pass_step();
            label.join(&step.work)
        })
}

/// A call, for [`Walk::entered`].
struct Entry {
    /// The node whose code makes it, and the node it goes to.
    from: Option<usize>,
    to: usize,
    /// The code of the body that can run before it.
    prefix: Label,
    /// What a source of the body can have left running before it, with the code since.
    left: Option<Label>,
}

/// How a message names an age: what leaves the request running, the work, and where it is.
fn words(source: &str, work: &str, place: &str) -> String {
    format!(
        "the requests that {source} can leave running (how long they have run at a later deadline or race depends on {work} in {place}; do that work before the request, or after the last deadline or race)"
    )
}

impl Walk<'_, '_> {
    /// `before` and `after` of `body`, with what lies between a source and a later site of it
    /// added to `found`: one entry for each step that raises it, so at most as many as a label
    /// has atoms. O(steps and calls in them).
    fn body(&self, body: &Body, held: Option<&Label>, found: &mut Vec<Age>) -> (Label, Label) {
        let steps: Vec<(Passage, bool)> = body
            .steps
            .iter()
            .map(|step| {
                label_counters::pass_step();
                self.step(step, held)
            })
            .collect();
        let first = steps.iter().position(|(step, _)| step.source);
        let last = steps.iter().rposition(|(step, _)| step.site);
        let (mut before, mut after) = (Label::public(), Label::public());
        let mut joined = Label::public();
        for (at, (step, both)) in steps.iter().enumerate() {
            before = match last {
                Some(last) if at < last => before.join(&step.work),
                Some(last) if at == last => before.join(&step.before),
                _ => before,
            };
            after = match first {
                Some(first) if at > first => after.join(&step.work),
                Some(first) if at == first => after.join(&step.after),
                _ => after,
            };
            let between = match (first, last) {
                _ if *both => &step.work,
                (Some(first), Some(last)) if first < at && at < last => &step.work,
                (Some(first), Some(last)) if first == at && at < last => &step.after,
                (Some(first), Some(last)) if first < at && at == last => &step.before,
                _ => continue,
            };
            if !between.flows_to(&joined) {
                if let (Some(source), Some(step)) =
                    (first.and_then(|f| body.steps.get(f)), body.steps.get(at))
                {
                    found.push(Age {
                        home: body.home,
                        label: between.clone(),
                        source: words(
                            &self.leaves(source, body, held),
                            &self.works(step, &joined, held),
                            &self.place(body),
                        ),
                    });
                }
                joined = joined.join(between);
            }
        }
        (before, after)
    }

    /// Adds each call in `body`, code of the node `from`, to `calls`. O(steps and calls in them).
    fn entries(
        &self,
        body: &Body,
        from: Option<usize>,
        held: Option<&Label>,
        calls: &mut Vec<Entry>,
    ) {
        let mut prefix = Label::public();
        let mut left: Option<Label> = None;
        for step in &body.steps {
            let (passage, _) = self.step(step, held);
            let source = |run: &Run| self.passage(self.node(run)).source;
            let sources = usize::from(self.is_source(step, held))
                + step.runs.iter().filter(|run| source(run)).count();
            // The parts of a statement have no order, so any other one can come first.
            let others = if step.whole || step.runs.len() > 1 {
                passage.work.clone()
            } else {
                held.map_or_else(|| step.work.clone(), |held| step.work.join(held))
            };
            for run in &step.runs {
                label_counters::pass_step();
                let Some(to) = self.node(run) else {
                    continue;
                };
                let own = usize::from(source(run) && !step.whole);
                let beside = (sources > own).then(|| internal().join(&others));
                let earlier = left.as_ref().map(|left| left.join(&others));
                calls.push(Entry {
                    from,
                    to,
                    prefix: prefix.join(&others),
                    left: match (earlier, beside) {
                        (Some(a), Some(b)) => Some(a.join(&b)),
                        (a, b) => a.or(b),
                    },
                });
            }
            left = match left {
                Some(left) => Some(left.join(&passage.work)),
                // A request that can be left running has at least the label of its answer.
                None => passage.source.then(|| internal().join(&passage.after)),
            };
            prefix = prefix.join(&passage.work);
        }
    }

    /// The label of what can be left running when each node is entered: by a source of the body
    /// that calls it, or one before the call of that body.
    fn entered(&self, calls: &[Entry]) -> Vec<Option<Label>> {
        let after = |call: &&Entry| call.left.is_some();
        let some = reached_from(&self.succ, calls.iter().filter(after).map(|call| call.to));
        let join = |a: &Option<Label>, b: &Option<Label>| match (a, b) {
            (Some(a), Some(b)) => Some(a.join(b)),
            (one, other) => one.clone().or_else(|| other.clone()),
        };
        let mut seed: Vec<Option<Label>> = vec![None; self.succ.len()];
        for call in calls {
            label_counters::pass_step();
            let entered = call.from.and_then(|from| some.get(from)).copied();
            let earlier = entered.unwrap_or(false).then(|| call.prefix.clone());
            if let Some(slot) = seed.get_mut(call.to) {
                *slot = join(slot, &join(&call.left, &earlier));
            }
        }
        let mut pred: Vec<Vec<usize>> = vec![Vec::new(); self.succ.len()];
        for (from, tos) in self.succ.iter().enumerate() {
            for &to in tos {
                if let Some(edges) = pred.get_mut(to) {
                    edges.push(from);
                }
            }
        }
        close(&pred, &seed, join)
    }

    /// How a message names the source in `step`.
    fn leaves(&self, step: &Step, body: &Body, held: Option<&Label>) -> String {
        if self.is_source(step, held) {
            return self.place(body);
        }
        let called = step.runs.iter().find_map(|run| match run {
            Run::Function(f) if self.passage(Some(*f)).source => Some(named(self.env, *f)),
            _ => None,
        });
        called.unwrap_or_else(|| self.place(body))
    }

    /// How a message names the work of `step` that is above `so_far`.
    fn works(&self, step: &Step, so_far: &Label, held: Option<&Label>) -> String {
        let called = step.runs.iter().find_map(|run| match run {
            Run::Function(f) if !self.passage(Some(*f)).work.flows_to(so_far) => {
                Some(format!("the work of {}", named(self.env, *f)))
            }
            _ => None,
        });
        called.unwrap_or_else(|| {
            if step.work.flows_to(so_far) && held.is_some() {
                "all that the policy can hold".to_owned()
            } else {
                "the code after them".to_owned()
            }
        })
    }

    fn place(&self, body: &Body) -> String {
        match body.home {
            Some(Caller::Function(f)) => named(self.env, f),
            Some(_) => "a handler's operation".to_owned(),
            None => "the code that the host or a test runs".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::residue::Residue;
    use super::super::timing::Outside;
    use super::*;
    use una_core::Level;

    fn at(level: Level) -> Label {
        Label {
            level,
            ..Label::public()
        }
    }

    fn body(work: &[Label]) -> Body {
        Body {
            home: Some(Caller::Function(0)),
            steps: work
                .iter()
                .map(|work| Step {
                    code: true,
                    work: work.clone(),
                    ..Step::empty()
                })
                .collect(),
        }
    }

    /// The closure over the graph has no symbolic label, so a function on a cycle takes those of
    /// its own steps: `L_res` then has what the package gives to the type parameter, and stays
    /// `public` where it gives `public` data.
    #[test]
    fn a_function_on_a_cycle_keeps_the_labels_of_its_type_parameters() {
        let public = Label::public();
        let generic = body(&[public.clone(), Label::symbol("T*"), public.clone()]);
        let label = unordered(&public, [&generic].into_iter());
        assert!(!label.is_public());
        assert!(label.concrete().is_public());
        let raised = |given: Level| {
            let outside = Outside::of_one(at(given), at(Level::Restricted));
            let mut residue = Residue::none();
            residue.add(&outside, generic.home, &label, "a source".to_owned());
            residue.label().clone()
        };
        assert_eq!(raised(Level::Secret), at(Level::Secret));
        assert_eq!(raised(Level::Public), public);
        // What it reaches counts too, and a body without a type parameter adds nothing to it.
        let plain = body(&[public.clone(), at(Level::Internal)]);
        let secret = at(Level::Secret);
        assert_eq!(unordered(&secret, [&plain].into_iter()), secret);
        assert_eq!(
            unordered(&public, [&plain].into_iter()),
            at(Level::Internal)
        );
    }
}
