//! The exact repair of U3013 (#2644): bind a nested call with `const` first.
//!
//! U3013 stays an error in every edition, with its code, message and location (Owner decision
//! of 2026-12-04 on the form-only rules audit, #2567). Its first repair gains an edit only where
//! the edit keeps what the program does, in the style of ADR 0096 rule 2: the edit inserts
//! `const <name> = <call>` (`let` up to edition 0.4) on a line of its own before the statement,
//! at the statement's indentation, and writes `<name>` in place of the call. Elsewhere the
//! diagnostic stays as it was, with its advice in the message and no repair.
//!
//! The edit is offered only when every condition holds:
//!
//! 1. The call cannot fail, so it needs no handling clause, whose choice is the author's.
//! 2. It runs every time the statement does, and outside a lambda: not in an operand of `and`,
//!    `or` or `implies` after the first, a branch of `if` or a `when` arm on one line, a
//!    handling clause, a `together` branch or a lambda ([`Checker::position_site`] notes it).
//! 3. The statement is a plain statement, a `const`, a `var` or a block's final line, with no
//!    `with` clause and no `within`: those would change the capabilities or the deadline the
//!    call runs under.
//! 4. Every U3013 of the statement meets 1 to 3, no two of the calls nest, no call is directly
//!    the operand of `attempt`, and nothing that the statement evaluates before the last of
//!    them, apart from the calls and their own arguments, can have an effect, fail or fault:
//!    only literals, text without interpolation, names, record fields, `not`, `and`, `or`,
//!    `implies`, `is` of a variant and `in` built from these. A comparison can abort on the
//!    memory budget (U6003, `spec/11 §7`), and so can interpolation, so neither may come
//!    before a call; in a text, only literal text comes before the interpolation that holds
//!    the calls. The calls then run first, in evaluation order
//!    (`spec/11 §3`, left to right), and nothing they move ahead of can be told apart from
//!    its old place.
//! 5. A generic callee whose type arguments the statement's context could decide is left
//!    alone, since a `const` of its own would infer them without that context.
//! 6. The name is the callee's, or the first of `name2`, `name3`, ... that ADR 0096 rule 3a
//!    allows ([`una_syntax::local_words`]) and that no other statement of the file is given,
//!    so that `una fix`, which applies the edits of one file in one round, never binds one
//!    name twice.
//!
//! Each U3013 of the statement carries the same edit, which `una fix` merges (ADR 0084 rule 3).
//! The edit has `escape_cost` 0 and widens nothing. Cost: O(s) in the statement's expression
//! and its calls, plus O(n log w) once per file for the names of rule 3a.

use std::collections::{BTreeMap, BTreeSet};

use una_diag::{Code, Location, Repair};
use una_project::Edition;
use una_syntax::Span;
use una_syntax::ast::{BinaryOp, Expr, ExprKind, Handled, IsTarget, Literal, TextPart, UnaryOp};

use super::check::Checker;
use super::records::Res;

/// The nested calls that U3013 reports in the statement being checked.
#[derive(Debug, Default)]
pub(crate) struct Hoist {
    /// Calls that stand where a `const` before the statement keeps their meaning.
    safe: BTreeSet<Span>,
    /// Calls that do not, whichever check of the same span noted them: one such note wins.
    unsafe_spans: BTreeSet<Span>,
}

impl Hoist {
    /// Notes a nested call that U3013 reports at `span`.
    pub(crate) fn note(&mut self, span: Span, safe: bool) {
        if safe {
            self.safe.insert(span);
        } else {
            self.unsafe_spans.insert(span);
        }
    }

    fn hoistable(&self, span: Span) -> bool {
        self.safe.contains(&span) && !self.unsafe_spans.contains(&span)
    }
}

/// The state saved when a statement starts: the outer statement's notes and the number of
/// diagnostics reported so far.
pub(crate) struct HoistMark {
    outer: Hoist,
    mark: usize,
}

