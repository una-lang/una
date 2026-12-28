//! The report of `una diff`: `una.guarantee-diff/1` and its human form (`spec/33 §10.2`).
//!
//! Both state the outcome that the gate would give with no approval, and neither calls a
//! difference an improvement: they give the changes with their verdicts, and counts.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::compare::{Basis, Change, Comparison, Part, Verdict};
use super::document::{Sealed, Snapshot};
use crate::snapshot::{PackageId, Tool};

/// The schema of `una diff --json`.
const SCHEMA: &str = "una.guarantee-diff/1";

/// What the diff never compares (`spec/33 §12`).
const LIMITS: [&str; 7] = [
    "a graph that links requirements, contracts, functions, authority, obligations, proofs and artifacts",
    "behavior that no contract, fact or obligation states",
    "structure, tests and coverage",
    "signatures and provenance of snapshots and approvals",
    "the source of the toolchain",
    "the internals of dependencies",
    "contracts outside the fragment of the verifier",
];

/// The marker of a report whose two sides were made by different verifiers.
const VERIFIER_CHANGED: &[&str] = &["verifier_changed"];

/// Where a side of the comparison came from.
#[derive(Clone, Debug)]
pub(crate) struct Origin {
    /// The path given on the command line.
    pub(crate) path: String,
    /// `package` or `snapshot`.
    pub(crate) kind: &'static str,
}

/// `una.guarantee-diff/1`, with its keys in the order of `spec/33 §10.2`.
#[derive(Serialize)]
pub(crate) struct Report<'a> {
    schema: &'static str,
    tool: Tool,
    package: &'a PackageId,
    baseline: SideDoc<'a>,
    current: SideDoc<'a>,
    date: &'a str,
    outcome: &'static str,
    summary: Summary,
    changes: Vec<ChangeDoc<'a>>,
    obligations: Obligations,
    requirements: Requirements,
    /// The approvals, `[]` when neither side has an approvals file, `null` when one has, since
    /// its entries are not read.
    approvals: Option<Vec<Value>>,
    analysis: Vec<PartDoc<'a>>,
    out_of_model: &'a [String],
    /// What the diff never compares.
    limits: [&'static str; 7],
}

#[derive(Serialize)]
struct SideDoc<'a> {
    path: &'a str,
    digest: &'a str,
    tool_version: &'a str,
    source_digest: &'a str,
    kind: &'static str,
    /// The name of the package this side is of.
    package: &'a str,
}

#[derive(Serialize)]
struct Summary {
    verdicts: Verdicts,
    categories: BTreeMap<&'static str, usize>,
    /// The parts of the analysis that are not complete: without them, no count of changes says
    /// that the two sides are equal.
    not_compared: Vec<&'static str>,
}

/// The counts by verdict. `inconclusive` counts the queries that did not decide.
#[derive(Serialize)]
struct Verdicts {
    regression: usize,
    review_required: usize,
    inconclusive: usize,
    change: usize,
}

#[derive(Serialize)]
struct ChangeDoc<'a> {
    id: &'a str,
    category: &'static str,
    code: &'static str,
    verdict: &'static str,
    basis: &'static str,
    symbol: SymbolDoc<'a>,
    before: Option<&'a Value>,
    after: Option<&'a Value>,
    scope: &'static str,
    /// The model of a refuted query; a comparison of facts has none.
    witness: Option<&'a Value>,
    approval: Option<&'a Value>,
    markers: &'static [&'static str],
}

#[derive(Serialize)]
struct SymbolDoc<'a> {
    baseline: Option<&'a str>,
    current: Option<&'a str>,
    #[serde(rename = "match")]
    matched: &'static str,
}

/// The obligations by status, per side; what was added, removed or proven again is not measured
/// and is `null`. How many this run solved depends on the proof cache, which is no input of the
/// comparison, so the document leaves it out (`spec/33 §11` rule 1).
#[derive(Serialize)]
struct Obligations {
    baseline: Statuses,
    current: Statuses,
    added: Option<usize>,
    removed: Option<usize>,
    reproved: Option<usize>,
}

#[derive(Default, Serialize)]
struct Statuses {
    eligible: usize,
    proven: usize,
    refuted: usize,
    unknown: usize,
}

#[derive(Serialize)]
struct Requirements {
    baseline: RequirementCounts,
    current: RequirementCounts,
}

#[derive(Default, Serialize)]
struct RequirementCounts {
    total: usize,
    active: usize,
    with_derived: usize,
}

#[derive(Serialize)]
struct PartDoc<'a> {
    part: &'static str,
    status: &'static str,
    reason: Option<&'static str>,
    detail: Option<&'a str>,
    differs: &'a [String],
}

