//! What the arguments of the calls into boundaries being checked grant them (ADR 0093 rules 3, 5,
//! 8, 14 and 15).
//!
//! Calls into boundaries nest: an argument of one may hold another. What a lambda or a function
//! value runs is granted to every call into a boundary whose arguments contain it, each checked
//! against its own ceiling, not only to the innermost. So a grant is recorded once, with where
//! it is written ([`Extent`]), and each call reads, when its arguments end, every grant recorded
//! while they were checked that its extent reaches. No code outside this module sees one of the
//! open calls: a grant cannot be given to the last of them alone.
//!
//! A grant is recorded in O(1) and read once by each call that contains it: O(G x D) for G grants
//! and D nested calls into boundaries, where D is at most the parser's
//! [`una_syntax::MAX_NESTING`], so linear in the program.

use una_syntax::Span;

use super::crossing::{Node, Source};
use super::ty::CapId;

/// What the arguments of a call into a boundary grant it (rule 5): the capabilities their
/// functions and lambdas use, the nodes they may run, and a release written in a lambda among
/// them. An argument evaluated before the call runs outside the boundary: only what runs inside
/// a lambda, wherever the lambda is written among the arguments, and the named functions given
/// as arguments, are the boundary's to run. A lambda given to a call that the arguments make
/// before the crossing counts too: such a call may return it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Granting {
    pub(crate) uses: Vec<(CapId, Vec<String>)>,
    pub(crate) targets: Vec<Node>,
    pub(crate) release: Option<Span>,
    /// A function value given to the boundary whose code is not known here: a parameter, a
    /// local or a computed value (rule 8, fail closed).
    pub(crate) opaque: Option<Span>,
    /// A parameter that an `of` clause names given to the boundary: it runs the effects its
    /// caller chooses, which no ceiling bounds (rule 5, fail closed).
    pub(crate) opaque_uses: Option<(Span, String)>,
    /// A lambda or function value given to the boundary that runs on a binding the check does
    /// not follow to where it was captured: what it holds is not bounded (rule 5, fail closed).
    pub(crate) unseen: Option<(Span, String)>,
    /// What the bindings that the functions and lambdas among them run on lead to where they
    /// are written (rule 15).
    pub(crate) sources: Vec<Source>,
}

/// One grant, as [`Granting`] collects it.
#[derive(Clone, Debug)]
pub(crate) enum Grant {
    Use(CapId, Vec<String>),
    Target(Node),
    Release(Span),
    Opaque(Span),
    OpaqueUses(Span, String),
    Unseen(Span, String),
    Source(Source),
}

/// The calls that a grant reaches, by the lambda depth of their arguments: those of at least
/// `floor` and below `code`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extent {
    /// The lambda depth of the code that runs. A function value given as an argument at depth
    /// `d` runs, as a lambda written there does, at `d + 1`.
    code: usize,
    /// The least depth of a call that receives the grant: the depth where a captured value is
    /// bound, since a call around that place sees where the value comes from. The parameter of
    /// a lambda is bound at the depth where the lambda is written, so the call that the lambda
    /// is given to receives it too (fail closed).
    floor: usize,
}

impl Extent {
    /// What code at lambda depth `code` runs, for every call whose arguments contain it.
    pub(crate) fn code(code: usize) -> Self {
        Self { code, floor: 0 }
    }

    /// What code at lambda depth `code` takes from a place at depth `bound`, 0 outside every
    /// lambda.
    pub(crate) fn captured(code: usize, bound: usize) -> Self {
        Self { code, floor: bound }
    }

    fn reaches(self, depth: usize) -> bool {
        self.floor <= depth && depth < self.code
    }
}

/// A call into a boundary, or an installation of a handler, whose arguments are being checked.
#[derive(Clone, Copy, Debug)]
struct Open {
    call: Span,
    /// The lambda depth of the call's arguments.
    depth: usize,
    /// The first grant recorded while its arguments are checked.
    first: usize,
}

/// The calls into boundaries whose arguments are being checked, and what was granted since the
/// outermost was opened.
#[derive(Debug, Default)]
pub(crate) struct Grants {
    /// Outermost first, so the depths never decrease.
    open: Vec<Open>,
    log: Vec<(Extent, Grant)>,
}