impl Checker<'_, '_, '_> {
    /// Starts collecting the U3013 calls of a statement.
    pub(crate) fn hoist_open(&mut self) -> HoistMark {
        HoistMark {
            outer: std::mem::take(&mut self.hoist),
            mark: self.report.count(),
        }
    }

    /// Ends the statement whose text starts at byte `start`, with `handled` its line
    /// expression when it has one: adds the edit to each U3013 of it when every condition of
    /// the module holds.
    pub(crate) fn hoist_close(
        &mut self,
        saved: HoistMark,
        start: usize,
        handled: Option<&Handled>,
    ) {
        let hoist = std::mem::replace(&mut self.hoist, saved.outer);
        let Some(handled) = handled else {
            return;
        };
        if !self.authority() {
            return;
        }
        if let Some((spans, repair)) = self.hoist_repair(&hoist, saved.mark, start, handled) {
            for span in spans {
                self.report
                    .repair_since(saved.mark, Code::U3013, span, repair.clone());
            }
        }
    }

    fn hoist_repair(
        &mut self,
        hoist: &Hoist,
        mark: usize,
        start: usize,
        handled: &Handled,
    ) -> Option<(Vec<Span>, Repair)> {
        // Rule 3: a `with` or a `within` decides what the call runs under.
        if !handled.with.is_empty() || handled.within.is_some() {
            return None;
        }
        let reported: Vec<Location> = self
            .report
            .since(mark)
            .iter()
            .filter(|d| d.code == Code::U3013)
            .map(|d| d.primary.clone())
            .collect();
        if reported.is_empty() {
            return None;
        }
        let expr_span = handled.expr.span;
        let inside = |span: &Span| {
            span.file == expr_span.file
                && expr_span.start <= span.start
                && span.end <= expr_span.end
        };
        let notes: Vec<(Span, Location)> = hoist
            .safe
            .iter()
            .chain(hoist.unsafe_spans.iter())
            .map(|span| (*span, self.report.location(*span)))
            .collect();
        // Rule 4: every U3013 of the statement is a call that may move.
        let mut candidates: Vec<Span> = Vec::new();
        for location in &reported {
            let (span, _) = notes.iter().find(|(_, at)| at == location)?;
            if !inside(span) || !hoist.hoistable(*span) {
                return None;
            }
            if !candidates.contains(span) {
                candidates.push(*span);
            }
        }
        // Rule 5: no type argument left to the context.
        for span in &candidates {
            if let Some(Res::Function { type_args, .. }) = self.records.res.get(span)
                && !type_args.is_empty()
            {
                return None;
            }
        }
        candidates.sort();
        let mut walk = Walk {
            candidates: &candidates,
            res: &self.records.res,
            order: Vec::new(),
        };
        if !walk.visit(&handled.expr) || walk.order.len() != candidates.len() {
            return None;
        }
        let order = walk.order;
        // The statement starts its line, after its indentation.
        let file = expr_span.file;
        let text = self.report.file_text(file);
        let line_start = text.get(..start)?.rfind('\n').map_or(0, |at| at + 1);
        let indent = text.get(line_start..start)?;
        if !indent.chars().all(|c| c == ' ') {
            return None;
        }
        // Rule 6: the names, in evaluation order.
        let mut bases: Vec<String> = Vec::new();
        for call in &order {
            let base = self.callee_word(call)?;
            if !base.starts_with(|c: char| c.is_ascii_lowercase())
                || base.contains("__")
                || base.ends_with('_')
            {
                return None;
            }
            bases.push(base);
        }
        let names = self.report.hoist_names(file, start, &bases)?;
        let word = if self.edition() >= Edition::V0_5 {
            "const"
        } else {
            "let"
        };
        let mut replacement = String::new();
        for (call, name) in order.iter().zip(&names) {
            let call_text = self.report.text(call.span);
            if call_text.is_empty() || call_text.contains('\n') {
                return None;
            }
            replacement.push_str(&format!("{word} {name} = {call_text}\n{indent}"));
        }
        let mut by_start: Vec<(Span, &String)> = order
            .iter()
            .map(|call| call.span)
            .zip(names.iter())
            .collect();
        by_start.sort();
        let mut at = start;
        for (span, name) in &by_start {
            replacement.push_str(text.get(at..span.start)?);
            replacement.push_str(name);
            at = span.end;
        }
        let description = match names.as_slice() {
            [name] => format!(
                "bind the call's result with `{word}` first, on a line of its own before the statement, as `{word} {name} = ...`, and use `{name}` in its place"
            ),
            _ => format!(
                "bind each call's result with `{word}` first, one line each before the statement in the order they run, as `{word} {} = ...`, and use the names in their places",
                names.first().map_or("", String::as_str)
            ),
        };
        let repair = self
            .report
            .edit(description, Span::new(file, start, at), replacement);
        Some((candidates, repair))
    }

    /// The word a hoisted call's name derives from: the function, method or operation called.
    fn callee_word(&self, call: &Expr) -> Option<String> {
        let ident = match &call.kind {
            ExprKind::Call { callee, .. } => match &callee.kind {
                ExprKind::Name(ident) | ExprKind::Field { name: ident, .. } => ident,
                _ => return None,
            },
            ExprKind::MethodCall { name, .. } | ExprKind::Field { name, .. } => name,
            ExprKind::CapOp { op, .. } => op,
            _ => return None,
        };
        Some(self.name(ident).to_owned())
    }
}

/// The walk of rule 4, in evaluation order (`spec/11 §3`): it finds the calls in the order
/// they run, and fails when something with a possible effect, failure or fault runs before
/// the last of them, outside their own arguments.
struct Walk<'w, 'e> {
    /// The calls to hoist, by span.
    candidates: &'w [Span],
    /// What the checker resolved, to tell a record field from a call written `e.f`.
    res: &'w BTreeMap<Span, Res>,
    /// The calls found, in evaluation order.
    order: Vec<&'e Expr>,
}

