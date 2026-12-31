//! Tier 1 (`spec/12`): the proof obligations of a checked package, discharged by the solver
//! pinned in `verification.lock`, and `una obligations` (`spec/13 §2`).
//!
//! Tier 1 runs once tier 0 reports nothing. the output of
//! `una obligations`.
//!
//! Before the solver runs, the checker's pending obligations are compared with those that tier 1
//! generated (`missing`): one that has none is an internal error (U8001). Tier 1 may prove what
//! a value owes at a place that the value goes to, as at the whole `if` whose branch it is, so
//! the comparison follows the value there over Core IR ([`una_core::taken()`]). **Its limit:** such
//! a place answers for every value that goes to it. When tier 1 generates the obligation of one
//! branch at the whole `if` and leaves out that of another, the first answers for both and the
//! comparison finds nothing. una#3499 closes it: with each function type's obligation at the
//! innermost branch (ADR 0103, amendment of 2026-12-20, item 1), no place but the value's own
//! has to answer. The comparison finds that an obligation is absent, never that one is complete.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use una_check::types::{Asked, PendingObligation};
use una_diag::{Code, Diagnostic, Location, ObligationKind, ObligationStatus, Position};
use una_project::{LoadError, parse_lock_file};
use una_syntax::{SourceDb, Span};
use una_verify::{Obligation, Outcome, Problem, Settings, SourceLayout};

use crate::{ExitStatus, Package, analyze, on_large_stack, report};

/// The wall-clock guard of the solver, `--solver-wallclock` (`spec/12 §5`).
pub const DEFAULT_WALLCLOCK: Duration = Duration::from_secs(60);

/// How tier 1 runs the solver: its wall-clock guard, and the user's key of the proof cache,
/// without which the cache is off (ADR 0064). It also carries Itaoca, where loading the package
/// looks for its registry packages after the vendor directory (ADR 0122 rule 30).
#[derive(Clone, Debug)]
pub struct Solving {
    pub(crate) wallclock: Duration,
    /// The memory limit of each solver child in MiB, `--solver-memory` (ADR 0124 rule 6).
    pub(crate) memory_mib: u64,
    pub(crate) proof_key: Option<crate::proof_key::ProofKey>,
    pub(crate) itaoca: Option<una_project::itaoca::Itaoca>,
    /// The call of `una mcp` that the command serves, which confines its loads and cancels its
    /// solvers (ADR 0150); `None` for a command of the command line.
    pub(crate) served: Option<std::sync::Arc<crate::mcp::Served>>,
}

impl Solving {
    /// The guard `wallclock`, with no proof cache and no Itaoca.
    pub fn new(wallclock: Duration) -> Solving {
        Solving {
            wallclock,
            memory_mib: crate::solver_child::DEFAULT_MEMORY_MIB,
            proof_key: None,
            itaoca: None,
            served: None,
        }
    }
}

/// What tier 1 found: every obligation and how it ended, in the order of `spec/12 §5`.
#[derive(Debug, Default)]
pub struct Verification {
    /// The obligations.
    pub obligations: Vec<Obligation>,
    /// Their outcomes, one per obligation.
    pub outcomes: Vec<Outcome>,
}

/// The diagnostics of tier 1, and the verification when the solver could run.
pub(crate) struct TierOne {
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) verification: Option<Verification>,
}

/// Generates the obligations of `program`, each of the checker's `pending` ones among them, and
/// discharges them (`spec/12 §3, §5`).
pub(crate) fn tier_one(
    package: &Package,
    program: &una_core::Program,
    pending: &[PendingObligation],
    solving: &Solving,
) -> TierOne {
    tier_one_cancellable(package, program, pending, solving, None)
}

/// [`tier_one`], whose solvers stop when `cancel` is set: the editor's newer change makes the
/// run useless (ADR 0063 rule 4).
pub(crate) fn tier_one_cancellable(
    package: &Package,
    program: &una_core::Program,
    pending: &[PendingObligation],
    solving: &Solving,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> TierOne {
    crate::always(tier_one_phases(
        package,
        program,
        pending,
        solving,
        cancel,
        None,
        &|| Ok(()),
    ))
}

/// [`tier_one`], timing its phases into `timings` when given, with the number of obligations
/// and the proof cache's hits and misses (`--timings`, #3144).
pub(crate) fn tier_one_timed(
    package: &Package,
    program: &una_core::Program,
    pending: &[PendingObligation],
    solving: &Solving,
    timings: Option<&crate::timings::Timings>,
) -> TierOne {
    crate::always(tier_one_phases(
        package,
        program,
        pending,
        solving,
        None,
        timings,
        &|| Ok(()),
    ))
}

/// [`tier_one_timed`], for a command that may serve a call of `una mcp`: it ends with
/// [`LoadError::Stopped`] once the call is cancelled, with no diagnostic, so an answer cut short is
/// never read as a package without errors.
pub(crate) fn tier_one_served(
    package: &Package,
    program: &una_core::Program,
    pending: &[PendingObligation],
    solving: &Solving,
    timings: Option<&crate::timings::Timings>,
) -> Result<TierOne, LoadError> {
    let served = solving.served.as_deref();
    let cancel = served.map(crate::mcp::Served::cancel);
    tier_one_phases(package, program, pending, solving, cancel, timings, &|| {
        crate::mcp::going(served)
    })
}

/// Tier 1: `obligations`, then `smt`, back to back (`docs/compiler/timings.md`). Without
/// `timings` no clock is read. `going` is called before each declaration whose obligations are
/// generated and around the solving, which `cancel` stops, and its error ends the tier.
fn tier_one_phases<E: Send>(
    package: &Package,
    program: &una_core::Program,
    pending: &[PendingObligation],
    solving: &Solving,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    timings: Option<&crate::timings::Timings>,
    going: &(dyn Fn() -> Result<(), E> + Sync),
) -> Result<TierOne, E> {
    use crate::timings::{Phase, lap, split};
    if let Some(mismatch) = encoding_mismatch(package) {
        return Ok(TierOne {
            diagnostics: vec![mismatch],
            verification: None,
        });
    }
    let since = lap(timings);
    let layout = source_layout(package);
    let generated = on_large_stack(|| {
        let mut hook = going;
        let generated = una_verify::generated_while(program, &package.sources, layout, &mut hook)?;
        Ok::<_, E>(generated.map(|generated| {
            let missing = missing(pending, &generated, program, &package.sources);
            (generated.obligations, missing)
        }))
    })?;
    let since = split(timings, Phase::Obligations, since);
    let (obligations, missing) = match generated {
        Ok(generated) => generated,
        Err(problem) => {
            return Ok(TierOne {
                diagnostics: vec![problem_diagnostic(package, problem)],
                verification: None,
            });
        }
    };
    // Before the solver, and before a package without obligations is accepted: what the checker
    // left to be proved and nothing generated would be proved by no one.
    if !missing.is_empty() {
        return Ok(TierOne {
            diagnostics: missing.into_iter().map(ungenerated_diagnostic).collect(),
            verification: None,
        });
    }
    if let Some(timings) = timings {
        timings.obligations(obligations.len());
    }
    if obligations.is_empty() {
        if let Some(timings) = timings {
            timings.proof_cache(settings(package, solving).cache.is_some(), 0, 0);
        }
        return Ok(TierOne {
            diagnostics: Vec::new(),
            verification: Some(Verification::default()),
        });
    }
    let mut settings = settings(package, solving);
    settings.cancel = cancel;
    let cache_enabled = settings.cache.is_some();
    let solved = una_verify::verify(&obligations, &settings);
    going()?;
    let found = match solved {
        Ok(outcomes) => {
            if let Some(timings) = timings {
                let hits = outcomes.iter().filter(|outcome| outcome.cached).count();
                timings.proof_cache(cache_enabled, hits, outcomes.len() - hits);
            }
            TierOne {
                diagnostics: una_verify::diagnostics(
                    &obligations,
                    &outcomes,
                    &package.sources,
                    package.message_format().kind(),
                ),
                verification: Some(Verification {
                    obligations,
                    outcomes,
                }),
            }
        }
        Err(problem) => TierOne {
            diagnostics: vec![problem_diagnostic(package, problem)],
            verification: None,
        },
    };
    split(timings, Phase::Smt, since);
    Ok(found)
}

/// An obligation as the checker and the verifier both name it: its kind, and the file, line and
/// column where its value starts.
type ObligationSite<'a> = (ObligationKind, &'a str, u32, u32);

