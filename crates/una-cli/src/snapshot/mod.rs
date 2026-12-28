//! The foundation the guarantee diff (ADR 0128) and Una Quality (ADR 0127) share, built first
//! (ADR 0128 rule 29, amendment of 2026-12-03, #2569): symbol identity (`spec/32 §3` rule 4)
//! and the snapshot header (`spec/32 §17.2`).
//!
//! `una diff` (#1316) and `una quality snapshot` (#1406) use these pieces unchanged and add only
//! what is their own. The matching and the header take the fingerprints they are given;
//! [`fingerprint`] computes them from a module's Core IR, and [`collect()`] makes the header of a
//! checked package.

pub mod collect;
pub mod fingerprint;
pub mod header;
pub mod identity;

pub use collect::{CollectError, Collected, collect, this_tool};
pub(crate) use collect::{collect_analyzed, read_as_written};
pub use fingerprint::{FingerprintError, RUN_CAP, module_symbols};

pub(crate) use header::is_date;
pub use header::{
    Document, Header, HeaderError, NoOwnKeys, OwnKeys, PackageId, Schema, SymbolEntry, Tool,
    source_digest,
};
pub use identity::{
    Fingerprint, IdentityError, Match, MatchKind, Side, Symbol, SymbolKind, match_symbols,
};
