//! `una diff` (`spec/33`, ADR 0128): what changed, between a baseline and a package, in what a
//! reader can trust.
//!
//! - [`document`]: `una.guarantee-snapshot/1`, the facts and contracts of a package, and its
//!   strict reader;
//! - [`gather`]: the snapshot of a checked package;
//! - [`canonical`]: the RFC 8785 text of a value, and the change ids over it;
//! - [`compare`]: the comparison of two snapshots, which reads nothing else;
//! - [`labels`]: the labels of a definition, by position, for that comparison;
//! - [`output`]: `una.guarantee-diff/1` and the human report;
//! - [`command`]: `una diff` and `una diff snapshot`.
//!
//! The symbols, their fingerprints, their matching and the snapshot's header are those of
//! [`crate::snapshot`], which Una Quality shares (ADR 0128 rule 29).

pub(crate) mod canonical;
pub(crate) mod command;
pub(crate) mod compare;
pub(crate) mod document;
pub(crate) mod gather;
pub(crate) mod labels;
pub(crate) mod output;

#[cfg(test)]
thread_local! {
    /// The work done on this thread: entries met, set members looked up and bytes written or
    /// read. The scaling tests compare it, whatever the machine's speed.
    pub(crate) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts `count` units of work, in the tests.
pub(crate) fn step(count: usize) {
    #[cfg(test)]
    STEPS.with(|steps| steps.set(steps.get() + count));
    #[cfg(not(test))]
    let _ = count;
}