fn side<'a>(sealed: &'a Sealed, origin: &'a Origin) -> SideDoc<'a> {
    let header = &sealed.snapshot.header;
    SideDoc {
        path: &origin.path,
        digest: &sealed.digest,
        tool_version: &header.tool().version,
        source_digest: header.source_digest(),
        kind: origin.kind,
        package: &header.package().name,
    }
}

fn statuses(snapshot: &Snapshot) -> Statuses {
    let mut counts = Statuses::default();
    for obligation in &snapshot.body.obligations {
        counts.eligible += 1;
        match obligation.status.as_str() {
            "proven" => counts.proven += 1,
            "refuted" => counts.refuted += 1,
            // A status this release does not know is not a proof.
            _ => counts.unknown += 1,
        }
    }
    counts
}

fn requirement_counts(snapshot: &Snapshot) -> RequirementCounts {
    let mut counts = RequirementCounts::default();
    for requirement in &snapshot.body.facts.requirements {
        counts.total += 1;
        counts.active += usize::from(requirement.status == "active");
        counts.with_derived += usize::from(!requirement.derived.is_empty());
    }
    counts
}

/// The parts of `comparison` that are not complete.
fn open(comparison: &Comparison) -> impl Iterator<Item = &Part> {
    comparison.parts.iter().filter(|part| !part.is_complete())
}

/// The report of `comparison`, run by `tool` on `date`.
pub(crate) fn report<'a>(
    comparison: &'a Comparison,
    baseline: (&'a Sealed, &'a Origin),
    current: (&'a Sealed, &'a Origin),
    tool: Tool,
    date: &'a str,
) -> Report<'a> {
    let count = |verdict: Verdict| {
        comparison
            .changes
            .iter()
            .filter(|change| change.verdict == verdict)
            .count()
    };
    let mut categories: BTreeMap<&'static str, usize> = BTreeMap::new();
    for change in &comparison.changes {
        *categories.entry(change.category.as_str()).or_default() += 1;
    }
    let markers: &'static [&'static str] = if comparison.verifier_changed {
        VERIFIER_CHANGED
    } else {
        &[]
    };
    let approvals = baseline
        .0
        .snapshot
        .body
        .approvals
        .is_some()
        .then(|| current.0.snapshot.body.approvals.clone())
        .flatten();
    Report {
        schema: SCHEMA,
        tool,
        package: current.0.snapshot.header.package(),
        baseline: side(baseline.0, baseline.1),
        current: side(current.0, current.1),
        date,
        outcome: if comparison.passes() { "pass" } else { "block" },
        summary: Summary {
            verdicts: Verdicts {
                regression: count(Verdict::Regression),
                review_required: count(Verdict::ReviewRequired),
                inconclusive: 0,
                change: count(Verdict::Change),
            },
            categories,
            not_compared: open(comparison).map(|part| part.part).collect(),
        },
        changes: comparison
            .changes
            .iter()
            .map(|change| ChangeDoc {
                id: &change.id,
                category: change.category.as_str(),
                code: change.category.code(),
                verdict: change.verdict.as_str(),
                basis: change.basis.as_str(),
                symbol: SymbolDoc {
                    baseline: change.baseline.as_deref(),
                    current: change.current.as_deref(),
                    matched: change.matched,
                },
                before: change.before.as_ref(),
                after: change.after.as_ref(),
                scope: change.scope,
                witness: None,
                approval: None,
                markers,
            })
            .collect(),
        obligations: Obligations {
            baseline: statuses(&baseline.0.snapshot),
            current: statuses(&current.0.snapshot),
            added: None,
            removed: None,
            reproved: None,
        },
        requirements: Requirements {
            baseline: requirement_counts(&baseline.0.snapshot),
            current: requirement_counts(&current.0.snapshot),
        },
        approvals,
        analysis: comparison
            .parts
            .iter()
            .map(|part| PartDoc {
                part: part.part,
                status: part.status,
                reason: part.reason,
                detail: part.detail.as_deref(),
                differs: &part.differs,
            })
            .collect(),
        out_of_model: &current.0.snapshot.body.facts.out_of_model,
        limits: LIMITS,
    }
}

