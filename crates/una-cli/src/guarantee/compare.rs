//! The comparison of two guarantee snapshots (`spec/33 §3` to `§7`): the facts, by value.
//!
//! It reads the two snapshots and nothing else. What it does not decide it says: a comparison
//! that needs the solver is `review_required`, and a part that this release does not compare is
//! in [`Comparison::parts`] as `not_measured`, so nothing undecided reads as unchanged
//! (`spec/33 §3` rule 2).
//!
//! Cost: O((V + F) log (V + F)) for V symbols and F facts on both sides, plus the size of the
//! values hashed for the change ids. Every fact is looked up in a sorted map; none is compared
//! with every other.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{Value, json};

use super::canonical::{canonical, change_id};
use super::document::{
    Assumption, Authority, Boundary, Coverage, Definition, LabelFact, ObligationFact, Operation,
    Policy, PremiseUse, Project, Requirement, Site, Snapshot,
};
use super::gather::{APPROVALS_FILES, QUALITY_FILES};
use super::labels::{Bounds, Place, places};
use super::step;
use crate::snapshot::{IdentityError, MatchKind, Symbol, SymbolKind, match_symbols};

/// The verdict of a change (`spec/33 §3` rule 1), in the order the report lists them. The fourth
/// verdict, `inconclusive`, is of a query that did not decide, and this comparison sends none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Verdict {
    Regression,
    ReviewRequired,
    Change,
}

impl Verdict {
    pub(crate) const ALL: [Verdict; 3] = [
        Verdict::Regression,
        Verdict::ReviewRequired,
        Verdict::Change,
    ];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Verdict::Regression => "regression",
            Verdict::ReviewRequired => "review_required",
            Verdict::Change => "change",
        }
    }
}

/// How a change was found (`spec/33 §3` rule 3). The fourth basis, `solver`, is of an
/// implication query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Basis {
    Fact,
    Match,
    Heuristic,
}

impl Basis {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Basis::Fact => "fact",
            Basis::Match => "match",
            Basis::Heuristic => "heuristic",
        }
    }
}

/// Declares the categories with their names and codes, so that a category cannot be added
/// without its code (`spec/33 §10.1` rule 1).
macro_rules! categories {
    ($($variant:ident $name:literal $code:literal,)*) => {
        /// The category of a change.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Category {
            $($variant,)*
        }

        impl Category {
            /// The name documents write.
            pub(crate) fn as_str(self) -> &'static str {
                match self {
                    $(Category::$variant => $name,)*
                }
            }

            /// Its code in the `UQ` registry (`spec/32 §18`).
            pub(crate) fn code(self) -> &'static str {
                match self {
                    $(Category::$variant => $code,)*
                }
            }
        }
    };
}

categories! {
    FootprintWidened "authority.footprint.widened" "UQ9101",
    FootprintNarrowed "authority.footprint.narrowed" "UQ9101",
    UsesWidened "authority.uses.widened" "UQ9101",
    UsesNarrowed "authority.uses.narrowed" "UQ9101",
    ConditionRelaxed "authority.condition.relaxed" "UQ9101",
    ConditionAdded "authority.condition.added" "UQ9101",
    LabelWidened "authority.label.widened" "UQ9101",
    LabelLowered "authority.label.lowered" "UQ9101",
    GrantWidened "authority.grant.widened" "UQ9101",
    GrantNarrowed "authority.grant.narrowed" "UQ9101",
    CeilingWidened "authority.ceiling.widened" "UQ9101",
    CeilingNarrowed "authority.ceiling.narrowed" "UQ9101",
    CeilingAdded "authority.ceiling.added" "UQ9101",
    BoundaryGrantWidened "authority.boundary_grant.widened" "UQ9101",
    BoundaryGrantNarrowed "authority.boundary_grant.narrowed" "UQ9101",
    TrustedAdded "trusted.module.added" "UQ9102",
    TrustedChanged "trusted.module.changed" "UQ9102",
    TrustedRemoved "trusted.module.removed" "UQ9102",
    PremiseAdded "trusted.premise.added" "UQ9102",
    PremiseRemoved "trusted.premise.removed" "UQ9102",
    DeclassificationAdded "information.declassification.added" "UQ9103",
    DeclassificationRemoved "information.declassification.removed" "UQ9103",
    PolicyChanged "information.policy.changed" "UQ9103",
    PolicyAdded "information.policy.added" "UQ9103",
    PolicyRemoved "information.policy.removed" "UQ9103",
    LabelCategoryRemoved "information.category.removed" "UQ9103",
    LabelCategoryAdded "information.category.added" "UQ9103",
    TimingAdded "information.timing.added" "UQ9103",
    TimingRemoved "information.timing.removed" "UQ9103",
    DefinitionLabelLowered "information.label.lowered" "UQ9103",
    DefinitionLabelRaised "information.label.raised" "UQ9103",
    PublicRemoved "symbol.public.removed" "UQ9104",
    PublicAdded "symbol.public.added" "UQ9104",
    Renamed "symbol.renamed" "UQ9104",
    Extracted "symbol.extracted" "UQ9104",
    CheckedAdded "escape.checked.added" "UQ9105",
    CheckedRemoved "escape.checked.removed" "UQ9105",
    BudgetRaised "escape.budget.raised" "UQ9105",
    BudgetLowered "escape.budget.lowered" "UQ9105",
    LockChanged "toolchain.lock.changed" "UQ9107",
    EditionChanged "toolchain.edition.changed" "UQ9107",
    ProfileChanged "toolchain.profile.changed" "UQ9107",
    VerifierChanged "toolchain.verifier.changed" "UQ9107",
    RequirementRemoved "requirement.removed" "UQ9108",
    RequirementAdded "requirement.added" "UQ9108",
    RequirementTextChanged "requirement.text.changed" "UQ9108",
    RequirementActivated "requirement.activated" "UQ9108",
    RequirementDeactivated "requirement.deactivated" "UQ9108",
    RequirementSourceChanged "requirement.source.changed" "UQ9108",
    RequirementOwnerChanged "requirement.owner.changed" "UQ9108",
    DerivationLost "requirement.derivation.lost" "UQ9108",
    DerivationAdded "requirement.derivation.added" "UQ9108",
    QualityChanged "policy.quality.changed" "UQ9201",
    ApprovalsChanged "policy.approvals.changed" "UQ9202",
}

/// One change (`spec/33 §1` rule 3).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Change {
    pub(crate) id: String,
    pub(crate) category: Category,
    pub(crate) verdict: Verdict,
    pub(crate) basis: Basis,
    /// The subject on each side (`spec/33 §8` rule 3), and how the two were matched.
    pub(crate) baseline: Option<String>,
    pub(crate) current: Option<String>,
    pub(crate) matched: &'static str,
    pub(crate) before: Option<Value>,
    pub(crate) after: Option<Value>,
    /// What was compared, and what was left out.
    pub(crate) scope: &'static str,
    /// Where it is, on the current side when it is there. No id depends on it.
    pub(crate) site: Option<Site>,
}

/// A part of the analysis, with a status and a reason of `spec/32 §2`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) part: &'static str,
    pub(crate) status: &'static str,
    pub(crate) reason: Option<&'static str>,
    /// What the part covers and leaves out.
    pub(crate) detail: Option<String>,
    /// What the two snapshots record differently and no change of the report states, by name.
    pub(crate) differs: Vec<String>,
}

impl Part {
    fn complete(part: &'static str) -> Part {
        Part {
            part,
            status: "complete",
            reason: None,
            detail: None,
            differs: Vec::new(),
        }
    }

    fn open(
        part: &'static str,
        (status, reason): (&'static str, &'static str),
        detail: impl Into<String>,
        differs: Vec<String>,
    ) -> Part {
        Part {
            part,
            status,
            reason: Some(reason),
            detail: Some(detail.into()),
            differs,
        }
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.status == "complete"
    }
}

/// Not compared by this release.
const OFF: (&str, &str) = ("not_measured", "off");

/// Compared but for what the detail names.
const PARTIAL: (&str, &str) = ("partial", "off");

/// Compared, over names that may stand for two things.
const AMBIGUOUS: (&str, &str) = ("partial", "unknown_construct");

/// Compared, over two sides that were not made alike.
const DISAGREE: (&str, &str) = ("inconclusive", "disagreement");

/// The changes, in the report's order, and the parts of the analysis.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Comparison {
    pub(crate) changes: Vec<Change>,
    pub(crate) parts: Vec<Part>,
    /// Whether the two snapshots were made by different versions of `una` or solvers.
    pub(crate) verifier_changed: bool,
}

impl Comparison {
    /// Whether the gate of `spec/33 §9` rule 1 would let this comparison pass with no approval.
    pub(crate) fn passes(&self) -> bool {
        self.parts.iter().all(Part::is_complete)
            && self
                .changes
                .iter()
                .all(|change| change.verdict == Verdict::Change)
    }
}

/// Which name of one side is which of the other: the symbols matched as `same` or `renamed`,
/// and the handlers whose operations they are.
#[derive(Default)]
struct Names {
    to_current: BTreeMap<String, String>,
    to_baseline: BTreeMap<String, String>,
}

