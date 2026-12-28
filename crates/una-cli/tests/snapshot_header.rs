//! The snapshot header of a package and the symbol identity across two versions of it
//! (`spec/32 §3` rule 4 and `§17.2`, ADR 0128 rules 2, 7 and 29, #2569), over the fixture
//! packages of `tests/fixtures/snapshot/`:
//! - `shared`: the header of `una.guarantee-snapshot/1` and `una.quality-snapshot/1`, pinned,
//!   and the same bytes on every run and from every directory;
//! - `rename`: a function renamed, with renamed binders and a new contract, is `renamed`; a
//!   function whose body changed keeps its name and is `same`;
//! - `ambiguity`: a fingerprint shared by two symbols of a side matches none of them, on either
//!   side;
//! - `extraction`: a function made of a run of `const`s taken out of another is `extracted_from`
//!   it, labeled `heuristic`.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::{Path, PathBuf};

use una_cli::snapshot::{Collected, MatchKind, Schema, Tool, collect, match_symbols};

const DATE: &str = "2026-12-10";

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/snapshot")
}

/// A tool that is the same on every machine: the solver library's digest differs between
/// builds, so the pin does not take this `una`'s.
fn tool() -> Tool {
    Tool {
        version: "0.0.0-pin".to_owned(),
        solver: None,
    }
}

