//! The foundation the guarantee diff (ADR 0128) and Una Quality (ADR 0127) share, built first
//! (ADR 0128 rule 29, amendment of 2026-12-03, #2569): symbol identity (`spec/32 §3` rule 4)
//! and the snapshot header (`spec/32 §17.2`).
//!
//! `una diff` (#1316) and `una quality snapshot` (#1406) use these pieces unchanged and add only
//! what is their own. This module computes no fingerprint from sources yet: the matching and the
//! header take the fingerprints they are given.

pub mod header;
pub mod identity;

pub use header::{
    Document, Header, HeaderError, NoOwnKeys, OwnKeys, PackageId, Schema, SymbolEntry, Tool,
    source_digest,
};
pub use identity::{
    Fingerprint, IdentityError, Match, MatchKind, Side, Symbol, SymbolKind, match_symbols,
};
