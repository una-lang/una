//! `una.guarantee-snapshot/1` (`spec/33 §2.2`): the facts and contracts of a package that the
//! guarantee diff compares.
//!
//! A snapshot is untrusted input (`spec/33 §11` rule 2). The reader takes only what the writer
//! writes: it bounds the file's size and nesting, refuses an unknown key, an unsorted or
//! repeated entry, and any text that is not, byte for byte, what writing the value it read
//! gives. So a key left out or written twice is an error, never a default.

use std::fmt;

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::canonical::sha256_hex;
use super::gather::APPROVALS_FILES;
use super::step;
use crate::snapshot::{
    Document, Fingerprint, Header, HeaderError, OwnKeys, PackageId, Schema, Symbol, SymbolEntry,
    SymbolKind, Tool,
};

/// The largest snapshot file the reader reads, in bytes.
pub(crate) const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The encoding of `spec/12 §4` that the terms of a snapshot are written for.
pub(crate) const ENCODING: &str = "una-smt-1";

/// A range of a source file: its path in the package, and the line and column of its start and
/// of its end, as `una.core/1` writes a span.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Site {
    pub(crate) file: String,
    pub(crate) start: [u32; 2],
    pub(crate) end: [u32; 2],
}

/// A project file and the SHA-256 of its bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectFile {
    pub(crate) name: String,
    pub(crate) digest: String,
}

/// The operations of one capability that a ceiling allows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ceiling {
    pub(crate) capability: String,
    pub(crate) operations: Vec<String>,
}

/// A boundary module and its ceiling (ADR 0093).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Boundary {
    pub(crate) module: String,
    pub(crate) ceiling: Vec<Ceiling>,
}

/// A locked function and its `uses` clauses as written (ADR 0092 rule 8).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Contract {
    pub(crate) function: String,
    pub(crate) uses: Vec<String>,
}

/// The fields of the verifier's lock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lock {
    pub(crate) encoding_version: String,
    pub(crate) solver: String,
    pub(crate) solver_version: String,
    pub(crate) logic: String,
    pub(crate) step_budget: u64,
    pub(crate) random_seed: u64,
}

/// What the project files say (`spec/33 §2.2` rule 2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Project {
    /// The project files that exist, by name.
    pub(crate) files: Vec<ProjectFile>,
    pub(crate) profile: String,
    pub(crate) max_memory: Option<u64>,
    /// The grants, sorted, or `null` when the manifest lists none, which is not an empty list:
    /// an empty list grants nothing, and no list leaves the package unchecked against one.
    pub(crate) grants: Option<Vec<String>>,
    pub(crate) boundaries: Vec<Boundary>,
    pub(crate) contracts: Vec<Contract>,
    pub(crate) trusted: Vec<String>,
    pub(crate) checked_per_module: u64,
    pub(crate) categories: Vec<String>,
    pub(crate) lock: Lock,
    /// Empty: a package with dependencies has no snapshot yet (`una.core/2`, ADR 0122 rule 59).
    pub(crate) dependencies: Vec<Value>,
}

/// The versions the terms are written in (`spec/33 §2.2` rule 3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CoreVersion {
    pub(crate) schema: String,
    pub(crate) encoding: String,
}

/// The signature and the contract of a function or of a handler's operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Signature {
    pub(crate) symbol: String,
    pub(crate) public: bool,
    /// The capability operation that a handler's operation implements, whose contract it has.
    pub(crate) implements: Option<String>,
    /// The header in the forms of `una.core/1`, without spans.
    pub(crate) contract: Value,
    pub(crate) site: Site,
}

/// A kind, predicate or capability that a contract may name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Definition {
    pub(crate) name: String,
    pub(crate) fingerprint: String,
    pub(crate) definition: Value,
}

/// A proof obligation and its outcome (`spec/33 §2.2` rule 5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObligationFact {
    pub(crate) declaration: String,
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) goal: String,
    pub(crate) status: String,
    pub(crate) reason: Option<String>,
    pub(crate) query: String,
}

/// A label (`spec/07 §2`): its level by its place in the order, and its sets, sorted. Its order
/// in Rust only sorts entries; it is not the order of labels.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelFact {
    /// `public` 0, `internal` 1, `confidential` 2, `secret` 3, `restricted` 4.
    pub(crate) level: u8,
    pub(crate) categories: Vec<String>,
    pub(crate) symbols: Vec<String>,
    /// The label as the language writes it.
    pub(crate) text: String,
}