fn collected(path: &Path) -> Collected {
    let package = una_cli::load(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    collect(&package, tool(), DATE.to_owned()).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The source digest of `shared`, computed outside Rust from the fixture's files:
/// `shasum -a 256 src/billing/ledger.una src/billing/refunds.una > list.txt; shasum -a 256
/// list.txt`, run in `tests/fixtures/snapshot/shared`.
const SHARED_SOURCE_DIGEST: &str =
    "4c7de8a43ae230e27c2b669ce99bf02624c420d15d5f068991a7982cf7a113a1";

/// The symbols of `shared`, sorted by qualified name, with their pinned body fingerprints. The
/// fingerprints were recorded from the first build of this test; a change of one is a change of
/// the fingerprint's encoding, which makes every earlier snapshot's symbols unmatched by
/// fingerprint, so it needs a new schema version (ADR 0128 rule 29).
const SHARED_SYMBOLS: [(&str, &str, &str); 5] = [
    (
        "function",
        "billing.ledger.in_credit",
        "e019c3f48013039ba1d2c2e90395fb37ede9452f235327f55024abd534cce4c6",
    ),
    (
        "function",
        "billing.refunds.refund",
        "8a10505ef9371ee6a53ce569e7b5ca64851d464b45383deca38d8676794deea1",
    ),
    (
        "function",
        "billing.refunds.refunds",
        "95c93256e2374246d923938bc308ed15c361c01f89d9e519fd980be35d725ef0",
    ),
    (
        "lambda",
        "billing.refunds.refunds#1",
        "7cafd576b24654503493a7b2abe413cd3ef6ea752a4adf97c16a02dfcbbac305",
    ),
    (
        "lambda",
        "billing.refunds.refunds#2",
        "e019c3f48013039ba1d2c2e90395fb37ede9452f235327f55024abd534cce4c6",
    ),
];

/// ADR 0128 rule 29: the shared header of a real package, pinned. Both snapshot families take it
/// from one `Header` value, and their bytes differ only in `schema`.
#[test]
fn the_shared_header_of_a_package_is_pinned() {
    let header = collected(&fixtures().join("shared")).header().clone();
    let guarantee = header.to_json(Schema::Guarantee).unwrap();
    let quality = header.to_json(Schema::Quality).unwrap();
    let symbols: Vec<String> = SHARED_SYMBOLS
        .iter()
        .map(|(kind, name, fingerprint)| {
            format!(r#"{{"kind":"{kind}","name":"{name}","fingerprint":"{fingerprint}"}}"#)
        })
        .collect();
    let body = format!(
        r#""tool":{{"version":"0.0.0-pin","solver":null}},"package":{{"name":"snapshot_shared","version":"1.0.0","edition":"0.5"}},"source_digest":"{SHARED_SOURCE_DIGEST}","date":"{DATE}","symbols":[{}]}}"#,
        symbols.join(",")
    );
    assert_eq!(
        guarantee,
        format!(r#"{{"schema":"una.guarantee-snapshot/1",{body}"#),
        "the header written now (record the fingerprints from it only for a new pin):\n{guarantee}"
    );
    assert_eq!(
        quality,
        format!(r#"{{"schema":"una.quality-snapshot/1",{body}"#)
    );
    assert_eq!(
        guarantee.replacen("una.guarantee-snapshot/1", "una.quality-snapshot/1", 1),
        quality
    );
}

/// `spec/32 §2` rule 5: the same sources give the same bytes, on every run and from whichever
/// directory the package is read.
#[test]
fn two_runs_write_identical_bytes() {
    let shared = fixtures().join("shared");
    let first = collected(&shared);
    let second = collected(&shared);
    assert_eq!(first, second);
    let elsewhere = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("snapshot-header-copy");
    let _ = std::fs::remove_dir_all(&elsewhere);
    copy_dir(&shared, &elsewhere);
    let moved = collected(&elsewhere);
    std::fs::remove_dir_all(&elsewhere).unwrap();
    for schema in [Schema::Guarantee, Schema::Quality] {
        let bytes = first.header().to_json(schema).unwrap();
        assert_eq!(bytes, second.header().to_json(schema).unwrap());
        assert_eq!(bytes, moved.header().to_json(schema).unwrap());
    }
    assert_eq!(first.symbols(), moved.symbols());
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    let mut entries: Vec<_> = std::fs::read_dir(from)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for entry in entries {
        let target = to.join(entry.file_name().unwrap());
        if entry.is_dir() {
            copy_dir(&entry, &target);
        } else {
            std::fs::copy(&entry, &target).unwrap();
        }
    }
}

/// The matches of the case `name`, as `(baseline name, current name, kind)`, sorted.
fn matches(name: &str) -> Vec<(String, String, String)> {
    let baseline = collected(&fixtures().join(name).join("baseline"));
    let current = collected(&fixtures().join(name).join("current"));
    let (b, c) = (baseline.symbols(), current.symbols());
    let mut out: Vec<(String, String, String)> = match_symbols(b, c)
        .unwrap()
        .into_iter()
        .map(|m| {
            let kind = match m.kind {
                MatchKind::ExtractedFrom { from } => format!("extracted_from {}", b[from].name),
                other => other.as_str().to_owned(),
            };
            (
                m.baseline.map_or_else(String::new, |i| b[i].name.clone()),
                m.current.map_or_else(String::new, |i| c[i].name.clone()),
                kind,
            )
        })
        .collect();
    out.sort();
    out
}

fn row(baseline: &str, current: &str, kind: &str) -> (String, String, String) {
    (baseline.to_owned(), current.to_owned(), kind.to_owned())
}

#[test]
fn a_renamed_function_with_a_new_contract_matches_as_renamed() {
    assert_eq!(
        matches("rename"),
        vec![
            row("shop.prices.dearer", "shop.prices.dearer", "same"),
            row("shop.prices.gross", "shop.prices.with_tax", "renamed"),
        ]
    );
}

#[test]
fn an_ambiguous_fingerprint_matches_nothing_on_either_side() {
    assert_eq!(
        matches("ambiguity"),
        vec![
            row("", "text.sizes.halve", "new"),
            row("", "text.sizes.halved", "new"),
            row("", "text.sizes.times_two", "new"),
            row("text.sizes.double", "", "removed"),
            row("text.sizes.half", "", "removed"),
            row("text.sizes.twice", "", "removed"),
        ]
    );
}

#[test]
fn an_extracted_function_is_matched_to_its_source_as_heuristic() {
    assert_eq!(
        matches("extraction"),
        vec![
            row(
                "",
                "orders.totals.gross_of",
                "extracted_from orders.totals.line_total"
            ),
            row(
                "orders.totals.line_total",
                "orders.totals.line_total",
                "same"
            ),
        ]
    );
    assert!(MatchKind::ExtractedFrom { from: 0 }.is_heuristic());
}
