//! Information flow (M6): the program counter, flows into declared types (U4001), failures and
//! calls under the program counter (U4002), sinks (U4003), following `spec/07`, the label
//! premises of `spec/10` and ADR 0031.

use una_diag::{Code, Escape};
use una_syntax::Span;

use super::Report;
use super::authority::Pass;
use super::check::Checker;
use super::label::{Accepts, Label};
use super::ty::{Flagged, FnUse, KindLabels, Refinement, ShowLabeled, Ty};
use super::unify::ReadMode;

/// `from ⊑ to`, where a symbolic label is below `to` only if `to` contains it or is `⊤`
/// (`spec/07 §7` rule 8, ADR 0038 D3.2).
pub(crate) fn below(from: &Label, to: &Label, top: &Label) -> bool {
    // `ℓ_T`, the label of a value of `T`, is below `ℓ*_T`, every label of its type argument.
    let mut from = from.clone();
    from.symbols
        .retain(|s| s.ends_with('*') || !to.symbols.contains(&format!("{s}*")));
    let from = &from;
    if from.flows_to(to) {
        return true;
    }
    top.concrete().flows_to(to) && from.concrete().flows_to(to)
}

/// The first position where a value's type does not flow into a declared type: the label
/// found there and the label allowed there. `top` is `⊤`. Kind arguments are compared by the
/// variance of their parameters (ADR 0046 rule 2): a covariant one as data, an invariant one
/// in both directions, so that its labels are equal at every position.
/// The third element says whether the position is covariant, where the value's data flows
/// into the declared type, rather than contravariant, where the declared type's flows into it.
fn violation(
    found: &Ty,
    expected: &Ty,
    covariant: bool,
    top: &Label,
    kinds: &KindLabels,
) -> Option<(Label, Label, bool)> {
    flow_violation(found, expected, covariant, top, kinds)
        .map(|found| (found.from, found.to, found.covariant))
}

/// Where a flow into a declared type fails, as [`violation`] finds it, for a message that
/// says which way the data goes there.
#[derive(Clone, Debug)]
pub(crate) struct Violation {
    /// The label of the data at the position.
    pub(crate) from: Label,
    /// The label allowed there.
    pub(crate) to: Label,
    /// Whether the value's data flows into the declared type there.
    pub(crate) covariant: bool,
    /// Whether the position lies in an argument of an invariant kind parameter, compared in
    /// the direction opposite to the flow's, where the labels must be equal rather than rise.
    pub(crate) invariant: bool,
}

/// [`violation`], with the position's [`Violation::invariant`] too.
pub(crate) fn flow_violation(
    found: &Ty,
    expected: &Ty,
    covariant: bool,
    top: &Label,
    kinds: &KindLabels,
) -> Option<Violation> {
    walk(found, expected, covariant, false, top, kinds)
}

/// The walk of [`flow_violation`]; `invariant` says whether it is inside the reversed pass of
/// an invariant kind argument.
///
/// The argument of an invariant parameter is compared in the walk's direction, then in the
/// other. The first of the two passes compares every invariant argument inside it in both
/// directions already, and the second starts only once the first has found nothing, so the
/// second leaves those out: they would find nothing again. Each position is compared at most
/// twice, and the violation found is the one that comparing them again would find first.
/// Linear in the size of the types.
fn walk(
    found: &Ty,
    expected: &Ty,
    covariant: bool,
    invariant: bool,
    top: &Label,
    kinds: &KindLabels,
) -> Option<Violation> {
    una_core::label_counters::flow_step();
    // A `Unit` value has one inhabitant, so it carries no information.
    if matches!(expected.unlabeled(), Ty::Unit) {
        return None;
    }
    let (from, to) = if covariant {
        (found.top_label(), expected.top_label())
    } else {
        (expected.top_label(), found.top_label())
    };
    if !below(&from, &to, top) {
        return Some(Violation {
            from,
            to,
            covariant,
            invariant,
        });
    }
    let go = |x: &Ty, y: &Ty, covariant: bool| walk(x, y, covariant, invariant, top, kinds);
    match (found.unlabeled(), expected.unlabeled()) {
        (Ty::List(x), Ty::List(y)) | (Ty::Dense(_, x), Ty::Dense(_, y)) => go(x, y, covariant),
        (Ty::Map(xk, xv), Ty::Map(yk, yv)) => {
            go(xk, yk, covariant).or_else(|| go(xv, yv, covariant))
        }
        // A collection is a value, as a map is: its arguments are compared as data.
        (Ty::Coll(i, xs), Ty::Coll(j, ys)) if i == j => xs
            .iter()
            .zip(ys.iter())
            .find_map(|(x, y)| go(x, y, covariant)),
        (Ty::Kind(i, xs), Ty::Kind(j, ys)) if i == j => {
            xs.iter().zip(ys).enumerate().find_map(|(index, (x, y))| {
                if !kinds.is_invariant(*i, index) {
                    go(x, y, covariant)
                } else if invariant {
                    // The pass before this one compared it both ways.
                    None
                } else {
                    go(x, y, covariant).or_else(|| walk(x, y, !covariant, true, top, kinds))
                }
            })
        }
        (Ty::Fn(f), Ty::Fn(g)) => f
            .params
            .iter()
            .zip(&g.params)
            .find_map(|(x, y)| go(x, y, !covariant))
            .or_else(|| go(&f.result, &g.result, covariant)),
        _ => None,
    }
}

/// A labeled argument of a `Json` constructor in edition 0.4 (ADR 0073 J5 as amended,
/// accepted): the U4001, U4002 and U4003 that a labeled `Json` causes name it, as a related
/// location, beside the labeled answer of [`Answer`] (#917).
#[derive(Clone, Debug)]
pub(crate) struct JsonSource {
    /// The argument.
    pub(crate) span: Span,
    /// The constructor, as `Str`.
    pub(crate) constructor: String,
    /// The join of every label the argument holds.
    pub(crate) label: Label,
}

/// The answer of an operation that its binding labels (ADR 0094 rule 2), where it is called.
#[derive(Clone, Debug)]
pub(crate) struct Answer {
    /// The call.
    pub(crate) span: Span,
    /// The binding, without `@`, as the call writes it.
    pub(crate) binding: String,
    /// The operation.
    pub(crate) op: String,
    /// The label the binding gives the operation's answers.
    pub(crate) label: Label,
    /// Whether the label is that of `Limited` instead (S-46, `spec/27 §10` rule 4): whether
    /// `acquire` of `std.limit` fails is `internal` whatever the binding.
    pub(crate) limited: bool,
}

/// What carries a labeled answer into a flow, for the words of ADR 0094 rule 7: a value, or
/// the program counter that a branch on the answer, or on whether it failed, raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carrier {
    /// The value at the flow, `this value`, `this argument` or `this item`.
    Value(&'static str),
    /// The condition the code runs under.
    Condition,
    /// A parameter of a function value, at a contravariant position of a flow: the answer
    /// would flow into it.
    Parameter,
}

/// Whether `label` contains the symbolic label of a type parameter.
pub(crate) fn symbolic(label: &Label) -> bool {
    label.symbols.iter().any(|symbol| !symbol.starts_with('?'))
}

