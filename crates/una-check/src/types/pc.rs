//! The program counter, `pc` of `spec/07 §3`, and the rules that hold a call to it.
//!
//! The body of a lambda given for an `of` parameter runs under the program counter of the call
//! that takes it, and a later argument of that call, or the lambda's own result, can still raise
//! it (`spec/07 §7` rule 9). So the label of a [`Pc`] is private to this module, and a check has
//! three ways to use it:
//! - a rule that refuses, [`Checker::pc_rule`]: checked now, and again with the final label;
//! - a read for which the label as it stands is enough, [`Pc::now`], with the reason in [`Why`];
//! - a statement's own program counter, [`Checker::statement_pc`]: no lambda body holds one.

use std::borrow::Cow;
use std::collections::BTreeSet;

use una_diag::Code;
use una_project::Edition;
use una_syntax::Span;

use super::authority::Pass;
use super::check::{Checker, Ctx};
use super::effects::OfRaise;
use super::flow::{Carrier, article};
use super::label::Label;
use super::ty::Ty;

/// The program counter label at a place, and the condition that raised it last.
#[derive(Clone, Debug)]
pub(crate) struct Pc {
    label: Label,
    from: Option<Span>,
    /// Whether `from` is a condition inside the body `body`, not one around it.
    inside: bool,
    /// The innermost lambda body here whose program counter can still rise, by its index in
    /// `Checker::open_bodies`.
    body: Option<usize>,
}

/// Why the label of a program counter as it stands is enough for a read of it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Why {
    /// An effect. The lambda whose body performs it is checked again with the final label
    /// ([`Checker::settle_raises`]).
    Effect,
    /// The label of a call's failure. The call itself is held to a `public` program counter by
    /// [`PcRule::Fails`].
    Failure,
    /// The file state: code in a lambda counts at the highest program counter there is
    /// ([`super::env::Entry::Lambda`]).
    Entry,
    /// A source of a timing label, joined with the final label by
    /// [`Checker::settle_sources`].
    Timing,
    /// A mark or a record that refuses nothing where it is made, kept by
    /// [`Checker::keep_mark`] and made again with the final label.
    Mark,
    /// A statement, which no lambda body holds.
    Statement,
}

/// A rule that refuses what stands under a program counter above its bound (U4002).
#[derive(Clone, Debug)]
pub(crate) enum PcRule<'r> {
    /// A call of the policy `callee`, which lowers data to `to` (`spec/07 §5` rule 2).
    Release { callee: Cow<'r, str>, to: Label },
    /// A call of `callee`, which can fail, or its installation as a handler (`spec/07 §3` rule
    /// 4).
    Fails {
        callee: Cow<'r, str>,
        installed: bool,
    },
    /// A failure raised here (`spec/07 §3` rule 3). `call` is the call whose value it tests.
    Fail {
        what: Cow<'r, str>,
        call: Option<Span>,
    },
    /// The parameter `name`, named by an `of` clause, run or passed on (ADR 0062 E4).
    Param { name: Cow<'r, str> },
}

impl PcRule<'_> {
    /// Whether the rule allows the program counter `label`.
    fn allows(&self, label: &Label) -> bool {
        match self {
            Self::Release { to, .. } => label.flows_to(to),
            Self::Fails { .. } | Self::Fail { .. } | Self::Param { .. } => label.is_public(),
        }
    }

    fn into_owned(self) -> PcRule<'static> {
        fn own(text: Cow<'_, str>) -> Cow<'static, str> {
            Cow::Owned(text.into_owned())
        }
        match self {
            Self::Release { callee, to } => PcRule::Release {
                callee: own(callee),
                to,
            },
            Self::Fails { callee, installed } => PcRule::Fails {
                callee: own(callee),
                installed,
            },
            Self::Fail { what, call } => PcRule::Fail {
                what: own(what),
                call,
            },
            Self::Param { name } => PcRule::Param { name: own(name) },
        }
    }
}

/// A lambda body whose program counter can still rise.
#[derive(Clone, Debug)]
pub(crate) struct OpenBody {
    /// The lambda.
    span: Span,
    /// The program counter where the lambda is written.
    outside: Pc,
    /// What raises it for the body.
    source: OfRaise,
    /// The type of the body, when the callee stops by it, as `first_where` does.
    result: Option<Ty>,
}

/// A rule that held in an open body, checked again once the declaration ends.
#[derive(Clone, Debug)]
pub(crate) struct KeptRule {
    span: Span,
    rule: PcRule<'static>,
    pc: Pc,
}