impl Names {
    fn insert(&mut self, baseline: &str, current: &str) {
        self.to_current
            .insert(baseline.to_owned(), current.to_owned());
        self.to_baseline
            .insert(current.to_owned(), baseline.to_owned());
    }

    /// The current name of the baseline's `name`. A test is its own name: tests are no symbols.
    fn current<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        if name.starts_with('@') {
            return Some(name);
        }
        self.to_current.get(name).map(String::as_str)
    }

    fn baseline<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        if name.starts_with('@') {
            return Some(name);
        }
        self.to_baseline.get(name).map(String::as_str)
    }
}

/// The subject of a change on each side.
#[derive(Clone, Copy)]
struct Subject<'a> {
    baseline: Option<&'a str>,
    current: Option<&'a str>,
}

impl<'a> Subject<'a> {
    /// A subject of the package, the same on both sides.
    fn both(name: &'a str) -> Subject<'a> {
        Subject {
            baseline: Some(name),
            current: Some(name),
        }
    }

    fn added(name: &'a str) -> Subject<'a> {
        Subject {
            baseline: None,
            current: Some(name),
        }
    }

    fn removed(name: &'a str) -> Subject<'a> {
        Subject {
            baseline: Some(name),
            current: None,
        }
    }

    fn matched(&self) -> &'static str {
        match (self.baseline, self.current) {
            (Some(b), Some(c)) if b != c => "renamed",
            (Some(_), Some(_)) => "same",
            (None, _) => "new",
            (_, None) => "removed",
        }
    }
}

const FACT: &str = "the two facts, compared as values";
const CONDITION: &str = "the two conditions, compared as terms; whether the old one implies the new one was not asked of the solver";
const CALL: &str =
    "the policy and the text of the call; how the value it releases is computed was not compared";
const DIGEST: &str = "the digests of the file; its rules were not read";
const SYMBOLS: &str = "the qualified names and the body fingerprints of both sides";

struct Comparer<'a> {
    before: &'a Snapshot,
    after: &'a Snapshot,
    names: Names,
    /// The symbols that are one on both sides, as they are on each.
    matched: Vec<(&'a Symbol, &'a Symbol)>,
    /// The baseline's symbols that match nothing, and the current side's.
    gone: Vec<&'a Symbol>,
    came: Vec<&'a Symbol>,
    /// The symbols of `gone` that a ceiling bound, when code of `came` may do what it did not
    /// allow: whether that code is theirs is not known.
    lost_ceiling: Vec<String>,
    /// The grants of a boundary that went when code it covered did, or when an entry that is not
    /// below its own took that code: whether the code is granted less is not known.
    lost_grants: Vec<String>,
    /// The definitions with a label whose position the other side does not have, or that only
    /// one side has.
    unpaired_labels: Vec<String>,
    changes: Vec<Change>,
}

/// The [`Comparison`] of the baseline `before` with `after`.
///
/// # Errors
///
/// [`IdentityError`] when a side has two symbols of one name, which no snapshot that was read
/// has.
pub(crate) fn compare(before: &Snapshot, after: &Snapshot) -> Result<Comparison, IdentityError> {
    let mut comparer = Comparer {
        before,
        after,
        names: Names::default(),
        matched: Vec::new(),
        gone: Vec::new(),
        came: Vec::new(),
        lost_ceiling: Vec::new(),
        lost_grants: Vec::new(),
        unpaired_labels: Vec::new(),
        changes: Vec::new(),
    };
    comparer.symbols()?;
    comparer.authority();
    comparer.footprint();
    comparer.grants();
    comparer.ceilings();
    comparer.trust();
    comparer.premises();
    comparer.escapes();
    comparer.information();
    comparer.definition_labels();
    let verifier_changed = comparer.toolchain();
    comparer.requirements();
    comparer.policy_files();
    let parts = comparer.parts();
    let mut changes = comparer.changes;
    changes.sort_by(|a, b| {
        let key = |c: &Change| (c.verdict, c.category.as_str());
        key(a)
            .cmp(&key(b))
            .then_with(|| a.site.cmp(&b.site))
            .then_with(|| a.current.cmp(&b.current))
            .then_with(|| a.baseline.cmp(&b.baseline))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(Comparison {
        changes,
        parts,
        verifier_changed,
    })
}

/// The names whose value differs between `old` and `new`, or that one of them lacks, sorted.
fn differing<V: PartialEq>(old: &BTreeMap<String, V>, new: &BTreeMap<String, V>) -> Vec<String> {
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    step(names.len());
    names
        .into_iter()
        .filter(|name| old.get(*name) != new.get(*name))
        .cloned()
        .collect()
}

/// The digest of each project file that is no policy file, by name.
fn settings(project: &Project) -> BTreeMap<String, &str> {
    project
        .files
        .iter()
        .filter(|file| {
            step(1);
            let name = file.name.as_str();
            !QUALITY_FILES.contains(&name) && !APPROVALS_FILES.contains(&name)
        })
        .map(|file| (file.name.clone(), file.digest.as_str()))
        .collect()
}

/// The names that a `uses` entry, which records a capability without its module, may give to two
/// capabilities: two of one side, or one of each side in different modules. Sorted.
fn shared_capabilities(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let host = format!("{}.", una_core::HOST_MODULE);
    let by_name = |side: &Snapshot| -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for definition in &side.body.context {
            step(1);
            // A `uses` entry says whether its capability is the host's.
            if definition.name.starts_with(&host) || kind_of(definition) != Some("cap") {
                continue;
            }
            if let Some((module, name)) = definition.name.rsplit_once('.') {
                out.entry(name.to_owned())
                    .or_default()
                    .insert(module.to_owned());
            }
        }
        out
    };
    let (old, new) = (by_name(before), by_name(after));
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    names
        .into_iter()
        .filter(|name| {
            let (was, is) = (old.get(*name), new.get(*name));
            was.is_some_and(|was| was.len() > 1)
                || is.is_some_and(|is| is.len() > 1)
                || (was.is_some() && is.is_some() && was != is)
        })
        .cloned()
        .collect()
}

/// The `kind` of a definition, as `una.core/1` names it.
fn kind_of(definition: &Definition) -> Option<&str> {
    definition.definition.get("kind").and_then(Value::as_str)
}

/// The items `side` holds, each keyed by its declaration's current name, its own key and its
/// place among the equal ones: the multiset of `spec/33 §6` rules 3 and 4.
fn multiset<'a, 'n, T>(
    side: &'a [T],
    declaration: impl Fn(&'a T) -> &'n str,
    key: impl Fn(&'a T) -> String,
) -> BTreeMap<(String, String, usize), &'a T> {
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for item in side {
        step(1);
        let (declaration, key) = (declaration(item).to_owned(), key(item));
        let ordinal = seen.entry((declaration.clone(), key.clone())).or_insert(0);
        out.insert((declaration, key, *ordinal), item);
        *ordinal += 1;
    }
    out
}

/// `items` as a JSON array of texts.
fn texts<'a>(items: impl IntoIterator<Item = &'a String>) -> Value {
    items
        .into_iter()
        .map(|item| Value::from(item.as_str()))
        .collect()
}

/// What an authority holds.
#[derive(Default)]
struct Used<'a> {
    /// Each operation, by its name as the header writes it, `@ledger: Ledger.credit`, with its
    /// capability.
    operations: BTreeMap<String, (&'a str, &'a Operation)>,
    /// Every entry by that name, a `uses of` clause as `of f`, as a change states it: an
    /// operation with its condition and its label, so that a change's id covers them too.
    entries: BTreeMap<String, Value>,
}

/// An operation's condition as a change states it.
fn condition_value(operation: &Operation) -> Value {
    operation
        .condition
        .as_ref()
        .map_or(Value::Null, |c| json!({ "term": c.term, "text": c.text }))
}

/// An operation's label as a change states it.
fn label_text(operation: &Operation) -> &str {
    operation
        .label
        .as_ref()
        .map_or("public", |label| label.text.as_str())
}

fn used(authority: Option<&Authority>) -> Used<'_> {
    let mut used = Used::default();
    let Some(authority) = authority else {
        return used;
    };
    for entry in &authority.uses {
        // A package's capability may have the name of the host's.
        let host = if entry.host { " (host)" } else { "" };
        for operation in &entry.operations {
            step(1);
            let name = format!(
                "@{}: {}.{}{host}",
                entry.binding, entry.capability, operation.name
            );
            let value = json!({
                "use": name,
                "condition": condition_value(operation),
                "label": label_text(operation),
            });
            used.entries.insert(name.clone(), value);
            used.operations
                .insert(name, (entry.capability.as_str(), operation));
        }
    }
    for param in &authority.uses_of {
        step(1);
        let name = format!("of {param}");
        used.entries.insert(name.clone(), json!({ "use": name }));
    }
    used
}

/// Whether what has the label `after` may flow only where what had `before` may: `after` is no
/// higher (`spec/07 §2`). `None` is `public`.
fn no_higher(after: Option<&LabelFact>, before: Option<&LabelFact>) -> bool {
    let Some(after) = after else {
        return true;
    };
    let Some(before) = before else {
        return false;
    };
    let within = |items: &[String], others: &[String]| {
        let others: BTreeSet<&String> = others.iter().collect();
        items.iter().all(|item| others.contains(item))
    };
    after.level <= before.level
        && within(&after.categories, &before.categories)
        && within(&after.symbols, &before.symbols)
}

