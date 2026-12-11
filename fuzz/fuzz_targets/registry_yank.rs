//! The `registry_yank` fuzz target: the reader of a yank, `ita-yank/1` (ADR 0122 rule 41,
//! `spec/30 §11` rule 11), on any text. Reading never panics, and a yank that reads names a full
//! version, comes from a source name that `publish to` could write, and names a package whose
//! last segment is neither reserved nor the skeleton of a reserved name (ADR 0122 rule 45,
//! #2742).
#![no_main]

use libfuzzer_sys::fuzz_target;
use una_project::ita::check_source_name;
use una_project::names::reserved_like;
use una_project::tlog::state::parse_yank;

fuzz_target!(|bytes: &[u8]| {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(yank) = parse_yank(&text) {
        assert!(!yank.name.is_empty());
        assert!(!yank.version.to_string().is_empty());
        assert!(check_source_name(&yank.source).is_ok());
        let last = yank.name.rsplit('/').next().unwrap_or(&yank.name);
        assert!(reserved_like(last).is_none());
    }
});