fn site(kind: ObligationKind, at: &Location) -> ObligationSite<'_> {
    (kind, at.file.as_str(), at.start.line, at.start.col)
}

/// The kind and the place of each obligation generated, or of each return path of one that has
/// them.
fn sites(sources: &SourceDb, obligations: &[Obligation]) -> Vec<(ObligationKind, Location)> {
    let mut out = Vec::new();
    for obligation in obligations {
        let own = std::slice::from_ref(&obligation.source);
        let spans = if obligation.paths.is_empty() {
            own
        } else {
            obligation.paths.as_slice()
        };
        let places = spans.iter().map(|span| sources.location(*span));
        out.extend(places.map(|place| (obligation.kind, place)));
    }
    out
}

/// Whether tier 1 generated nothing of the kind of `one` at the value's own place, when it is
/// asked for it there ([`Asked`]). Only this direction makes a program accepted without a proof.
fn is_absent(
    one: &PendingObligation,
    held: &BTreeSet<ObligationSite<'_>>,
    sources: &SourceDb,
) -> bool {
    match one.asked {
        Asked::Here => !held.contains(&site(one.kind, &one.location)),
        Asked::Value { at, .. } => !held.contains(&site(one.kind, &sources.location(at))),
        Asked::Branches | Asked::Task => false,
    }
}

/// The obligations of `pending` that [`is_absent`] is true of, in the checker's order.
#[cfg(test)]
fn ungenerated<'p>(
    pending: &'p [PendingObligation],
    generated: &[(ObligationKind, Location)],
    sources: &SourceDb,
) -> Vec<&'p PendingObligation> {
    let held = held(generated);
    let absent = |one: &&PendingObligation| is_absent(one, &held, sources);
    pending.iter().filter(absent).collect()
}

/// The places of `generated`, to look one up.
fn held(generated: &[(ObligationKind, Location)]) -> BTreeSet<ObligationSite<'_>> {
    generated.iter().map(|(kind, at)| site(*kind, at)).collect()
}

/// How many obligations of function types tier 1 generated at each place.
fn function_types(
    sources: &SourceDb,
    obligations: &[Obligation],
) -> BTreeMap<(String, u32, u32), usize> {
    let mut counts: BTreeMap<(String, u32, u32), usize> = BTreeMap::new();
    for one in obligations.iter().filter(|one| one.site.function_type) {
        *counts
            .entry(place(&sources.location(one.source)))
            .or_default() += 1;
    }
    counts
}

/// The file, line and column where `at` starts.
fn place(at: &Location) -> (String, u32, u32) {
    (at.file.clone(), at.start.line, at.start.col)
}

/// The obligations that the checker found and tier 1 did not generate at the value's own place,
/// in the checker's order, less
/// - those generated at a place that the value goes to, and that of a `do` line's value that no
///   `expect` line reads ([`una_core::Taken`]);
/// - those at code that nothing reaches.
///
/// An obligation of another sort at the same place never answers for a function type, and fewer
/// of function types than the value owes there never answer for all of them: they are counted.
///
/// Only when some are missing are Core IR and that code looked at: O(n log n) for n expressions
/// and obligations, and O(m · (u + p log n)) for m missing, u positions of that code and p places
/// that one value goes to.
fn missing<'p>(
    pending: &'p [PendingObligation],
    generated: &una_verify::Generated<'_>,
    program: &una_core::Program,
    sources: &SourceDb,
) -> Vec<&'p PendingObligation> {
    let places = sites(sources, &generated.obligations);
    let counts = function_types(sources, &generated.obligations);
    let counted = |at: &Location| counts.get(&place(at)).copied().unwrap_or(0);
    let places = held(&places);
    let short = |one: &PendingObligation| {
        one.function_types > 0
            && matches!(one.asked, Asked::Value { at, .. }
                if counted(&sources.location(at)) < one.function_types)
    };
    let mut missing: Vec<&PendingObligation> = pending
        .iter()
        .filter(|&one| is_absent(one, &places, sources) || short(one))
        .collect();
    if missing.is_empty() {
        return missing;
    }
    let taken = una_core::taken(program);
    missing.retain(|one| {
        let Asked::Value { at, held } = one.asked else {
            return true;
        };
        // The places of the value, each once: two of its spans may start at one place.
        let (mut answered, mut found) = (false, BTreeSet::new());
        for span in taken.places(at).into_iter().chain(taken.places(held)) {
            if taken.is_unread(span) {
                return false;
            }
            let there = sources.location(span);
            answered |= places.contains(&site(one.kind, &there));
            found.insert(place(&there));
        }
        let owed: usize = found.iter().filter_map(|at| counts.get(at)).sum();
        !answered || owed < one.function_types
    });
    if missing.is_empty() {
        return missing;
    }
    let unreached = generated.unreached().into_iter();
    let unreached: Vec<(Option<ObligationKind>, Location)> = unreached
        .map(|(kind, span)| (kind, sources.location(span)))
        .collect();
    missing.retain(|one| {
        !unreached
            .iter()
            .any(|(kind, code)| is_unreached(one, *kind, code))
    });
    missing
}