/// The operations a ceiling allows, each with its capability.
type Allowed<'a> = BTreeSet<(&'a str, &'a str)>;

/// The entry of `ceilings` whose extent holds `module`, with its key: the module's own or the
/// nearest above it, since an entry covers the modules below it (ADR 0093 rule 9).
fn nearest<'c, 'a>(
    ceilings: &'c BTreeMap<&'a str, Allowed<'a>>,
    module: &str,
) -> Option<(&'a str, &'c Allowed<'a>)> {
    let mut path = module;
    loop {
        step(1);
        if let Some((key, ceiling)) = ceilings.get_key_value(path) {
            return Some((*key, ceiling));
        }
        path = path.rsplit_once('.')?.0;
    }
}

/// Whether the entry `key` covers `module`, by whole segments of the path.
fn covers(key: &str, module: &str) -> bool {
    module
        .strip_prefix(key)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The module of a symbol that a boundary binds: a function `m.f`, or an operation `m.h.op` of a
/// handler. A lambda is bound as its function, and a predicate can do nothing.
fn bound_module(symbol: &Symbol) -> Option<&str> {
    let (above, _) = symbol.name.rsplit_once('.')?;
    match symbol.kind {
        SymbolKind::Function => Some(above),
        SymbolKind::HandlerOperation => above.rsplit_once('.').map(|(module, _)| module),
        SymbolKind::Predicate | SymbolKind::Lambda => None,
    }
}

/// One operation that the calls of the package grant a boundary: the capability, the operation,
/// the provider, and the handler by its current name when both sides have it.
type Granted<'a> = (&'a str, &'a str, &'a str, Option<String>);

/// The provider of a grant that is a binding, as it is or narrowed (ADR 0093 rule 16).
const BINDING: &str = "binding";
const NARROWED: &str = "narrowed binding";

/// What a boundary is granted, as a change states it.
fn granted_value(granted: &BTreeSet<Granted<'_>>) -> Value {
    granted
        .iter()
        .map(|(capability, operation, provider, handler)| {
            json!({
                "operation": format!("{capability}.{operation}"),
                "provider": provider,
                "handler": handler,
            })
        })
        .collect()
}

/// Where each function and handler's operation of `side` is, by its name.
fn sites_of(side: &Snapshot) -> BTreeMap<&str, &Site> {
    let signatures = side.body.signatures.iter();
    signatures
        .map(|signature| (signature.symbol.as_str(), &signature.site))
        .collect()
}

/// A ceiling as a change states it.
fn ceiling_value(ceiling: &Allowed<'_>) -> Value {
    ceiling
        .iter()
        .map(|(capability, operation)| Value::from(format!("{capability}.{operation}")))
        .collect()
}

/// The host capability that a grant is of, by the word it starts with (`spec/13 §5`).
fn granted_capability(grant: &str) -> &str {
    match grant.split(':').next().unwrap_or(grant) {
        "console" => "Console",
        "clock" => "Clock",
        "env" => "Env",
        "files" => "Files",
        "keys" => "Keys",
        "http" => "Http",
        "serve" => "HttpServer",
        other => other,
    }
}

impl<'a> Comparer<'a> {
    #[allow(clippy::too_many_arguments)] // Each argument is one part of the change's record.
    fn push(
        &mut self,
        category: Category,
        verdict: Verdict,
        basis: Basis,
        subject: Subject<'_>,
        before: Option<Value>,
        after: Option<Value>,
        scope: &'static str,
        site: Option<&Site>,
    ) {
        self.changes.push(Change {
            id: change_id(
                category.as_str(),
                subject.baseline,
                subject.current,
                before.as_ref(),
                after.as_ref(),
            ),
            category,
            verdict,
            basis,
            baseline: subject.baseline.map(str::to_owned),
            current: subject.current.map(str::to_owned),
            matched: subject.matched(),
            before,
            after,
            scope,
            site: site.cloned(),
        });
    }

    /// A change between two facts.
    fn fact(
        &mut self,
        category: Category,
        verdict: Verdict,
        subject: Subject<'_>,
        before: Option<Value>,
        after: Option<Value>,
        site: Option<&Site>,
    ) {
        self.push(
            category,
            verdict,
            Basis::Fact,
            subject,
            before,
            after,
            FACT,
            site,
        );
    }

    /// `spec/33 §4`: the matching, and the public symbols that came and went.
    fn symbols(&mut self) -> Result<(), IdentityError> {
        let (before, after) = (self.before, self.after);
        let matches = match_symbols(&before.symbols, &after.symbols)?;
        let signatures = |side: &'a Snapshot| -> BTreeMap<&'a str, (bool, &'a Site)> {
            side.body
                .signatures
                .iter()
                .map(|s| (s.symbol.as_str(), (s.public, &s.site)))
                .collect()
        };
        let (old, new) = (signatures(before), signatures(after));
        // The baseline handlers that the operations of each current handler come from, and back.
        let mut handlers: BTreeSet<(&str, &str)> = BTreeSet::new();
        for found in &matches {
            step(1);
            let b = found.baseline.and_then(|index| before.symbols.get(index));
            let c = found.current.and_then(|index| after.symbols.get(index));
            let was = b.and_then(|symbol| old.get(symbol.name.as_str()));
            let is = c.and_then(|symbol| new.get(symbol.name.as_str()));
            let was_public = was.is_some_and(|(public, _)| *public);
            let is_public = is.is_some_and(|(public, _)| *public);
            let site = is.or(was).map(|(_, site)| *site);
            let subject = Subject {
                baseline: b.map(|symbol| symbol.name.as_str()),
                current: c.map(|symbol| symbol.name.as_str()),
            };
            match (b, c) {
                (Some(b), None) => self.gone.push(b),
                (None, Some(c)) => self.came.push(c),
                _ => {}
            }
            if let (Some(b), Some(c)) = (b, c) {
                self.names.insert(&b.name, &c.name);
                self.matched.push((b, c));
                if c.kind == SymbolKind::HandlerOperation
                    && let (Some((from, _)), Some((to, _))) =
                        (b.name.rsplit_once('.'), c.name.rsplit_once('.'))
                {
                    handlers.insert((from, to));
                }
            }
            let kind = |symbol: Option<&Symbol>| {
                symbol.map(|symbol| json!({ "kind": symbol.kind.as_str() }))
            };
            if was_public && !is_public {
                self.push(
                    Category::PublicRemoved,
                    Verdict::Regression,
                    Basis::Fact,
                    subject,
                    kind(b),
                    None,
                    SYMBOLS,
                    site,
                );
            } else if is_public && !was_public {
                self.push(
                    Category::PublicAdded,
                    Verdict::Change,
                    Basis::Fact,
                    subject,
                    None,
                    kind(c),
                    SYMBOLS,
                    site,
                );
            }
            match (found.kind, c) {
                (MatchKind::Renamed, Some(c)) if c.kind != SymbolKind::Lambda => self.push(
                    Category::Renamed,
                    Verdict::Change,
                    Basis::Match,
                    subject,
                    kind(b),
                    kind(Some(c)),
                    SYMBOLS,
                    site,
                ),
                (MatchKind::ExtractedFrom { from }, Some(c)) => {
                    let from = before.symbols.get(from).map(|symbol| symbol.name.as_str());
                    self.push(
                        Category::Extracted,
                        Verdict::Change,
                        Basis::Heuristic,
                        subject,
                        None,
                        Some(json!({ "kind": c.kind.as_str(), "extracted_from": from })),
                        SYMBOLS,
                        site,
                    );
                }
                _ => {}
            }
        }
        // A handler is matched when its operations agree on it: one split or joined is new.
        let mut from_count: BTreeMap<&str, usize> = BTreeMap::new();
        let mut to_count: BTreeMap<&str, usize> = BTreeMap::new();
        for (from, to) in &handlers {
            *from_count.entry(*from).or_default() += 1;
            *to_count.entry(*to).or_default() += 1;
        }
        for (from, to) in handlers {
            if from_count.get(from) == Some(&1) && to_count.get(to) == Some(&1) {
                self.names.insert(from, to);
            }
        }
        Ok(())
    }

    /// `spec/33 §6` rule 1, per function and per handler.
    fn authority(&mut self) {
        let (before, after) = (&self.before.body.facts, &self.after.body.facts);
        let sites = sites_of(self.after);
        let was_public: BTreeSet<&str> = self
            .before
            .body
            .signatures
            .iter()
            .filter(|s| s.public)
            .map(|s| s.symbol.as_str())
            .collect();
        for (old, new) in [
            (&before.authority, &after.authority),
            (&before.handler_authority, &after.handler_authority),
        ] {
            let old_by_name: BTreeMap<&str, &Authority> =
                old.iter().map(|a| (a.name.as_str(), a)).collect();
            let new_names: BTreeSet<&str> = new.iter().map(|a| a.name.as_str()).collect();
            for authority in new {
                let name = authority.name.as_str();
                let from = self.names.baseline(name).map(str::to_owned);
                let was = from.as_deref().and_then(|b| old_by_name.get(b)).copied();
                // One that became public is compared as new, with an empty `uses`: no caller
                // outside its module had its authority before.
                let exposed = authority.public
                    && !was.is_some_and(|was| was.public)
                    && !from.as_deref().is_some_and(|b| was_public.contains(b));
                self.uses(
                    if exposed { None } else { was },
                    Some(authority),
                    Subject {
                        baseline: from.as_deref(),
                        current: Some(name),
                    },
                    sites.get(name).copied(),
                );
            }
            for authority in old {
                let name = authority.name.as_str();
                let Some(to) = self.names.current(name).map(str::to_owned) else {
                    continue;
                };
                if !new_names.contains(to.as_str()) {
                    let site = sites.get(to.as_str()).copied();
                    self.uses(
                        Some(authority),
                        None,
                        Subject {
                            baseline: Some(name),
                            current: Some(&to),
                        },
                        site,
                    );
                }
            }
        }
    }