/// The report as lines for a reader. Every line goes through one function, which escapes it
/// whole: a name, a path or a text of a package or of a snapshot writes no line of its own and
/// no control character (`spec/33 §10.2` rule 1).
pub(crate) fn human(report: &Report<'_>, comparison: &Comparison) -> String {
    let mut out = String::new();
    let mut line = |text: String| {
        out.push_str(&una_diag::text::escaped(&text));
        out.push('\n');
    };
    let not_compared = report.summary.not_compared.join(", ");
    line(format!(
        "guarantee diff: {}, {} {} in the parts compared{}{not_compared}",
        report.outcome,
        comparison.changes.len(),
        if comparison.changes.len() == 1 {
            "change"
        } else {
            "changes"
        },
        if not_compared.is_empty() {
            ""
        } else {
            "; not compared: "
        }
    ));
    line(format!(
        "package {} {}, edition {}",
        report.package.name, report.package.version, report.package.edition
    ));
    for (name, side) in [("baseline", &report.baseline), ("current", &report.current)] {
        line(format!("{name}: {} {}", side.kind, side.path));
        line(format!("  package {}", side.package));
        line(format!("  digest {}", side.digest));
        line(format!("  sources {}", side.source_digest));
        line(format!("  una {}", side.tool_version));
    }
    if report.current.kind == "snapshot" {
        line("both sides were read from files; no package was checked".to_owned());
    }
    line(format!("date: {}", report.date));
    line(format!(
        "outcome: {}, with no approval applied",
        report.outcome
    ));
    if comparison.verifier_changed {
        line("the two sides were made by different verifiers (verifier_changed)".to_owned());
    }
    for verdict in Verdict::ALL {
        let changes: Vec<&Change> = comparison
            .changes
            .iter()
            .filter(|change| change.verdict == verdict)
            .collect();
        if changes.is_empty() {
            continue;
        }
        line(format!("{} ({}):", verdict.as_str(), changes.len()));
        for change in changes {
            change_lines(change, &mut line);
        }
    }
    if comparison.changes.is_empty() {
        line("no change in the parts compared; see the parts not complete below".to_owned());
    }
    let obligations = &report.obligations;
    for (name, side) in [
        ("baseline", &obligations.baseline),
        ("current", &obligations.current),
    ] {
        line(format!(
            "obligations of the {name}: {} eligible, {} proven, {} refuted, {} unknown",
            side.eligible, side.proven, side.refuted, side.unknown
        ));
    }
    for (name, side) in [
        ("baseline", &report.requirements.baseline),
        ("current", &report.requirements.current),
    ] {
        line(format!(
            "requirements of the {name}: {}, {} active, {} with a derived function",
            side.total, side.active, side.with_derived
        ));
    }
    line(match &report.approvals {
        Some(approvals) => format!("approvals: {}", approvals.len()),
        None => "approvals: not read".to_owned(),
    });
    let open: Vec<&Part> = open(comparison).collect();
    if !open.is_empty() {
        line("not complete:".to_owned());
        for part in open {
            line(format!(
                "  {}: {} ({}): {}",
                part.part,
                part.status,
                part.reason.unwrap_or("no reason"),
                part.detail.as_deref().unwrap_or("no detail")
            ));
            if !part.differs.is_empty() {
                line(format!(
                    "    {} differ, or are on one side only: {}",
                    part.differs.len(),
                    part.differs.join(", ")
                ));
            }
        }
    }
    // What a complete part leaves out is said too, so that "complete" is not read as more.
    for part in comparison.parts.iter().filter(|part| part.is_complete()) {
        if let Some(detail) = &part.detail {
            line(format!("compared: {}: {detail}", part.part));
        }
    }
    line("never compared:".to_owned());
    for limit in report.limits {
        line(format!("  {limit}"));
    }
    line(format!(
        "outside the verification model: {}",
        report.out_of_model.join(", ")
    ));
    out
}

/// The lines of one change.
fn change_lines(change: &Change, line: &mut impl FnMut(String)) {
    let name = match (&change.baseline, &change.current) {
        (Some(baseline), Some(current)) if baseline != current => {
            format!("{baseline} -> {current}")
        }
        (_, Some(current)) => current.clone(),
        (Some(baseline), None) => baseline.clone(),
        (None, None) => String::new(),
    };
    line(format!("  {} {name}", change.category.as_str()));
    if let Some(site) = &change.site {
        let [row, column] = site.start;
        line(format!("    at {}:{row}:{column}", site.file));
    }
    // Facts and inferred relations are kept apart (`spec/33 §3` rule 3).
    let found = match change.basis {
        Basis::Fact => "fact",
        Basis::Match => "inferred, by an equal body fingerprint",
        Basis::Heuristic => "inferred, by a heuristic",
    };
    line(format!("    basis: {found}; {}", change.scope));
    for (side, value) in [("before", &change.before), ("after", &change.after)] {
        if let Some(value) = value {
            line(format!("    {side}: {value}"));
        }
    }
    line(format!("    id: {}", change.id));
}