/// A mark made under a program counter, made again once the declaration ends when the body it
/// stands in is raised above `public` by then. Marks are only added.
#[derive(Clone, Debug)]
pub(crate) enum PcMark {
    /// The construct at the span is `quiet` ([`Checker::quiet_site`]).
    Site(Span),
    /// The call at the span, of this function, is `quiet` if it can reach an event
    /// ([`Checker::quiet_call_site`]).
    Call(Span, usize),
    /// The operation at the span is `quiet` ([`Checker::quiet_op_site`]).
    Op(Span),
    /// The call at the span enters a raised frame ([`Checker::depth_mark`]).
    Depth(Span),
    /// A check point ([`Checker::switch_site`]), with its label as checked, and its index in the
    /// findings when it is recorded there already.
    Switch(Box<super::switch::SwitchSite>, Option<usize>),
    /// The call of a generic function at this index of `Checker::unsettled_gives`.
    Give(usize),
}

/// A program counter with the declaration's final labels.
struct FinalPc {
    label: Label,
    from: Option<Span>,
    /// Whether a lambda around it is refused already.
    refused: bool,
}

impl Pc {
    /// The program counter that every body starts at (ADR 0031 rule 4).
    pub(crate) fn public() -> Self {
        Self {
            label: Label::public(),
            from: None,
            inside: false,
            body: None,
        }
    }

    /// This program counter raised by `label`, which the condition at `from` decides.
    pub(crate) fn raised(&self, label: &Label, from: Option<Span>) -> Self {
        Self {
            label: self.label.join(label),
            from: from.or(self.from),
            inside: self.inside || from.is_some(),
            body: self.body,
        }
    }

    /// The label as it stands, which a later argument may still raise: `_why` says why that is
    /// enough. A check that refuses is a [`PcRule`] instead.
    pub(crate) fn now(&self, _why: Why) -> &Label {
        &self.label
    }

    /// The condition that raised it last.
    pub(crate) fn from(&self) -> Option<Span> {
        self.from
    }

    /// This program counter with the final label of each open body, `finals`, by index. O(1)
    /// label joins. A body that is not there counts as `top`.
    fn settled(&self, finals: &[FinalPc], top: &Label) -> FinalPc {
        let Some(body) = self.body else {
            return FinalPc {
                label: self.label.clone(),
                from: self.from,
                refused: false,
            };
        };
        let Some(body) = finals.get(body) else {
            return FinalPc {
                label: top.clone(),
                from: self.from,
                refused: false,
            };
        };
        FinalPc {
            label: self.label.join(&body.label),
            from: if self.inside { self.from } else { body.from },
            refused: body.refused,
        }
    }
}

