//! The guarantee snapshot of a package that was checked at tier 1 (`spec/33 §2.2`).
//!
//! The facts are the compiler's: the build report's, from the function that builds it, and
//! those of Core IR, the manifest and the lock where a comparison needs a symbol or a term that
//! the report leaves out. Nothing here is decided, and no value of a run is read.
//!
//! Cost: one walk of the program's Core and of its trees, and O(F log F) to sort the F facts.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{self, Read};
use std::path::Path;

use serde_json::Value;
use una_core::{CapOp, Decl, HOST_MODULE, Program};
use una_syntax::Span;
use una_syntax::ast::DeclKind;

use super::canonical::{digest, sha256_hex};
use super::document::{
    Assumption, Authority, Body, Boundary, BoundaryGrant, BoundaryGrants, Ceiling, CheckedSite,
    Condition, Contract, CoreVersion, Coverage, Definition, ENCODING, Facts, Information,
    LabelFact, Lock, MAX_BYTES, ObligationFact, Operation, Policy, PolicyCall, Premise, PremiseUse,
    Project, ProjectFile, ReadError, Requirement, Sealed, Signature, Site, Snapshot, Tcb, Timing,
    TrustedModule, UseFact,
};
use super::step;
use crate::contract::Modules;
use crate::core_json::{self, Terms};
use crate::report::Sites;
use crate::snapshot::{CollectError, Tool, collect_analyzed, read_as_written};
use crate::verification::{Verification, lock_of, package_root};
use crate::{Analysis, ExitStatus, Package};

/// The policy files a snapshot records by digest, when the package root holds them
/// (`spec/33 §2.2` rule 2).
const POLICY_FILES: [&str; 4] = [
    "guarantees.toml",
    "guarantees.una",
    "quality.toml",
    "quality.una",
];

/// The approvals files among [`POLICY_FILES`].
pub(crate) const APPROVALS_FILES: [&str; 2] = ["guarantees.toml", "guarantees.una"];

/// The quality configuration files among [`POLICY_FILES`].
pub(crate) const QUALITY_FILES: [&str; 2] = ["quality.toml", "quality.una"];

/// The largest policy file read, in bytes.
const MAX_POLICY_BYTES: u64 = 16 * 1024 * 1024;

/// Why a package has no snapshot.
#[derive(Debug)]
pub(crate) enum GatherError {
    /// Its header could not be collected.
    Collect(CollectError),
    /// A value could not be encoded.
    Encode(serde_json::Error),
    /// A project file could not be read as it is written.
    File(String, String),
    /// Its document could not be read back.
    Seal(ReadError),
}

impl fmt::Display for GatherError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GatherError::Collect(error) => write!(f, "{error}"),
            GatherError::Encode(error) => {
                write!(f, "internal error: encoding the snapshot failed: {error}")
            }
            GatherError::File(name, problem) => write!(f, "`{name}` cannot be read: {problem}"),
            GatherError::Seal(ReadError::Size) => write!(
                f,
                "the package is too large for a guarantee snapshot: its snapshot would be larger than {MAX_BYTES} bytes, the limit of the format, so `una diff` cannot compare the package"
            ),
            GatherError::Seal(error) => write!(
                f,
                "the package's snapshot cannot be used as a baseline: {error}"
            ),
        }
    }
}

impl std::error::Error for GatherError {}

impl From<CollectError> for GatherError {
    fn from(error: CollectError) -> Self {
        GatherError::Collect(error)
    }
}

impl From<serde_json::Error> for GatherError {
    fn from(error: serde_json::Error) -> Self {
        GatherError::Encode(error)
    }
}

impl GatherError {
    /// The exit status it ends a command with: a package or a file that a snapshot cannot
    /// describe is a problem of the invocation, and anything else is a bug (`spec/13 §5`).
    pub(crate) fn status(&self) -> ExitStatus {
        match self {
            GatherError::Collect(
                CollectError::SingleFile
                | CollectError::Dependencies
                | CollectError::Manifest(_)
                | CollectError::NotChecked(_)
                | CollectError::NotBytes(_),
            )
            | GatherError::File(..)
            | GatherError::Seal(ReadError::Size | ReadError::Shape(_)) => ExitStatus::Usage,
            GatherError::Collect(
                CollectError::Generated(_) | CollectError::Fingerprint(_) | CollectError::Header(_),
            )
            | GatherError::Encode(_)
            | GatherError::Seal(_) => ExitStatus::Internal,
        }
    }
}

