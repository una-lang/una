//! The work of gathering, writing, reading and comparing a package's snapshot as the package
//! grows, counted, not timed (ADR 0128, "Complexity").

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{GatherError, gather};
use crate::guarantee::STEPS;
use crate::guarantee::compare::compare;
use crate::guarantee::document::ReadError;
use crate::snapshot::Tool;
use crate::verification::Verification;

/// The lock of a package with no dependency, as `una ita lock` writes it.
const LOCK: &str = "-- Written by `una ita`; do not edit.\nlock 1\n\nsolver\n  encoding \"una-smt-1\"\n  name \"z3\"\n  version \"5.1.0\"\n  logic \"QF_UFLIA\"\n  steps 5000000\n  seed 0\n";

/// A package of `size` requirements, functions that derive from them and use one capability,
/// and handlers of it.
fn package(size: usize) -> crate::Package {
    let mut source =
        String::from("module m\n\npub capability Store\n  op put(value: Int) -> Unit\n");
    for i in 0..size {
        write!(
            source,
            "\nrequirement R_{i}\n  text \"value {i} is stored\"\n  source human\n  owner store\n  status active\n\npub put{i:05}(value: Int) -> Unit\n  uses @store: Store[put]\n  derived from R_{i}\n=\n  @store.put(value)\n\nhandler store{i:05}() for Store\n  op put(value) = unit\n"
        )
        .unwrap();
    }
    let mut package = crate::package::load_files(&[
        (
            "ita.una".to_owned(),
            "ita gathered\n  version 0.1.0\n  edition 0.5\n".to_owned(),
        ),
        ("src/m.una".to_owned(), source),
    ])
    .unwrap();
    package.lock = Some(package.sources.add("ita.lock", LOCK.as_bytes()));
    package
}

/// The work of the whole path but the check and the solver.
fn work(size: usize) -> usize {
    let package = package(size);
    let analysis = crate::on_large_stack(|| crate::analyze(&package, None));
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let verification = Verification {
        obligations: Vec::new(),
        outcomes: Vec::new(),
    };
    let tool = Tool {
        version: "0.0.0".to_owned(),
        solver: None,
    };
    STEPS.with(|steps| steps.set(0));
    let sealed = gather(
        &package,
        &analysis,
        &verification,
        &BTreeSet::new(),
        tool,
        "2026-12-24".to_owned(),
    )
    .unwrap();
    assert_eq!(sealed.snapshot.body.facts.authority.len(), size);
    let comparison = compare(&sealed.snapshot, &sealed.snapshot).unwrap();
    assert!(comparison.changes.is_empty());
    STEPS.with(std::cell::Cell::get)
}

#[test]
fn the_work_of_the_whole_path_grows_with_the_package() {
    let (small, large) = (work(40), work(320));
    assert!(small >= 40, "{small}");
    // Eight times the package; line numbers and digits grow with its logarithm.
    assert!(large <= 9 * small, "{small} then {large}");
}

#[test]
fn a_package_too_large_for_a_snapshot_is_told_so() {
    let error = GatherError::Seal(ReadError::Size);
    assert_eq!(error.status(), crate::ExitStatus::Usage);
    let text = error.to_string();
    assert!(
        text.contains("too large for a guarantee snapshot"),
        "{text}"
    );
    assert!(text.contains("67108864 bytes"), "{text}");
}