impl Checker<'_, '_, '_> {
    /// Whether labels are checked here: in pass 2, outside clauses, `via` bodies and `expect`
    /// lines, whose contexts turn them off.
    pub(crate) fn labels(&self) -> bool {
        self.pass == Pass::Check && self.ctx.labels
    }

    /// Whether code here stands under a program counter above `public` for the trace (S-39,
    /// `spec/26 §6` rule 4): the events that the runtime appends by itself, `stop`, `timeout`
    /// and `cancelled`, are sinks that accept `public`, as `Console.print` is. The program
    /// counter counts with the effect floor of an operation body and the timing floor of a
    /// `within`, as an effect's does (`spec/07 §3` rule 4, `spec/27 §5`), and a body that no
    /// label rule checks counts as `⊤`. A label of a type parameter is not `public` either.
    fn raised(&self) -> bool {
        self.raised_pc()
            || self
                .ctx
                .timing
                .as_ref()
                .is_some_and(|(timing, _, _)| !timing.is_public())
    }

    /// As [`Self::raised`], without the timing floor: whether the program counter, joined with
    /// the effect floor, is above `public`, or no label rule checks the body. Only then do the
    /// operations of quiet code append no event (S-42, #1515): under a timing floor alone their
    /// occurrence is the reported timing channel, and they keep their events (`spec/27 §5`
    /// rule 7).
    fn raised_pc(&self) -> bool {
        let mut pc = self.ctx.pc.clone();
        if let Some(floor) = &self.ctx.floor {
            pc = pc.join(floor);
        }
        // A lambda written in a `via` body (D5.2) runs where the unchecked `via` code calls
        // it, under a program counter no rule tracks: raised, as that code is.
        !self.ctx.labels || self.ctx.via_body || !pc.is_public()
    }

    /// Records `span`, a construct whose running appends events of its own to the trace, as
    /// `quiet` when it stands under a raised program counter ([`Self::raised`]): a `for ever`
    /// loop, a `within`, a `first of`, a `tasks`, `together`, `together for` or `start`
    /// statement (S-40), a call
    /// of a function value, or an operation, which a handler of the package may serve (S-39,
    /// `spec/26 §6` rule 4); or the handler call of a `with` binding, whose installation then
    /// takes no number, so that no instance id shows whether it ran (S-41).
    pub(crate) fn quiet_site(&mut self, span: Span) {
        self.quiet_site_under(span, &Label::public());
    }

    /// As [`Self::quiet_site`], for a call that stands under `pc ⊔ raise` rather than `pc`: the
    /// call of a function value labeled `l_f` stands under `pc ⊔ l_f` (`spec/07 §3` rule 4,
    /// T-App), and the value's label is joined with the decisions its arguments carry (ADR 0067
    /// amendment). Such a call is quiet when `raise` is above `public`, a symbolic label
    /// included, even at a `public` program counter (S-39 round 4, `spec/26 §6` rule 4).
    pub(crate) fn quiet_site_under(&mut self, span: Span, raise: &Label) {
        if self.pass != Pass::Check {
            return;
        }
        if self.raised_pc() || !raise.is_public() {
            self.findings.quiet.insert(span);
            self.findings.hushed.insert(span);
        } else if self.raised() {
            self.findings.quiet.insert(span);
        }
    }

    /// Records the call at `span` of the function `callee` under a raised program counter
    /// ([`Self::raised`]): once every body is checked, [`close_quiet`] marks it `quiet` when the
    /// callee can reach a construct whose running appends events of its own.
    pub(crate) fn quiet_call_site(&mut self, span: Span, callee: usize) {
        self.quiet_call_site_under(span, callee, &Label::public());
    }

    /// As [`Self::quiet_call_site`], for a named call that runs under `pc ⊔ raise`: the
    /// decision that edition 0.1 raises a call by when its arguments give function values data
    /// decided by values of a type parameter (`ℓ*_T`, T-Call, #346, #350).
    pub(crate) fn quiet_call_site_under(&mut self, span: Span, callee: usize, raise: &Label) {
        if self.pass != Pass::Check {
            return;
        }
        if self.raised_pc() || !raise.is_public() {
            self.findings.quiet_calls.insert(span, callee);
        } else if self.raised() {
            self.findings.timing_calls.insert(span, callee);
        }
    }

    /// Records the operation at `span` under a raised program counter ([`Self::raised`]): once
    /// every body is checked, [`close_quiet`] marks it `quiet`, so that neither its own event nor
    /// those of a handler's code that serves it are recorded (S-39, S-42, #1515).
    pub(crate) fn quiet_op_site(&mut self, span: Span) {
        if self.pass != Pass::Check {
            return;
        }
        if self.raised_pc() {
            self.findings.quiet_ops.insert(span);
        } else if self.raised() {
            self.findings.timing_ops.insert(span);
        }
    }

    /// `ty` with its solved variables replaced, labels included. The code reads these labels:
    /// a watched variable met is read, at its value when solved, and as `public` when an
    /// unsolved one is left in the result (#3101).
    pub(crate) fn labeled(&self, ty: &Ty) -> Ty {
        let labeled = self.vars.resolve_labeled(ty);
        self.vars.note_unsolved(&labeled);
        labeled
    }

    /// The top label of `ty`, its solved variables replaced: the top label of
    /// [`Checker::labeled`], reading only the variables that decide it, not those below the top
    /// (#3101). O(S) for the resolution.
    pub(crate) fn top_of(&self, ty: &Ty) -> Label {
        let label = self.shape_labeled(ty).top_label();
        self.vars.note_top(ty);
        label
    }

    /// `ty` with its solved variables replaced, labels included, for a type that keeps the
    /// variables still unsolved, as a hint or an expected type that flows are checked against
    /// later: a solved watched variable replaced by its value is read, since the result keeps
    /// that value, and an unsolved one stays a variable, which is not read (#3101,
    /// [`ReadMode::Bind`]).
    pub(crate) fn labeled_keeping(&self, ty: &Ty) -> Ty {
        let saved = self.vars.set_mode(ReadMode::Bind);
        let kept = self.labeled(ty);
        self.vars.set_mode(saved);
        kept
    }

    /// `ty` with its solved variables replaced, labels included, for its shape only: no label
    /// of it is read, so a watched variable met is not recorded (#3101). A caller that computes
    /// a label from a part of it calls [`Checker::labeled`] for that part instead.
    pub(crate) fn shape_labeled(&self, ty: &Ty) -> Ty {
        let saved = self.vars.set_mode(ReadMode::Off);
        let shape = self.vars.resolve_labeled(ty);
        self.vars.set_mode(saved);
        shape
    }

    /// The deep label of `ty`, its solved variables replaced: the join of every label at a
    /// position that holds data, the labels its kinds' fields declare included (`spec/07 §7`
    /// rule 3).
    pub(crate) fn deep(&self, ty: &Ty) -> Label {
        self.labeled(ty).deep_label(&self.env.kind_labels)
    }

    /// The first answer checked in this declaration, in source order, that the binding labels
    /// above `allowed` and whose label `found` carries: the labeled answer a flow from `found`
    /// to `allowed` reveals (ADR 0094 rule 7). Every answer the flow carries has its label
    /// within `found`, so the answer that caused the flow is never filtered out; when several
    /// qualify, the first in source order is named.
    ///
    /// [`Self::note_answer`] keeps one answer per distinct label, so the scan is bounded by the
    /// labels the declaration's header and rebindings write, not by the size of its body, and
    /// reporting many flows in a body that reads many answers stays linear.
    pub(crate) fn answer_in(&self, found: &Label, allowed: &Label) -> Option<&Answer> {
        let top = self.top();
        self.answers
            .iter()
            .filter(|answer| {
                below(&answer.label, found, &top) && !below(&answer.label, allowed, &top)
            })
            .min_by_key(|answer| (answer.span.start, answer.span.end))
    }

    /// Records a labeled argument of a `Json` constructor: the earliest in source order of each
    /// distinct label is kept, unless it holds the known one, as [`Self::note_answer`] keeps answers, so the list is bounded by
    /// the distinct labels of the declaration, and naming one stays linear in the reports.
    pub(crate) fn note_json_source(&mut self, source: JsonSource) {
        let key = |s: &JsonSource| (s.span.start, s.span.end);
        match self
            .json_sources
            .iter_mut()
            .find(|known| known.label == source.label)
        {
            // An argument that holds the known one, as the list given to `Array` holds the
            // `Str` in it, says less: the innermost source is kept.
            Some(known)
                if key(&source) < key(known)
                    && !(source.span.start <= known.span.start
                        && known.span.end <= source.span.end) =>
            {
                *known = source;
            }
            Some(_) => {}
            None => self.json_sources.push(source),
        }
    }

    /// Names in `diagnostic`, a U4001, U4002 or U4003 of a flow from `found` to `allowed`, the
    /// first labeled argument of a `Json` constructor in this declaration whose label `found`
    /// carries and `allowed` does not (ADR 0073 J5 as amended, accepted, #917): the message says
    /// that this argument labeled a `Json` value, and the argument is a related location. The
    /// clause states what the argument did, not that this value holds it, since labels do not
    /// record their sources; the label filter keeps it to a source that explains the label.
    fn name_json_source(
        &self,
        diagnostic: &mut una_diag::Diagnostic,
        found: &Label,
        allowed: &Label,
    ) {
        let top = self.top();
        let Some(source) = self
            .json_sources
            .iter()
            .filter(|s| below(&s.label, found, &top) && !below(&s.label, allowed, &top))
            .min_by_key(|s| (s.span.start, s.span.end))
        else {
            return;
        };
        let at = self.report.location(source.span);
        if at == diagnostic.primary || diagnostic.related.iter().any(|r| r.location == at) {
            return;
        }
        let (constructor, label) = (&source.constructor, &source.label);
        diagnostic.message.push_str(&format!(
            "; the argument of `{constructor}` made a `Json` value `{label}`"
        ));
        diagnostic.related.push(self.report.related(
            source.span,
            format!("the `{label}` argument of `{constructor}`"),
        ));
    }

    /// Records a labeled answer (ADR 0094 rule 7): the earliest in source order of each
    /// distinct label is kept, since [`Self::answer_in`] chooses by label and then by source
    /// order, so the choice is the same as over every answer.
    pub(crate) fn note_answer(&mut self, answer: Answer) {
        let key = |a: &Answer| (a.span.start, a.span.end);
        match self
            .answers
            .iter_mut()
            .find(|known| known.label == answer.label && known.limited == answer.limited)
        {
            Some(known) if key(&answer) < key(known) => *known = answer,
            Some(_) => {}
            None => self.answers.push(answer),
        }
    }

    /// Names in `diagnostic`, a U4001, U4002 or U4003 of a flow from `found` to `allowed`,
    /// the labeled answer that the flow reveals, when there is one ([`Self::answer_in`]): the
    /// message says that `carrier` carries the answer of the binding's operation and its label,
    /// the call is a related location, and the first repair names them too, with today's
    /// routes: read the operation through another binding, change the sink, or, last, release
    /// the answer through a policy of a trusted module (ADR 0094 rule 7, ADR 0095).
    pub(crate) fn name_answer(
        &self,
        diagnostic: &mut una_diag::Diagnostic,
        carrier: Carrier,
        found: &Label,
        allowed: &Label,
    ) {
        self.name_json_source(diagnostic, found, allowed);
        let Some(answer) = self.answer_in(found, allowed) else {
            return;
        };
        let (binding, op, label) = (&answer.binding, &answer.op, &answer.label);
        let (named, what) = if answer.limited {
            (
                format!(
                    "whether `@{binding}.{op}` failed, labeled `{label}`, the label `Limited` carries"
                ),
                format!("whether `@{binding}.{op}` failed"),
            )
        } else {
            (
                format!("the answer of `@{binding}.{op}`, labeled `{label}`"),
                format!("the answer of `@{binding}.{op}`"),
            )
        };
        let (subject, route) = match carrier {
            Carrier::Value(what) => (
                what,
                format!("send the value only where `{label}` data may go"),
            ),
            Carrier::Condition => (
                "the condition",
                "decide this without branching on it".to_owned(),
            ),
            Carrier::Parameter => (
                "this flow",
                format!("pass a function whose parameter accepts `{label}` data"),
            ),
        };
        diagnostic
            .message
            .push_str(&format!("; {subject} carries {named}"));
        // The call as a related location, unless the diagnostic is there or already names it.
        let at = self.report.location(answer.span);
        if at != diagnostic.primary && diagnostic.related.iter().all(|r| r.location != at) {
            diagnostic
                .related
                .push(self.report.related(answer.span, what.clone()));
        }
        // No binding lowers the label of `Limited` (`spec/27 §10` rule 4), so its repair names
        // only the routes that remain.
        let advice = if answer.limited && carrier == Carrier::Condition {
            format!(
                "{subject} carries {named}: under it, perform only operations that accept `{label}`, or {route}"
            )
        } else if answer.limited {
            format!("{subject} carries {named}: {route}")
        } else {
            format!(
                "{subject} carries {named}: read `{op}` through a binding whose `{op}` answers within `{allowed}`, or {route}"
            )
        };
        diagnostic.repairs.insert(0, Report::advice(advice));
        if !diagnostic
            .repairs
            .iter()
            .any(|repair| repair.escape.is_some())
        {
            diagnostic.repairs.push(Report::escape(
                Escape::Trusted,
                format!("release {what} through a policy of a trusted module"),
            ));
        }
    }

    /// Reports `code` at `span` with `message`, a flow from `found` to `allowed`, naming the
    /// labeled answer that `carrier` carries into it (ADR 0094 rule 7).
    pub(crate) fn flow_error(
        &mut self,
        code: Code,
        span: Span,
        message: String,
        carrier: Carrier,
        found: &Label,
        allowed: &Label,
    ) {
        let mut diagnostic = self.report.make(code, span, message);
        self.name_answer(&mut diagnostic, carrier, found, allowed);
        self.report.push(diagnostic);
    }

    /// `⊤`: `restricted` with every declared category.
    pub(crate) fn top(&self) -> Label {
        Label::top(&self.env.categories)
    }

    /// U4001: the value at `span`, of type `found`, flows into `expected`, a declared type
    /// described by `into` (`spec/07 §3` rule 5, `spec/10 §2`).
    pub(crate) fn flow(&mut self, span: Span, found: &Ty, expected: &Ty, into: &str) {
        self.flow_as(span, found, expected, None, into, None);
    }

    /// [`Checker::flow`] into a declared type that the program cannot change, a field of a
    /// kind of the standard library or a parameter of a host operation, with `advice` on
    /// what can apply instead of raising it (#404).
    pub(crate) fn flow_fixed(
        &mut self,
        span: Span,
        found: &Ty,
        expected: &Ty,
        into: &str,
        advice: String,
    ) {
        self.flow_as(span, found, expected, None, into, Some(advice));
    }

    /// U4001: an argument at `span`, of type `found`, of an operation whose parameter, described
    /// by `into`, is declared `declared` (ADR 0050, `spec/07 §7` rule 4). It flows into the
    /// declared type with every covariant position taken as `⊤`, since `accepts` bounds the
    /// data there ([`Checker::sink`]); contravariant positions and invariant kind arguments are
    /// compared as at any other call argument.
    pub(crate) fn op_argument_flow(
        &mut self,
        span: Span,
        found: &Ty,
        declared: &Ty,
        into: &str,
        advice: Option<String>,
    ) {
        if !self.labels() {
            return;
        }
        let view = self
            .labeled(declared)
            .op_parameter(true, &self.top(), &self.env.kind_labels);
        self.flow_as(span, found, &view, Some(declared), into, advice);
    }

    /// Checks again, with the final labels of the declaration's variables, each flow that
    /// passed while a variable in it was not final (#2793). A flow refused now is U4001 at its
    /// span, as it would have been had the variables been final when it was checked; a span
    /// that has a U4001 already keeps that one. Then checks each read of a variable watched for
    /// a lambda parameter ([`Checker::settle_reads`], #3101). O(F × (S + log D) + V × (S +
    /// log D)) for `F` such flows and `V` read variables, of types of size `S`, and `D`
    /// diagnostics of the declaration, plus O(D) once.
    pub(crate) fn settle_flows(&mut self) {
        // The declaration is typed: from here on no resolution is a read of what the code
        // assumed, and the variables have their final labels (#3101).
        self.vars.set_mode(ReadMode::Off);
        if self.unsettled_flows.is_empty()
            && self.unsettled_reads.is_empty()
            && !self.vars.has_reads()
        {
            return;
        }
        // The places of this declaration's U4001, gathered once: a flow is checked again only
        // where none is reported, in O(log D) for D diagnostics of the declaration.
        let mut refused: std::collections::BTreeSet<una_diag::Location> = self
            .report
            .diagnostics
            .get(self.started..)
            .unwrap_or_default()
            .iter()
            .filter(|d| d.code == Code::U4001)
            .map(|d| d.primary.clone())
            .collect();
        let flows = std::mem::take(&mut self.unsettled_flows);
        for flow in flows {
            let place = self.report.location(flow.span);
            if refused.contains(&place) {
                continue;
            }
            let before = self.report.count();
            // The label rules applied where the flow was recorded.
            self.flow_checked(
                flow.span,
                &flow.found,
                &flow.expected,
                flow.shown.as_ref(),
                &flow.into,
                flow.advice,
            );
            if self.report.count() != before {
                refused.insert(place);
            }
        }
        // A flow refused above records nothing; one that passes again is final now.
        self.unsettled_flows.clear();
        // Editions 0.1 and 0.2: the parameters held to their types at binding (#2793). Editions
        // 0.3 and later: the reads of the watched variables (#3101). A declaration has one
        // edition, so one of the two is empty.
        self.settle_bound_reads(&mut refused);
        self.settle_reads(&mut refused);
    }

    /// The bind-time rule of #2793, kept as is for editions `0.1` and `0.2` (`spec/07 §7` rule
    /// 2): each parameter recorded by [`Checker::read_labels`] is held to its labels when it
    /// was bound, a variable then unsolved counted as `public`, whatever its body read.
    fn settle_bound_reads(&mut self, refused: &mut std::collections::BTreeSet<una_diag::Location>) {
        let reads = std::mem::take(&mut self.unsettled_reads);
        let top = self.top();
        for read in reads {
            let place = self.report.location(read.span);
            if refused.contains(&place) {
                continue;
            }
            let now = self.deep(&read.ty);
            if !below(&now, &read.label, &top) {
                refused.insert(place);
                let shown = ShowLabeled(&self.labeled(&read.ty), self).to_string();
                let message = format!(
                    "{} is `{}` where the code was checked, and this value is `{shown}`: a flow from `{now}` to `{}`",
                    read.what, read.label, read.label
                );
                self.report.error(Code::U4001, read.span, message);
                continue;
            }
            // Position by position: the deep label leaves out the results of function types
            // and joins every position into one, so a rise at one position hides behind a
            // label another already had. The type the body assumed flows into it from the type
            // it has now, as an argument into a parameter: a function result read through a
            // call, as `h(0)` of `h: fn(Int) -> V`, counts. A variable unsolved when the labels
            // were recorded had none, so its value counts as `public` at every position: a rise
            // after that point, later in the same body included, is refused.
            let assumed = read
                .assumed
                .replace_vars(&|var| self.vars.resolve_unlabeled(&Ty::Var(var)));
            let final_ty = self.labeled(&read.ty);
            let Some((from, to, _)) =
                violation(&final_ty, &assumed, true, &top, &self.env.kind_labels)
            else {
                continue;
            };
            refused.insert(place);
            let message = format!(
                "{} is `{}` where the code was checked, and this value is `{}`: a flow from `{from}` to `{to}`",
                read.what,
                ShowLabeled(&assumed, self),
                ShowLabeled(&final_ty, self)
            );
            self.report.error(Code::U4001, read.span, message);
        }
    }

    /// The per-site read rule of `spec/07 §7` rule 2, editions `0.3` and later (#3101). A
    /// lambda parameter without an annotation watches the variables at the positions of its
    /// expected type where it receives data ([`super::unify::Vars::watch`]). Each time the
    /// checker computed a label from such a variable, it read it: a solved one at its value
    /// then, an unsolved one as `public` at every position (`Vars::note_chain`,
    /// [`super::unify::Vars::note_unsolved`]); the first read of each variable is kept, since
    /// labels only rise. Now that the variables are final, each read
    /// variable's final type MUST flow into the type it had when it was first read, position by
    /// position, as an argument into a parameter, the variables in that type at their final
    /// labels, which their own reads bound: otherwise a label computed from it was too low,
    /// and the parameter is U4001, once, with the repair that annotates it. A variable that no
    /// code read may rise: every flow it is part of is checked again above, so its rise is
    /// label-transparent. O(V × (S + log D)).
    fn settle_reads(&mut self, refused: &mut std::collections::BTreeSet<una_diag::Location>) {
        let reads = self.vars.take_reads();
        let top = self.top();
        for (var, read) in reads {
            let final_ty = self.labeled(&Ty::Var(var));
            // A variable then unsolved had no label: `public` at every position. A solved one
            // had its value's own labels; the variables inside it are compared at their own
            // reads, so they take their final labels here.
            let read_ty = match &read.value {
                None => self.vars.resolve_unlabeled(&Ty::Var(var)),
                Some(value) => self.labeled(value),
            };
            let Some((from, to, _)) =
                violation(&final_ty, &read_ty, true, &top, &self.env.kind_labels)
            else {
                continue;
            };
            // Every parameter that shares the variable receives the risen labels, and the
            // read may be through any of them: each is U4001 with the repair that annotates
            // it, so following every repair removes every error (#3101, review 1, L2).
            let params: Vec<WatchedParam> = self
                .vars
                .watchers(var)
                .iter()
                .filter_map(|index| self.watched_params.get(*index).cloned())
                .collect();
            let shared = (params.len() > 1).then(|| {
                let names: Vec<String> = params.iter().map(|p| format!("`{}`", p.name)).collect();
                format!(
                    "; the lambda parameters {} share this type variable, so annotate each of them",
                    names.join(", ")
                )
            });
            for param in &params {
                let place = self.report.location(param.span);
                if refused.contains(&place) {
                    continue;
                }
                refused.insert(place);
                let receives = self.labeled(&param.expected);
                let mut diagnostic = self.report.make(
                    Code::U4001,
                    param.span,
                    format!(
                        "lambda parameter `{}` receives `{}`, but code read the labels of its type before they rose to that: a flow from `{from}` to `{to}`{}",
                        param.name,
                        ShowLabeled(&receives, self),
                        shared.as_deref().unwrap_or_default()
                    ),
                );
                diagnostic
                    .repairs
                    .push(self.annotate_repair(param, &receives));
                self.report.push(diagnostic);
            }
        }
    }

    /// The repair of a U4001 of [`Checker::settle_reads`]: annotate the parameter with the type
    /// it receives, so its body is checked with the final labels. An exact edit when that type
    /// can be written, as `acc: List[T]` or `acc: List[secret Int]`; advice in words when it
    /// holds a label no annotation writes, such as `label(T*)` or an unsolved variable.
    fn annotate_repair(&self, param: &WatchedParam, receives: &Ty) -> una_diag::Repair {
        match self.show_annotation(receives) {
            Some(written) => self.report.edit(
                format!(
                    "annotate the parameter with the type it receives, as in `fn({}: {written}, ...)`, so its body is checked with those labels",
                    param.name
                ),
                param.span,
                format!("{}: {written}", param.name),
            ),
            None => Report::advice(format!(
                "annotate the parameter `{}` with the type it receives, so its body is checked with those labels; or read its labels only after the code that raises them",
                param.name
            )),
        }
    }

    /// `ty`, labels included, as an annotation writes it, or `None` when no annotation writes
    /// it exactly: a starred symbolic label `label(T*)`, a lazy label `?v` or a variable, a
    /// refinement that has no written name (`refined_display`), or a function type with
    /// refinements, which [`ShowLabeled`] does not show. A refined element type with a name, as
    /// `List[Pos]`, is written by that name (`Pos`), so the annotation keeps its refinements
    /// and the obligations they give (ADR 0103). A plain symbolic label `label(T)` is left
    /// out, since it stands for the labels of the values of `T`, which writing `T` gives
    /// (`spec/07 §7` rule 8). O(S).
    pub(crate) fn show_annotation(&self, ty: &Ty) -> Option<String> {
        if ty.flags().var || !self.writable_refinements(ty) {
            return None;
        }
        let unwritable = std::cell::Cell::new(false);
        let written = ty.map_labels(&|label: &Label| {
            if label
                .symbols
                .iter()
                .any(|s| s.ends_with('*') || s.starts_with('?'))
            {
                unwritable.set(true);
            }
            // Only plain symbols are left once a starred or lazy one returns `None` below, and
            // writing `T` gives a plain one: every symbol is dropped.
            let mut out = label.clone();
            out.symbols.clear();
            out
        });
        if unwritable.get() {
            return None;
        }
        Some(ShowLabeled(&written, &super::check::Written(self)).to_string())
    }

    /// Whether every refinement in `ty` is written by [`ShowLabeled`] as source: each refined
    /// position has exactly one refinement, since a name writes only the last one and an
    /// edit would drop the others (#3101, review 2); an alias it names is declared in the
    /// module being checked, since the name is written without a module and another
    /// module's alias would not resolve (U1001), and it takes no arguments, which the name
    /// leaves out; and no function type carries refinements. Otherwise the repair is advice
    /// in words. O(S).
    fn writable_refinements(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Refined(refinements, inner) => {
                let [refinement] = &**refinements else {
                    return false;
                };
                let local = match refinement {
                    Refinement::Range(..) => true,
                    // The name is written without the alias's arguments, as `NonEmpty` of
                    // `NonEmpty[Int]`: only an alias without arguments is written whole.
                    Refinement::Alias(id, args) => {
                        args.is_empty()
                            && self
                                .env
                                .aliases
                                .get(*id)
                                .is_some_and(|alias| alias.module == self.module)
                    }
                };
                local
                    && self.env.refined_display(refinements, "_").is_some()
                    && self.writable_refinements(inner)
            }
            Ty::Labeled(_, inner) | Ty::Measured(_, inner) => self.writable_refinements(inner),
            Ty::List(element) | Ty::Dense(_, element) => self.writable_refinements(element),
            Ty::Map(key, value) => {
                self.writable_refinements(key) && self.writable_refinements(value)
            }
            Ty::Kind(_, args) | Ty::Coll(_, args) => {
                args.iter().all(|arg| self.writable_refinements(arg))
            }
            Ty::Fn(function) => {
                function.refinements.params.iter().all(Vec::is_empty)
                    && function.refinements.result.is_empty()
                    && function.params.iter().all(|p| self.writable_refinements(p))
                    && self.writable_refinements(&function.result)
            }
            _ => true,
        }
    }

    /// Records that code may read the labels of a value of type `ty` at `span`, described by
    /// `what`, from now on, while a variable in `ty` may still rise: once the declaration ends,
    /// every label `ty` then has MUST be below the label it has now, at every position the
    /// code could observe, function results included, a variable unsolved now counted as
    /// `public`, or the code computed with labels that were too low (U4001 at `span`, #2793).
    /// A lambda records each parameter when it binds it, before its body is checked.
    pub(crate) fn read_labels(&mut self, span: Span, ty: &Ty, what: &str) {
        if !self.labels() || !ty.flags().var {
            return;
        }
        let label = self.deep(ty);
        let assumed = self.labeled(ty);
        self.unsettled_reads.push(UnsettledRead {
            span,
            ty: ty.clone(),
            label,
            assumed,
            what: what.to_owned(),
        });
    }

    /// [`Checker::flow`] into `expected`; the message shows `shown` instead when given, and
    /// `advice` is offered as a repair without an edit.
    fn flow_as(
        &mut self,
        span: Span,
        found: &Ty,
        expected: &Ty,
        shown: Option<&Ty>,
        into: &str,
        advice: Option<String>,
    ) {
        if !self.labels() {
            return;
        }
        self.flow_checked(span, found, expected, shown, into, advice);
    }

    /// [`Checker::flow_as`] where the label rules apply.
    fn flow_checked(
        &mut self,
        span: Span,
        found: &Ty,
        expected: &Ty,
        shown: Option<&Ty>,
        into: &str,
        advice: Option<String>,
    ) {
        // A flow whose types hold a variable node is checked again with the final labels below,
        // so it reads no label the code assumes (#3101). A flow whose types reach a variable
        // only through a lazy label `?v`, as the `Int` result of a call of a generic function
        // (`summary::raise_at`), is not checked again: settling `?v` here reads `v`, recorded
        // as for any other label the code computes (#3101, review 1, High).
        let checked_again = found.flags().var || expected.flags().var;
        let saved = checked_again.then(|| self.vars.set_mode(ReadMode::Off));
        let (found_ty, expected_ty) = (self.labeled(found), self.labeled(expected));
        if let Some(saved) = saved {
            self.vars.set_mode(saved);
        }
        let top = self.top();
        let Some((from, to, covariant)) =
            violation(&found_ty, &expected_ty, true, &top, &self.env.kind_labels)
        else {
            // A variable of the declaration in either type may still be raised by what comes
            // later, as the call that applies a generic call's function result at once or the
            // call it is an argument of: a solved variable keeps the join of every type it
            // meets (`spec/07 §7` rule 1). The flow is then checked again with the final labels
            // (#2793).
            if found.flags().var || expected.flags().var {
                self.unsettled_flows.push(UnsettledFlow {
                    span,
                    found: found.clone(),
                    expected: expected.clone(),
                    shown: shown.cloned(),
                    into: into.to_owned(),
                    advice,
                });
            }
            return;
        };
        let expected_ty = shown.map_or(expected_ty, |shown| self.labeled(shown));
        let (found_shown, expected_shown) = (
            ShowLabeled(&found_ty, self).to_string(),
            ShowLabeled(&expected_ty, self).to_string(),
        );
        let residue = self.residue_clause_for(&from, &to);
        let mut diagnostic = self.report.make(
            Code::U4001,
            span,
            format!(
                "{into} is `{expected_shown}`, and this value is `{found_shown}`: a flow from `{from}` to `{to}`{residue}"
            ),
        );
        if let Some(advice) = advice {
            diagnostic.repairs.push(Report::advice(advice));
        }
        // At a contravariant position, a parameter of a function type, the data flows from the
        // declared type into the value: the answer would reach the value's parameter.
        let carrier = if covariant {
            Carrier::Value("this value")
        } else {
            Carrier::Parameter
        };
        self.name_answer(&mut diagnostic, carrier, &from, &to);
        self.report.push(diagnostic);
    }

    /// U4001: each branch of a construct, at its span and of its type, flows into the value
    /// that joins them (ADR 0046 rule 3). The join is above every branch except at an
    /// invariant parameter of a kind, where it keeps the labels of the first branch.
    /// D-160: ADR 0046 rule 3 makes a branch join a flow site without saying which
    /// type the join has; it is the first branch's at an invariant argument, so a later
    /// branch that differs there is U4001 at that branch.
    pub(crate) fn join_flows(&mut self, joined: &Ty, branches: Vec<(Span, Ty)>) {
        if branches.len() < 2 {
            return;
        }
        for (span, ty) in branches {
            self.flow(span, &ty, joined, "the value that joins the branches");
        }
    }

    /// U4001 for an implicit flow into a result: a branching construct in a return position
    /// whose condition, labeled `label`, exceeds the result's top label.
    pub(crate) fn implicit_result(
        &mut self,
        condition: Span,
        label: &Label,
        expected: &Ty,
        into: &str,
    ) {
        if !self.labels() {
            return;
        }
        let expected = self.labeled(expected);
        if matches!(expected.unlabeled(), Ty::Unit) {
            return;
        }
        let allowed = expected.top_label();
        if below(label, &allowed, &self.top()) {
            return;
        }
        let mut diagnostic = self.report.make(
            Code::U4001,
            condition,
            format!(
                "{into} is `{allowed}`, and which value it returns depends on this `{label}` condition: a flow from `{label}` to `{allowed}`"
            ),
        );
        self.name_answer(&mut diagnostic, Carrier::Condition, label, &allowed);
        self.report.push(diagnostic);
    }

    /// The program counter inside the branches of a construct whose condition at `span` has
    /// label `label`, and the value raise; returns the saved program counter.
    pub(crate) fn raise_pc(&mut self, label: &Label, span: Span) -> (Label, Option<Span>) {
        let saved = (self.ctx.pc.clone(), self.ctx.pc_from);
        if !label.is_public() {
            self.ctx.pc = self.ctx.pc.join(label);
            self.ctx.pc_from = Some(span);
        }
        saved
    }

    /// Restores the program counter that [`Checker::raise_pc`] saved.
    pub(crate) fn restore_pc(&mut self, saved: (Label, Option<Span>)) {
        self.ctx.pc = saved.0;
        self.ctx.pc_from = saved.1;
    }

    /// U4002: `what` fails, which is allowed only under a `public` program counter
    /// (`spec/07 §3` rule 3). `extra` is the label of a value it also branches on.
    /// At the construct, with the labeled condition as a related location.
    pub(crate) fn fail_under_pc(&mut self, span: Span, what: &str, extra: Option<(&Label, Span)>) {
        if !self.labels() {
            return;
        }
        let mut label = self.ctx.pc.clone();
        let mut from = self.ctx.pc_from;
        if let Some((value, value_span)) = extra
            && !value.is_public()
        {
            label = label.join(value);
            from = from.or(Some(value_span));
        }
        if label.is_public() {
            return;
        }
        let mut diagnostic = self.report.make(
            Code::U4002,
            span,
            format!(
                "{what} depends on `{label}` data, so its failure would reveal it; return a labeled value instead of failing"
            ),
        );
        if let Some(from) = from
            && from != span
        {
            diagnostic
                .related
                .push(self.report.related(from, "the labeled condition"));
        }
        // ADR 0098: a policy call whose `via` would fail publicly but for a `Keys` handler
        // named elsewhere says where, so the reason is not hidden.
        if let Some((_, call)) = extra
            && let Some((at, note)) = self.via_notes.get(&call)
        {
            diagnostic
                .related
                .push(self.report.related(*at, note.clone()));
        }
        self.name_answer(
            &mut diagnostic,
            Carrier::Condition,
            &label,
            &Label::public(),
        );
        self.report.push(diagnostic);
    }

    /// The code checked, for the highest program counter it can be entered under (S-14,
    /// ADR 0085).
    pub(crate) fn entry(&self) -> super::env::Entry {
        use super::env::Entry;
        if self.lambda_depth > 0 {
            Entry::Lambda
        } else if let Some(floor) = &self.ctx.floor {
            Entry::Floor(floor.clone())
        } else if let Some(f) = self.current {
            Entry::Function(f)
        } else {
            Entry::Root
        }
    }

    /// The meet of the `accepts` labels of the operations in `uses`, `bound_eff` of
    /// `spec/07 §7` rule 4, and `⊤` (`None`) when none of them bounds its arguments
    /// (`spec/10 §5`). A callee that can fail is bounded by `⊥` besides, which
    /// [`Checker::call_under_pc`] checks at the program counter of the call.
    pub(crate) fn bound(&self, uses: &[FnUse]) -> Option<Label> {
        bound_of(self.env, uses)
    }

    /// U4002: a call of `callee`, or the installation of a handler (`installed`), with the
    /// effects of `uses` and failures when `fails`, under the program counter (`spec/07 §3`
    /// rule 4, `spec/10 §5`). `value` is the label of the function value called,
    /// which raises the program counter of the call (T-App, ADR 0038 D1).
    /// - A callee that can fail is allowed only under a `public` program counter, that of the
    ///   body itself in a handler operation (ADR 0038 D4).
    /// - Effects are allowed only when the program counter, raised by the effect floor of a
    ///   handler operation body (ADR 0038 D4), is below `bound_eff`, and never under a
    ///   symbolic program counter (ADR 0038 D3.3).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_under_pc(
        &mut self,
        span: Span,
        callee: &str,
        uses: &[FnUse],
        fails: bool,
        installed: bool,
        value: &Label,
    ) {
        if !self.labels() {
            return;
        }
        let pc = self.ctx.pc.join(value);
        let a = article(&pc.to_string());
        let action = if installed { "installed" } else { "called" };
        if fails && !pc.is_public() {
            self.under_pc(
                span,
                format!(
                    "{callee} can fail, and it is {action} under {a} `{pc}` condition, which would be revealed"
                ),
                Some((&pc, &Label::public())),
            );
            return;
        }
        if uses.is_empty() {
            return;
        }
        let floor = self.ctx.floor.clone();
        let effect_pc = floor.as_ref().map_or_else(|| pc.clone(), |f| pc.join(f));
        // ADR 0117 IF2: inside `e within d`, the timing floor raises it too.
        let timing = self.ctx.timing.clone();
        let effect_pc = timing
            .as_ref()
            .map_or_else(|| effect_pc.clone(), |(t, _, _)| effect_pc.join(t));
        // ADR 0117 amendment of 2026-12-11 (B.4): after a call whose depth labeled data decide,
        // whether the callee's effects happen would reveal them.
        // Effects that accept any label (`⊤`) are still not allowed under a symbolic floor.
        if !symbolic(&effect_pc) {
            let bound = self.bound(uses).unwrap_or_else(|| self.top());
            if self.depth_effect(span, &effect_pc, &bound) {
                return;
            }
        }
        if effect_pc.is_public() {
            return;
        }
        if symbolic(&effect_pc) {
            self.under_pc(
                span,
                format!(
                    "{callee} has effects, and it is {action} under {a} `{pc}` condition on a value of a type parameter, whose label is known only at each call"
                ),
                None,
            );
            return;
        }
        let Some(bound) = self.bound(uses) else {
            return;
        };
        if effect_pc.flows_to(&bound) {
            return;
        }
        let floored = floor.as_ref().map_or_else(|| pc.clone(), |f| pc.join(f));
        if let Some((t, within, construct)) = timing
            && floored.flows_to(&bound)
        {
            let place = construct.place();
            let words = construct.words();
            let residue = self.residue_clause(&bound);
            let mut diagnostic = self.report.make(
                Code::U4002,
                span,
                format!(
                    "{callee} has effects that accept at most `{bound}` data, and it is {action} {place}, depending on `{t}` timing, which whether its effects happen would reveal{residue}"
                ),
            );
            diagnostic
                .related
                .push(self.report.related(within, format!("the `{words}`")));
            self.report.push(diagnostic);
            return;
        }
        let message = match floor {
            Some(floor) if pc.flows_to(&bound) => format!(
                "{callee} has effects that accept at most `{bound}` data, and it is {action} in an operation body whose callers may pass `{floor}` data, which it would reveal"
            ),
            _ => format!(
                "{callee} has effects that accept at most `{bound}` data, and it is {action} under {a} `{pc}` condition, which would be revealed"
            ),
        };
        self.under_pc(span, message, Some((&pc, &bound)));
    }

    /// U4002 at `span`, with the condition that raised the program counter as a related
    /// location. `flow`, the program counter's label and the label it exceeds, names the
    /// labeled answer the condition carries (ADR 0094 rule 7).
    fn under_pc(&mut self, span: Span, message: String, flow: Option<(&Label, &Label)>) {
        let mut diagnostic = self.report.make(Code::U4002, span, message);
        if let Some(from) = self.ctx.pc_from {
            diagnostic
                .related
                .push(self.report.related(from, "the labeled condition"));
        }
        if let Some((found, allowed)) = flow {
            self.name_answer(&mut diagnostic, Carrier::Condition, found, allowed);
        }
        self.report.push(diagnostic);
    }
    /// U4002: a policy that lowers data to `to`, called under a program counter above it
    /// (`spec/07 §5` rule 2, T-Declassify).
    pub(crate) fn declassify_under_pc(&mut self, span: Span, callee: &str, to: &Label) {
        if !self.labels() || self.ctx.pc.flows_to(to) {
            return;
        }
        let pc = self.ctx.pc.clone();
        let a = article(&pc.to_string());
        let mut diagnostic = self.report.make(
            Code::U4002,
            span,
            format!(
                "{callee} lowers data to `{to}`, and it is called under {a} `{pc}` condition, which its result would reveal"
            ),
        );
        if let Some(from) = self.ctx.pc_from {
            diagnostic
                .related
                .push(self.report.related(from, "the labeled condition"));
        }
        self.name_answer(&mut diagnostic, Carrier::Condition, &pc, to);
        self.report.push(diagnostic);
    }

    /// U4005: the `via` function `id` of a policy is used at `span` other than through its
    /// policy, which is its only entry point (`spec/07 §5` rule 3); `call` says the use is a
    /// direct call, not the function named as a value.
    pub(crate) fn via_site(&mut self, id: usize, span: Span, call: bool) {
        // #3080: whatever the body's base. The body of an opaque predicate is checked under
        // `Base::Quiet` and runs under `checked` (`spec/06 §6`), so a direct call of a `via`
        // function there would release without its policy; in a clause the call is also U2014.
        if self.pass != Pass::Check {
            return;
        }
        // A `via` function may call itself directly: that call runs only once its policy has
        // entered it. Named as a value, or called inside a lambda, it is a value that may
        // leave its body in the result it releases, and a later call through that value would
        // enter it without its policy (`spec/07 §7` rule 5).
        if call && self.lambda_depth == 0 && self.current == Some(id) {
            return;
        }
        let Some(policy) = self.env.vias.get(&id).copied() else {
            return;
        };
        let (name, policy_name) = (
            self.env.functions.get(id).map_or("?", |f| f.name),
            self.env.functions.get(policy).map_or("?", |f| f.name),
        );
        self.report.error(
            Code::U4005,
            span,
            format!(
                "`{name}` is the `via` function of policy `{policy_name}`, which is its only entry point; call `{policy_name}` instead"
            ),
        );
    }

    /// U4003: operation `what`, whose arguments are sinks with label `accepts`, under the
    /// program counter, with `args` (`spec/07 §3` rule 4, `spec/07 §4`).
    /// At the argument that exceeds `accepts`, or at the operation when the
    /// program counter alone exceeds it.
    pub(crate) fn sink(&mut self, span: Span, what: &str, accepts: &Accepts, args: &[(Span, Ty)]) {
        if !self.labels() {
            return;
        }
        // ADR 0038 D3.3: no capability operation under a symbolic program counter.
        if symbolic(&self.ctx.pc) {
            let pc = self.ctx.pc.clone();
            let a = article(&pc.to_string());
            self.under_pc(
                span,
                format!(
                    "{what} runs under {a} `{pc}` condition on a value of a type parameter, whose label is known only at each call, so its sink cannot be checked here"
                ),
                None,
            );
            return;
        }
        let Some(accepts) = accepts else {
            // It accepts any label, but no operation runs under a symbolic depth floor either.
            let (pc, top) = (self.ctx.pc.clone(), self.top());
            self.depth_effect(span, &pc, &top);
            return;
        };
        // ADR 0038 D4: in a handler operation body, the effect floor raises the program
        // counter to the operation's `accepts`.
        let floor = self.ctx.floor.clone();
        let floored = floor
            .as_ref()
            .map_or_else(|| self.ctx.pc.clone(), |f| self.ctx.pc.join(f));
        // ADR 0117 IF2: inside `e within d`, the timing floor raises it too.
        let timing = self.ctx.timing.clone();
        let pc = timing
            .as_ref()
            .map_or_else(|| floored.clone(), |(t, _, _)| floored.join(t));
        if let Some((t, within, construct)) = timing
            && floored.flows_to(accepts)
            && !pc.flows_to(accepts)
        {
            let place = match construct {
                super::within::Construct::Within => {
                    "inside a `within` whose deadline can cut the code before it"
                }
                super::within::Construct::FirstOf => {
                    "in a branch of `first of`, which a sibling that wins can cut before it"
                }
            };
            let words = construct.words();
            let residue = self.residue_clause(accepts);
            let mut diagnostic = self.report.make(
                Code::U4003,
                span,
                format!(
                    "{what} accepts `{accepts}` data, and it runs {place}, depending on `{t}` timing, which whether it runs would reveal{residue}"
                ),
            );
            diagnostic
                .related
                .push(self.report.related(within, format!("the `{words}`")));
            self.report.push(diagnostic);
            return;
        }
        // ADR 0117 amendment of 2026-12-11 (B.4): after a call whose depth labeled data decide,
        // whether the operation runs would reveal them.
        if self.depth_effect(span, &pc, accepts) {
            return;
        }
        if !pc.flows_to(accepts) {
            let message = match floor {
                Some(floor) if self.ctx.pc.flows_to(accepts) => format!(
                    "{what} accepts `{accepts}` data, and it runs in an operation body whose callers may pass `{floor}` data, which it would reveal"
                ),
                _ => format!(
                    "{what} accepts `{accepts}` data, and it runs under {} `{pc}` condition, which it would reveal",
                    article(&pc.to_string())
                ),
            };
            let mut diagnostic = self.report.make(Code::U4003, span, message);
            if let Some(from) = self.ctx.pc_from {
                diagnostic
                    .related
                    .push(self.report.related(from, "the labeled condition"));
            }
            let at = self.ctx.pc.clone();
            self.name_answer(&mut diagnostic, Carrier::Condition, &at, accepts);
            self.report.push(diagnostic);
            return;
        }
        for (arg_span, ty) in args {
            let label = self.labeled(ty).sent_label(true, &self.env.kind_labels);
            if !below(&label, accepts, &self.top()) {
                let residue = self.residue_clause_for(&label, accepts);
                let mut diagnostic = self.report.make(
                    Code::U4003,
                    *arg_span,
                    format!(
                        "{what} accepts `{accepts}` data, and this argument is `{label}`{residue}"
                    ),
                );
                // ADR 0095: sending only accepted data keeps the label; a policy, which
                // widens the trusted base, comes last.
                let top = self.top();
                // An interpolated value with a labeled field: name the field (ADR 0068 D8).
                if let Some((_, field, kind, field_label)) =
                    self.written_fields
                        .iter()
                        .find(|(span, _, _, field_label)| {
                            span == arg_span && !below(field_label, accepts, &top)
                        })
                {
                    diagnostic.repairs.push(super::Report::advice(format!(
                        "field `{field}` of `{kind}` is `{field_label}`: interpolate only the fields that {what} accepts"
                    )));
                    diagnostic.repairs.push(super::Report::escape(
                        Escape::Trusted,
                        format!("declassify `{field}` through a policy of a trusted module"),
                    ));
                } else {
                    diagnostic.repairs.push(super::Report::advice(format!(
                        "send {what} only data labeled `{accepts}` or lower, or send this value to an operation that accepts `{label}`"
                    )));
                    diagnostic.repairs.push(super::Report::escape(
                        Escape::Trusted,
                        "declassify the value through a policy of a trusted module",
                    ));
                }
                self.name_answer(
                    &mut diagnostic,
                    Carrier::Value("this argument"),
                    &label,
                    accepts,
                );
                self.report.push(diagnostic);
            }
        }
    }
}