/// Text on one line, for a reader.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The snapshot of `package`, checked as `analysis`, verified as `verification` and with the
/// trivial clauses `trivial`, sealed. Runs on the caller's stack, which must be the large one.
pub(crate) fn gather(
    package: &Package,
    analysis: &Analysis,
    verification: &Verification,
    trivial: &BTreeSet<(String, Span)>,
    tool: Tool,
    date: String,
) -> Result<Sealed, GatherError> {
    let collected = collect_analyzed(package, analysis, tool, date)?;
    let gatherer = Gatherer {
        package,
        analysis,
        modules: Modules {
            sources: &package.sources,
            interner: &analysis.interner,
            trees: &analysis.trees,
            mounts: &analysis.mounts,
        },
        terms: Terms::default(),
    };
    let project = gatherer.project()?;
    let approvals = if project
        .files
        .iter()
        .any(|file| APPROVALS_FILES.contains(&file.name.as_str()))
    {
        None
    } else {
        Some(Vec::new())
    };
    let snapshot = Snapshot {
        header: collected.header().clone(),
        symbols: collected.symbols().to_vec(),
        body: Body {
            project,
            core: CoreVersion {
                schema: core_json::SCHEMA.to_owned(),
                encoding: ENCODING.to_owned(),
            },
            signatures: gatherer.signatures()?,
            context: gatherer.context()?,
            obligations: obligations(verification),
            facts: gatherer.facts(trivial)?,
            approvals,
        },
    };
    snapshot.seal().map_err(GatherError::Seal)
}

/// The obligations with their outcomes, by declaration and id.
fn obligations(verification: &Verification) -> Vec<ObligationFact> {
    let mut obligations: Vec<ObligationFact> = verification
        .obligations
        .iter()
        .zip(&verification.outcomes)
        .map(|(obligation, outcome)| ObligationFact {
            declaration: obligation.declaration.clone(),
            id: obligation.id.clone(),
            kind: obligation.kind.as_str().to_owned(),
            goal: obligation.goal.clone(),
            status: outcome.status.as_str().to_owned(),
            reason: outcome.reason.clone(),
            query: obligation.query_digest(),
        })
        .collect();
    step(obligations.len());
    obligations.sort_by(|a, b| (&a.declaration, &a.id).cmp(&(&b.declaration, &b.id)));
    obligations
}

/// A boundary's ceiling, by capability and operation.
fn ceilings(written: &[una_project::Ceiling]) -> Vec<Ceiling> {
    let mut allowed: BTreeMap<&String, BTreeSet<&String>> = BTreeMap::new();
    for ceiling in written {
        step(ceiling.ops.len());
        allowed
            .entry(&ceiling.capability)
            .or_default()
            .extend(&ceiling.ops);
    }
    allowed
        .into_iter()
        .map(|(capability, operations)| Ceiling {
            capability: capability.clone(),
            operations: operations.into_iter().cloned().collect(),
        })
        .collect()
}

/// The host premises by id, with what the package uses each for: `used` as the build report
/// states it, and for H5 the labeled operations of `authorities`, which the report writes as
/// text (`spec/33 §2.2` rule 6).
fn premises<'a>(
    used: Vec<(&'static str, Vec<String>)>,
    authorities: impl Iterator<Item = &'a Authority>,
) -> Vec<Premise> {
    let mut labeled = Vec::new();
    for authority in authorities {
        for entry in &authority.uses {
            for operation in &entry.operations {
                step(1);
                if operation.label.is_some() {
                    labeled.push(PremiseUse {
                        symbol: Some(authority.name.clone()),
                        capability: entry.capability.clone(),
                        host: entry.host,
                        operation: operation.name.clone(),
                        label: operation.label.clone(),
                    });
                }
            }
        }
    }
    let mut premises: Vec<Premise> = used
        .into_iter()
        .map(|(id, used_for)| {
            let mut uses = if id == crate::report::LABELED_PREMISE {
                std::mem::take(&mut labeled)
            } else {
                used_for
                    .iter()
                    .map(|used| {
                        let (capability, operation) =
                            used.split_once('.').unwrap_or((used.as_str(), ""));
                        PremiseUse {
                            symbol: None,
                            capability: capability.to_owned(),
                            host: true,
                            operation: operation.to_owned(),
                            label: None,
                        }
                    })
                    .collect()
            };
            step(uses.len());
            uses.sort();
            Premise {
                id: id.to_owned(),
                uses,
            }
        })
        .collect();
    premises.sort_by(|a, b| a.id.cmp(&b.id));
    premises
}