    /// The `uses` of one function or handler on both sides.
    fn uses(
        &mut self,
        was: Option<&Authority>,
        is: Option<&Authority>,
        subject: Subject<'_>,
        site: Option<&Site>,
    ) {
        let (old, new) = (used(was), used(is));
        step(old.entries.len() + new.entries.len());
        let widened = new.entries.keys().any(|k| !old.entries.contains_key(k));
        let narrowed = old.entries.keys().any(|k| !new.entries.contains_key(k));
        let value = |used: &Used<'_>| Some(used.entries.values().cloned().collect::<Value>());
        if widened {
            // The callers' headers bound a private function's.
            let verdict = if is.is_some_and(|is| is.public) {
                Verdict::Regression
            } else {
                Verdict::Change
            };
            self.fact(
                Category::UsesWidened,
                verdict,
                subject,
                value(&old),
                value(&new),
                site,
            );
        }
        if narrowed {
            self.fact(
                Category::UsesNarrowed,
                Verdict::Change,
                subject,
                value(&old),
                value(&new),
                site,
            );
        }
        // An operation whose binding was renamed is compared with one that went, of the same
        // capability and name, so a renamed binding hides neither a condition nor a label.
        let mut gone: BTreeMap<(&str, &str), VecDeque<(&String, &Operation)>> = BTreeMap::new();
        for (name, (capability, operation)) in &old.operations {
            if !new.operations.contains_key(name) {
                gone.entry((*capability, operation.name.as_str()))
                    .or_default()
                    .push_back((name, *operation));
            }
        }
        for (name, (capability, operation)) in &new.operations {
            let was = match old.operations.get(name) {
                Some((_, was)) => Some((name, *was)),
                None => gone
                    .get_mut(&(*capability, operation.name.as_str()))
                    .and_then(VecDeque::pop_front),
            };
            if let Some(was) = was {
                self.condition(was, (name, *operation), subject, site);
                self.label(was, (name, *operation), subject, site);
            }
        }
    }

    /// The condition of one operation on both sides, each with its name there.
    fn condition(
        &mut self,
        (was, old): (&String, &Operation),
        (is, new): (&String, &Operation),
        subject: Subject<'_>,
        site: Option<&Site>,
    ) {
        let term = |operation: &Operation| operation.condition.as_ref().map(|c| c.term.clone());
        if term(old) == term(new) {
            return;
        }
        let value = |name: &str, operation: &Operation| {
            Some(json!({ "operation": name, "condition": condition_value(operation) }))
        };
        let (category, verdict, scope) = match (&old.condition, &new.condition) {
            (Some(_), None) => (Category::ConditionRelaxed, Verdict::Regression, FACT),
            (None, _) => (Category::ConditionAdded, Verdict::Change, FACT),
            (Some(_), Some(_)) => (
                Category::ConditionRelaxed,
                Verdict::ReviewRequired,
                CONDITION,
            ),
        };
        self.push(
            category,
            verdict,
            Basis::Fact,
            subject,
            value(was, old),
            value(is, new),
            scope,
            site,
        );
    }

    fn label(
        &mut self,
        (was, old): (&String, &Operation),
        (is, new): (&String, &Operation),
        subject: Subject<'_>,
        site: Option<&Site>,
    ) {
        if old.label == new.label {
            return;
        }
        let value = |name: &str, operation: &Operation| {
            Some(json!({ "operation": name, "label": label_text(operation) }))
        };
        // Raised, the operation answers on behalf of more. Lowered, its answers may flow where
        // they could not: the label is the least they carry (ADR 0094 rule 1).
        let category = if no_higher(new.label.as_ref(), old.label.as_ref()) {
            Category::LabelLowered
        } else {
            Category::LabelWidened
        };
        self.fact(
            category,
            Verdict::Regression,
            subject,
            value(was, old),
            value(is, new),
            site,
        );
    }