/// The indefinite article before a label written in a message: `an internal`, `a secret`
/// (R-034).
fn article(label: &str) -> &'static str {
    match label.chars().next() {
        Some('a' | 'e' | 'i' | 'o' | 'u' | 'A' | 'E' | 'I' | 'O' | 'U') => "an",
        _ => "a",
    }
}

/// The meet of the `accepts` labels of the operations in `uses`, and `None` when none of them
/// bounds its arguments: `bound_eff` of `spec/07 §7` rule 4.
pub(crate) fn bound_of(env: &super::env::Env<'_>, uses: &[FnUse]) -> Option<Label> {
    let mut bound: Option<Label> = None;
    for need in uses {
        let Some(capability) = need.capability.and_then(|c| env.capabilities.get(c)) else {
            continue;
        };
        for op in capability
            .ops
            .iter()
            .filter(|o| need.ops.iter().any(|n| n == o.name))
        {
            if let Some(accepts) = &op.accepts {
                bound = Some(match bound {
                    Some(bound) => bound.meet(accepts),
                    None => accepts.clone(),
                });
            }
        }
    }
    bound
}

/// Closes the `quiet` marks over the call graph, once every body is checked (S-39, `spec/26 §6`
/// rule 4): a call under a raised program counter is `quiet` when its callee can run a
/// construct that appends events to the trace, and every operation there is `quiet`, since
/// its own event is one (S-42, #1515); both are also `hushed`, so that the operations they
/// run append no event. Under the timing floor of a `within` or a `first of` alone, a call is
/// `quiet` when its callee can run a construct that appends events of its own (an operation
/// counting only when the package declares a handler), and an operation when the package
/// declares one, as S-39 made them; they are not `hushed`, so operations keep their events.
///
/// A function can run such a construct when its body, its lambdas included, holds a `for
/// ever`, a `within`, a `first of`, a `tasks`, `together` or `together for` statement or a
/// `start`, or says `diverges`; when it calls a function value, applies a function argument
/// whose code is not known at the call, installs a handler, or performs an operation (always
/// under a raised program counter, while the package declares a handler under a timing floor);
/// or when it calls or names a function that can. A prelude function that applies a
/// function argument can too. The standard library's own bodies hold no such construct. The
/// closure is a least fixed point over the reversed call edges, linear in their number.
pub(crate) fn close_quiet(env: &super::env::Env<'_>, findings: &mut super::Findings) {
    use std::collections::{BTreeMap, BTreeSet};
    if findings.quiet_calls.is_empty()
        && findings.quiet_ops.is_empty()
        && findings.timing_calls.is_empty()
        && findings.timing_ops.is_empty()
    {
        return;
    }
    let handlers = env.handlers.iter().any(|h| env.in_package(h.module));
    let mut seeds: BTreeSet<usize> = env
        .functions
        .iter()
        .enumerate()
        .filter(|(_, def)| def.diverges)
        .map(|(id, _)| id)
        .collect();
    seeds.extend(findings.withins.iter().filter_map(|site| site.function));
    seeds.extend(
        findings
            .deadline_loops
            .iter()
            .filter_map(|site| site.function),
    );
    seeds.extend(findings.tasks_sites.iter().filter_map(|site| site.function));
    seeds.extend(findings.task_functions.iter().copied());
    seeds.extend(findings.value_callers.iter().copied());
    seeds.extend(findings.opaque_applies.iter().map(|&(f, _)| f));
    seeds.extend(findings.installs.iter().map(|&(f, _)| f));
    let performers: BTreeSet<usize> = findings
        .graph_edges
        .iter()
        .filter_map(|edge| match (edge.from, &edge.to) {
            (Some(super::timing::Caller::Function(f)), super::timing::Target::Op(..)) => Some(f),
            _ => None,
        })
        .collect();
    let mut callers: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(caller, callee, _) in &findings.edges {
        callers.entry(callee).or_default().push(caller);
    }
    // A policy's call runs its `via` function (#1673).
    for &(policy, via) in &findings.policy_vias {
        callers.entry(via).or_default().push(policy);
    }
    let close = |mut set: BTreeSet<usize>| {
        let mut pending: Vec<usize> = set.iter().copied().collect();
        while let Some(f) = pending.pop() {
            for &caller in callers.get(&f).into_iter().flatten() {
                if set.insert(caller) {
                    pending.push(caller);
                }
            }
        }
        set
    };
    // The functions that can run a construct whose running appends events of its own (S-39);
    // an operation counts when the package declares a handler, whose code may run one.
    let mut own = seeds.clone();
    if handlers {
        own.extend(performers.iter().copied());
    }
    let own = close(own);
    // S-42 (#1515): under a raised program counter, an operation's own event counts too,
    // whatever serves it, so a function that performs one can append an event there.
    let mut any = seeds;
    any.extend(performers);
    let any = close(any);
    let applies = |callee: usize| {
        env.functions
            .get(callee)
            .is_some_and(|def| super::timing::applies_function(env, def))
    };
    for (span, callee) in std::mem::take(&mut findings.quiet_calls) {
        if any.contains(&callee) || applies(callee) {
            findings.quiet.insert(span);
            findings.hushed.insert(span);
        }
    }
    // Under a timing floor alone, a call is quiet as S-39 made it, and keeps its operations'
    // events (`spec/27 §5` rule 7).
    for (span, callee) in std::mem::take(&mut findings.timing_calls) {
        if own.contains(&callee) || applies(callee) {
            findings.quiet.insert(span);
        }
    }
    let ops = std::mem::take(&mut findings.quiet_ops);
    findings.hushed.extend(ops.iter().copied());
    findings.quiet.extend(ops);
    let timed = std::mem::take(&mut findings.timing_ops);
    if handlers {
        findings.quiet.extend(timed);
    }
}