/// `items` sorted, each once.
fn as_set(items: &[String]) -> Vec<String> {
    let items: BTreeSet<&String> = items.iter().collect();
    items.into_iter().cloned().collect()
}

/// `label` as a fact, or `None` for `public`.
fn label_fact(label: &una_core::Label) -> Option<LabelFact> {
    use una_core::Level;
    if label.is_public() {
        return None;
    }
    Some(LabelFact {
        level: match label.level {
            Level::Public => 0,
            Level::Internal => 1,
            Level::Confidential => 2,
            Level::Secret => 3,
            Level::Restricted => 4,
        },
        categories: label.categories.iter().map(|c| c.to_string()).collect(),
        symbols: label.symbols.iter().map(|s| s.to_string()).collect(),
        text: label.to_string(),
    })
}

/// The bytes of the policy file `name` in `root`, or `None` when there is none.
fn policy_file(root: &Path, name: &str) -> Result<Option<Vec<u8>>, GatherError> {
    let failed = |error: String| GatherError::File(name.to_owned(), error);
    let file = match std::fs::File::open(root.join(name)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed(error.to_string())),
    };
    let mut bytes = Vec::new();
    file.take(MAX_POLICY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| failed(error.to_string()))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_POLICY_BYTES {
        return Err(failed(format!(
            "it is larger than {MAX_POLICY_BYTES} bytes"
        )));
    }
    Ok(Some(bytes))
}

struct Gatherer<'p> {
    package: &'p Package,
    analysis: &'p Analysis,
    modules: Modules<'p>,
    terms: Terms,
}