/// A condition on an operation (ADR 0092): its term, and its text for a reader.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Condition {
    pub(crate) term: Value,
    pub(crate) text: String,
}

/// An operation that a `uses` entry allows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Operation {
    pub(crate) name: String,
    /// The label it gives, or `null` for `public`.
    pub(crate) label: Option<LabelFact>,
    pub(crate) condition: Option<Condition>,
}

/// One entry of `uses`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UseFact {
    pub(crate) binding: String,
    pub(crate) capability: String,
    /// Whether the capability is the host's.
    pub(crate) host: bool,
    pub(crate) operations: Vec<Operation>,
}

/// The authority of a function or of a handler, by its qualified name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Authority {
    pub(crate) name: String,
    pub(crate) public: bool,
    pub(crate) inferred: bool,
    pub(crate) uses: Vec<UseFact>,
    /// The parameters of its `uses of` clauses (ADR 0062).
    pub(crate) uses_of: Vec<String>,
}

/// What the calls of the package grant a boundary by one provider (ADR 0093 rule 16).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundaryGrant {
    /// The capability as the build report names it: with its module when the program has
    /// another of its name.
    pub(crate) capability: String,
    /// `binding`, `narrowed binding` or `handler`.
    pub(crate) provider: String,
    /// The handler's qualified name, for a handler.
    pub(crate) handler: Option<String>,
    pub(crate) operations: Vec<String>,
}

/// What the calls of the package grant the boundary of one key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundaryGrants {
    pub(crate) boundary: String,
    pub(crate) grants: Vec<BoundaryGrant>,
}

/// A use of the host that a premise rests on: an operation of a host capability, with no symbol
/// and no label, or for H5 a labeled operation of a function or a handler.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PremiseUse {
    pub(crate) symbol: Option<String>,
    pub(crate) capability: String,
    /// Whether the capability is the host's.
    pub(crate) host: bool,
    pub(crate) operation: String,
    pub(crate) label: Option<LabelFact>,
}

/// A premise on the host (ADR 0094 rule 5), by its id, and what the package uses it for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Premise {
    pub(crate) id: String,
    /// Sorted. A use of H5 that two bindings of one symbol make is here twice.
    pub(crate) uses: Vec<PremiseUse>,
}

/// A policy call. `declaration` is the function, handler operation or predicate that holds it,
/// or `@test.<module>.<name>` for a test.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PolicyCall {
    pub(crate) declaration: String,
    pub(crate) policy: String,
    /// The call as written, on one line.
    pub(crate) text: String,
    pub(crate) site: Site,
}

/// A policy declaration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Policy {
    pub(crate) name: String,
    pub(crate) from: Value,
    pub(crate) to: Value,
    pub(crate) via: String,
    pub(crate) purpose: String,
    pub(crate) owner: String,
}

/// A site whose deadline turns timing into values (ADR 0116 rule 21). `function` is empty
/// outside a function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Timing {
    pub(crate) function: String,
    pub(crate) construct: String,
    pub(crate) label: String,
    pub(crate) site: Site,
}

/// The facts of information flow.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Information {
    pub(crate) policy_calls: Vec<PolicyCall>,
    pub(crate) policies: Vec<Policy>,
    pub(crate) timing: Vec<Timing>,
}

/// A `checked` site: its predicate as a term over `it`, and the text of the construct.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CheckedSite {
    pub(crate) declaration: String,
    pub(crate) predicate: Value,
    pub(crate) text: String,
    pub(crate) site: Site,
}

/// What a capability declaration assumes of the environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Assumption {
    pub(crate) capability: String,
    pub(crate) operations: Vec<String>,
    pub(crate) ensures: Vec<String>,
}

/// A trusted module, with the SHA-256 of its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TrustedModule {
    pub(crate) module: String,
    pub(crate) lines: usize,
    pub(crate) digest: String,
}

/// The trusted base of the package.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tcb {
    pub(crate) trusted_modules: Vec<TrustedModule>,
    pub(crate) host_capabilities: Vec<String>,
}

/// A requirement (`spec/08 §1`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Requirement {
    pub(crate) id: String,
    pub(crate) status: String,
    pub(crate) text: String,
    pub(crate) source: String,
    pub(crate) owner: String,
    pub(crate) derived: Vec<String>,
    pub(crate) site: Site,
}

/// The counts of `coverage` (`spec/13 §6`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Coverage {
    pub(crate) pub_functions: usize,
    pub(crate) with_ensures: usize,
    pub(crate) with_derived_from: usize,
    pub(crate) trivial_ensures: usize,
}