/// Whether `one` is at code that nothing reaches: inside `code`, or, when only an obligation of
/// `kind` is not generated there, one of it where `code` starts.
fn is_unreached(one: &PendingObligation, kind: Option<ObligationKind>, code: &Location) -> bool {
    let (at, start, end) = (&one.location.start, &code.start, &code.end);
    let (at, start) = ((at.line, at.col), (start.line, start.col));
    one.location.file == code.file
        && match kind {
            Some(kind) => one.kind == kind && at == start,
            None => start <= at && at < (end.line, end.col),
        }
}

/// The internal error of an obligation that the checker found and tier 1 did not generate.
fn ungenerated_diagnostic(missing: &PendingObligation) -> Diagnostic {
    Diagnostic::error(
        Code::U8001,
        format!(
            "internal error: the `{}` obligation that the checker found here was not generated, so nothing would prove it; the package is rejected",
            missing.kind.as_str()
        ),
        missing.location.clone(),
    )
}

/// The diagnostic of a solver that cannot run (U5003) or of a query it rejects (U8001).
pub(crate) fn problem_diagnostic(package: &Package, problem: Problem) -> Diagnostic {
    match problem {
        Problem::Solver(message) => {
            Diagnostic::error(Code::U5003, message, solver_version_location(package))
        }
        Problem::Query { id, message } => Diagnostic::error(
            Code::U8001,
            format!("internal error: obligation {id} could not be encoded: {message}"),
            root_location(package),
        ),
        Problem::UnresolvedKind { module, name } => Diagnostic::error(
            Code::U8001,
            format!(
                "internal error: Core IR names the kind `{name}` of module `{module}`, which nothing declares, so no obligation was generated"
            ),
            root_location(package),
        ),
        Problem::UnresolvedCallee { name, what } => Diagnostic::error(
            Code::U8001,
            format!(
                "internal error: Core IR names the {what} `{name}`, which nothing declares, so no obligation was generated"
            ),
            root_location(package),
        ),
        Problem::UntypedField {
            owner,
            variant,
            index,
        } => Diagnostic::error(
            Code::U8001,
            format!(
                "internal error: the type of field {index} of variant {variant} of `{owner}` was not found, so no obligation was generated"
            ),
            root_location(package),
        ),
        Problem::Unanswered { declaration } => Diagnostic::error(
            Code::U8001,
            format!(
                "internal error: tier 1 did not compare each value in `{declaration}` with the type it enters, so no obligation was generated"
            ),
            root_location(package),
        ),
    }
}

/// U5003 when `ita.lock` pins the encoding of another edition than the package's (`spec/12 §9`,
/// ADR 0033, amendment of 2026-12-10, decision 6): `una-smt-2` belongs to edition `0.6` and
/// `una-smt-1` to the editions before it, so that a lock names the facts its proofs may use.
/// Tier 1 stops there, with or without an obligation or a cached proof. One reading of the lock
/// and the manifest, O(n) in their size.
fn encoding_mismatch(package: &Package) -> Option<Diagnostic> {
    let id = package
        .lock
        .filter(|_| package.format == una_project::Format::Ita)?;
    let (manifest, _) = crate::package::project(package);
    let (lock, _) = una_project::ita::parse_ita_lock(package.sources.file(id));
    let (pinned, encoding) = (&lock.solver.encoding_version, manifest.edition.encoding());
    if pinned == encoding {
        return None;
    }
    let written = lock.read.solver.as_ref()?.encoding.range.clone();
    let mut diagnostic = Diagnostic::error(
        Code::U5003,
        format!(
            "ita.lock pins the encoding {pinned}, and a package of edition {} is verified with {encoding}",
            manifest.edition.name()
        ),
        package
            .sources
            .location(Span::new(id, written.start, written.end)),
    );
    diagnostic.repairs.push(una_diag::Repair {
        rank: 1,
        escape: None,
        description: "run `una ita lock`, which writes the encoding of the package's edition"
            .to_owned(),
        edit: None,
        widens: None,
    });
    Some(diagnostic)
}

/// Prints the diagnostics of a tier 1 that could not run: exit code 3 for an internal error
/// (`spec/13 §5`), 1 otherwise.
pub(crate) fn report_unverified(
    diagnostics: &[Diagnostic],
    package: &Package,
    json: bool,
    color: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    let printed = report(diagnostics, &package.sources, json, color, stdout, stderr)?;
    Ok(if diagnostics.iter().any(|d| d.code == Code::U8001) {
        ExitStatus::Internal
    } else {
        printed
    })
}

/// The solver settings of a package: its lock, or the default lock of a single file, and its
/// proof cache under the user's key, when there is one (ADR 0064).
pub(crate) fn settings(package: &Package, solving: &Solving) -> Settings {
    let (text, lock) = lock_of(package);
    Settings {
        solver: std::sync::Arc::new(solver_launcher(solving.memory_mib)),
        lock: una_verify::Lock {
            text,
            solver_version: lock.solver_version.clone(),
            step_budget: lock.step_budget,
            random_seed: lock.random_seed,
        },
        wallclock: solving.wallclock,
        cache: package_root(package)
            .zip(solving.proof_key.as_ref())
            .and_then(|(root, key)| {
                let dir = root.join(".una").join("cache").join("proofs");
                una_verify::ProofCache::new(root, dir, key.secret.clone())
            }),
        cancel: None,
    }
}