impl Gatherer<'_> {
    fn site(&self, span: Span) -> Site {
        let location = self.package.sources.location(span);
        Site {
            file: location.file,
            start: [location.start.line, location.start.col],
            end: [location.end.line, location.end.col],
        }
    }

    fn program(&self) -> &Program {
        &self.analysis.program
    }

    /// `spec/33 §2.2` rule 2.
    fn project(&self) -> Result<Project, GatherError> {
        let (manifest, _) = crate::package::project(self.package);
        let mut files = Vec::new();
        for id in [self.package.manifest, self.package.lock]
            .into_iter()
            .flatten()
        {
            let file = self.package.sources.file(id);
            if !read_as_written(file) {
                return Err(CollectError::NotBytes(file.path().to_owned()).into());
            }
            files.push(ProjectFile {
                name: file.path().to_owned(),
                digest: sha256_hex(file.text().as_bytes()),
            });
        }
        if let Some(root) = package_root(self.package) {
            for name in POLICY_FILES {
                if let Some(bytes) = policy_file(&root, name)? {
                    files.push(ProjectFile {
                        name: name.to_owned(),
                        digest: sha256_hex(&bytes),
                    });
                }
            }
        }
        files.sort_by(|a, b| a.name.cmp(&b.name));
        let sorted = |items: &[una_project::Located]| {
            let mut values: Vec<String> = items.iter().map(|item| item.value.clone()).collect();
            values.sort();
            values.dedup();
            values
        };
        let mut boundaries: Vec<Boundary> = manifest
            .boundaries
            .iter()
            .map(|boundary| Boundary {
                module: boundary.module.value.clone(),
                ceiling: ceilings(&boundary.ceiling),
            })
            .collect();
        boundaries.sort_by(|a, b| a.module.cmp(&b.module));
        let mut contracts: Vec<Contract> = manifest
            .contracts
            .iter()
            .map(|contract| Contract {
                function: contract.function.value.clone(),
                uses: contract.clauses.iter().map(|c| c.value.clone()).collect(),
            })
            .collect();
        contracts.sort_by(|a, b| a.function.cmp(&b.function));
        let (_, lock) = lock_of(self.package);
        Ok(Project {
            files,
            profile: manifest.profile.name().to_owned(),
            max_memory: manifest.max_memory,
            grants: manifest.grants_listed.then(|| sorted(&manifest.grants)),
            boundaries,
            contracts,
            trusted: sorted(&manifest.trusted),
            checked_per_module: manifest.checked_per_module,
            categories: sorted(&manifest.categories),
            lock: Lock {
                encoding_version: lock.encoding_version,
                solver: lock.solver,
                solver_version: lock.solver_version,
                logic: lock.logic,
                step_budget: lock.step_budget,
                random_seed: lock.random_seed,
            },
            dependencies: Vec::new(),
        })
    }

    /// The operations of every capability declaration by name, by the module and name of its path.
    fn capabilities(&self) -> BTreeMap<(&str, &str), BTreeMap<&str, &CapOp>> {
        let program = self.program();
        let own = program.modules.iter().flat_map(|module| {
            module
                .decls
                .iter()
                .map(move |decl| (module.path.as_str(), decl))
        });
        own.chain(program.host.iter().map(|decl| (HOST_MODULE, decl)))
            .filter_map(|(module, decl)| match decl {
                Decl::Cap { name, ops } => Some((
                    (module, name.as_str()),
                    ops.iter().map(|op| (op.name.as_str(), op)).collect(),
                )),
                _ => None,
            })
            .collect()
    }

    /// Where each handler's name is written, by its qualified name.
    fn handler_spans(&self) -> BTreeMap<String, Span> {
        let mut spans = BTreeMap::new();
        for (_, tree) in self.modules.trees {
            let Some(path) = self.modules.path(tree) else {
                continue;
            };
            for decl in &tree.decls {
                if let DeclKind::Handler(handler) = &decl.kind {
                    let name = self.modules.name(handler.name.name);
                    spans.insert(format!("{path}.{name}"), handler.name.span);
                }
            }
        }
        spans
    }

    /// `spec/33 §2.2` rule 3: a handler's operation has the contract of the operation it
    /// implements, whose parameters, types and clauses its own declaration does not repeat.
    fn signatures(&self) -> Result<Vec<Signature>, GatherError> {
        let capabilities = self.capabilities();
        let public_handlers = crate::report::public_handlers(&self.modules);
        let handler_spans = self.handler_spans();
        let mut signatures = Vec::new();
        for module in &self.program().modules {
            for decl in &module.decls {
                match decl {
                    Decl::Fun(fun) => signatures.push(Signature {
                        symbol: format!("{}.{}", module.path, fun.name),
                        public: fun.public,
                        implements: None,
                        contract: self.terms.header(fun)?,
                        site: self.site(fun.span),
                    }),
                    Decl::Handler {
                        name,
                        capability_path,
                        ops,
                        ..
                    } => {
                        let handler = format!("{}.{name}", module.path);
                        let declared = capabilities.get(&(
                            capability_path.module.as_str(),
                            capability_path.name.as_str(),
                        ));
                        let Some(span) = handler_spans.get(&handler) else {
                            return Err(CollectError::Generated(handler).into());
                        };
                        for op in ops {
                            step(1);
                            let operation = declared.and_then(|ops| ops.get(op.name.as_str()));
                            signatures.push(Signature {
                                symbol: format!("{handler}.{}", op.name),
                                public: public_handlers.contains(&handler),
                                implements: Some(format!(
                                    "{}.{}",
                                    capability_path.qualified(),
                                    op.name
                                )),
                                contract: match operation {
                                    Some(operation) => self.terms.operation(operation)?,
                                    None => Value::Null,
                                },
                                site: self.site(*span),
                            });
                        }
                    }
                    Decl::Alias { .. }
                    | Decl::Data { .. }
                    | Decl::Pred { .. }
                    | Decl::Cap { .. }
                    | Decl::Policy { .. } => {}
                }
            }
        }
        step(signatures.len());
        signatures.sort_by(|a, b| a.symbol.cmp(&b.symbol));
        Ok(signatures)
    }

    /// `spec/33 §2.2` rule 4: every kind, predicate and capability of the program, which holds
    /// those the contracts name.
    fn context(&self) -> Result<Vec<Definition>, GatherError> {
        let program = self.program();
        let mut context = Vec::new();
        let own = program.modules.iter().flat_map(|module| {
            module
                .decls
                .iter()
                .map(move |decl| (module.path.as_str(), decl))
        });
        for (module, decl) in own.chain(program.host.iter().map(|decl| (HOST_MODULE, decl))) {
            let name = match decl {
                Decl::Alias { name, .. }
                | Decl::Data { name, .. }
                | Decl::Pred { name, .. }
                | Decl::Cap { name, .. } => name,
                Decl::Fun(_) | Decl::Handler { .. } | Decl::Policy { .. } => continue,
            };
            let hash = |text: &str| sha256_hex(text.as_bytes());
            let Some(definition) = self.terms.definition(decl, hash)? else {
                continue;
            };
            step(1);
            context.push(Definition {
                name: format!("{module}.{name}"),
                fingerprint: digest(&definition),
                definition,
            });
        }
        context.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(context)
    }

    /// The `uses` entries of Core `uses`, each with whether its capability is the host's, from
    /// the checker's header `written`.
    fn uses(
        &self,
        uses: &[una_core::Use],
        written: &[una_check::types::HeaderUse],
    ) -> Result<Vec<UseFact>, GatherError> {
        let hosts: BTreeSet<&str> = written
            .iter()
            .filter(|w| w.host)
            .map(|w| w.cap.as_str())
            .collect();
        let mut entries: BTreeMap<(&str, &str), BTreeMap<&str, Operation>> = BTreeMap::new();
        for u in uses {
            let gives: BTreeMap<&str, &una_core::Label> =
                u.gives.iter().map(|(op, l)| (op.as_str(), l)).collect();
            let conds: BTreeMap<&str, &una_core::Clause> =
                u.conds.iter().map(|(op, c)| (op.as_str(), c)).collect();
            let operations = entries
                .entry((u.cap.as_str(), u.capability.as_str()))
                .or_default();
            for op in &u.ops {
                step(1);
                let condition = match conds.get(op.as_str()) {
                    Some(clause) => Some(Condition {
                        term: self.terms.term(&clause.term)?,
                        text: one_line(&clause.text),
                    }),
                    None => None,
                };
                let operation = Operation {
                    name: op.clone(),
                    label: gives.get(op.as_str()).and_then(|label| label_fact(label)),
                    condition,
                };
                // Two entries for one operation could state two conditions: neither is dropped.
                if operations.insert(op.as_str(), operation).is_some() {
                    return Err(GatherError::Seal(ReadError::Order("uses")));
                }
            }
        }
        Ok(entries
            .into_iter()
            .map(|((binding, capability), operations)| UseFact {
                binding: binding.to_owned(),
                capability: capability.to_owned(),
                host: hosts.contains(binding),
                operations: operations.into_values().collect(),
            })
            .collect())
    }

    /// The authority of the functions, then of the handlers, that have any.
    fn authority(&self) -> Result<(Vec<Authority>, Vec<Authority>), GatherError> {
        let headers: BTreeMap<(&str, &str), &una_check::Header> = self
            .analysis
            .headers
            .iter()
            .map(|h| ((h.module.as_str(), h.name.as_str()), h))
            .collect();
        let handler_headers: BTreeMap<(&str, &str), &una_check::HandlerHeader> = self
            .analysis
            .handler_headers
            .iter()
            .map(|h| ((h.module.as_str(), h.name.as_str()), h))
            .collect();
        let public_handlers = crate::report::public_handlers(&self.modules);
        let (mut functions, mut handlers) = (Vec::new(), Vec::new());
        for module in &self.program().modules {
            for decl in &module.decls {
                match decl {
                    Decl::Fun(fun) => {
                        let header = headers.get(&(module.path.as_str(), fun.name.as_str()));
                        let uses_of = header.map_or(&fun.uses_of, |h| &h.uses_of);
                        if fun.uses.is_empty() && uses_of.is_empty() {
                            continue;
                        }
                        functions.push(Authority {
                            name: format!("{}.{}", module.path, fun.name),
                            public: fun.public,
                            inferred: header.is_some_and(|h| h.uses_inferred),
                            uses: self
                                .uses(&fun.uses, header.map_or(&[][..], |h| h.uses.as_slice()))?,
                            uses_of: as_set(uses_of),
                        });
                    }
                    Decl::Handler { name, uses, .. } if !uses.is_empty() => {
                        let header = handler_headers.get(&(module.path.as_str(), name.as_str()));
                        let qualified = format!("{}.{name}", module.path);
                        handlers.push(Authority {
                            public: public_handlers.contains(&qualified),
                            name: qualified,
                            inferred: false,
                            uses: self.uses(uses, header.map_or(&[][..], |h| h.uses.as_slice()))?,
                            uses_of: Vec::new(),
                        });
                    }
                    _ => {}
                }
            }
        }
        functions.sort_by(|a, b| a.name.cmp(&b.name));
        handlers.sort_by(|a, b| a.name.cmp(&b.name));
        Ok((functions, handlers))
    }

    /// What the calls of the package grant each boundary: the checker's entries, by boundary,
    /// capability and provider, with the operations of every call together.
    fn boundary_grants(&self) -> Vec<BoundaryGrants> {
        type Provided<'g> = (&'g str, &'g str, Option<&'g str>);
        let mut boundaries: BTreeMap<&str, BTreeMap<Provided<'_>, BTreeSet<&String>>> =
            BTreeMap::new();
        for entry in &self.analysis.boundary_grants {
            step(1 + entry.ops.len());
            let provided = (
                entry.capability.as_str(),
                entry.provider,
                entry.handler.as_deref(),
            );
            boundaries
                .entry(entry.boundary.as_str())
                .or_default()
                .entry(provided)
                .or_default()
                .extend(&entry.ops);
        }
        boundaries
            .into_iter()
            .map(|(boundary, grants)| BoundaryGrants {
                boundary: boundary.to_owned(),
                grants: grants
                    .into_iter()
                    .map(
                        |((capability, provider, handler), operations)| BoundaryGrant {
                            capability: capability.to_owned(),
                            provider: provider.to_owned(),
                            handler: handler.map(str::to_owned),
                            operations: operations.into_iter().cloned().collect(),
                        },
                    )
                    .collect(),
            })
            .collect()
    }

    /// The policy calls and the `checked` sites, each with the declaration that holds it, in
    /// the order of the source.
    fn sites(&self) -> Result<(Vec<PolicyCall>, Vec<CheckedSite>), GatherError> {
        let (mut calls, mut escapes) = (Vec::new(), Vec::new());
        let mut add = |declaration: &str, sites: Sites<'_>| -> Result<(), GatherError> {
            for (span, policy) in sites.declassify {
                step(1);
                calls.push(PolicyCall {
                    declaration: declaration.to_owned(),
                    policy,
                    text: one_line(self.modules.text(span)),
                    site: self.site(span),
                });
            }
            for (span, predicate) in sites.checked {
                step(1);
                escapes.push(CheckedSite {
                    declaration: declaration.to_owned(),
                    predicate: self.terms.term(predicate)?,
                    text: one_line(self.modules.text(span)),
                    site: self.site(span),
                });
            }
            Ok(())
        };
        for module in &self.program().modules {
            for decl in &module.decls {
                match decl {
                    Decl::Handler { name, ops, .. } => {
                        for op in ops {
                            let mut sites = Sites::default();
                            sites.expr(&op.body);
                            add(&format!("{}.{name}.{}", module.path, op.name), sites)?;
                        }
                    }
                    Decl::Fun(_) | Decl::Pred { .. } => {
                        let name = match decl {
                            Decl::Fun(fun) => fun.name.as_str(),
                            Decl::Pred { name, .. } => name.as_str(),
                            _ => continue,
                        };
                        let mut sites = Sites::default();
                        sites.decl(decl);
                        add(&format!("{}.{name}", module.path), sites)?;
                    }
                    _ => {}
                }
            }
            for example in &module.examples {
                let mut sites = Sites::default();
                sites.expr(&example.body);
                add(&format!("@test.{}.{}", module.path, example.name), sites)?;
            }
        }
        calls.sort_by(|a, b| (&a.site, &a.declaration).cmp(&(&b.site, &b.declaration)));
        escapes.sort_by(|a, b| (&a.site, &a.declaration).cmp(&(&b.site, &b.declaration)));
        Ok((calls, escapes))
    }

    fn policies(&self) -> Result<Vec<Policy>, GatherError> {
        let written = crate::report::policies(&self.modules);
        let mut policies = Vec::new();
        for module in &self.program().modules {
            for decl in &module.decls {
                let Decl::Policy {
                    name,
                    from,
                    to,
                    via,
                } = decl
                else {
                    continue;
                };
                let name = format!("{}.{name}", module.path);
                let (purpose, owner) = written.get(&name).cloned().unwrap_or_default();
                policies.push(Policy {
                    name,
                    from: self.terms.ty(from)?,
                    to: self.terms.ty(to)?,
                    via: via.qualified(),
                    purpose,
                    owner,
                });
            }
        }
        policies.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(policies)
    }

    fn requirements(&self, derived: &BTreeMap<String, Vec<String>>) -> Vec<Requirement> {
        let mut requirements = Vec::new();
        for (_, tree) in self.modules.trees {
            for decl in &tree.decls {
                let DeclKind::Requirement(requirement) = &decl.kind else {
                    continue;
                };
                let written = crate::trace::requirement_doc(&self.modules, requirement);
                step(1);
                requirements.push(Requirement {
                    derived: derived
                        .get(&written.id)
                        .map_or_else(Vec::new, |d| as_set(d)),
                    id: written.id,
                    status: written.status.to_owned(),
                    text: written.text,
                    source: written.source,
                    owner: written.owner,
                    site: self.site(requirement.id.span),
                });
            }
        }
        requirements.sort_by(|a, b| a.id.cmp(&b.id));
        requirements
    }

    /// The SHA-256 of the file of each module, by its path in the program.
    fn module_digests(&self) -> BTreeMap<String, String> {
        self.modules
            .trees
            .iter()
            .filter_map(|(id, tree)| {
                let path = self.modules.path(tree)?;
                let text = self.package.sources.file(*id).text();
                Some((path, sha256_hex(text.as_bytes())))
            })
            .collect()
    }

    /// `spec/33 §2.2` rule 6.
    fn facts(&self, trivial: &BTreeSet<(String, Span)>) -> Result<Facts, GatherError> {
        let report = crate::report::facts(self.package, self.analysis, trivial);
        let (authority, handler_authority) = self.authority()?;
        let (policy_calls, escapes) = self.sites()?;
        let digests = self.module_digests();
        let mut timing: Vec<Timing> = self
            .analysis
            .timing
            .iter()
            .map(|site| Timing {
                function: site.function.clone(),
                construct: site.construct.to_owned(),
                label: site.label.to_string(),
                site: Site {
                    file: site.location.file.clone(),
                    start: [site.location.start.line, site.location.start.col],
                    end: [site.location.end.line, site.location.end.col],
                },
            })
            .collect();
        timing.sort_by(|a, b| (&a.site, &a.construct).cmp(&(&b.site, &b.construct)));
        let mut trusted_modules = Vec::with_capacity(report.trusted_modules.len());
        for (module, lines) in report.trusted_modules {
            let Some(digest) = digests.get(&module).cloned() else {
                return Err(GatherError::File(
                    module,
                    "the trusted module has no file".to_owned(),
                ));
            };
            trusted_modules.push(TrustedModule {
                module,
                lines,
                digest,
            });
        }
        let [
            pub_functions,
            with_ensures,
            with_derived_from,
            trivial_ensures,
        ] = report.coverage;
        let premises = premises(report.premises, authority.iter().chain(&handler_authority));
        Ok(Facts {
            authority,
            handler_authority,
            boundary_grants: self.boundary_grants(),
            information: Information {
                policy_calls,
                policies: self.policies()?,
                timing,
            },
            escapes,
            assumptions: report
                .assumptions
                .into_iter()
                .map(|(capability, operations, ensures)| Assumption {
                    capability,
                    operations,
                    ensures,
                })
                .collect(),
            premises,
            tcb: Tcb {
                trusted_modules,
                host_capabilities: report.host_capabilities,
            },
            requirements: self.requirements(&report.derived),
            coverage: Coverage {
                pub_functions,
                with_ensures,
                with_derived_from,
                trivial_ensures,
            },
            out_of_model: report.out_of_model.into_iter().map(str::to_owned).collect(),
        })
    }
}

#[cfg(test)]
#[path = "gather_tests.rs"]
mod tests;