/// The facts of the build report (`spec/33 §2.2` rule 6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Facts {
    pub(crate) authority: Vec<Authority>,
    pub(crate) handler_authority: Vec<Authority>,
    pub(crate) boundary_grants: Vec<BoundaryGrants>,
    pub(crate) information: Information,
    pub(crate) escapes: Vec<CheckedSite>,
    pub(crate) assumptions: Vec<Assumption>,
    pub(crate) premises: Vec<Premise>,
    pub(crate) tcb: Tcb,
    pub(crate) requirements: Vec<Requirement>,
    pub(crate) coverage: Coverage,
    pub(crate) out_of_model: Vec<String>,
}

/// The keys of a guarantee snapshot after its header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Body {
    pub(crate) project: Project,
    pub(crate) core: CoreVersion,
    pub(crate) signatures: Vec<Signature>,
    pub(crate) context: Vec<Definition>,
    pub(crate) obligations: Vec<ObligationFact>,
    pub(crate) facts: Facts,
    /// The approvals of the package: empty without an approvals file, `null` when it has one,
    /// whose entries this release does not read (slice #1319).
    pub(crate) approvals: Option<Vec<Value>>,
}

/// A guarantee snapshot: the shared header, the symbols with their runs of `let`s, sorted by
/// name, and the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) header: Header,
    pub(crate) symbols: Vec<Symbol>,
    pub(crate) body: Body,
}

/// A snapshot with the text it is written as and the SHA-256 of that text.
#[derive(Clone, Debug)]
pub(crate) struct Sealed {
    pub(crate) snapshot: Snapshot,
    pub(crate) text: String,
    pub(crate) digest: String,
}