impl Checker<'_, '_, '_> {
    /// Whether the rules that held in a lambda body are checked again with its final program
    /// counter in the edition of the code. Edition `0.1` has no `of` clause, so no lambda body
    /// there starts above `public` (ADR 0031 rule 4) and nothing is ever kept.
    fn keeps_pc_rules(&self) -> bool {
        self.edition() >= Edition::V0_2
    }

    /// The program counter of a statement or a loop, whose conditions are checked in full before
    /// it. The body of a lambda is one expression, so it holds none; that is confirmed once the
    /// declaration ends ([`Self::settle_pc_rules`]).
    pub(crate) fn statement_pc(&mut self) -> Label {
        self.statement_in_body |= self.ctx.pc.body.is_some();
        self.ctx.pc.now(Why::Statement).clone()
    }

    /// Raises the program counter of `ctx`, the context of the body of the lambda at `span`, by
    /// `raise`, resolved from `source`. When that can still change, or `by_result` says that the
    /// lambda's own result raises it too, the body is open, and this returns its index.
    #[inline(never)]
    pub(crate) fn open_body(
        &mut self,
        ctx: &mut Ctx,
        span: Span,
        raise: &Label,
        source: &OfRaise,
        by_result: bool,
    ) -> Option<usize> {
        let outside = self.ctx.pc.clone();
        ctx.pc = if raise.is_public() {
            outside.clone()
        } else {
            outside.raised(raise, Some(span))
        };
        if self.pass != Pass::Check
            || !ctx.labels
            || !(by_result || source.varies())
            || !self.keeps_pc_rules()
        {
            return None;
        }
        let index = self.open_bodies.len();
        self.open_bodies.push(OpenBody {
            span,
            outside,
            source: source.clone(),
            result: None,
        });
        ctx.pc.body = Some(index);
        ctx.pc.inside = false;
        Some(index)
    }

    /// Records that the callee stops by the result of the body `index`, of type `result`.
    pub(crate) fn body_result(&mut self, index: usize, result: &Ty) {
        if let Some(body) = self.open_bodies.get_mut(index) {
            body.result = Some(result.clone());
        }
    }

    /// Checks `rule` at `span` under the program counter joined with `value`, the label of a
    /// value that the construct also depends on, at `value_at`: U4002 when it is above the
    /// rule's bound. In an open body a rule that holds is kept, for [`Self::settle_pc_rules`].
    /// Returns whether it holds. O(1) label joins.
    pub(crate) fn pc_rule(
        &mut self,
        span: Span,
        rule: PcRule<'_>,
        value: &Label,
        value_at: Option<Span>,
    ) -> bool {
        let label = self.ctx.pc.label.join(value);
        if !rule.allows(&label) {
            let value_at = value_at.filter(|_| !value.is_public());
            let from = self.ctx.pc.from.or(value_at);
            self.refuse_pc(span, &rule, &label, from);
            return false;
        }
        if self.ctx.pc.body.is_some() {
            let pc = Pc {
                label,
                ..self.ctx.pc.clone()
            };
            self.kept_rules.push(KeptRule {
                span,
                rule: rule.into_owned(),
                pc,
            });
        }
        true
    }

    /// Whether the program counter here can still rise, so that a mark is kept.
    pub(crate) fn pc_is_open(&self) -> bool {
        self.ctx.pc.body.is_some()
    }

    /// Keeps `mark` for [`Self::settle_marks`], in an open body.
    pub(crate) fn keep_mark(&mut self, mark: PcMark) {
        if let Some(body) = self.ctx.pc.body {
            self.kept_marks.push((mark, body));
        }
    }

    /// Makes each mark kept by [`Self::keep_mark`] whose body ends above `public`, as when the
    /// label is known first. Runs before [`Self::settle_gives`], which reads the calls it
    /// raises. O(B × S + M log M) for `M` marks in `B` open bodies with types of size `S`.
    pub(crate) fn settle_marks(&mut self) {
        let kept = std::mem::take(&mut self.kept_marks);
        if kept.is_empty() {
            return;
        }
        let finals = self.final_pcs(&self.open_bodies, &BTreeSet::new());
        let top = self.top();
        for (mark, body) in kept {
            let label = finals.get(body).map_or(&top, |body| &body.label);
            if label.is_public() {
                continue;
            }
            match mark {
                PcMark::Site(span) => {
                    self.findings.quiet.insert(span);
                    self.findings.hushed.insert(span);
                }
                PcMark::Call(span, callee) => {
                    self.findings.timing_calls.remove(&span);
                    self.findings.quiet_calls.insert(span, callee);
                }
                PcMark::Op(span) => {
                    self.findings.timing_ops.remove(&span);
                    self.findings.quiet_ops.insert(span);
                }
                PcMark::Depth(span) => {
                    self.findings.raised_calls.insert(span);
                }
                PcMark::Switch(mut site, at) => {
                    site.label = site.label.join(label);
                    if let Some(policy) = &mut site.policy {
                        policy.place = policy.place.join(label);
                    }
                    match at.and_then(|at| self.findings.switch_sites.get_mut(at)) {
                        Some(known) => *known = *site,
                        None => self.findings.switch_sites.push(*site),
                    }
                }
                PcMark::Give(at) => {
                    if let Some(give) = self.unsettled_gives.get_mut(at) {
                        give.base = give.base.take().map(|base| base.join(label));
                    }
                }
            }
        }
    }

    /// Keeps the event `event` of the timing frames, the program counter as a source of the label
    /// `τ` of a site here (ADR 0116 IF5), when the body can still rise.
    pub(crate) fn keep_source(&mut self, event: Option<(usize, usize)>) {
        if let Some(body) = self.ctx.pc.body
            && let Some((frame, index)) = event
        {
            self.kept_sources.push((frame, index, body));
        }
    }

    /// Joins the final program counter of its body into each source kept by
    /// [`Self::keep_source`], so that `τ` counts what every argument of the call decides. The
    /// labels `τ` are solved over the package after each probe, from what this leaves
    /// (`types::check_package`). Runs once the variables have their final labels. O(B × S + K)
    /// for `K` such sources in `B` open bodies with types of size `S`.
    pub(crate) fn settle_sources(&mut self) {
        let kept = std::mem::take(&mut self.kept_sources);
        if kept.is_empty() {
            return;
        }
        let finals = self.final_pcs(&self.open_bodies, &BTreeSet::new());
        let top = self.top();
        for (frame, index, body) in kept {
            let label = finals.get(body).map_or(&top, |body| &body.label);
            self.findings.frames.raise_source(frame, index, label);
        }
    }

    /// The program counter of each of `bodies` with the final labels of the declaration's
    /// variables, `refused` being the places that have an error already. An outer body comes
    /// before those in it, so each takes one step, however deep it is: O(B × S + B log D) for
    /// `B` bodies with types of size `S` and `D` such places.
    fn final_pcs(
        &self,
        bodies: &[OpenBody],
        refused: &BTreeSet<una_diag::Location>,
    ) -> Vec<FinalPc> {
        let top = self.top();
        let mut finals: Vec<FinalPc> = Vec::with_capacity(bodies.len());
        for body in bodies {
            let mut own = self.of_raise(&body.source);
            if let Some(result) = &body.result {
                own = own.join(&self.top_of(result));
            }
            let outside = body.outside.settled(&finals, &top);
            finals.push(FinalPc {
                label: outside.label.join(&own),
                from: if own.is_public() {
                    outside.from
                } else {
                    Some(body.span)
                },
                refused: outside.refused || refused.contains(&self.report.location(body.span)),
            });
        }
        finals
    }

    /// Checks each rule kept in an open body again, with the final labels of the declaration's
    /// variables (`spec/07 §7` rule 9): the body runs under what every argument of the call
    /// decides, wherever it is written. It is held to the rule's own bound, so a rise that stays
    /// below it refuses nothing. A place that has an error of a program counter keeps that one,
    /// and so does every rule of a lambda refused as a whole. Runs after
    /// [`Self::settle_raises`], once for each check of a declaration, whose checker holds the
    /// rules. O(B × S + K + (B + K + D) log D) for `B` open bodies with types of size `S`, `K` kept
    /// rules and `D` diagnostics of the declaration.
    pub(crate) fn settle_pc_rules(&mut self) {
        let bodies = std::mem::take(&mut self.open_bodies);
        let kept = std::mem::take(&mut self.kept_rules);
        if !kept.is_empty() {
            let top = self.top();
            let refused: BTreeSet<una_diag::Location> = self
                .report
                .diagnostics
                .get(self.started..)
                .unwrap_or_default()
                .iter()
                .filter(|d| d.code == Code::U4002 || d.code == Code::U4003)
                .map(|d| d.primary.clone())
                .collect();
            let finals = self.final_pcs(&bodies, &refused);
            // A call of a policy that can fail answers to two rules at one place, each with its
            // own error, as when the label is known first.
            let mut said: BTreeSet<(Span, bool)> = BTreeSet::new();
            for KeptRule { span, rule, pc } in kept {
                let pc = pc.settled(&finals, &top);
                if pc.refused
                    || rule.allows(&pc.label)
                    || refused.contains(&self.report.location(span))
                {
                    continue;
                }
                if said.insert((span, matches!(rule, PcRule::Release { .. }))) {
                    self.refuse_pc(span, &rule, &pc.label, pc.from);
                }
            }
        }
        if self.statement_in_body
            && self.report.count() == self.started
            && let Some(span) = self.decl_span
        {
            self.report.error(
                Code::U8001,
                span,
                "internal error: a statement of this declaration was checked in the body of a lambda, whose program counter was not final (`spec/07 §7` rule 9)",
            );
        }
    }

    /// U4002: `rule` does not allow the program counter `label` at `span`, which the condition
    /// at `from` raised.
    #[inline(never)]
    fn refuse_pc(&mut self, span: Span, rule: &PcRule<'_>, label: &Label, from: Option<Span>) {
        let a = article(&label.to_string());
        let public = Label::public();
        let (message, bound, related) = match rule {
            PcRule::Release { callee, to } => (
                format!(
                    "{callee} lowers data to `{to}`, and it is called under {a} `{label}` condition, which its result would reveal"
                ),
                to,
                "the labeled condition",
            ),
            PcRule::Fails { callee, installed } => {
                let action = if *installed { "installed" } else { "called" };
                (
                    format!(
                        "{callee} can fail, and it is {action} under {a} `{label}` condition, which would be revealed"
                    ),
                    &public,
                    "the labeled condition",
                )
            }
            PcRule::Fail { what, .. } => (
                format!(
                    "{what} depends on `{label}` data, so its failure would reveal it; return a labeled value instead of failing"
                ),
                &public,
                "the labeled condition",
            ),
            PcRule::Param { name } => (
                format!(
                    "`{name}` runs effects that this function cannot see, so it is called only under a `public` condition, and this one is `{label}`"
                ),
                &public,
                "the condition that raises it",
            ),
        };
        let mut diagnostic = self.report.make(Code::U4002, span, message);
        let is_fail = matches!(rule, PcRule::Fail { .. });
        if let Some(from) = from
            && !(is_fail && from == span)
        {
            diagnostic.related.push(self.report.related(from, related));
        }
        // ADR 0098: a policy call whose `via` would fail publicly but for a `Keys` handler
        // named elsewhere says where, so the reason is not hidden.
        if let PcRule::Fail {
            call: Some(call), ..
        } = rule
            && let Some((at, note)) = self.via_notes.get(call)
        {
            diagnostic
                .related
                .push(self.report.related(*at, note.clone()));
        }
        self.name_answer(&mut diagnostic, Carrier::Condition, label, bound);
        self.report.push(diagnostic);
    }
}
