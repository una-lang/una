//! Verification (`spec/12`): obligation generation over Core IR, the SMT-LIB encoding, the
//! solver driver, the proof cache, counterexamples and the diagnostics U5001 and U5002.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod cache;
mod frame;
mod generate;
mod kept;
mod report;
mod run;
mod scopes;
mod smt;
mod solver;
mod written;

pub use cache::{KEY_DOMAIN, ProofCache};
pub use generate::{
    Effect, EffectAt, Generated, Obligation, Site, SourceLayout, Within, generated,
    generated_while, obligations, obligations_while, trivial_ensures, unwrap_layout,
};
pub use report::diagnostics;
pub use run::{Lock, Outcome, Problem, Settings, queries, verify};
pub use solver::{Ended, Raw, Solver};