/// The launcher of solver children (ADR 0124): `una` re-executed, each child limited to
/// `memory_mib`; in the toolchain's own test builds, a stand-in named by `UNA_SOLVER_STAND_IN`.
fn solver_launcher(memory_mib: u64) -> crate::solver_child::Launcher {
    let launcher = crate::solver_child::Launcher::new(memory_mib);
    #[cfg(feature = "test-hooks")]
    let launcher = {
        #[allow(clippy::disallowed_methods)]
        let stand_in = std::env::var_os("UNA_SOLVER_STAND_IN").map(PathBuf::from);
        launcher.with_stand_in(stand_in)
    };
    launcher
}

/// How the verifier and `una contract` normalize the source text they show, by the package's
/// edition: edition 0.4, whose canonical form wraps long lines, erases that layout; earlier
/// editions keep the text as before (`spec/12 §8`, ADR 0125, amendment of 2026-10-25).
pub(crate) fn source_layout(package: &Package) -> SourceLayout {
    let (manifest, _) = crate::package::project(package);
    if manifest.edition >= una_project::Edition::V0_4 {
        SourceLayout::Wrapped
    } else {
        SourceLayout::Joined
    }
}

/// The text and the settings of the package's lock, or of the default lock.
pub(crate) fn lock_of(package: &Package) -> (String, una_project::Lock) {
    match package.lock {
        Some(id) if package.format == una_project::Format::Ita => {
            let (lock, _) = una_project::ita::parse_ita_lock(package.sources.file(id));
            // The proof cache's key covers the solver section only, in its canonical text,
            // under its own domain (ADR 0122 rule 48), so it never equals a `verification.lock`
            // and adding a dependency invalidates nothing.
            (
                format!(
                    "{}\n{}",
                    una_verify::KEY_DOMAIN,
                    una_project::ita::solver_text(&lock.solver)
                ),
                lock.solver,
            )
        }
        Some(id) => {
            // Its errors, those of its encoding included, are U7004 of the package (#2743).
            let file = package.sources.file(id);
            let (lock, _) = parse_lock_file(file);
            (file.text().to_owned(), lock)
        }
        None => {
            let (manifest, _) = crate::package::project(package);
            let lock = una_project::Lock::of(manifest.edition);
            (default_lock_text(&lock), lock)
        }
    }
}

/// The text of the default lock of a single file, for the keys of its proof cache.
fn default_lock_text(lock: &una_project::Lock) -> String {
    format!(
        "encoding_version = \"{}\"\nsolver = \"{}\"\nsolver_version = \"{}\"\nlogic = \"{}\"\nstep_budget = {}\nrandom_seed = {}\n",
        lock.encoding_version,
        lock.solver,
        lock.solver_version,
        lock.logic,
        lock.step_budget,
        lock.random_seed
    )
}

/// The directory of `una.toml`, or of the file of a single-file package.
pub(crate) fn package_root(package: &Package) -> Option<PathBuf> {
    let file = package
        .manifest
        .or_else(|| package.modules.first().copied())?;
    let path = package.disk_paths.get(&file)?;
    Some(path.parent().map_or_else(PathBuf::new, Path::to_path_buf))
}

/// Where U5003 points: the `solver_version` value of `verification.lock`, or 1:1 of the
/// package root without one (ADR 0022 rule 4).
fn solver_version_location(package: &Package) -> Location {
    if let Some(id) = package.lock {
        let text = package.sources.file(id).text();
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            if line.trim_start().starts_with("solver_version")
                && let Some(open) = line.find('"')
                && let Some(close) = line.get(open + 1..).and_then(|rest| rest.find('"'))
            {
                let start = offset + open;
                let end = start + close + 2;
                return package.sources.location(Span::new(id, start, end));
            }
            offset += line.len();
        }
        return package.sources.location(Span::at(id, 0));
    }
    root_location(package)
}

fn root_location(package: &Package) -> Location {
    let file = package
        .manifest
        .or_else(|| package.modules.first().copied());
    match file {
        Some(id) => package.sources.location(Span::at(id, 0)),
        None => Location {
            file: String::new(),
            start: Position { line: 1, col: 1 },
            end: Position { line: 1, col: 1 },
        },
    }
}

/// `una.obligations/1` (`spec/13 §2`).
#[derive(Serialize)]
struct ObligationsDocument<'a> {
    schema: &'static str,
    obligations: Vec<ObligationDoc<'a>>,
}

#[derive(Serialize)]
struct ObligationDoc<'a> {
    id: &'a str,
    kind: ObligationKind,
    domain: &'static str,
    status: ObligationStatus,
    source: Location,
    declaration: &'a str,
    goal: &'a str,
    hypotheses: &'a [String],
    cached: bool,
}

/// The options of `una obligations`.
#[derive(Clone, Debug)]
pub(crate) struct ObligationsOptions {
    pub(crate) json: bool,
    pub(crate) color: bool,
    /// How tier 1 runs the solver (ADR 0064).
    pub(crate) solving: crate::verification::Solving,
}

/// `una obligations [path]`: every obligation with its status (`spec/13 §2, §5`).
pub(crate) fn obligations_command(
    path: &Path,
    options: ObligationsOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    let package = match crate::package::load_in(
        path,
        &std::collections::BTreeMap::new(),
        options.solving.itaoca.as_ref(),
    ) {
        Ok(package) => package,
        Err(error) => {
            writeln!(stderr, "error: {error}")?;
            return Ok(ExitStatus::Usage);
        }
    };
    let analysis = on_large_stack(|| analyze(&package, None));
    if !analysis.diagnostics.is_empty() {
        return report(
            &analysis.diagnostics,
            &package.sources,
            options.json,
            options.color,
            stdout,
            stderr,
        );
    }
    let found = tier_one(
        &package,
        &analysis.program,
        &analysis.pending,
        &options.solving,
    );
    let Some(verification) = found.verification else {
        return report_unverified(
            &found.diagnostics,
            &package,
            options.json,
            options.color,
            stdout,
            stderr,
        );
    };
    let unproven = verification
        .outcomes
        .iter()
        .any(|outcome| outcome.status != ObligationStatus::Proven);
    if options.json {
        let document = ObligationsDocument {
            schema: "una.obligations/1",
            obligations: verification
                .obligations
                .iter()
                .zip(&verification.outcomes)
                .map(|(obligation, outcome)| ObligationDoc {
                    id: &obligation.id,
                    kind: obligation.kind,
                    domain: "semantic",
                    status: outcome.status,
                    source: package.sources.location(obligation.source),
                    declaration: &obligation.declaration,
                    goal: &obligation.goal,
                    hypotheses: &obligation.hypotheses,
                    cached: outcome.cached,
                })
                .collect(),
        };
        match una_diag::json_text(&document) {
            Ok(text) => writeln!(stdout, "{text}")?,
            Err(error) => {
                writeln!(
                    stderr,
                    "internal compiler error (U8001): rendering the obligations as JSON failed: {error}"
                )?;
                return Ok(ExitStatus::Internal);
            }
        }
    } else {
        for (obligation, outcome) in verification.obligations.iter().zip(&verification.outcomes) {
            // A goal quotes the source's text, escaped once here (#2633).
            writeln!(
                stdout,
                "{}",
                una_diag::text::escaped(&listing_line(obligation, outcome, &package.sources))
            )?;
        }
    }
    stdout.flush()?;
    Ok(if unproven {
        ExitStatus::Errors
    } else {
        ExitStatus::Success
    })
}