impl Grants {
    /// The arguments of `call` are checked from here, at lambda depth `depth`.
    pub(crate) fn open(&mut self, call: Span, depth: usize) {
        self.open.push(Open {
            call,
            depth,
            first: self.log.len(),
        });
    }

    /// Whether the arguments being checked at lambda depth `depth` are those of `call` itself,
    /// rather than of a call among them. It says whose arguments they are, never who receives
    /// a grant.
    pub(crate) fn arguments_of(&self, call: Span, depth: usize) -> bool {
        self.open
            .last()
            .is_some_and(|open| open.call == call && open.depth == depth)
    }

    /// Whether an open call contains code at lambda depth `code`: the outermost does whenever
    /// one does.
    pub(crate) fn reach(&self, code: usize) -> bool {
        self.open.first().is_some_and(|open| open.depth < code)
    }

    /// Records `grant` for every open call that `extent` reaches.
    pub(crate) fn record(&mut self, extent: Extent, grant: Grant) {
        if self.reach(extent.code) {
            self.log.push((extent, grant));
        }
    }

    /// The arguments of the call opened last end here: what they grant it. The grants stay
    /// recorded for the calls around it.
    pub(crate) fn close(&mut self) -> Granting {
        let mut granting = Granting::default();
        let Some(closed) = self.open.pop() else {
            return granting;
        };
        for (extent, grant) in self.log.get(closed.first..).unwrap_or_default() {
            una_core::label_counters::pass_step();
            if extent.reaches(closed.depth) {
                granting.add(grant.clone());
            }
        }
        if self.open.is_empty() {
            self.log.clear();
        }
        granting
    }
}

impl Granting {
    /// Adds `grant`; the first release and the first value of each unknown kind are kept.
    fn add(&mut self, grant: Grant) {
        match grant {
            Grant::Use(capability, ops) => self.uses.push((capability, ops)),
            Grant::Target(node) => self.targets.push(node),
            Grant::Source(source) => self.sources.push(source),
            Grant::Release(span) => {
                self.release.get_or_insert(span);
            }
            Grant::Opaque(span) => {
                self.opaque.get_or_insert(span);
            }
            Grant::OpaqueUses(span, name) => {
                self.opaque_uses.get_or_insert((span, name));
            }
            Grant::Unseen(span, name) => {
                self.unseen.get_or_insert((span, name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: usize) -> Span {
        let mut db = una_syntax::SourceDb::new();
        let file = db.add("t.una", b"");
        Span {
            file,
            start,
            end: start + 1,
        }
    }

    fn targets(granting: &Granting) -> Vec<Node> {
        granting.targets.clone()
    }

    #[test]
    fn every_call_that_contains_the_code_receives_the_grant() {
        let mut grants = Grants::default();
        grants.open(at(1), 0);
        grants.open(at(2), 1);
        // In the outer call's lambda, among the inner call's own arguments.
        grants.record(Extent::code(1), Grant::Target(Node::Function(1)));
        // In a lambda among the inner call's arguments.
        grants.record(Extent::code(2), Grant::Target(Node::Function(2)));
        assert_eq!(targets(&grants.close()), [Node::Function(2)]);
        // In the outer call's lambda, after the inner call.
        grants.record(Extent::code(1), Grant::Target(Node::Function(3)));
        assert_eq!(
            targets(&grants.close()),
            [Node::Function(1), Node::Function(2), Node::Function(3)]
        );
    }

    #[test]
    fn a_captured_value_reaches_only_the_calls_from_where_it_is_bound() {
        let mut grants = Grants::default();
        grants.open(at(1), 0);
        grants.open(at(2), 1);
        grants.record(Extent::captured(2, 1), Grant::Opaque(at(7)));
        grants.record(Extent::captured(1, 0), Grant::Opaque(at(8)));
        assert_eq!(grants.close().opaque, Some(at(7)));
        assert_eq!(grants.close().opaque, Some(at(8)));
    }

    #[test]
    fn an_argument_evaluated_before_the_call_grants_nothing() {
        let mut grants = Grants::default();
        grants.record(Extent::code(1), Grant::Release(at(3)));
        grants.open(at(1), 0);
        grants.record(Extent::code(0), Grant::Release(at(4)));
        assert_eq!(grants.close().release, None);
        // Nothing is left for the next call.
        grants.open(at(2), 0);
        assert_eq!(grants.close().release, None);
    }
}
