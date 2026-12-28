//! The residue label `L_res` (ADR 0116 P9), which every timing site of a package joins, and the
//! one way into it.
//!
//! What enters it comes from one function, for the call of it that ran, and reaches the sites of
//! every other, so its symbolic labels must leave their function first (`spec/27 §11` rule 4,
//! [`Outside`]). The fields are private to this module and [`Residue::add`] is the only code that
//! writes them, so no analysis can join a label that still names a type parameter as its own
//! function does.

use std::collections::BTreeMap;

use super::timing::{Caller, Outside, Timing};
use una_core::Label;

/// The residue label `L_res` of ADR 0116 P9, with each construct that raises it, as a message
/// names it. Until the reactor ends an interrupted request with its task (ADR 0117 step 6), a
/// request whose task is cancelled before its own time-out keeps its helper, its slots and the
/// cores its exchange spends until its next I/O step, beside whatever code runs later. So every
/// timing site of the package (C), and `L_lim` (P10), joins it. `L_srv` is joined in too
/// ([`super::timing::server_label`]).
#[derive(Clone, Debug)]
pub(crate) struct Residue {
    /// `L_res`: `public` when no construct can leave a request behind.
    label: Label,
    /// Each construct whose requests can be left behind, with its label, in source order.
    sources: Vec<(Label, String)>,
    /// The place of each source in `sources`, by how a message names it.
    index: BTreeMap<String, usize>,
}

impl Residue {
    /// No residue: a package with no `tasks` statement and no `first of` that reaches `Http`.
    pub(crate) fn none() -> Residue {
        Residue {
            label: Label::public(),
            sources: Vec::new(),
            index: BTreeMap::new(),
        }
    }

    /// Joins `label`, of code in the node `home`, as code outside that node reads it: a symbolic
    /// label of `home`'s type parameters gives way to what the package gives to them, and any
    /// other, as one of code whose node is not known (`None`), to `⊤`. A source named twice keeps
    /// the join of its labels. One whose label a `via` raises says so, with the policy.
    /// O(log n) for `n` sources, and one join.
    pub(crate) fn add(
        &mut self,
        outside: &Outside,
        home: Option<Caller>,
        label: &Label,
        source: String,
    ) {
        let source = match outside.why_raised(home, label) {
            Some(why) => format!("{source} ({why})"),
            None => source,
        };
        let label = outside.label(home, label);
        self.label = self.label.join(&label);
        match self.index.get(&source) {
            Some(&at) => {
                if let Some((joined, _)) = self.sources.get_mut(at) {
                    *joined = joined.join(&label);
                }
            }
            None => {
                self.index.insert(source.clone(), self.sources.len());
                self.sources.push((label, source));
            }
        }
    }

    /// `L_res`.
    pub(crate) fn label(&self) -> &Label {
        &self.label
    }

    /// The first source whose label does not flow to `bound`, for a message.
    pub(crate) fn culprit(&self, bound: &Label) -> Option<&(Label, String)> {
        self.sources
            .iter()
            .find(|(label, _)| !label.flows_to(bound))
    }

    /// `timing` with `L_res` joined in, each source after the site's own, so that a message
    /// names the site's own source first when it is above the bound (ADR 0116 C).
    pub(crate) fn join_into(&self, mut timing: Timing) -> Timing {
        if self.label.is_public() {
            return timing;
        }
        timing.label = timing.label.join(&self.label);
        timing.sources.extend(self.sources.iter().cloned());
        timing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use una_core::Level;

    fn at(level: Level) -> Label {
        Label {
            level,
            ..Label::public()
        }
    }

    /// What enters `L_res` has left its function: with what the package gives to the type
    /// parameters where the function is known, with `⊤` where it is not.
    #[test]
    fn a_symbolic_label_enters_only_as_code_outside_its_function_reads_it() {
        let outside = Outside::of_one(at(Level::Confidential), at(Level::Restricted));
        let own = Label::symbol("T*");
        let entered = |home: Option<Caller>, label: &Label| {
            let mut residue = Residue::none();
            residue.add(&outside, home, label, "a source".to_owned());
            assert_eq!(
                residue.culprit(&Label::public()).map(|s| &s.0),
                Some(residue.label())
            );
            residue.label().clone()
        };
        let function = Some(Caller::Function(0));
        assert_eq!(entered(function, &own), at(Level::Confidential));
        assert_eq!(
            entered(function, &own.join(&at(Level::Secret))),
            at(Level::Secret)
        );
        // A symbolic label that is not of the function, and one of code in no function.
        assert_eq!(
            entered(function, &Label::symbol("U*")),
            at(Level::Restricted)
        );
        assert_eq!(entered(None, &own), at(Level::Restricted));
        assert_eq!(entered(None, &at(Level::Internal)), at(Level::Internal));
    }
}