    /// `spec/33 §6` rule 1: the operations that some function or handler of the package uses.
    fn footprint(&mut self) {
        let footprint = |side: &'a Snapshot| -> BTreeSet<(&'a str, &'a str, bool)> {
            let facts = &side.body.facts;
            facts
                .authority
                .iter()
                .chain(&facts.handler_authority)
                .flat_map(|authority| &authority.uses)
                .flat_map(|entry| {
                    entry.operations.iter().map(move |operation| {
                        step(1);
                        (
                            entry.capability.as_str(),
                            operation.name.as_str(),
                            entry.host,
                        )
                    })
                })
                .collect()
        };
        let (old, new) = (footprint(self.before), footprint(self.after));
        // A package's capability may have the name of the host's.
        let value = |capability: &str, operation: &str, host: bool| {
            Some(json!({ "capability": capability, "operation": operation, "host": host }))
        };
        for (capability, operation, host) in new.difference(&old) {
            self.fact(
                Category::FootprintWidened,
                Verdict::Regression,
                Subject::added(&format!("@footprint.{capability}.{operation}")),
                None,
                value(capability, operation, *host),
                None,
            );
        }
        for (capability, operation, host) in old.difference(&new) {
            self.fact(
                Category::FootprintNarrowed,
                Verdict::Change,
                Subject::removed(&format!("@footprint.{capability}.{operation}")),
                value(capability, operation, *host),
                None,
                None,
            );
        }
    }

    /// `spec/33 §6` rule 1: the grants and the host capabilities, per capability.
    fn grants(&mut self) {
        let by_capability =
            |side: &'a Snapshot| -> BTreeMap<&'a str, (BTreeSet<&'a String>, bool)> {
                let mut out: BTreeMap<&str, (BTreeSet<&String>, bool)> = BTreeMap::new();
                for grant in side.body.project.grants.iter().flatten() {
                    step(1);
                    out.entry(granted_capability(grant))
                        .or_default()
                        .0
                        .insert(grant);
                }
                for capability in &side.body.facts.tcb.host_capabilities {
                    step(1);
                    out.entry(capability).or_default().1 = true;
                }
                out
            };
        let (old, new) = (by_capability(self.before), by_capability(self.after));
        let none = (BTreeSet::new(), false);
        let capabilities: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for capability in capabilities {
            let was = old.get(capability).unwrap_or(&none);
            let is = new.get(capability).unwrap_or(&none);
            if was == is {
                continue;
            }
            let value = |(grants, host): &(BTreeSet<&String>, bool)| {
                Some(json!({ "grants": texts(grants.iter().copied()), "host": host }))
            };
            let widened = !is.0.is_subset(&was.0) || (is.1 && !was.1);
            let (category, verdict) = if widened {
                (Category::GrantWidened, Verdict::Regression)
            } else {
                (Category::GrantNarrowed, Verdict::Change)
            };
            self.fact(
                category,
                verdict,
                Subject::both(&format!("@grant.{capability}")),
                value(was),
                value(is),
                None,
            );
        }
        // A manifest that stops listing its grants is no longer checked against them.
        let listed = |project: &Project| project.grants.is_some();
        let (was, is) = (
            listed(&self.before.body.project),
            listed(&self.after.body.project),
        );
        if was != is {
            let (category, verdict) = if was {
                (Category::GrantWidened, Verdict::Regression)
            } else {
                (Category::GrantNarrowed, Verdict::Change)
            };
            self.fact(
                category,
                verdict,
                Subject::both("@grant.*"),
                Some(json!({ "listed": was })),
                Some(json!({ "listed": is })),
                None,
            );
        }
    }

    /// `spec/33 §6` rule 1: the ceilings of the boundaries.
    fn ceilings(&mut self) {
        let allowed = |boundary: &'a Boundary| -> Allowed<'a> {
            boundary
                .ceiling
                .iter()
                .flat_map(|ceiling| {
                    ceiling.operations.iter().map(move |operation| {
                        step(1);
                        (ceiling.capability.as_str(), operation.as_str())
                    })
                })
                .collect()
        };
        let by_module = |side: &'a Snapshot| -> BTreeMap<&'a str, Allowed<'a>> {
            side.body
                .project
                .boundaries
                .iter()
                .map(|boundary| (boundary.module.as_str(), allowed(boundary)))
                .collect()
        };
        let (old, new) = (by_module(self.before), by_module(self.after));
        let modules: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for module in modules {
            let (was, is) = (old.get(module), new.get(module));
            // No entry is no ceiling, the widest one.
            let (category, verdict) = match (was, is) {
                (Some(was), Some(is)) if was == is => continue,
                (Some(was), Some(is)) if !is.is_subset(was) => {
                    (Category::CeilingWidened, Verdict::Regression)
                }
                (Some(_), None) => (Category::CeilingWidened, Verdict::Regression),
                // A new entry below one that covered its module may allow what that did not.
                (None, Some(is)) if nearest(&old, module).is_some_and(|c| !is.is_subset(c.1)) => {
                    (Category::CeilingWidened, Verdict::Regression)
                }
                // Whether it binds less than before depends on where its code was: `moved_code`.
                (None, _) => (Category::CeilingAdded, Verdict::Change),
                _ => (Category::CeilingNarrowed, Verdict::Change),
            };
            let name = format!("@boundary.{module}");
            let subject = Subject {
                baseline: was.map(|_| name.as_str()),
                current: is.map(|_| name.as_str()),
            };
            let (was, is) = (was.map(ceiling_value), is.map(ceiling_value));
            self.fact(category, verdict, subject, was, is, None);
        }
        self.moved_code(&old, &new);
        self.unmatched_code(&old, &new);
        self.boundary_grants(&old, &new);
    }

    /// `spec/33 §6` rule 1: what the calls of the package grant each boundary, by operation and
    /// provider, under the ceilings `ceilings_before` and `ceilings_after`. O(G log G) for G
    /// grants, after one walk of the symbols.
    fn boundary_grants(
        &mut self,
        ceilings_before: &BTreeMap<&'a str, Allowed<'a>>,
        ceilings_after: &BTreeMap<&'a str, Allowed<'a>>,
    ) {
        type Grants<'g> = BTreeMap<&'g str, BTreeSet<Granted<'g>>>;
        let (before, after) = (self.before, self.after);
        let grants = |side: &'a Snapshot, renamed: Option<&Names>| -> Grants<'a> {
            let mut out: Grants<'a> = BTreeMap::new();
            for entry in &side.body.facts.boundary_grants {
                let granted = out.entry(entry.boundary.as_str()).or_default();
                for grant in &entry.grants {
                    // A renamed handler is the same one.
                    let handler = grant.handler.as_deref().map(|name| {
                        let current = renamed.and_then(|names| names.current(name));
                        current.unwrap_or(name).to_owned()
                    });
                    for operation in &grant.operations {
                        step(1);
                        granted.insert((
                            grant.capability.as_str(),
                            operation.as_str(),
                            grant.provider.as_str(),
                            handler.clone(),
                        ));
                    }
                }
            }
            out
        };
        let old = grants(before, Some(&self.names));
        let new = grants(after, None);

        // The entries that covered a module that is gone, or that no entry covers now, or only
        // one above their own, across whose code no call is a grant any more.
        let present: BTreeSet<&str> = after.symbols.iter().filter_map(bound_module).collect();
        let covered: BTreeSet<&str> = before.symbols.iter().filter_map(bound_module).collect();
        let mut uncovered: BTreeSet<&str> = BTreeSet::new();
        for module in covered {
            step(1);
            let Some((key, _)) = nearest(ceilings_before, module) else {
                continue;
            };
            let still = present.contains(module)
                && nearest(ceilings_after, module).is_some_and(|(now, _)| covers(key, now));
            if !still {
                uncovered.insert(key);
            }
        }

        let none = BTreeSet::new();
        let boundaries: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for boundary in boundaries {
            let was = old.get(boundary).unwrap_or(&none);
            let is = new.get(boundary).unwrap_or(&none);
            step(was.len() + is.len());
            if was == is {
                continue;
            }
            // A binding that went where a narrowed one came, for one operation.
            let became_narrowed = |grant: &Granted<'a>| {
                let binding: Granted<'a> = (grant.0, grant.1, BINDING, None);
                let narrowed: Granted<'a> = (grant.0, grant.1, NARROWED, None);
                was.contains(&binding)
                    && !is.contains(&binding)
                    && is.contains(&narrowed)
                    && !was.contains(&narrowed)
            };
            let widened = is
                .difference(was)
                .any(|grant| grant.2 != NARROWED || !became_narrowed(grant));
            let mut narrowed = false;
            for grant in was.difference(is) {
                let (capability, operation, provider, _) = grant;
                let became = *provider == BINDING && became_narrowed(grant);
                if became || !uncovered.contains(boundary) {
                    narrowed = true;
                } else {
                    self.lost_grants.push(format!(
                        "@boundary.{boundary}: {capability}.{operation} by a {provider}"
                    ));
                }
            }
            let name = format!("@boundary.{boundary}");
            let subject = Subject {
                baseline: (ceilings_before.contains_key(boundary) || !was.is_empty())
                    .then_some(name.as_str()),
                current: (ceilings_after.contains_key(boundary) || !is.is_empty())
                    .then_some(name.as_str()),
            };
            for (found, category, verdict) in [
                (widened, Category::BoundaryGrantWidened, Verdict::Regression),
                (narrowed, Category::BoundaryGrantNarrowed, Verdict::Change),
            ] {
                if found {
                    self.fact(
                        category,
                        verdict,
                        subject,
                        Some(granted_value(was)),
                        Some(granted_value(is)),
                        None,
                    );
                }
            }
        }
        self.lost_grants.dedup();
    }

    /// The ceiling that binds each function and handler's operation whose code left the extent
    /// of its boundary: a move is a widening unless what binds it now allows no more. For code
    /// that stays in the extent, the entry's own change says it. Each pair of entries is
    /// compared once.
    fn moved_code(
        &mut self,
        old: &BTreeMap<&'a str, Allowed<'a>>,
        new: &BTreeMap<&'a str, Allowed<'a>>,
    ) {
        let sites = sites_of(self.after);
        let mut no_wider: BTreeMap<(&str, &str), bool> = BTreeMap::new();
        for (was, is) in std::mem::take(&mut self.matched) {
            step(1);
            // A function that took a predicate's name is new code.
            if bound_module(was).is_none() {
                self.came.push(is);
                continue;
            }
            // Without a ceiling the code was bound by none, the widest.
            let Some((key, ceiling)) = bound_module(was).and_then(|module| nearest(old, module))
            else {
                continue;
            };
            // A predicate that took the name can do nothing, and the code may be elsewhere.
            let Some(module) = bound_module(is) else {
                self.gone.push(was);
                continue;
            };
            if covers(key, module) {
                continue;
            }
            let now = nearest(new, module);
            if let Some((current, allowed)) = now
                && *no_wider.entry((key, current)).or_insert_with(|| {
                    step(allowed.len());
                    allowed.is_subset(ceiling)
                })
            {
                continue;
            }
            let value = |(key, ceiling): (&str, &Allowed<'_>)| json!({ "boundary": key, "ceiling": ceiling_value(ceiling) });
            self.fact(
                Category::CeilingWidened,
                Verdict::Regression,
                Subject {
                    baseline: Some(&was.name),
                    current: Some(&is.name),
                },
                Some(value((key, ceiling))),
                now.map(value),
                sites.get(is.name.as_str()).copied(),
            );
        }
    }

    /// Finds the code that a ceiling bound and that matches nothing, when new code is bound by no
    /// ceiling or by one that allows more. The new ceilings are joined first, so each old one is
    /// compared once, in time linear in the entries.
    fn unmatched_code(
        &mut self,
        old: &BTreeMap<&'a str, Allowed<'a>>,
        new: &BTreeMap<&'a str, Allowed<'a>>,
    ) {
        let mut unbound = false;
        let mut keys: BTreeSet<&str> = BTreeSet::new();
        let mut allowed: Allowed<'_> = BTreeSet::new();
        for module in self.came.iter().filter_map(|symbol| bound_module(symbol)) {
            step(1);
            match nearest(new, module) {
                None => unbound = true,
                Some((key, ceiling)) => {
                    if keys.insert(key) {
                        step(ceiling.len());
                        allowed.extend(ceiling);
                    }
                }
            }
        }
        let mut wider: BTreeMap<&str, bool> = BTreeMap::new();
        for symbol in &self.gone {
            step(1);
            let Some((key, ceiling)) = bound_module(symbol).and_then(|module| nearest(old, module))
            else {
                continue;
            };
            let wider = *wider.entry(key).or_insert_with(|| {
                step(ceiling.len());
                unbound || !allowed.is_subset(ceiling)
            });
            if wider {
                self.lost_ceiling.push(symbol.name.clone());
            }
        }
        self.lost_ceiling.sort_unstable();
    }

    /// `spec/33 §6` rule 2.
    fn trust(&mut self) {
        let digests = |side: &'a Snapshot| -> BTreeMap<&'a str, &'a str> {
            side.body
                .facts
                .tcb
                .trusted_modules
                .iter()
                .map(|trusted| {
                    step(1);
                    (trusted.module.as_str(), trusted.digest.as_str())
                })
                .collect()
        };
        let (old, new) = (digests(self.before), digests(self.after));
        let value = |digest: Option<&&str>| digest.map(|digest| json!({ "digest": digest }));
        let modules: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for module in modules {
            let (was, is) = (old.get(module), new.get(module));
            let (category, verdict) = match (was, is) {
                (None, _) => (Category::TrustedAdded, Verdict::Regression),
                (_, None) => (Category::TrustedRemoved, Verdict::Change),
                (Some(was), Some(is)) if was != is => {
                    (Category::TrustedChanged, Verdict::Regression)
                }
                _ => continue,
            };
            let name = format!("@module.{module}");
            let subject = Subject {
                baseline: was.map(|_| name.as_str()),
                current: is.map(|_| name.as_str()),
            };
            self.fact(category, verdict, subject, value(was), value(is), None);
        }
    }

    /// `spec/33 §6` rule 2: what each host premise is used for, as a multiset, with the symbol of
    /// a labeled operation by its current name.
    fn premises(&mut self) {
        let (before, after) = (self.before, self.after);
        let by_id = |side: &'a Snapshot| -> BTreeMap<&'a str, &'a [PremiseUse]> {
            let premises = side.body.facts.premises.iter();
            premises
                .map(|p| (p.id.as_str(), p.uses.as_slice()))
                .collect()
        };
        let (old, new) = (by_id(before), by_id(after));
        let (old_sites, new_sites) = (sites_of(before), sites_of(after));
        let key = |used: &PremiseUse| {
            canonical(&json!([
                used.host,
                used.capability,
                used.operation,
                used.label
            ]))
        };
        let value = |used: &PremiseUse, ordinal: usize| {
            Some(json!({
                "symbol": used.symbol,
                "capability": used.capability,
                "host": used.host,
                "operation": used.operation,
                "label": used.label.as_ref().map(|label| label.text.as_str()),
                "ordinal": ordinal,
            }))
        };
        let site = |used: &PremiseUse, sites: &BTreeMap<&str, &'a Site>| {
            let symbol = used.symbol.as_deref();
            symbol.and_then(|symbol| sites.get(symbol).copied())
        };
        let ids: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for id in ids {
            let names = &self.names;
            let was = multiset(
                old.get(id).copied().unwrap_or_default(),
                |used| {
                    let name = used.symbol.as_deref().unwrap_or_default();
                    names.current(name).unwrap_or(name)
                },
                key,
            );
            let is = multiset(
                new.get(id).copied().unwrap_or_default(),
                |used| used.symbol.as_deref().unwrap_or_default(),
                key,
            );
            let name = format!("@premise.{id}");
            for (place, &used) in &is {
                if !was.contains_key(place) {
                    self.fact(
                        Category::PremiseAdded,
                        Verdict::Regression,
                        Subject::both(&name),
                        None,
                        value(used, place.2),
                        site(used, &new_sites),
                    );
                }
            }
            for (place, &used) in &was {
                if !is.contains_key(place) {
                    self.fact(
                        Category::PremiseRemoved,
                        Verdict::Change,
                        Subject::both(&name),
                        value(used, place.2),
                        None,
                        site(used, &old_sites),
                    );
                }
            }
        }
    }

    /// Reports the items that one side has and the other does not: `added`, a regression, and
    /// `removed`, a change. An item of a symbol that the other side does not have counts too.
    #[allow(clippy::too_many_arguments)] // Each argument reads one part of an item.
    fn difference<T>(
        &mut self,
        sides: (&'a [T], &'a [T]),
        categories: (Category, Category),
        scope: &'static str,
        declaration: impl Fn(&'a T) -> &'a str,
        key: impl Fn(&'a T) -> String,
        value: impl Fn(&'a T, usize) -> Value,
        site: impl Fn(&'a T) -> &'a Site,
    ) {
        let names = std::mem::take(&mut self.names);
        // Every baseline item by the current name of its declaration. One that is gone keeps
        // its own, which no current symbol has: equal names always match.
        let old = multiset(
            sides.0,
            |item| {
                let name = declaration(item);
                names.current(name).unwrap_or(name)
            },
            &key,
        );
        let new = multiset(sides.1, &declaration, &key);
        let subject_of = |name: &'a str| if name.is_empty() { "@package" } else { name };
        for (place, &item) in &new {
            if old.contains_key(place) {
                continue;
            }
            let name = declaration(item);
            let subject = Subject {
                baseline: if name.is_empty() {
                    Some("@package")
                } else {
                    names.baseline(name)
                },
                current: Some(subject_of(name)),
            };
            self.push(
                categories.0,
                Verdict::Regression,
                Basis::Fact,
                subject,
                None,
                Some(value(item, place.2)),
                scope,
                Some(site(item)),
            );
        }
        for (place, &item) in &old {
            if new.contains_key(place) {
                continue;
            }
            let name = declaration(item);
            let subject = Subject {
                baseline: Some(subject_of(name)),
                current: if name.is_empty() {
                    Some("@package")
                } else {
                    names.current(name)
                },
            };
            self.push(
                categories.1,
                Verdict::Change,
                Basis::Fact,
                subject,
                Some(value(item, place.2)),
                None,
                scope,
                Some(site(item)),
            );
        }
        self.names = names;
    }

    /// `spec/33 §6` rule 3.
    fn escapes(&mut self) {
        let sides = (
            self.before.body.facts.escapes.as_slice(),
            self.after.body.facts.escapes.as_slice(),
        );
        self.difference(
            sides,
            (Category::CheckedAdded, Category::CheckedRemoved),
            FACT,
            |site| &site.declaration,
            |site| canonical(&site.predicate),
            |site, ordinal| {
                json!({ "predicate": site.predicate, "text": site.text, "ordinal": ordinal })
            },
            |site| &site.site,
        );
        let (was, is) = (
            self.before.body.project.checked_per_module,
            self.after.body.project.checked_per_module,
        );
        if was != is {
            let (category, verdict) = if is > was {
                (Category::BudgetRaised, Verdict::Regression)
            } else {
                (Category::BudgetLowered, Verdict::Change)
            };
            self.fact(
                category,
                verdict,
                Subject::both("@package"),
                Some(json!({ "checked_per_module": was })),
                Some(json!({ "checked_per_module": is })),
                None,
            );
        }
    }

    /// `spec/33 §6` rule 4.
    fn information(&mut self) {
        let (before, after) = (
            &self.before.body.facts.information,
            &self.after.body.facts.information,
        );
        self.difference(
            (
                before.policy_calls.as_slice(),
                after.policy_calls.as_slice(),
            ),
            (
                Category::DeclassificationAdded,
                Category::DeclassificationRemoved,
            ),
            CALL,
            |call| &call.declaration,
            |call| format!("{}\n{}", call.policy, call.text),
            |call, ordinal| json!({ "policy": call.policy, "text": call.text, "ordinal": ordinal }),
            |call| &call.site,
        );
        self.difference(
            (before.timing.as_slice(), after.timing.as_slice()),
            (Category::TimingAdded, Category::TimingRemoved),
            FACT,
            |site| &site.function,
            |site| format!("{}\n{}", site.construct, site.label),
            |site, ordinal| {
                json!({ "construct": site.construct, "label": site.label, "ordinal": ordinal })
            },
            |site| &site.site,
        );
        let policies = |side: &'a [Policy]| -> BTreeMap<&'a str, &'a Policy> {
            side.iter()
                .map(|policy| {
                    step(1);
                    (policy.name.as_str(), policy)
                })
                .collect()
        };
        let (old, new) = (policies(&before.policies), policies(&after.policies));
        let value = |policy: Option<&&Policy>| {
            policy.map(|policy| {
                json!({
                    "from": policy.from,
                    "to": policy.to,
                    "via": policy.via,
                    "purpose": policy.purpose,
                    "owner": policy.owner,
                })
            })
        };
        let names: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for name in names {
            let (was, is) = (old.get(name), new.get(name));
            let (category, verdict) = match (was, is) {
                (None, _) => (Category::PolicyAdded, Verdict::Change),
                (_, None) => (Category::PolicyRemoved, Verdict::Change),
                (Some(was), Some(is)) if was != is => {
                    (Category::PolicyChanged, Verdict::Regression)
                }
                _ => continue,
            };
            let subject = Subject {
                baseline: was.map(|_| name),
                current: is.map(|_| name),
            };
            self.fact(category, verdict, subject, value(was), value(is), None);
        }
        let categories = |side: &'a Snapshot| -> BTreeSet<&'a String> {
            side.body.project.categories.iter().collect()
        };
        let (old, new) = (categories(self.before), categories(self.after));
        for category in old.difference(&new) {
            step(1);
            self.fact(
                Category::LabelCategoryRemoved,
                Verdict::Regression,
                Subject::removed(&format!("@label.{category}")),
                Some(json!({ "category": category })),
                None,
                None,
            );
        }
        for category in new.difference(&old) {
            step(1);
            self.fact(
                Category::LabelCategoryAdded,
                Verdict::Change,
                Subject::added(&format!("@label.{category}")),
                None,
                Some(json!({ "category": category })),
                None,
            );
        }
    }

    /// `spec/33 §6` rule 4: the labels of the kinds, aliases and capabilities, by position. A
    /// label whose position the other side does not have is compared with nothing: the part
    /// `information` names its definition.
    fn definition_labels(&mut self) {
        let definitions = |side: &'a Snapshot| -> BTreeMap<&'a str, &'a Value> {
            let context = side.body.context.iter();
            context
                .filter(|definition| kind_of(definition) != Some("pred"))
                .map(|definition| (definition.name.as_str(), &definition.definition))
                .collect()
        };
        let (old, new) = (definitions(self.before), definitions(self.after));
        let value = |at: &str, place: &Place| {
            let label = place.label.as_ref().map(|label| label.text.as_str());
            Some(json!({ "position": at, "label": label }))
        };
        let names: BTreeSet<&str> = old.keys().chain(new.keys()).copied().collect();
        for name in names {
            step(1);
            let (was, is) = (old.get(name).copied(), new.get(name).copied());
            if was == is {
                continue;
            }
            let (Some(was), Some(is)) = (was.and_then(places), is.and_then(places)) else {
                self.unpaired_labels.push(name.to_owned());
                continue;
            };
            let mut unpaired = false;
            let positions: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
            for at in positions {
                let (before, after) = match (was.get(at), is.get(at)) {
                    (Some(before), Some(after)) => (before, after),
                    (one, other) => {
                        unpaired |= one.or(other).is_some_and(Place::restricts);
                        continue;
                    }
                };
                if before.label == after.label {
                    continue;
                }
                let raised = before.bounds == Bounds::Read
                    && after.bounds == Bounds::Read
                    && no_higher(before.label.as_ref(), after.label.as_ref());
                let (category, verdict) = if raised {
                    (Category::DefinitionLabelRaised, Verdict::Change)
                } else {
                    (Category::DefinitionLabelLowered, Verdict::Regression)
                };
                self.fact(
                    category,
                    verdict,
                    Subject::both(name),
                    value(at, before),
                    value(at, after),
                    None,
                );
            }
            if unpaired {
                self.unpaired_labels.push(name.to_owned());
            }
        }
    }

    /// `spec/33 §7` rule 2. Returns whether the verifiers differ.
    fn toolchain(&mut self) -> bool {
        let fields = |project: &'a Project| -> [(&'static str, Value); 6] {
            let lock = &project.lock;
            [
                (
                    "encoding_version",
                    Value::from(lock.encoding_version.as_str()),
                ),
                ("solver", Value::from(lock.solver.as_str())),
                ("solver_version", Value::from(lock.solver_version.as_str())),
                ("logic", Value::from(lock.logic.as_str())),
                ("step_budget", Value::from(lock.step_budget)),
                ("random_seed", Value::from(lock.random_seed)),
            ]
        };
        let old = fields(&self.before.body.project);
        let new = fields(&self.after.body.project);
        for ((field, was), (_, is)) in old.into_iter().zip(new) {
            if was != is {
                self.fact(
                    Category::LockChanged,
                    Verdict::Regression,
                    Subject::both(&format!("@lock.{field}")),
                    Some(was),
                    Some(is),
                    None,
                );
            }
        }
        let (was, is) = (self.before.header.package(), self.after.header.package());
        if was.edition != is.edition {
            self.fact(
                Category::EditionChanged,
                Verdict::Regression,
                Subject::both("@package"),
                Some(json!({ "edition": was.edition })),
                Some(json!({ "edition": is.edition })),
                None,
            );
        }
        let (was, is) = (&self.before.body.project, &self.after.body.project);
        for (field, was, is) in [
            ("profile", json!(was.profile), json!(is.profile)),
            ("max_memory", json!(was.max_memory), json!(is.max_memory)),
        ] {
            if was != is {
                self.fact(
                    Category::ProfileChanged,
                    Verdict::Regression,
                    Subject::both("@package"),
                    Some(json!({ field: was })),
                    Some(json!({ field: is })),
                    None,
                );
            }
        }
        let (was, is) = (self.before.header.tool(), self.after.header.tool());
        let changed = was != is;
        if changed {
            self.fact(
                Category::VerifierChanged,
                Verdict::Change,
                Subject::both("@package"),
                Some(json!({ "version": was.version, "solver": was.solver })),
                Some(json!({ "version": is.version, "solver": is.solver })),
                None,
            );
        }
        changed
    }

    /// `spec/33 §7` rule 3.
    fn requirements(&mut self) {
        let by_id = |side: &'a Snapshot| -> BTreeMap<&'a str, &'a Requirement> {
            side.body
                .facts
                .requirements
                .iter()
                .map(|requirement| {
                    step(1);
                    (requirement.id.as_str(), requirement)
                })
                .collect()
        };
        let (old, new) = (by_id(self.before), by_id(self.after));
        let whole = |requirement: &Requirement| {
            Some(json!({
                "status": requirement.status,
                "text": requirement.text,
                "source": requirement.source,
                "owner": requirement.owner,
            }))
        };
        for (id, was) in &old {
            let name = format!("@requirement.{id}");
            let Some(is) = new.get(id) else {
                self.fact(
                    Category::RequirementRemoved,
                    Verdict::Regression,
                    Subject::removed(&name),
                    whole(was),
                    None,
                    Some(&was.site),
                );
                continue;
            };
            self.requirement(&name, was, is);
        }
        for (id, is) in &new {
            if !old.contains_key(id) {
                self.fact(
                    Category::RequirementAdded,
                    Verdict::Change,
                    Subject::added(&format!("@requirement.{id}")),
                    None,
                    whole(is),
                    Some(&is.site),
                );
            }
        }
    }

    /// A requirement that both sides have.
    fn requirement(&mut self, name: &str, was: &Requirement, is: &Requirement) {
        // Activation is a person's decision, and a requirement that is no longer in force promises
        // less: either way is a regression.
        let status = if is.status == "active" {
            Category::RequirementActivated
        } else {
            Category::RequirementDeactivated
        };
        let fields = [
            (
                Category::RequirementTextChanged,
                Verdict::Regression,
                &was.text,
                &is.text,
            ),
            (status, Verdict::Regression, &was.status, &is.status),
            (
                Category::RequirementSourceChanged,
                Verdict::Regression,
                &was.source,
                &is.source,
            ),
            (
                Category::RequirementOwnerChanged,
                Verdict::Change,
                &was.owner,
                &is.owner,
            ),
        ];
        for (category, verdict, before, after) in fields {
            if before != after {
                self.fact(
                    category,
                    verdict,
                    Subject::both(name),
                    Some(Value::from(before.as_str())),
                    Some(Value::from(after.as_str())),
                    Some(&is.site),
                );
            }
        }
        // A renamed function still derives from the requirement.
        let derived: BTreeSet<&str> = is.derived.iter().map(String::as_str).collect();
        let mut kept = BTreeSet::new();
        let mut lost = false;
        for function in &was.derived {
            step(1);
            match self.names.current(function) {
                Some(current) if derived.contains(current) => {
                    kept.insert(current.to_owned());
                }
                _ => lost = true,
            }
        }
        let gained = derived.iter().any(|function| !kept.contains(*function));
        for (found, category, verdict) in [
            (lost, Category::DerivationLost, Verdict::Regression),
            (gained, Category::DerivationAdded, Verdict::Change),
        ] {
            if found {
                self.fact(
                    category,
                    verdict,
                    Subject::both(name),
                    Some(texts(&was.derived)),
                    Some(texts(&is.derived)),
                    Some(&is.site),
                );
            }
        }
    }

    /// The parts of the analysis (`spec/33 §10.2` rule 5), each once, in a fixed order. A part that
    /// is not compared names what the two snapshots record differently for it, so a weakening
    /// that no category states yet is never read as nothing.
    fn parts(&self) -> Vec<Part> {
        let (before, after) = (&self.before.body, &self.after.body);
        let current = |name: &str| self.names.current(name).unwrap_or(name).to_owned();
        let mut parts = Vec::new();

        let (was, is) = (self.before.header.package(), self.after.header.package());
        parts.push(if was.name == is.name {
            Part::complete("package")
        } else {
            Part::open(
                "package",
                DISAGREE,
                format!(
                    "the baseline is of the package {}, the current side of {}",
                    was.name, is.name
                ),
                Vec::new(),
            )
        });

        parts.push(Part {
            detail: Some(
                "functions, handlers' operations, predicates and lambdas; that a public kind, capability or predicate went is in the part definitions".to_owned(),
            ),
            ..Part::complete("symbols")
        });

        type Written<'v> = BTreeMap<String, (&'v Option<String>, &'v Value)>;
        let old: Written<'_> = before
            .signatures
            .iter()
            .map(|s| (current(&s.symbol), (&s.implements, &s.contract)))
            .collect();
        let new: Written<'_> = after
            .signatures
            .iter()
            .map(|s| (s.symbol.clone(), (&s.implements, &s.contract)))
            .collect();
        parts.push(Part::open(
            "contracts",
            OFF,
            "signatures, requires, ensures and fails are recorded and not compared",
            differing(&old, &new),
        ));

        let definitions = |side: &'a [Definition]| -> BTreeMap<String, &'a Value> {
            side.iter()
                .map(|definition| (definition.name.clone(), &definition.definition))
                .collect()
        };
        parts.push(Part::open(
            "definitions",
            OFF,
            "kinds, predicates and capabilities are recorded and not compared; whether one is public is not recorded",
            differing(&definitions(&before.context), &definitions(&after.context)),
        ));

        let assumed = |side: &'a [Assumption]| -> BTreeMap<String, &'a Assumption> {
            side.iter().map(|a| (a.capability.clone(), a)).collect()
        };
        parts.push(Part::open(
            "assumptions",
            OFF,
            "what each capability promises is recorded and not compared",
            differing(
                &assumed(&before.facts.assumptions),
                &assumed(&after.facts.assumptions),
            ),
        ));

        let old = before.project.contracts.iter();
        let new = after.project.contracts.iter();
        parts.push(Part::open(
            "contract_locks",
            OFF,
            "the locked clauses are recorded and not compared",
            differing(
                &old.map(|c| (current(&c.function), &c.uses)).collect(),
                &new.map(|c| (c.function.clone(), &c.uses)).collect(),
            ),
        ));

        // Terms written in two encodings are not one language (`spec/33 §2.2` rule 3).
        let encodings = (before.core != after.core)
            .then_some("the two sides write their terms in different versions of una.core or of the encoding, so equal terms may differ in meaning");
        let shared = shared_capabilities(self.before, self.after);
        // The capabilities of `shared` that a grant or a labeled operation names.
        let mut granted: BTreeSet<&String> = BTreeSet::new();
        let mut labeled: BTreeSet<&String> = BTreeSet::new();
        for facts in [&before.facts, &after.facts] {
            let grants = facts.boundary_grants.iter().flat_map(|b| &b.grants);
            granted.extend(grants.map(|grant| &grant.capability));
            let uses = facts.premises.iter().flat_map(|premise| &premise.uses);
            labeled.extend(uses.filter(|u| !u.host).map(|u| &u.capability));
        }
        let ambiguous = |names: BTreeSet<&String>| -> Vec<String> {
            step(names.len());
            let names = names.into_iter();
            names
                .filter(|name| shared.binary_search(name).is_ok())
                .cloned()
                .collect()
        };
        let (granted, labeled) = (ambiguous(granted), ambiguous(labeled));
        let mut detail = Vec::new();
        if !shared.is_empty() {
            detail.push("capabilities of one name in different modules are not told apart, since a uses entry is recorded without the capability's module");
        }
        if !self.lost_ceiling.is_empty() {
            detail.push("functions or handlers' operations that a ceiling bound are gone, and new ones are bound by none or by one that allows more; whether they are the same code is not known");
        }
        detail.push("code that was moved and edited at once, extracted, or whose body another symbol shares, is compared as new, so the ceiling that bound it before is not compared");
        let state = match encodings {
            Some(why) => {
                detail.insert(0, why);
                Some(DISAGREE)
            }
            None if !shared.is_empty() => Some(AMBIGUOUS),
            None if !self.lost_ceiling.is_empty() => Some(PARTIAL),
            None => None,
        };
        let detail = detail.join("; ");
        let mut differs = shared;
        differs.extend(self.lost_ceiling.iter().cloned());
        parts.push(match state {
            Some(state) => Part::open("authority", state, detail, differs),
            None => Part {
                detail: Some(detail),
                ..Part::complete("authority")
            },
        });
        let same_name = "capabilities of one name in different modules are not told apart";
        parts.push(if granted.is_empty() && self.lost_grants.is_empty() {
            Part::complete("boundary_grants")
        } else {
            let mut detail = Vec::new();
            if !granted.is_empty() {
                detail.push(same_name);
            }
            if !self.lost_grants.is_empty() {
                detail.push("these grants went with a module that their boundary covered, or that a wider entry or none covers now; whether its code is granted less was not compared");
            }
            let state = if granted.is_empty() {
                PARTIAL
            } else {
                AMBIGUOUS
            };
            let mut differs = granted;
            differs.extend(self.lost_grants.iter().cloned());
            Part::open("boundary_grants", state, detail.join("; "), differs)
        });
        // Another set of premises is another model of the host.
        let premises = |side: &'a Snapshot| -> BTreeMap<String, ()> {
            let premises = side.body.facts.premises.iter();
            premises.map(|premise| (premise.id.clone(), ())).collect()
        };
        let ids = differing(&premises(self.before), &premises(self.after));
        parts.push(if !ids.is_empty() {
            Part::open(
                "premises",
                DISAGREE,
                "the two sides do not list the same premises",
                ids,
            )
        } else if labeled.is_empty() {
            Part::complete("premises")
        } else {
            Part::open("premises", AMBIGUOUS, same_name, labeled)
        });
        parts.push(Part::complete("trust"));
        parts.push(match encodings {
            Some(detail) => Part::open("escapes", DISAGREE, detail, Vec::new()),
            None => Part::complete("escapes"),
        });
        let labels = "policy calls, policies, timing sites, label categories and the labels of kinds, aliases and capabilities are compared; a label at a position that only one side has, or in a definition that only one side has, is not compared, one in a signature is in the part contracts, and one in a handler's parameters or in a body is not recorded";
        parts.push(Part::open(
            "information",
            if encodings.is_some() {
                DISAGREE
            } else {
                PARTIAL
            },
            encodings.map_or(labels.to_owned(), |why| format!("{labels}; {why}")),
            self.unpaired_labels.clone(),
        ));

        type Proofs<'v> = BTreeMap<String, Vec<[&'v str; 4]>>;
        let proofs = |side: &'a [ObligationFact], old: bool| -> Proofs<'a> {
            let mut out: Proofs<'a> = BTreeMap::new();
            for o in side {
                step(1);
                let name = if old {
                    current(&o.declaration)
                } else {
                    o.declaration.clone()
                };
                out.entry(name)
                    .or_default()
                    .push([&o.kind, &o.goal, &o.status, &o.query]);
            }
            for proofs in out.values_mut() {
                proofs.sort_unstable();
            }
            out
        };
        parts.push(Part::open(
            "obligations",
            OFF,
            "the obligations are counted by status and not compared",
            differing(
                &proofs(&before.obligations, true),
                &proofs(&after.obligations, false),
            ),
        ));
        parts.push(Part::complete("toolchain"));
        parts.push(Part::complete("requirements"));
        parts.push(Part::open(
            "requirement.traceability",
            OFF,
            "the build report does not state it",
            Vec::new(),
        ));
        parts.push(Part::open(
            "requirement.tests",
            OFF,
            "the build report does not state which tests a requirement has",
            Vec::new(),
        ));
        let counts = |coverage: &Coverage| {
            BTreeMap::from([
                ("coverage.pub_functions".to_owned(), coverage.pub_functions),
                ("coverage.with_ensures".to_owned(), coverage.with_ensures),
                (
                    "coverage.with_derived_from".to_owned(),
                    coverage.with_derived_from,
                ),
                (
                    "coverage.trivial_ensures".to_owned(),
                    coverage.trivial_ensures,
                ),
            ])
        };
        parts.push(Part::open(
            "specification_quality",
            OFF,
            "the counts of the build report's coverage are recorded and not compared; it states no findings by contract",
            differing(&counts(&before.facts.coverage), &counts(&after.facts.coverage)),
        ));

        let files = differing(&settings(&before.project), &settings(&after.project));
        parts.push(if files.is_empty() {
            Part::complete("project_files")
        } else {
            Part::open(
                "project_files",
                PARTIAL,
                "these files differ; their grants, boundaries, locked contracts, trusted modules, escape budget, labels, profile, memory limit and solver section are recorded, and nothing else in them is, such as the entry, drive and serve settings",
                files,
            )
        });
        parts.push(Part::complete("policy_files"));
        parts.push(if before.approvals.is_some() && after.approvals.is_some() {
            Part::complete("approvals")
        } else {
            Part::open(
                "approvals",
                OFF,
                "a side has an approvals file, whose entries are not read",
                Vec::new(),
            )
        });

        parts.push(Part::complete("profile"));

        let channels = |side: &'a [String]| -> BTreeMap<String, ()> {
            side.iter().map(|channel| (channel.clone(), ())).collect()
        };
        let channels = differing(
            &channels(&before.facts.out_of_model),
            &channels(&after.facts.out_of_model),
        );
        parts.push(if channels.is_empty() {
            Part::complete("out_of_model")
        } else {
            Part::open(
                "out_of_model",
                OFF,
                "the two sides leave different channels outside the verification model",
                channels,
            )
        });

        parts.push(match self.after.unproven_note() {
            None => Part::complete("check"),
            Some(note) => Part::open("check", ("partial", "check_failed"), note, Vec::new()),
        });
        parts
    }

    /// `spec/33 §7` rule 7: the policy files, by digest.
    fn policy_files(&mut self) {
        for (names, category, verdict) in [
            (
                QUALITY_FILES,
                Category::QualityChanged,
                Verdict::ReviewRequired,
            ),
            (APPROVALS_FILES, Category::ApprovalsChanged, Verdict::Change),
        ] {
            let digests = |side: &'a Snapshot| -> BTreeMap<&'a str, &'a str> {
                side.body
                    .project
                    .files
                    .iter()
                    .filter(|file| names.contains(&file.name.as_str()))
                    .map(|file| (file.name.as_str(), file.digest.as_str()))
                    .collect()
            };
            let (was, is) = (digests(self.before), digests(self.after));
            if was != is {
                self.push(
                    category,
                    verdict,
                    Basis::Fact,
                    Subject::both("@package"),
                    Some(json!(was)),
                    Some(json!(is)),
                    DIGEST,
                    None,
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "compare_tests.rs"]
mod tests;