/// `<status> <id> <kind> <file>:<line>:<col> <goal>`, and `(cached)` when it came from the
/// proof cache.
fn listing_line(obligation: &Obligation, outcome: &Outcome, sources: &SourceDb) -> String {
    let location = sources.location(obligation.source);
    let cached = if outcome.cached { " (cached)" } else { "" };
    format!(
        "{:<8} {} {:<13} {}:{}:{} {}{cached}",
        outcome.status.as_str(),
        obligation.id,
        obligation.kind.as_str(),
        location.file,
        location.start.line,
        location.start.col,
        obligation.goal
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(file: &str, line: u32, col: u32) -> Location {
        Location {
            file: file.to_owned(),
            start: Position { line, col },
            end: Position { line, col: col + 1 },
        }
    }

    fn found(kind: ObligationKind, location: Location) -> PendingObligation {
        PendingObligation {
            kind,
            location,
            origin: None,
            asked: Asked::Here,
            function_types: 0,
        }
    }

    #[test]
    fn an_obligation_that_nothing_generates_is_an_internal_error() {
        let refinement = ObligationKind::Refinement;
        let pending = [
            found(refinement, at("src/a.una", 3, 5)),
            found(refinement, at("src/a.una", 4, 5)),
        ];
        let both = [
            (refinement, at("src/a.una", 4, 5)),
            (refinement, at("src/a.una", 3, 5)),
            // One that the checker did not record is proved all the same.
            (refinement, at("src/a.una", 9, 1)),
        ];
        assert!(ungenerated(&pending, &both, &SourceDb::new()).is_empty());
        // The second item of a tuple whose obligation no one generates.
        assert_eq!(
            ungenerated(&pending, &both[1..], &SourceDb::new()),
            [&pending[1]]
        );
        assert_eq!(ungenerated(&pending, &[], &SourceDb::new()).len(), 2);
        // Another kind, another file and another column are other obligations.
        for other in [
            (ObligationKind::EffectCondition, at("src/a.una", 4, 5)),
            (refinement, at("src/b.una", 4, 5)),
            (refinement, at("src/a.una", 4, 6)),
        ] {
            let generated = [both[1].clone(), other];
            assert_eq!(
                ungenerated(&pending, &generated, &SourceDb::new()),
                [&pending[1]]
            );
        }
        let diagnostic = ungenerated_diagnostic(&pending[1]);
        assert_eq!(diagnostic.code, Code::U8001);
        assert_eq!(diagnostic.primary, at("src/a.una", 4, 5));
    }

    /// The package of `text` in the module `m`, and its analysis, which finds no error in it.
    fn analyzed(text: &str) -> (Package, crate::Analysis) {
        let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
        let files = [
            file("ita.una", "ita m\n  version 0.1.0\n  edition 0.5\n"),
            file("src/m.una", text),
        ];
        let package = crate::package::load_files(&files).unwrap();
        let analysis = on_large_stack(|| analyze(&package, None));
        // Files in memory have no lock.
        let others = analysis.diagnostics.iter();
        let others: Vec<_> = others.filter(|d| d.code != Code::U7009).collect();
        assert!(others.is_empty(), "{others:?}");
        (package, analysis)
    }

    #[test]
    fn tier_one_rejects_a_package_whose_obligation_is_not_generated() {
        let (package, analysis) = analyzed("module m\n\npub next(n: Int) -> Int = n + 1\n");
        // One that the checker would have left to be proved, at a place that has none. It is
        // found before any solver starts.
        let mut pending = analysis.pending.clone();
        pending.push(found(ObligationKind::Refinement, at("src/m.una", 3, 28)));
        let solving = Solving::new(DEFAULT_WALLCLOCK);
        let result = tier_one(&package, &analysis.program, &pending, &solving);
        assert!(result.verification.is_none());
        let [diagnostic] = result.diagnostics.as_slice() else {
            panic!("{:?}", result.diagnostics);
        };
        assert_eq!(diagnostic.code, Code::U8001);
        assert_eq!(diagnostic.primary, at("src/m.una", 3, 28));
    }

    #[test]
    fn an_obligation_in_code_that_nothing_reaches_is_not_missing() {
        // No path of the value of `y` completes, so nothing after it has an obligation: neither
        // its own refinement, the call of `need`, nor the result.
        let text = "module m\n\nkind Bad = Low | High\n\nkind Pos = Int where it > 0\n\nneed(n: Pos) -> Pos = n\n\npub after(x: Int) -> Pos\n  fails Bad\n=\n  const y: Pos = if x > 0 then fail Low else fail High\n  need(x)\n";
        let (package, analysis) = analyzed(text);
        let layout = source_layout(&package);
        let generated = una_verify::generated(&analysis.program, &package.sources, layout).unwrap();
        let left = |pending: &[PendingObligation]| {
            let held = sites(&package.sources, &generated.obligations);
            (
                ungenerated(pending, &held, &package.sources).len(),
                missing(pending, &generated, &analysis.program, &package.sources).len(),
            )
        };
        let (without, with) = left(&analysis.pending);
        assert!(without > 0, "{:?}", analysis.pending);
        assert_eq!(with, 0, "{:?}", analysis.pending);
        // One in the code that is reached, on the line of the value, is missing all the same.
        let live = [found(ObligationKind::Refinement, at("src/m.una", 12, 21))];
        assert_eq!(left(&live), (1, 1));
    }

    #[test]
    fn an_obligation_that_only_the_verifier_has_is_never_an_internal_error() {
        let refinement = ObligationKind::Refinement;
        let generated = [
            (refinement, at("src/a.una", 3, 5)),
            (refinement, at("src/a.una", 3, 20)),
            (ObligationKind::EffectCondition, at("src/a.una", 3, 5)),
        ];
        // The checker recorded none, as for the arguments of an `update` written without labels.
        assert!(ungenerated(&[], &generated, &SourceDb::new()).is_empty());
        // It recorded one: the others, of its line and of its very place, are no reason to refuse.
        let pending = [found(refinement, at("src/a.una", 3, 5))];
        assert!(ungenerated(&pending, &generated, &SourceDb::new()).is_empty());
        // One place that the checker recorded twice needs only one that is generated there.
        let twice = [pending[0].clone(), pending[0].clone()];
        assert!(ungenerated(&twice, &generated[..1], &SourceDb::new()).is_empty());
    }

    /// The kinds that the programs of the tests below use.
    const KINDS: &str =
        "module m\n\npub kind Pos = Int where it > 0\n\npub kind Big = Int where it > 10\n\n";

    /// How many pending obligations tier 1 has at another place or not at all, and those that
    /// the comparison finds missing, once `keep` has chosen among the obligations of `text`.
    fn compared(text: &str, keep: impl Fn(usize, &Location) -> bool) -> (usize, Vec<Position>) {
        let (package, analysis) = analyzed(&format!("{KINDS}{text}"));
        compared_in(&package, &analysis, keep)
    }

    /// [`compared`] for a package that is already analyzed.
    fn compared_in(
        package: &Package,
        analysis: &crate::Analysis,
        keep: impl Fn(usize, &Location) -> bool,
    ) -> (usize, Vec<Position>) {
        let (program, sources) = (&analysis.program, &package.sources);
        let mut generated =
            una_verify::generated(program, sources, source_layout(package)).unwrap();
        let mut index = 0;
        generated.obligations.retain(|one| {
            index += 1;
            keep(index - 1, &sources.location(one.source))
        });
        let held = sites(sources, &generated.obligations);
        let elsewhere = ungenerated(&analysis.pending, &held, sources).len();
        let missing = missing(&analysis.pending, &generated, program, sources);
        let places = missing.into_iter().map(|one| one.location.start);
        (elsewhere, places.collect())
    }

    #[test]
    fn a_default_answers_for_itself_in_editions_0_1_and_0_2() {
        // Where tier 1 refutes a value of `default_places_refuted_*`, and the statement at which
        // the checker leaves it to be proved, both by line and column in edition 0.1. The
        // module of edition 0.2 has one line more above them.
        let places = [
            ((30, 18), (29, 3)),
            ((34, 3), (34, 3)),
            ((41, 20), (40, 5)),
            ((47, 27), (47, 27)),
            ((53, 27), (53, 27)),
            ((60, 36), (59, 3)),
        ];
        for (edition, below) in [("0_1", 0), ("0_2", 1)] {
            let case = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/conformance/verification")
                .join(format!("default_places_refuted_{edition}"));
            let package = crate::package::load(&case).unwrap();
            let analysis = on_large_stack(|| analyze(&package, None));
            assert!(
                analysis.diagnostics.is_empty(),
                "{:?}",
                analysis.diagnostics
            );
            let position = |(line, col): (u32, u32)| Position {
                line: line + below,
                col,
            };
            let whole = compared_in(&package, &analysis, |_, _| true);
            assert_eq!(whole.1, Vec::new(), "{edition}");
            for (value, statement) in places {
                let lost = position(value);
                let left = compared_in(&package, &analysis, |_, at| at.start != lost);
                assert_eq!(left.1, [position(statement)], "{edition}: {value:?}");
            }
        }
    }

    #[test]
    fn each_branch_that_a_lambda_returns_in_parentheses_answers_for_itself() {
        // The whole `if` owes nothing: each branch does, at its own place.
        let text = "pub later(c: Bool, f: fn(Pos) -> Int) -> fn(Int) -> fn(Big) -> Int = fn(q) -> (if c then f else f)\n";
        assert_eq!(compared(text, |_, _| true), (0, Vec::new()));
        for col in [90, 97] {
            let place = Position { line: 7, col };
            assert_eq!(compared(text, |_, at| at.start != place), (1, vec![place]));
        }
    }

    #[test]
    fn an_update_in_place_owes_at_the_call_and_its_item_at_the_item() {
        // The new map owes the refinement of `Few` at the call, and the stored value that of
        // `Pos` at the value: neither answers for the other.
        let text = "pub kind Few = Map[Int, Pos] where it.len <= 9\n\npub put(edit p: Few, x: Int) -> Bool\n=\n  if p.len < 9 and x > 0\n    edit p.set(key: 1, value: x)\n    true\n  else\n    false\n";
        assert_eq!(compared(text, |_, _| true), (0, Vec::new()));
        for place in [
            Position { line: 12, col: 5 },
            Position { line: 12, col: 31 },
        ] {
            assert_eq!(compared(text, |_, at| at.start != place), (1, vec![place]));
        }
    }

    /// Two branches that each take fewer numbers than the binder of the whole `if` promises.
    const TWO_BRANCHES: &str = "pub both(c: Bool, d: fn(Pos) -> Int, o: fn(Pos) -> Int) -> Int\n=\n  const r: fn(Big) -> Int = if c\n    d\n  else\n    o\n  1\n";

    #[test]
    fn an_obligation_at_the_place_a_value_goes_to_answers_for_it() {
        // The checker names each branch, and tier 1 proves both at the whole `if`.
        assert_eq!(compared(TWO_BRANCHES, |_, _| true), (2, Vec::new()));
        // With none there, both are missing.
        let (d, o) = (Position { line: 10, col: 5 }, Position { line: 12, col: 5 });
        assert_eq!(compared(TWO_BRANCHES, |_, _| false), (2, vec![d, o]));
    }

    #[test]
    fn the_whole_answers_for_a_branch_that_tier_one_leaves_out() {
        // The limit of the comparison: of the two obligations at the whole `if` only one is
        // left, so nothing proves the other branch, and the comparison finds nothing. With each
        // one at its own branch (una#3499) this test has one missing.
        assert!(compared(TWO_BRANCHES, |index, _| index != 0).1.is_empty());
        assert!(compared(TWO_BRANCHES, |index, _| index != 1).1.is_empty());
        assert_eq!(compared(TWO_BRANCHES, |index, _| index > 1).1.len(), 2);
    }

    #[test]
    fn an_obligation_of_another_value_never_answers() {
        // Two binders of one function, each with an obligation of one kind at a whole `if`.
        let text = "pub apart(c: Bool, d: fn(Pos) -> Int, o: fn(Big) -> Int) -> Int\n=\n  const r: fn(Big) -> Int = if c\n    d\n  else\n    o\n  const s: fn(Big) -> Int = if c\n    o\n  else\n    d\n  1\n";
        assert_eq!(compared(text, |_, _| true), (2, Vec::new()));
        let first = compared(text, |_, at| at.start.line != 9);
        assert_eq!(first, (2, vec![Position { line: 10, col: 5 }]));
        let second = compared(text, |_, at| at.start.line != 13);
        assert_eq!(second, (2, vec![Position { line: 16, col: 5 }]));
    }

    #[test]
    fn a_default_and_the_call_answer_each_for_its_own_value() {
        // The checker names both function types at the call, and tier 1 each at its value.
        let text = "pub kind Boom = | Bang\n\npub call(c: Bool, v: fn(Pos) -> Int) -> fn(Pos) -> Int\n  fails Boom\n=\n  if c\n    fail Bang\n  v\n\npub returned(c: Bool, v: fn(Pos) -> Int, d: fn(Pos) -> Int) -> fn(Big) -> Int\n=\n  call(c, v)\n    if error use d\n";
        assert_eq!(compared(text, |_, _| true), (0, Vec::new()));
        let call = Position { line: 18, col: 3 };
        assert_eq!(compared(text, |_, at| at.start.line != 19).1, [call]);
        assert_eq!(compared(text, |_, at| at.start.line != 18).1, [call]);
    }

    /// A call whose own function type owes nothing at any binder of the tests below.
    const CALL: &str = "pub kind Boom = | Bang\n\npub call(c: Bool, v: fn(Int) -> Int) -> fn(Int) -> Int\n  fails Boom\n=\n  if c\n    fail Bang\n  v\n\n";

    #[test]
    fn a_default_alone_owes_what_the_call_does_not() {
        let text = format!(
            "{CALL}pub returned(c: Bool, v: fn(Int) -> Int, d: fn(Pos) -> Int) -> fn(Big) -> Int\n=\n  call(c, v)\n    if error use d\n"
        );
        assert_eq!(compared(&text, |_, _| true), (0, Vec::new()));
        // Without the default's own, nothing else answers for it.
        let call = Position { line: 18, col: 3 };
        assert_eq!(compared(&text, |_, at| at.start.line != 19).1, [call]);
    }

    #[test]
    fn a_race_answers_for_the_values_of_its_tasks() {
        let text = format!(
            "{CALL}pub race(c: Bool, v: fn(Int) -> Int, d: fn(Pos) -> Int, o: fn(Big) -> Int) -> Int\n=\n  const r: fn(Big) -> Int = first of\n    call(c, v)\n      if error use d\n    o\n  1\n"
        );
        assert_eq!(compared(&text, |_, _| true).1, Vec::new());
        // Without the obligation of the race, the default has none.
        let default = Position { line: 19, col: 5 };
        let missing = compared(&text, |_, at| at.start.line != 18).1;
        assert!(missing.contains(&default), "{missing:?}");
    }

    #[test]
    fn a_branch_that_fails_owes_nothing_and_the_other_one_does() {
        let text = "pub kind Bad = Low | High\n\npub one(x: Int) -> Int\n  fails Bad\n=\n  const y: Pos = if x > 0 then fail Low else 3\n  y\n";
        assert_eq!(compared(text, |_, _| true).1, Vec::new());
        let missing = compared(text, |_, _| false).1;
        let (whole, fails) = (
            Position { line: 12, col: 18 },
            Position { line: 12, col: 32 },
        );
        let value = Position { line: 12, col: 46 };
        assert!(missing.contains(&whole), "{missing:?}");
        assert!(missing.contains(&value), "{missing:?}");
        assert!(!missing.contains(&fails), "{missing:?}");
    }

    #[test]
    fn a_join_in_parentheses_is_compared_by_its_branches() {
        let text = "pub grouped(c: Bool, d: List[Big], o: List[Big]) -> Int\n=\n  const r: List[Pos] = (if c then d else o)\n  r.len\n";
        assert_eq!(compared(text, |_, _| true), (0, Vec::new()));
        let (d, o) = (Position { line: 9, col: 35 }, Position { line: 9, col: 42 });
        // Each branch is asked for, whatever the other has.
        assert_eq!(compared(text, |_, at| at.start != d).1, [d]);
        assert_eq!(compared(text, |_, at| at.start != o).1, [o]);
    }

    #[test]
    fn a_task_of_a_together_for_gives_a_forecast_only() {
        let text =
            "pub each(xs: List[List[Big]]) -> List[List[Pos]]\n=\n  together for x in xs\n    x\n";
        let (_, analysis) = analyzed(&format!("{KINDS}{text}"));
        let task = Position { line: 10, col: 5 };
        let of_task = analysis.pending.iter();
        let asked: Vec<Asked> = of_task
            .filter(|one| one.location.start == task)
            .map(|one| one.asked)
            .collect();
        assert!(!asked.is_empty(), "{:?}", analysis.pending);
        assert!(asked.iter().all(|asked| *asked == Asked::Task), "{asked:?}");
        // The list owes what the result asks of its items, at the list as a whole.
        assert_eq!(compared(text, |_, _| true), (0, Vec::new()));
        let list = Position { line: 9, col: 3 };
        assert_eq!(compared(text, |_, _| false), (1, vec![list]));
    }

    #[test]
    fn a_predicate_called_in_a_clause_leaves_nothing_to_prove() {
        // The clauses state facts and never run, so no argument in them owes the kind of a
        // predicate's parameter; the argument of the call in code does.
        let text = "predicate reflect low(n: Pos) -> Bool = n < 5\n\npredicate reflect both(n: Int) -> Bool = low(n) and low(n - 1)\n\nkind Low = Int where low(it)\n\npub clauses(n: Int) -> Int\n  requires low(n)\n  ensures low(result)\n=\n  n\n\npub code(n: Big) -> Bool = low(n)\n";
        assert_eq!(compared(text, |_, _| true).1, Vec::new());
        let missing = compared(text, |_, _| false).1;
        let refined: Vec<u32> = missing.iter().map(|at| at.line).collect();
        assert_eq!(refined, [17, 19]);
    }

    #[test]
    fn a_constructor_in_a_field_of_a_type_parameter_answers_at_the_whole() {
        let text = "pub kind Box[T]\n  item: T\n\npub kind Own[T]\n  a: Option[fn(Big) -> Int]\n  b: T\n\npub built(f: fn(Pos) -> Int) -> Box[Option[fn(Big) -> Int]] = Box(item: Some(f))\n\npub own(f: fn(Pos) -> Int) -> Own[fn(Big) -> Int] = Own(a: Some(f), b: f)\n";
        assert_eq!(compared(text, |_, _| true).1, Vec::new());
        // Without the obligation of the whole, the value inside it has none.
        let inside = Position { line: 14, col: 73 };
        let missing = compared(text, |_, at| at.start.line != 14).1;
        assert!(missing.contains(&inside), "{missing:?}");
        // In a field of a type of its own, only the value's own place answers, though the whole
        // has an obligation too. The checker asks for it twice, as the value of an argument whose
        // function type is compared and as a flow into the field, so its one loss is named twice.
        let fixed = Position { line: 16, col: 60 };
        let missing: BTreeSet<Position> = compared(text, |_, at| at.start != fixed)
            .1
            .into_iter()
            .collect();
        assert_eq!(missing, BTreeSet::from([fixed]));
    }

    #[test]
    fn a_proof_at_the_whole_answers_only_for_the_value_it_is_of() {
        // Two values inside one whole: tier 1 proves both at the whole, and the loss of either is
        // seen, whatever the other has.
        let two = "pub kind Two[T, U]\n  a: T\n  b: U\n\npub built(g: fn(Pos) -> Int) -> Int\n=\n  const r: Two[List[fn(Big) -> Int], List[fn(Big) -> Int]] = Two(a: [g], b: [g])\n  1\n";
        let whole = Position { line: 13, col: 62 };
        assert_eq!(compared(two, |_, _| true).1, Vec::new());
        for lost in 0..2 {
            let seen = std::cell::Cell::new(0);
            let missing = compared(two, |_, at| {
                let here = at.start == whole;
                seen.set(seen.get() + usize::from(here));
                !here || seen.get() != lost + 1
            });
            assert_eq!(seen.get(), 2);
            assert!(missing.1.contains(&whole), "{lost}: {missing:?}");
        }
        // The whole has an obligation of its own there, of its kind's `where`, which is no
        // function type's and never answers for one.
        let own = "pub kind Tag[T]\n  item: T\n  n: Int\n\npub kind Held = Tag[Option[fn(Big) -> Int]] where it.n > 0\n\npub built(f: fn(Pos) -> Int) -> Held = Tag(item: Some(f), n: 1)\n";
        let whole = Position { line: 13, col: 40 };
        assert_eq!(compared(own, |_, _| true).1, Vec::new());
        let missing = compared(own, |_, at| at.start != whole).1;
        assert!(missing.contains(&whole), "{missing:?}");
        // Nor does one of a kind's argument there: without the function type's, whichever of
        // the two that is, the value is missing one.
        let mixed = "pub kind Two[T, U]\n  a: T\n  b: U\n\npub built(x: Two[Big, fn(Pos) -> Int]) -> Two[Pos, fn(Big) -> Int] = x\n";
        let whole = Position { line: 11, col: 70 };
        assert_eq!(compared(mixed, |_, _| true).1, Vec::new());
        let missing = (0..2).map(|lost| compared(mixed, |index, _| index != lost).1);
        assert!(missing.into_iter().any(|missing| missing.contains(&whole)));
    }

    #[test]
    fn a_constructor_set_into_a_field_is_asked_for_at_its_arguments() {
        let text = "pub kind Box[T]\n  item: T\n\npub set(edit b: Box[Box[fn(Big) -> Int]], c: Bool, f: fn(Pos) -> Int, g: fn(Pos) -> Int) -> Int\n=\n  b.item = Box(item: f)\n  b.item = Box(item: if c then f else g)\n  1\n";
        assert_eq!(compared(text, |_, _| true).1, Vec::new());
        for line in [12, 13] {
            let argument = Position { line, col: 22 };
            let missing = compared(text, |_, at| at.start != argument).1;
            assert!(missing.contains(&argument), "{missing:?}");
        }
    }

    #[test]
    fn a_join_that_nothing_gives_a_type_asks_nothing_that_each_branch_has() {
        let same = "pub same(c: Bool, x: Big, y: Big) -> Int\n=\n  const r = if c\n    x\n  else\n    y\n  r\n";
        assert_eq!(compared(same, |_, _| false), (0, Vec::new()));
        // With a declared type, each branch owes it.
        let given = same.replace("const r =", "const r: Pos =");
        assert_eq!(compared(&given, |_, _| true).1, Vec::new());
        assert!(!compared(&given, |_, _| false).1.is_empty());
    }

    #[test]
    fn a_join_that_nothing_gives_a_type_asks_only_what_it_keeps() {
        // The join keeps no refinement that one branch lacks, so neither branch owes one.
        let lists = "pub list(c: Bool, d: List[Pos], o: List[Int]) -> Int\n=\n  const r = if c\n    d\n  else\n    o\n  r.len\n";
        assert_eq!(compared(lists, |_, _| false), (0, Vec::new()));
        // At an invariant parameter it has the first one's argument, which the other enters.
        let cells = "pub kind Cell[T]\n  get: T\n  put: fn(T) -> Int\n\npub cell(c: Bool, a: Cell[Pos], b: Cell[Int]) -> Int\n=\n  const r = if c\n    a\n  else\n    b\n  1\n";
        assert_eq!(compared(cells, |_, _| true), (0, Vec::new()));
        let other = Position { line: 16, col: 5 };
        assert_eq!(compared(cells, |_, _| false), (1, vec![other]));
    }
}
