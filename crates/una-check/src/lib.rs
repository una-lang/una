//! Resolution, types, effects, capabilities, labels, inference and elaboration to Core.
//!
//! M3 implements names (`names`), M4 types (`types`); later milestones add the other checks.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod names;
pub mod types;

pub use names::{
    Lock, LockClause, ModuleInput, PackageInput, Poison, RunInput, check_names,
    check_names_indexed, check_names_poisoned,
};
/// The names of `std.host` that only an import brings into scope, edition 0.4 (ADR 0123 rule
/// 0, `spec/31 §1`): the one list of them, which the standard library listing reads.
pub fn server_names() -> &'static [&'static str] {
    &names::prelude::SERVER_NAMES
}

pub use types::{
    Between, DriveUnits, HandlerHeader, Header, HeaderUse, INTERRUPTIBLE, Index, Interruptible,
    InterruptibleHome, PendingObligation, Rejected, StandardSource, TimingEdge, TimingGraph,
    TimingNode, TimingPlace, TimingSite, TimingTarget, TypeCheck, between_summaries,
    builtin_methods, check_types, check_types_while, check_types_with_rejected, importable_sources,
    numeric_methods, standard_source,
};

/// What an import of the standard module `path` reaches in `edition`, as the resolver reads it
/// (`spec/10 §11` rule 10): its exported names, none when `path` is not a standard module that
/// a package of `edition` can import. Read-only, for the completeness test of the cost table of
/// `spec/14 §5` (ADR 0132 rule 24).
pub fn std_module_names(path: &str, edition: una_project::Edition) -> &'static [&'static str] {
    names::prelude::exports(path, edition)
}

/// Every name of the prelude in a module of `edition`, as the resolver lists them (`spec/14
/// §1`): its functions, types, variants and capabilities. Read-only, for the clash checks
/// between editions (ADR 0121 rule 11), which take the difference of two editions from it.
pub fn prelude_names(edition: una_project::Edition) -> Vec<&'static str> {
    names::prelude_names(edition)
}