impl<'e> Walk<'_, 'e> {
    /// Whether a call is still to come.
    fn remaining(&self) -> bool {
        self.order.len() < self.candidates.len()
    }

    /// Whether `span` holds a call to hoist, or is one.
    fn holds(&self, span: Span) -> bool {
        self.candidates
            .iter()
            .any(|c| c.file == span.file && span.start <= c.start && c.end <= span.end)
    }

    /// Visits `expr`; false when the edit would not be exact.
    fn visit(&mut self, expr: &'e Expr) -> bool {
        if self.candidates.contains(&expr.span) {
            // No two calls nest: the inner one would run inside the outer one's `const`.
            let nested = self
                .candidates
                .iter()
                .any(|c| *c != expr.span && expr.span.start <= c.start && c.end <= expr.span.end);
            if nested {
                return false;
            }
            self.order.push(expr);
            return true;
        }
        if !self.remaining() {
            return true;
        }
        if !self.holds(expr.span) {
            // Runs before a call still to come, so it moves after it.
            return self.inert(expr);
        }
        match &expr.kind {
            ExprKind::Paren(inner) => self.visit(inner),
            ExprKind::Binary { op, left, right } => {
                self.visit(left) && self.visit(right) && (!self.remaining() || inert_op(*op))
            }
            ExprKind::Unary { op, operand } => {
                self.visit(operand) && (!self.remaining() || *op == UnaryOp::Not)
            }
            ExprKind::Field { target, .. } => {
                self.visit(target) && (!self.remaining() || self.plain_field(expr.span))
            }
            ExprKind::Is { value, target } => {
                self.visit(value) && (!self.remaining() || matches!(target, IsTarget::Variant(_)))
            }
            ExprKind::In { value, .. } => self.visit(value),
            ExprKind::List(items) => items.iter().all(|item| self.visit(item)),
            // Interpolation converts each value as it comes and reserves memory as the text
            // grows (`spec/11 §7`, U6003): only literal text, short of the 64 KiB at which a
            // growth reserves, may come before the interpolation that holds the calls, and no
            // call may come after it.
            ExprKind::Literal(Literal::Text(lit)) => {
                let mut before = 0usize;
                for part in &lit.parts {
                    if !self.remaining() {
                        break;
                    }
                    match part {
                        TextPart::Text(text) => before += text.len(),
                        TextPart::Interpolation(inner) => {
                            if before >= TEXT_RESERVE
                                || !self.holds(inner.span)
                                || !self.visit(inner)
                                || self.remaining()
                            {
                                return false;
                            }
                        }
                    }
                }
                !self.remaining()
            }
            // A call that is not hoisted runs after its arguments: only after the last call.
            ExprKind::Call { callee, args } => {
                self.visit(callee)
                    && args.iter().all(|arg| self.visit(&arg.value))
                    && !self.remaining()
            }
            ExprKind::MethodCall { target, args, .. } => {
                self.visit(target)
                    && args.iter().all(|arg| self.visit(&arg.value))
                    && !self.remaining()
            }
            ExprKind::CapOp { args, .. } => {
                args.iter().all(|arg| self.visit(&arg.value)) && !self.remaining()
            }
            // The condition runs first; a call in a branch never reaches here (rule 2).
            ExprKind::IfLine { condition, .. } => self.visit(condition) && !self.remaining(),
            ExprKind::Checked { value, .. } => self.visit(value) && !self.remaining(),
            // `attempt` of a bound name would attempt nothing; a call deeper inside cannot
            // fail, so moving it out of the `attempt` changes no failure it handles.
            ExprKind::Attempt {
                operand,
                within: None,
            } => {
                !self.candidates.contains(&operand.span) && self.visit(operand) && !self.remaining()
            }
            _ => false,
        }
    }

    /// Whether `expr` has no effect, cannot fail and cannot fault, so that running it after
    /// the calls cannot be told from running it before. A comparison is not: `==` and `!=`
    /// on values with parts check the memory budget and can abort with U6003, and the order
    /// operators are left out with them; nor is a text with an interpolation, which converts
    /// and reserves as it grows (`spec/11 §7`).
    fn inert(&self, expr: &Expr) -> bool {
        match &expr.kind {
            ExprKind::Literal(Literal::Text(lit)) => lit
                .parts
                .iter()
                .all(|part| matches!(part, TextPart::Text(_))),
            ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::UpperName(_) => true,
            ExprKind::Paren(inner) => self.inert(inner),
            ExprKind::Field { target, .. } => self.plain_field(expr.span) && self.inert(target),
            ExprKind::Unary {
                op: UnaryOp::Not,
                operand,
            } => self.inert(operand),
            ExprKind::Binary { op, left, right } => {
                inert_op(*op) && self.inert(left) && self.inert(right)
            }
            ExprKind::Is {
                value,
                target: IsTarget::Variant(_),
            }
            | ExprKind::In { value, .. } => self.inert(value),
            _ => false,
        }
    }

    /// Whether `e.f` at `span` reads a record field or a length, not a call of `f`.
    fn plain_field(&self, span: Span) -> bool {
        matches!(self.res.get(&span), Some(Res::Field { .. } | Res::Len))
    }
}

/// The operators that cannot fault on any operands: the logical ones, on `Bool`.
fn inert_op(op: BinaryOp) -> bool {
    matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Implies)
}

/// The size from which a text that interpolation builds reserves memory as it grows
/// (`spec/11 §7`, "Writing an integer").
const TEXT_RESERVE: usize = 64 * 1024;