/// A flow into a declared type that passed while a variable in it could still be raised, kept
/// to be checked again when the declaration ends ([`Checker::settle_flows`]).
#[derive(Clone, Debug)]
pub(crate) struct UnsettledFlow {
    span: Span,
    found: Ty,
    expected: Ty,
    shown: Option<Ty>,
    into: String,
    advice: Option<String>,
}

/// A lambda parameter without an annotation whose expected type holds a variable, in edition
/// `0.3` or later: the variables at the positions where it receives data are watched for it
/// ([`super::unify::Vars::watch`], #3101).
#[derive(Clone, Debug)]
pub(crate) struct WatchedParam {
    /// The parameter's name, where it is written.
    pub(crate) span: Span,
    /// Its name.
    pub(crate) name: String,
    /// Its expected type, with the variables in it.
    pub(crate) expected: Ty,
}

/// The labels code read of a value whose type held a variable, kept to be checked again when
/// the declaration ends ([`Checker::read_labels`]).
#[derive(Clone, Debug)]
pub(crate) struct UnsettledRead {
    span: Span,
    ty: Ty,
    /// The deep label of `ty` when it was recorded.
    label: Label,
    /// `ty` with its labels when it was recorded, its solved variables replaced; a variable
    /// then unsolved stays one.
    assumed: Ty,
    what: String,
}