/// Why a text is not a guarantee snapshot.
#[derive(Debug)]
pub(crate) enum ReadError {
    /// It is larger than [`MAX_BYTES`].
    Size,
    /// It is not UTF-8.
    Encoding,
    /// It is not JSON of the document's shape: an unknown key, a wrong type, or a nesting past
    /// the parser's limit.
    Shape(serde_json::Error),
    /// Its `schema` is another one.
    Schema(String),
    /// Its header is not valid.
    Header(HeaderError),
    /// A value is not of the form this key takes.
    Value(&'static str),
    /// The entries under this key are not sorted, or one is repeated.
    Order(&'static str),
    /// The text is not what the writer writes for the value it holds.
    NotCanonical,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Size => write!(
                f,
                "it is larger than {MAX_BYTES} bytes, the limit of a snapshot"
            ),
            ReadError::Encoding => write!(f, "it is not UTF-8"),
            ReadError::Shape(error) => {
                write!(f, "it is not a document of `una diff snapshot`: {error}")
            }
            ReadError::Schema(schema) => write!(
                f,
                "its schema is `{schema}`, not `{}`",
                Schema::Guarantee.as_str()
            ),
            ReadError::Header(error) => write!(f, "{error}"),
            ReadError::Value(key) => write!(f, "a value of `{key}` is not of its form"),
            ReadError::Order(key) => {
                write!(
                    f,
                    "the entries of `{key}` are not sorted, or one is repeated"
                )
            }
            ReadError::NotCanonical => {
                write!(f, "it is not written as `una diff snapshot` writes it")
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// The document as it is read, before its header is checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    schema: String,
    tool: Tool,
    package: PackageId,
    source_digest: String,
    date: String,
    symbols: Vec<RawSymbol>,
    project: Project,
    core: CoreVersion,
    signatures: Vec<Signature>,
    context: Vec<Definition>,
    obligations: Vec<ObligationFact>,
    facts: Facts,
    approvals: Option<Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSymbol {
    kind: String,
    name: String,
    fingerprint: String,
    /// Absent when empty.
    #[serde(default)]
    runs: Vec<String>,
}

/// The one key that says what the rest is.
#[derive(Deserialize)]
struct Head {
    schema: String,
}

/// The writer's view of a snapshot: the keys it adds to the shared header.
struct Own<'a>(&'a Snapshot);

impl OwnKeys for Own<'_> {
    fn symbol_keys<M: SerializeMap>(
        &self,
        symbol: &SymbolEntry,
        map: &mut M,
    ) -> Result<(), M::Error> {
        let found = self
            .0
            .symbols
            .binary_search_by(|other| other.name.cmp(&symbol.name));
        if let Some(own) = found.ok().and_then(|index| self.0.symbols.get(index))
            && !own.runs.is_empty()
        {
            map.serialize_entry("runs", &own.runs)?;
        }
        Ok(())
    }

    fn after_symbols<M: SerializeMap>(&self, map: &mut M) -> Result<(), M::Error> {
        let body = &self.0.body;
        map.serialize_entry("project", &body.project)?;
        map.serialize_entry("core", &body.core)?;
        map.serialize_entry("signatures", &body.signatures)?;
        map.serialize_entry("context", &body.context)?;
        map.serialize_entry("obligations", &body.obligations)?;
        map.serialize_entry("facts", &body.facts)?;
        map.serialize_entry("approvals", &body.approvals)
    }
}

/// Whether the keys `key` gives never decrease: the order of a list that is no set, such as the
/// calls of one policy at one place.
fn ordered<T, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> bool {
    step(items.len());
    items.windows(2).all(|pair| match pair {
        [a, b] => key(a) <= key(b),
        _ => true,
    })
}

/// Whether the keys `key` gives are strictly increasing: sorted, and none repeated.
fn increasing<T, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> bool {
    step(items.len());
    items.windows(2).all(|pair| match pair {
        [a, b] => key(a) < key(b),
        _ => true,
    })
}

impl Snapshot {
    /// How many of its obligations are not proven.
    pub(crate) fn unproven(&self) -> usize {
        let obligations = self.body.obligations.iter();
        obligations.filter(|o| o.status != "proven").count()
    }

    /// What to say of the obligations that are not proven, when there are any.
    pub(crate) fn unproven_note(&self) -> Option<String> {
        match self.unproven() {
            0 => None,
            1 => Some("1 obligation of the current package is not proven".to_owned()),
            count => Some(format!(
                "{count} obligations of the current package are not proven"
            )),
        }
    }

    /// The document, on one line and without the final line feed.
    fn text(&self) -> Result<String, serde_json::Error> {
        una_diag::json_text(&Document {
            schema: Schema::Guarantee,
            header: &self.header,
            own: &Own(self),
        })
    }

    /// The order of every list that is a set, which the comparison reads as one.
    fn check_order(&self) -> Result<(), ReadError> {
        let body = &self.body;
        let facts = &body.facts;
        let project = &body.project;
        let unique = |items: &[String]| increasing(items, |item: &String| item.clone());
        let checks = [
            ("symbols", increasing(&self.symbols, |s| s.name.clone())),
            ("files", increasing(&project.files, |f| f.name.clone())),
            ("grants", project.grants.as_deref().is_none_or(unique)),
            (
                "boundaries",
                increasing(&project.boundaries, |b| b.module.clone()),
            ),
            (
                "contracts",
                increasing(&project.contracts, |c| c.function.clone()),
            ),
            ("trusted", unique(&project.trusted)),
            ("categories", unique(&project.categories)),
            (
                "signatures",
                increasing(&body.signatures, |s| s.symbol.clone()),
            ),
            ("context", increasing(&body.context, |d| d.name.clone())),
            (
                "authority",
                increasing(&facts.authority, |a| a.name.clone()),
            ),
            (
                "handler_authority",
                increasing(&facts.handler_authority, |a| a.name.clone()),
            ),
            (
                "boundary_grants",
                increasing(&facts.boundary_grants, |b| b.boundary.clone())
                    && facts.boundary_grants.iter().all(|boundary| {
                        increasing(&boundary.grants, |g| {
                            (g.capability.clone(), g.provider.clone(), g.handler.clone())
                        }) && boundary.grants.iter().all(|g| unique(&g.operations))
                    }),
            ),
            (
                "premises",
                increasing(&facts.premises, |p| p.id.clone())
                    && facts
                        .premises
                        .iter()
                        .all(|premise| ordered(&premise.uses, PremiseUse::clone)),
            ),
            (
                "policies",
                increasing(&facts.information.policies, |p| p.name.clone()),
            ),
            (
                "assumptions",
                increasing(&facts.assumptions, |a| a.capability.clone()),
            ),
            (
                "trusted_modules",
                increasing(&facts.tcb.trusted_modules, |t| t.module.clone()),
            ),
            ("host_capabilities", unique(&facts.tcb.host_capabilities)),
            (
                "requirements",
                increasing(&facts.requirements, |r| r.id.clone()),
            ),
            (
                "derived",
                facts.requirements.iter().all(|r| unique(&r.derived)),
            ),
            (
                "ceiling",
                project.boundaries.iter().all(|boundary| {
                    increasing(&boundary.ceiling, |c| c.capability.clone())
                        && boundary.ceiling.iter().all(|c| unique(&c.operations))
                }),
            ),
            (
                "uses",
                facts
                    .authority
                    .iter()
                    .chain(&facts.handler_authority)
                    .all(|authority| {
                        increasing(&authority.uses, |u| {
                            (u.binding.clone(), u.capability.clone(), u.host)
                        }) && authority
                            .uses
                            .iter()
                            .all(|u| increasing(&u.operations, |o| o.name.clone()))
                            && unique(&authority.uses_of)
                    }),
            ),
            (
                "escapes",
                ordered(&facts.escapes, |e| (e.site.clone(), e.declaration.clone())),
            ),
            (
                "policy_calls",
                ordered(&facts.information.policy_calls, |c| {
                    (c.site.clone(), c.declaration.clone())
                }),
            ),
            (
                "timing",
                ordered(&facts.information.timing, |t| {
                    (t.site.clone(), t.construct.clone())
                }),
            ),
            (
                "obligations",
                ordered(&body.obligations, |o| (o.declaration.clone(), o.id.clone())),
            ),
        ];
        match checks.into_iter().find(|(_, sorted)| !sorted) {
            Some((key, _)) => Err(ReadError::Order(key)),
            None => Ok(()),
        }
    }

    /// The snapshot with its text and digest. The text is read back and must give this
    /// snapshot: one that no later run could read as a baseline is refused here, where it can
    /// still be corrected. O(n log n) in the size of the document.
    pub(crate) fn seal(self) -> Result<Sealed, ReadError> {
        let mut text = self.text().map_err(ReadError::Shape)?;
        text.push('\n');
        let sealed = read(text.into_bytes())?;
        if sealed.snapshot != self {
            return Err(ReadError::NotCanonical);
        }
        Ok(sealed)
    }
}

/// Reads a snapshot's bytes.
pub(crate) fn read(bytes: Vec<u8>) -> Result<Sealed, ReadError> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_BYTES {
        return Err(ReadError::Size);
    }
    step(bytes.len());
    let digest = sha256_hex(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| ReadError::Encoding)?;
    let head: Head = serde_json::from_str(&text).map_err(ReadError::Shape)?;
    if head.schema != Schema::Guarantee.as_str() {
        return Err(ReadError::Schema(head.schema));
    }
    let raw: Raw = serde_json::from_str(&text).map_err(ReadError::Shape)?;
    let mut symbols = Vec::with_capacity(raw.symbols.len());
    for symbol in raw.symbols {
        let runs: Option<Vec<Fingerprint>> = symbol
            .runs
            .iter()
            .map(|run| Fingerprint::from_hex(run))
            .collect();
        symbols.push(Symbol {
            kind: SymbolKind::from_name(&symbol.kind).ok_or(ReadError::Value("kind"))?,
            name: symbol.name,
            fingerprint: Fingerprint::from_hex(&symbol.fingerprint)
                .ok_or(ReadError::Value("fingerprint"))?,
            runs: runs.ok_or(ReadError::Value("runs"))?,
        });
    }
    if !raw.project.dependencies.is_empty() {
        return Err(ReadError::Value("dependencies"));
    }
    // Without an approvals file there is no approval, and the entries of one are not read: any
    // other pair would show as approvals that were compared.
    let approvals_file = raw
        .project
        .files
        .iter()
        .any(|file| APPROVALS_FILES.contains(&file.name.as_str()));
    let approvals = match &raw.approvals {
        Some(entries) => entries.is_empty() && !approvals_file,
        None => approvals_file,
    };
    if !approvals {
        return Err(ReadError::Value("approvals"));
    }
    let entries = symbols
        .iter()
        .map(|symbol| SymbolEntry {
            kind: symbol.kind,
            name: symbol.name.clone(),
            fingerprint: symbol.fingerprint,
        })
        .collect();
    let header = Header::new(raw.tool, raw.package, raw.source_digest, raw.date, entries)
        .map_err(ReadError::Header)?;
    let snapshot = Snapshot {
        header,
        symbols,
        body: Body {
            project: raw.project,
            core: raw.core,
            signatures: raw.signatures,
            context: raw.context,
            obligations: raw.obligations,
            facts: raw.facts,
            approvals: raw.approvals,
        },
    };
    snapshot.check_order()?;
    // `raw.schema` was checked as the head's. The final line feed is the writer's.
    let written = snapshot.text().map_err(ReadError::Shape)?;
    if raw.schema != Schema::Guarantee.as_str() || text.strip_suffix('\n') != Some(written.as_str())
    {
        return Err(ReadError::NotCanonical);
    }
    Ok(Sealed {
        snapshot,
        text,
        digest,
    })
}
