//! `una fix [path]`: applies the mechanical repairs that `una check` reports (ADR 0084).
//!
//! Edits are applied in memory, in rounds that each check the package again at tier 0, where
//! every mechanical edit but one comes from. A round whose tier-0 check is clean also checks
//! tier 1, when the requested tier is 1, for the edits of callees' conditions (ADR 0084 and ADR
//! 0092, amendments of 2026-10-14). Then every module that parses is formatted, each changed
//! file is written once, and the package is checked at the requested tier for what remains.
//!
//! Every load of the run reads the manifest from disk again, and each one is checked as the
//! first is (#2535, #2606): a manifest with errors is reported and stops the run, and a manifest
//! that differs from the one the run started with stops it as a usage error. The run never
//! reads a module in an edition other than the one the manifest stated when it started, and
//! writes nothing after such a stop.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use una_check::types::PendingObligation;
use una_diag::{Code, Diagnostic, Domain, Edit, ObligationKind, Position, Repair, in_output_order};
use una_project::{Edition, Format, LoadError};
use una_syntax::{Interner, SourceDb};

use crate::fix_edits::{self, Composed};
use crate::package::{self, Package};
use crate::verification::{self, Solving};
use crate::{ExitStatus, Tier, analyze_while, check_files_while, keyword_set, on_large_stack};

/// The most rounds one run applies (ADR 0084 rule 3).
const MAX_ROUNDS: usize = 16;

/// The schema of `una fix --json`.
const FIX_SCHEMA: &str = "una.fix/1";

/// The options of `una fix`.
pub(crate) struct FixOptions {
    /// The tier of the final check.
    pub(crate) tier: Tier,
    /// Report what would be applied, and write nothing.
    pub(crate) dry_run: bool,
    pub(crate) json: bool,
    pub(crate) color: bool,
    pub(crate) solving: Solving,
}

/// Why rounds stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Stopped {
    /// A round found no edit to apply.
    Done,
    /// The texts returned to a state already seen.
    Cycle,
    /// [`MAX_ROUNDS`] rounds ran.
    Limit,
}

/// An applied edit, with its positions in the text of its round.
#[derive(Clone, Debug, Serialize)]
struct Applied {
    round: usize,
    file: String,
    code: Code,
    description: String,
    start: Position,
    end: Position,
    replacement: String,
}

/// A first repair with an edit that was not applied, in the final text.
#[derive(Clone, Debug, Serialize)]
struct Skipped {
    file: String,
    code: Code,
    start: Position,
    description: String,
    reason: &'static str,
}

/// An edit against the original text of its file (#2625): applied in one pass with the others
/// of its file, they give the text `una fix` writes.
#[derive(Clone, Debug, Serialize)]
struct OriginalEdit {
    file: String,
    start: Position,
    end: Position,
    replacement: String,
}

/// `una.fix/1`, with keys in the order of ADR 0084 rule 6 and `edits` (#2625, ADR 0076 rule 1).
#[derive(Serialize)]
struct FixDocument<'a> {
    schema: &'static str,
    dry_run: bool,
    rounds: usize,
    stopped: Stopped,
    applied: &'a [Applied],
    skipped: &'a [Skipped],
    formatted: &'a [String],
    edits: &'a [OriginalEdit],
    diagnostics: Vec<&'a Diagnostic>,
}

/// One module of the package as `una fix` holds it.
struct Module {
    /// Where it is on disk, which is also its key in a loading overlay.
    disk: PathBuf,
    /// Its decoded text, as the rounds leave it.
    text: String,
    /// Whether the file on disk differs from its decoded text: `\r\n` line ends.
    crlf: bool,
    /// Whether it holds invalid UTF-8; such a file is never written.
    invalid: bool,
}

/// What the first load of a run read of the package's manifest, which every later load of the
/// run must read again (#2606): the manifest's format and text, and for a single file the
/// edition of the manifest above it.
#[derive(Debug, PartialEq, Eq)]
struct Pinned {
    format: Format,
    both_manifests: bool,
    manifest: Option<String>,
    enclosing_edition: Option<Edition>,
}

impl Pinned {
    /// What `package` was loaded with. O(n) in the size of the manifest.
    fn of(package: &Package) -> Pinned {
        Pinned {
            format: package.format,
            both_manifests: package.both_manifests,
            manifest: package
                .manifest
                .map(|id| package.sources.file(id).text().to_owned()),
            enclosing_edition: package.enclosing_edition,
        }
    }
}

/// Why a load stopped the run.
enum Stop {
    /// A usage error, already reported on stderr: a file cannot be read any more, or the
    /// manifest changed since the run started.
    Usage,
    /// The manifest has these errors now (#2535, #2606).
    Manifest(Box<Package>, Vec<Diagnostic>),
}

/// What the run wrote before a stop: nothing, unless the stop came at the final check or at a
/// failed write after other files were written (#2666).
#[derive(Clone, Copy)]
struct Written<'a> {
    rounds: usize,
    stopped: Stopped,
    applied: &'a [Applied],
    formatted: &'a [String],
    /// The files written only with `\n` for their `\r\n` line ends, which no `formatted`
    /// line names (#2666).
    line_ends: &'a [String],
    /// The composed edits of what was written, against the files as read (#2625).
    edits: &'a [OriginalEdit],
    /// Whether the stop came after the files were written: its output then says what was.
    after_writes: bool,
}

impl Written<'_> {
    /// Nothing was written.
    const NOTHING: Written<'static> = Written {
        rounds: 0,
        stopped: Stopped::Done,
        applied: &[],
        formatted: &[],
        line_ends: &[],
        edits: &[],
        after_writes: false,
    };
}

/// `una fix [path]` (`spec/13 §5`, ADR 0084).
pub(crate) fn fix_command(
    path: &Path,
    options: FixOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    let root = crate::write_root(path);
    let served = options.solving.served.clone();
    let mut write = |disk: &Path, text: &str| match &served {
        Some(served) => served.write(disk, text),
        None => crate::write_through_rename(&root, disk, text),
    };
    fix_with(path, options, &mut || {}, &mut write, stdout, stderr)
}

/// [`fix_command`], which calls `before_load` before each load of the package after the
/// first, and writes each changed file with `write`: the tests change the manifest there, as
/// an editor saving it during the run would, and make a write fail, as a full disk would.
fn fix_with(
    path: &Path,
    options: FixOptions,
    before_load: &mut dyn FnMut(),
    write: &mut dyn FnMut(&Path, &str) -> io::Result<()>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    // As `package::load`, confined when the command serves a call of `una mcp` (ADR 0150).
    let served = options.solving.served.clone();
    let package = match package::load_served(path, &BTreeMap::new(), None, served.as_deref()) {
        Ok(package) => package,
        Err(error) => {
            writeln!(stderr, "error: {error}")?;
            return Ok(ExitStatus::Usage);
        }
    };
    // A manifest with errors chooses no edition to read the modules in, so no repair is taken
    // and no module formatted or written: its errors are reported (#2535).
    let refused = package::manifest_errors(&package);
    if !refused.is_empty() {
        return refuse(
            &package,
            &refused,
            Written::NOTHING,
            &options,
            stdout,
            stderr,
        );
    }
    // Each later load must read this manifest again, or the run stops (#2606).
    let pinned = Pinned::of(&package);
    let mut modules = modules_of(&package);
    let original: BTreeMap<String, String> = modules
        .iter()
        .map(|(name, module)| (name.clone(), module.text.clone()))
        .collect();
    let mut applied = Vec::new();
    // Each module's change from its original text, through the rounds and the format step.
    let mut composed: BTreeMap<String, Composed> = BTreeMap::new();
    let mut seen = BTreeSet::from([texts(&modules)]);
    let mut rounds = 0;
    // What the last round's tier 1 checked, every file of the package, and its diagnostics:
    // the final check reuses them when every file is the same, rather than solve again.
    let mut checked: Option<(Files, Vec<Diagnostic>)> = None;
    let stopped = loop {
        let package = match reload(
            path,
            &modules,
            &pinned,
            before_load,
            served.as_deref(),
            stderr,
        )? {
            Ok(package) => package,
            Err(stop) => return end(stop, Written::NOTHING, &options, stdout, stderr),
        };
        let (diagnostics, program, pending) = match analyzed(&package, served.as_deref()) {
            Ok(analyzed) => analyzed,
            Err(stopped) => {
                writeln!(stderr, "error: {stopped}")?;
                return Ok(ExitStatus::Usage);
            }
        };
        let mut taken = take_round(&diagnostics, &package.sources, &modules);
        // ADR 0084, amendment of 2026-10-14: a clean tier 0 checks tier 1, whose only
        // candidates are the edits of refuted `effect_condition` obligations. The report gives
        // none while an obligation is unknown (ADR 0092's condition (h)), so such a round takes
        // no edit and the rounds stop. A program for which the checker computed no such edit
        // has no candidate there, so its tier 1 is left to the final check.
        if diagnostics.is_empty()
            && options.tier == Tier::One
            && (!program.condition_edits.is_empty() || restores_locks(&program))
        {
            let found = match verification::tier_one_served(
                &package,
                &program,
                &pending,
                &options.solving,
                None,
            ) {
                Ok(found) => found.diagnostics,
                Err(stopped) => {
                    writeln!(stderr, "error: {stopped}")?;
                    return Ok(ExitStatus::Usage);
                }
            };
            let candidates: Vec<Diagnostic> = found
                .iter()
                .filter(|diagnostic| tier_one_candidate(diagnostic))
                .cloned()
                .collect();
            taken = take_round(&candidates, &package.sources, &modules);
            checked = snapshot(&package.sources).map(|files| (files, found));
        }
        if taken.is_empty() {
            break Stopped::Done;
        }
        rounds += 1;
        for (name, edits) in taken {
            let Some(module) = modules.get_mut(&name) else {
                continue;
            };
            let step: Vec<fix_edits::StepEdit> = edits
                .iter()
                .map(|(start, end, edit, ..)| (*start..*end, edit.replacement.len()))
                .collect();
            composed.entry(name.clone()).or_default().then(&step);
            // From the end of the text, so that earlier offsets stay valid.
            for (start, end, edit, code, description) in edits.into_iter().rev() {
                module.text.replace_range(start..end, &edit.replacement);
                applied.push(Applied {
                    round: rounds,
                    file: name.clone(),
                    code,
                    description,
                    start: edit.location.start,
                    end: edit.location.end,
                    replacement: edit.replacement,
                });
            }
        }
        if !seen.insert(texts(&modules)) {
            break Stopped::Cycle;
        }
        if rounds == MAX_ROUNDS {
            break Stopped::Limit;
        }
    };
    // Within a round, edits were applied from the end of each file; report them in text order.
    applied.sort_by(|a, b| {
        (a.round, &a.file, a.start.line, a.start.col).cmp(&(
            b.round,
            &b.file,
            b.start.line,
            b.start.col,
        ))
    });
    let package = match reload(
        path,
        &modules,
        &pinned,
        before_load,
        served.as_deref(),
        stderr,
    )? {
        Ok(package) => package,
        Err(stop) => return end(stop, Written::NOTHING, &options, stdout, stderr),
    };
    let unformatted: BTreeMap<String, String> = modules
        .iter()
        .map(|(name, module)| (name.clone(), module.text.clone()))
        .collect();
    // A canonical form that does not parse is a bug of the formatter: nothing is written, and
    // the internal error is reported (#2661).
    let formatted = match format_modules(&package, &mut modules, served.as_deref()) {
        Ok(Ok(formatted)) => formatted,
        Err(stopped) => {
            writeln!(stderr, "error: {stopped}")?;
            return Ok(ExitStatus::Usage);
        }
        Ok(Err(refused)) => {
            return refuse(
                &package,
                &refused,
                Written::NOTHING,
                &options,
                stdout,
                stderr,
            );
        }
    };
    for name in &formatted {
        if let (Some(before), Some(module)) = (unformatted.get(name), modules.get(name)) {
            let step = fix_edits::line_diff(before, &module.text);
            composed.entry(name.clone()).or_default().then(&step);
        }
    }
    let edits = original_edits(&original, &modules, &composed);
    let line_ends = line_ends_only(&modules, &formatted);
    // The files are written: a stop here reports what was written with the manifest's errors.
    let written = Written {
        rounds,
        stopped,
        applied: &applied,
        formatted: &formatted,
        line_ends: &line_ends,
        edits: &edits,
        after_writes: true,
    };
    if !options.dry_run {
        let changed = |name: &String, module: &Module| {
            !module.invalid && (original.get(name) != Some(&module.text) || module.crlf)
        };
        if let Some(served) = &served {
            let targets = modules
                .iter()
                .filter(|(name, module)| changed(name, module))
                .map(|(_, module)| module.disk.as_path());
            if let Err(refused) = served.admits_writes(targets) {
                writeln!(stderr, "error: {refused}")?;
                return Ok(ExitStatus::Usage);
            }
        }
        let mut done: BTreeSet<&str> = BTreeSet::new();
        for (name, module) in &modules {
            if !changed(name, module) {
                continue;
            }
            if let Err(error) = write(&module.disk, &module.text) {
                writeln!(
                    stderr,
                    "error: {}; no further file is written",
                    crate::cannot_write(&module.disk, &error)
                )?;
                return partly_written(written, &done, &options, stdout, stderr);
            }
            done.insert(name.as_str());
        }
    }
    let package = match reload(
        path,
        &modules,
        &pinned,
        before_load,
        served.as_deref(),
        stderr,
    )? {
        Ok(package) => package,
        Err(stop) => return end(stop, written, &options, stdout, stderr),
    };
    // Stopped here, the run says what it wrote, as after a changed manifest.
    let (mut diagnostics, program, pending) = match analyzed(&package, served.as_deref()) {
        Ok(analyzed) => analyzed,
        Err(stopped) => {
            writeln!(stderr, "error: {stopped}")?;
            return end(Stop::Usage, written, &options, stdout, stderr);
        }
    };
    if options.tier == Tier::One && diagnostics.is_empty() {
        diagnostics = match snapshot(&package.sources).and_then(|now| reused(checked, &now)) {
            Some(found) => found,
            None => {
                match verification::tier_one_served(
                    &package,
                    &program,
                    &pending,
                    &options.solving,
                    None,
                ) {
                    Ok(found) => found.diagnostics,
                    Err(stopped) => {
                        writeln!(stderr, "error: {stopped}")?;
                        return end(Stop::Usage, written, &options, stdout, stderr);
                    }
                }
            }
        };
    }
    let mut skipped = skipped_repairs(&diagnostics, &modules, stopped);
    // ADR 0137 rule 11: the `let`s of doc comments' code are listed with the rest, in text order.
    let left = doc_comment_lets(&package, &modules);
    if !left.is_empty() {
        skipped.extend(left);
        skipped.sort_by(|a, b| {
            (&a.file, a.start.line, a.start.col).cmp(&(&b.file, b.start.line, b.start.col))
        });
    }
    if options.json {
        let document = FixDocument {
            schema: FIX_SCHEMA,
            dry_run: options.dry_run,
            rounds,
            stopped,
            applied: &applied,
            skipped: &skipped,
            formatted: &formatted,
            edits: &edits,
            diagnostics: in_output_order(&diagnostics),
        };
        match una_diag::json_text(&document) {
            Ok(text) => writeln!(stdout, "{text}")?,
            Err(error) => {
                writeln!(
                    stderr,
                    "internal compiler error (U8001): rendering the output as JSON failed: {error}"
                )?;
                return Ok(ExitStatus::Internal);
            }
        }
        stdout.flush()?;
        return Ok(status(&diagnostics));
    }
    for edit in &applied {
        writeln!(
            stdout,
            "fixed {}:{}:{} {} {}",
            edit.file, edit.start.line, edit.start.col, edit.code, edit.description
        )?;
    }
    // #2625: a change of the format step is a change `una fix` writes, so it is listed too.
    for file in &formatted {
        writeln!(stdout, "formatted {file}")?;
    }
    print_line_ends(&line_ends, stdout)?;
    for skip in &skipped {
        writeln!(
            stdout,
            "skipped {}:{}:{} {} {}: {}",
            skip.file, skip.start.line, skip.start.col, skip.code, skip.description, skip.reason
        )?;
    }
    print_stopped(stopped, stdout)?;
    stdout.flush()?;
    crate::report(
        &diagnostics,
        &package.sources,
        false,
        options.color,
        stdout,
        stderr,
    )
}

/// The diagnostics of `package` at tier 0, its Core IR and what the checker left to be proved, or
/// the error of a call of `una mcp` that was cancelled meanwhile.
fn analyzed(
    package: &Package,
    served: Option<&crate::mcp::Served>,
) -> Result<(Vec<Diagnostic>, una_core::Program, Vec<PendingObligation>), LoadError> {
    on_large_stack(|| {
        analyze_while(package, None, &mut || crate::mcp::going(served))
            .map(|analysis| (analysis.diagnostics, analysis.program, analysis.pending))
    })
}

/// The output of a run that `stop` ended, after it wrote `written`. A usage error after the
/// files were written, such as a valid manifest that changed at the final check (#2606), still
/// says what was written, with exit code 2, so that the caller knows which files changed.
fn end(
    stop: Stop,
    written: Written<'_>,
    options: &FixOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    match stop {
        Stop::Usage if written.after_writes => {
            match print_written(written, &[], options, stdout, stderr)? {
                Some(failed) => Ok(failed),
                None => Ok(ExitStatus::Usage),
            }
        }
        Stop::Usage => Ok(ExitStatus::Usage),
        Stop::Manifest(package, errors) => {
            refuse(&package, &errors, written, options, stdout, stderr)
        }
    }
}

/// The output of `una fix` for a package whose manifest has `errors` (#2535, #2606): what the
/// run wrote before it found them, which is nothing unless they appeared after the files were
/// written, and the errors, as `una check` reports them.
fn refuse(
    package: &Package,
    errors: &[Diagnostic],
    written: Written<'_>,
    options: &FixOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    if let Some(failed) = print_written(written, errors, options, stdout, stderr)? {
        return Ok(failed);
    }
    if options.json {
        return Ok(status(errors));
    }
    crate::report(
        errors,
        &package.sources,
        false,
        options.color,
        stdout,
        stderr,
    )
}

/// Prints what a stopped run wrote: with `--json`, the `una.fix/1` document with `diagnostics`,
/// its composed `edits` included (#2625); otherwise its `fixed`, `formatted` and `normalized`
/// lines (#2666) and, when the rounds did not finish, its `stopped:` line. No final check ran,
/// so nothing is listed as skipped. `Some` with the exit status when the document cannot be
/// rendered.
fn print_written(
    written: Written<'_>,
    diagnostics: &[Diagnostic],
    options: &FixOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<Option<ExitStatus>> {
    if options.json {
        let document = FixDocument {
            schema: FIX_SCHEMA,
            dry_run: options.dry_run,
            rounds: written.rounds,
            stopped: written.stopped,
            applied: written.applied,
            skipped: &[],
            formatted: written.formatted,
            edits: written.edits,
            diagnostics: in_output_order(diagnostics),
        };
        match una_diag::json_text(&document) {
            Ok(text) => writeln!(stdout, "{text}")?,
            Err(error) => {
                writeln!(
                    stderr,
                    "internal compiler error (U8001): rendering the output as JSON failed: {error}"
                )?;
                return Ok(Some(ExitStatus::Internal));
            }
        }
        stdout.flush()?;
        return Ok(None);
    }
    for edit in written.applied {
        writeln!(
            stdout,
            "fixed {}:{}:{} {} {}",
            edit.file, edit.start.line, edit.start.col, edit.code, edit.description
        )?;
    }
    for file in written.formatted {
        writeln!(stdout, "formatted {file}")?;
    }
    print_line_ends(written.line_ends, stdout)?;
    print_stopped(written.stopped, stdout)?;
    stdout.flush()?;
    Ok(None)
}

/// The output of a run whose write of a file failed after it wrote the files of `done` (#2666):
/// what it wrote, as a stop after the writes reports it, restricted to those files, with exit
/// code 2. A failure at the first file wrote nothing, and prints nothing more, as a usage error
/// before the writes. O(a + f + e) in the applied edits, files and composed edits.
fn partly_written(
    written: Written<'_>,
    done: &BTreeSet<&str>,
    options: &FixOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    if done.is_empty() {
        return Ok(ExitStatus::Usage);
    }
    let applied: Vec<Applied> = written
        .applied
        .iter()
        .filter(|edit| done.contains(edit.file.as_str()))
        .cloned()
        .collect();
    let formatted: Vec<String> = written
        .formatted
        .iter()
        .filter(|file| done.contains(file.as_str()))
        .cloned()
        .collect();
    let line_ends: Vec<String> = written
        .line_ends
        .iter()
        .filter(|file| done.contains(file.as_str()))
        .cloned()
        .collect();
    let edits: Vec<OriginalEdit> = written
        .edits
        .iter()
        .filter(|edit| done.contains(edit.file.as_str()))
        .cloned()
        .collect();
    let written = Written {
        applied: &applied,
        formatted: &formatted,
        line_ends: &line_ends,
        edits: &edits,
        ..written
    };
    match print_written(written, &[], options, stdout, stderr)? {
        Some(failed) => Ok(failed),
        None => Ok(ExitStatus::Usage),
    }
}

/// The modules that `una fix` writes, or with `--dry-run` would write, with `\n` for their
/// `\r\n` line ends (ADR 0015 D2) and that the format step did not change, as a module that
/// does not parse: no `formatted` line names them, so the human output lists them apart
/// (#2666). In path order.
fn line_ends_only(modules: &BTreeMap<String, Module>, formatted: &[String]) -> Vec<String> {
    modules
        .iter()
        .filter(|(name, module)| module.crlf && !module.invalid && !formatted.contains(*name))
        .map(|(name, _)| name.clone())
        .collect()
}

/// The `normalized` lines of the files of [`line_ends_only`] (`spec/13 §5`, #2666).
fn print_line_ends(files: &[String], stdout: &mut dyn Write) -> io::Result<()> {
    for file in files {
        writeln!(stdout, "normalized {file}: \\r\\n line ends written as \\n")?;
    }
    Ok(())
}

/// The `stopped:` line of rounds that did not finish (`spec/13 §5`).
fn print_stopped(stopped: Stopped, stdout: &mut dyn Write) -> io::Result<()> {
    match stopped {
        Stopped::Done => Ok(()),
        Stopped::Cycle => writeln!(stdout, "stopped: the edits returned to an earlier text"),
        Stopped::Limit => writeln!(stdout, "stopped: {MAX_ROUNDS} rounds applied"),
    }
}

/// The edits of every changed module against its original text, by file and then in text
/// order (#2625): applied to the file as read in one pass, from the last to the first, those
/// of a file give exactly the bytes `una fix` writes, or would write with `--dry-run`. A file
/// whose bytes differ from its decoded text, by its `\r\n` line ends (ADR 0015 D2), is written
/// whole with `\n` line ends, so its one edit replaces all of it. O(n + e) per file of n bytes
/// and e edits, past the composition.
fn original_edits(
    original: &BTreeMap<String, String>,
    modules: &BTreeMap<String, Module>,
    composed: &BTreeMap<String, Composed>,
) -> Vec<OriginalEdit> {
    let mut edits = Vec::new();
    for (name, module) in modules {
        let Some(text) = original.get(name) else {
            continue;
        };
        if module.invalid || *text == module.text && !module.crlf {
            continue;
        }
        let found = if module.crlf {
            vec![fix_edits::OriginalEdit {
                range: 0..text.len(),
                replacement: module.text.clone(),
            }]
        } else {
            composed
                .get(name)
                .cloned()
                .unwrap_or_default()
                .edits(text, &module.text)
        };
        let offsets: Vec<usize> = found
            .iter()
            .flat_map(|edit| [edit.range.start, edit.range.end])
            .collect();
        let at = fix_edits::positions(text, &offsets);
        for (edit, ends) in found.into_iter().zip(at.chunks(2)) {
            let (Some(&start), Some(&end)) = (ends.first(), ends.get(1)) else {
                continue;
            };
            edits.push(OriginalEdit {
                file: name.clone(),
                start,
                end,
                replacement: edit.replacement,
            });
        }
    }
    edits
}

/// The modules of `package`, by their path relative to the package root.
fn modules_of(package: &Package) -> BTreeMap<String, Module> {
    package
        .modules
        .iter()
        .filter_map(|&id| {
            let file = package.sources.file(id);
            let disk = package.disk_paths.get(&id)?.clone();
            let invalid = file.text().char_indices().any(|(offset, c)| {
                c == char::REPLACEMENT_CHARACTER && file.is_invalid_sequence(offset)
            });
            Some((
                file.path().to_owned(),
                Module {
                    disk,
                    text: file.text().to_owned(),
                    crlf: file.first_crlf().is_some(),
                    invalid,
                },
            ))
        })
        .collect()
}

/// Every module's text, in path order: one state of the rounds.
fn texts(modules: &BTreeMap<String, Module>) -> Vec<String> {
    modules.values().map(|module| module.text.clone()).collect()
}

/// The package at `path` with the modules' current texts, after `before_load`. Its manifest,
/// read from disk again, is checked as the run's first load checked it (#2535, #2606): one with
/// errors stops the run with them, and one that differs from `pinned`, the manifest the run
/// started with, stops it as a usage error reported on `stderr`, so that no module is read in
/// an edition the run did not start with. A file that cannot be read any more is a usage error
/// too. O(n) in the size of the package.
fn reload(
    path: &Path,
    modules: &BTreeMap<String, Module>,
    pinned: &Pinned,
    before_load: &mut dyn FnMut(),
    served: Option<&crate::mcp::Served>,
    stderr: &mut dyn Write,
) -> io::Result<Result<Package, Stop>> {
    before_load();
    let overlay: BTreeMap<PathBuf, String> = modules
        .values()
        .filter(|module| !module.invalid)
        .map(|module| (module.disk.clone(), module.text.clone()))
        .collect();
    let package = match package::load_served(path, &overlay, None, served) {
        Ok(package) => package,
        Err(error) => {
            writeln!(stderr, "error: {error}")?;
            return Ok(Err(Stop::Usage));
        }
    };
    let refused = package::manifest_errors(&package);
    if !refused.is_empty() {
        return Ok(Err(Stop::Manifest(Box::new(package), refused)));
    }
    if Pinned::of(&package) != *pinned {
        let manifest = match package.manifest {
            Some(id) => format!("`{}`", package.sources.file(id).path()),
            None => format!("the manifest above `{}`", path.display()),
        };
        writeln!(
            stderr,
            "error: {manifest} changed while `una fix` ran; no further file is written, run `una fix` again"
        )?;
        return Ok(Err(Stop::Usage));
    }
    Ok(Ok(package))
}

/// Every file of a package as it was loaded, by path: the modules, `una.toml` and
/// `verification.lock`.
type Files = BTreeMap<String, String>;

/// Every file of the package by its content, when its decoded text is its bytes: no file holds
/// invalid UTF-8 or a `\r\n`, the two things decoding changes (ADR 0015 D2). `None` otherwise,
/// and then no tier-1 result is reused.
fn snapshot(sources: &SourceDb) -> Option<Files> {
    sources
        .files()
        .map(|(_, file)| {
            let invalid = file.text().char_indices().any(|(offset, c)| {
                c == char::REPLACEMENT_CHARACTER && file.is_invalid_sequence(offset)
            });
            (!invalid && file.first_crlf().is_none())
                .then(|| (file.path().to_owned(), file.text().to_owned()))
        })
        .collect()
}

/// The diagnostics of a round's tier 1, when the final check is of the same package: every file
/// byte for byte the same, `una.toml` and `verification.lock` included (ADR 0084, amendment of
/// 2026-10-14). Otherwise the final check solves again.
fn reused(checked: Option<(Files, Vec<Diagnostic>)>, now: &Files) -> Option<Vec<Diagnostic>> {
    checked.and_then(|(files, found)| (&files == now).then_some(found))
}

/// Whether a diagnostic of tier 1 may give `una fix` an edit: a refuted `effect_condition`
/// obligation (ADR 0084, amendment of 2026-10-14) or a refuted `contract_lock` obligation
/// (amendment of 2026-10-15), the only kinds of tier 1 whose repair carries one. Another kind
/// needs its own amendment first.
fn tier_one_candidate(diagnostic: &Diagnostic) -> bool {
    let kind = diagnostic
        .obligation
        .as_ref()
        .map(|obligation| obligation.kind);
    // ADR 0084, amendment of 2026-10-15: a refuted `contract_lock` obligation is U3023, and
    // its restoration a candidate too; an unknown obligation (U5002) never is.
    (diagnostic.code == Code::U5001 && kind == Some(ObligationKind::EffectCondition))
        || (diagnostic.code == Code::U3023 && kind == Some(ObligationKind::ContractLock))
}

/// Whether the checker computed an edit that restores a locked condition in some header (ADR
/// 0092, amendment of 2026-10-15): such a program has a tier-1 candidate to look for.
fn restores_locks(program: &una_core::Program) -> bool {
    program.modules.iter().any(|module| {
        module.decls.iter().any(|decl| match decl {
            una_core::Decl::Fun(fun) => fun.locks.iter().any(|lock| lock.edit.is_some()),
            _ => false,
        })
    })
}

/// The first repair of `diagnostic`, in the order `spec/13 §1` prints them: by escape cost,
/// then rank.
fn first_repair(diagnostic: &Diagnostic) -> Option<&Repair> {
    diagnostic
        .repairs
        .iter()
        .min_by_key(|repair| repair.order_key())
}

/// Why a first repair with an edit is not applied; `None` when it is a candidate.
fn ineligible(
    diagnostic: &Diagnostic,
    repair: &Repair,
    edit: &Edit,
    modules: &BTreeMap<String, Module>,
    unparsed: &BTreeSet<&str>,
) -> Option<&'static str> {
    if repair.escape.is_some() {
        return Some("escape cost");
    }
    if repair.widens() || !keeps_ceiling(diagnostic.code, &edit.replacement) {
        return Some("widens authority");
    }
    match modules.get(&edit.location.file) {
        None => Some("not a module"),
        Some(module) if module.invalid => Some("invalid UTF-8"),
        // The final `una fmt` step formats every file that parses.
        Some(_) if diagnostic.code == Code::U7001 => Some("formatting"),
        // ADR 0137 rule 11: the rewrite of `let` is left in a file that does not parse, and
        // listed; once the file's syntax errors are repaired, a later round takes it.
        Some(_)
            if diagnostic.code == Code::U7007 && unparsed.contains(edit.location.file.as_str()) =>
        {
            Some("does not parse")
        }
        Some(_) => None,
    }
}

/// The files where `diagnostics` hold a syntax error (`spec/13 §4`, domain `syntax`): the files
/// that do not parse, where the rewrite of `let` waits (ADR 0137 rule 11).
fn unparsed(diagnostics: &[Diagnostic]) -> BTreeSet<&str> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code.domain() == Domain::Syntax)
        .map(|diagnostic| diagnostic.primary.file.as_str())
        .collect()
}

/// Each `let` in the code of a doc comment of the package's modules, between backticks, in a
/// package of edition 0.5 or later (ADR 0137 rule 11): `una fix` cannot rewrite it exactly, since
/// a doc comment's code is text no check reads, so it lists the site and leaves it. Its
/// description is the rewrite a binding there would take. Linear in the size of the modules.
fn doc_comment_lets(package: &Package, modules: &BTreeMap<String, Module>) -> Vec<Skipped> {
    let (manifest, _) = package::project(package);
    if manifest.edition < una_project::Edition::V0_5 {
        return Vec::new();
    }
    let keywords = keyword_set(manifest.edition);
    let mut interner = Interner::new();
    let mut sites = Vec::new();
    for &id in &package.modules {
        let file = package.sources.file(id);
        if modules.get(file.path()).is_none_or(|module| module.invalid) {
            continue;
        }
        let lexed = una_syntax::lex_in(file, id, &mut interner, keywords);
        for comment in lexed.comments.iter().filter(|comment| comment.doc) {
            let text = file
                .text()
                .get(comment.span.start..comment.span.end)
                .unwrap_or("");
            for (offset, edit) in lets_in_code(text) {
                sites.push(Skipped {
                    file: file.path().to_owned(),
                    code: Code::U7007,
                    start: file.position(comment.span.start + offset),
                    description: if edit { "write `var`" } else { "write `const`" }.to_owned(),
                    reason: "doc comment",
                });
            }
        }
    }
    sites
}

/// The offset of each word `let` of `text` inside a backtick span, and whether the word `edit`
/// follows it after spaces, as in `let edit x`.
fn lets_in_code(text: &str) -> Vec<(usize, bool)> {
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut in_code = false;
    let mut previous: Option<u8> = None;
    for (at, &c) in bytes.iter().enumerate() {
        if c == b'`' {
            in_code = !in_code;
        } else if in_code
            && !previous.is_some_and(word)
            && text.get(at..).is_some_and(|rest| rest.starts_with("let"))
            && !bytes.get(at + 3).is_some_and(|&next| word(next))
        {
            let rest = text.get(at + 3..).unwrap_or("");
            let after = rest.trim_start_matches(' ');
            let edit = after.len() < rest.len()
                && after.starts_with("edit")
                && !after.as_bytes().get(4).is_some_and(|&next| word(next));
            found.push((at, edit));
        }
        previous = Some(c);
    }
    found
}

/// Whether an edit of a diagnostic of `code` that writes `replacement` grants a boundary
/// nothing beyond what the checker bounded (ADR 0093 rule 6, ADR 0084). The checker gives a
/// boundary diagnostic an edit only for a U3020 whose grant lies within the ceiling, and that
/// edit is one narrowed rebinding, ` with @x = @y[ops]` or `, @x = @y[ops]`. Any other edit of
/// U3020, U3021 or U3024 would grant a whole binding, a handler or an escape to code the
/// consumer does not trust, so it is never applied, whatever a later checker offers. The
/// ceiling itself is in `una.toml`, which `una fix` never writes. Linear in the replacement.
fn keeps_ceiling(code: Code, replacement: &str) -> bool {
    if !matches!(code, Code::U3020 | Code::U3021 | Code::U3024) {
        return true;
    }
    code == Code::U3020 && narrowed_grant(replacement)
}

/// Whether `text` is exactly one narrowed rebinding added to a statement: ` with @x = @y[ops]`
/// or `, @x = @y[ops]`, with names and at least one operation, and nothing else.
fn narrowed_grant(text: &str) -> bool {
    let Some(binding) = text
        .strip_prefix(" with ")
        .or_else(|| text.strip_prefix(", "))
    else {
        return false;
    };
    let name = |part: &str| {
        part.strip_prefix('@').is_some_and(|rest| {
            !rest.is_empty() && rest.chars().all(|c| c.is_alphanumeric() || c == '_')
        })
    };
    let Some((target, source)) = binding.split_once(" = ") else {
        return false;
    };
    let Some((held, ops)) = source
        .strip_suffix(']')
        .and_then(|rest| rest.split_once('['))
    else {
        return false;
    };
    name(target)
        && name(held)
        && ops
            .split(", ")
            .all(|op| !op.is_empty() && op.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

/// One candidate edit of a round: its byte range in the current text, the edit, the code of
/// its diagnostic and the repair's description.
type Candidate = (usize, usize, Edit, Code, String);

/// The edits of one round, by file, in text order: the candidates that conflict with none
/// taken before them (ADR 0084 rule 3).
fn take_round(
    diagnostics: &[Diagnostic],
    sources: &SourceDb,
    modules: &BTreeMap<String, Module>,
) -> BTreeMap<String, Vec<Candidate>> {
    let mut by_file: BTreeMap<String, Vec<(Candidate, usize)>> = BTreeMap::new();
    let unparsed = unparsed(diagnostics);
    for (index, diagnostic) in in_output_order(diagnostics).into_iter().enumerate() {
        let Some(repair) = first_repair(diagnostic) else {
            continue;
        };
        let Some(edit) = &repair.edit else {
            continue;
        };
        if ineligible(diagnostic, repair, edit, modules, &unparsed).is_some() {
            continue;
        }
        let Some((start, end)) = range(sources, edit) else {
            continue;
        };
        by_file
            .entry(edit.location.file.clone())
            .or_default()
            .push((
                (
                    start,
                    end,
                    edit.clone(),
                    diagnostic.code,
                    repair.description.clone(),
                ),
                index,
            ));
    }
    by_file
        .into_iter()
        .map(|(file, mut candidates)| {
            candidates.sort_by_key(|((start, end, ..), index)| (*start, *end, *index));
            let mut taken: Vec<Candidate> = Vec::new();
            for (candidate, _) in candidates {
                if taken.iter().any(|t| same(t, &candidate)) {
                    continue;
                }
                if taken.iter().all(|t| !conflict(t, &candidate)) {
                    taken.push(candidate);
                }
            }
            (file, taken)
        })
        .collect()
}

/// Whether two edits are the same: one range and one replacement.
fn same(a: &Candidate, b: &Candidate) -> bool {
    a.0 == b.0 && a.1 == b.1 && a.2.replacement == b.2.replacement
}

/// Whether two edits conflict: their ranges overlap, or they touch at a point where either
/// inserts.
fn conflict(a: &Candidate, b: &Candidate) -> bool {
    let (a_start, a_end) = (a.0, a.1);
    let (b_start, b_end) = (b.0, b.1);
    if a_start < b_end && b_start < a_end {
        return true;
    }
    let touch = a_end == b_start || b_end == a_start;
    touch && (a_start == a_end || b_start == b_end)
}

/// The byte range in the current text of `edit`, whose positions count Unicode scalar values
/// (`spec/13 §1`).
fn range(sources: &SourceDb, edit: &Edit) -> Option<(usize, usize)> {
    let (_, file) = sources
        .files()
        .find(|(_, file)| file.path() == edit.location.file)?;
    let start = offset(file.text(), file.line_starts(), edit.location.start)?;
    let end = offset(file.text(), file.line_starts(), edit.location.end)?;
    (start <= end).then_some((start, end))
}

/// The byte offset of `position` in `text`, or `None` when the text has no such position.
fn offset(text: &str, line_starts: &[usize], position: Position) -> Option<usize> {
    let line = usize::try_from(position.line.checked_sub(1)?).ok()?;
    let col = usize::try_from(position.col.checked_sub(1)?).ok()?;
    let start = *line_starts.get(line)?;
    let end = line_starts.get(line + 1).copied().unwrap_or(text.len());
    text.get(start..end)?
        .char_indices()
        .map(|(index, _)| start + index)
        .chain(std::iter::once(end))
        .nth(col)
}

/// Formats every module of `package`, loaded with the texts of `modules`, that parses (ADR 0084
/// rule 4), and returns the paths of those it changed, or the internal errors (U8001) of the
/// modules whose canonical form does not parse, with no module changed (#2661). The outer error is
/// a call of `una mcp` that was cancelled, with no module changed either.
fn format_modules(
    package: &Package,
    modules: &mut BTreeMap<String, Module>,
    served: Option<&crate::mcp::Served>,
) -> Result<Result<Vec<String>, Vec<Diagnostic>>, LoadError> {
    let (manifest, _) = package::project(package);
    let keywords = keyword_set(manifest.edition);
    let checks = on_large_stack(|| {
        let mut interner = Interner::new();
        check_files_while(
            &package.sources,
            &crate::with_keywords(&package.modules, keywords),
            &mut interner,
            &crate::constructors::mounted_modules(package),
            &mut || crate::mcp::going(served),
        )
    })?;
    let refused: Vec<Diagnostic> = checks
        .iter()
        .filter_map(|checked| checked.refused.clone())
        .collect();
    if !refused.is_empty() {
        return Ok(Err(refused));
    }
    let mut formatted = Vec::new();
    for checked in checks {
        let Some(canonical) = checked.canonical else {
            continue;
        };
        let name = package.sources.file(checked.id).path();
        let Some(module) = modules.get_mut(name) else {
            continue;
        };
        if module.invalid {
            continue;
        }
        if module.text != canonical || module.crlf {
            module.text = canonical;
            formatted.push(name.to_owned());
        }
    }
    Ok(Ok(formatted))
}

/// The first repairs with an edit that the final check still reports and that `una fix` did
/// not apply, with the reason; an edit that is still a candidate waited on a conflict when the
/// rounds stopped.
fn skipped_repairs(
    diagnostics: &[Diagnostic],
    modules: &BTreeMap<String, Module>,
    stopped: Stopped,
) -> Vec<Skipped> {
    let unparsed = unparsed(diagnostics);
    in_output_order(diagnostics)
        .into_iter()
        .filter_map(|diagnostic| {
            let repair = first_repair(diagnostic)?;
            let edit = repair.edit.as_ref()?;
            let reason = match ineligible(diagnostic, repair, edit, modules, &unparsed) {
                // A formatting edit left after the final format belongs to a file that does
                // not parse; its syntax errors say why.
                Some("formatting") => return None,
                Some(reason) => reason,
                None if stopped == Stopped::Done => return None,
                None => "round limit",
            };
            Some(Skipped {
                file: edit.location.file.clone(),
                code: diagnostic.code,
                description: repair.description.clone(),
                start: edit.location.start,
                reason,
            })
        })
        .collect()
}

/// The exit status that the remaining diagnostics imply (ADR 0036), as `una check` exits.
fn status(diagnostics: &[Diagnostic]) -> ExitStatus {
    if diagnostics.iter().any(|d| d.code == Code::U8001) {
        ExitStatus::Internal
    } else if diagnostics.is_empty() {
        ExitStatus::Success
    } else {
        ExitStatus::Errors
    }
}

#[cfg(test)]
mod tests {
    use super::{Files, FixOptions, fix_with, keeps_ceiling, reused};
    use crate::mcp::Served;
    use crate::verification::Solving;
    use crate::{ExitStatus, Tier};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use una_diag::{Code, Diagnostic, Location, Position};
    use una_project::Confinement;

    /// The manifest of the package of [`package`], of `edition`.
    fn manifest(edition: &str) -> String {
        format!("ita waits\n  version 0.1.0\n  edition {edition}\n")
    }

    /// A module that `una fix` repairs in two rounds in edition 0.5: the `=` of the header,
    /// then the `let` once the file parses (ADR 0137 rule 11).
    const MODULE: &str = "module m\n\npub double(x: Int) -> Int =\n  let y = x + x\n  y\n";

    /// [`MODULE`] as `una fix` leaves it.
    const FIXED: &str = "module m\n\npub double(x: Int) -> Int\n=\n  const y = x + x\n  y\n";

    /// A locked package of edition 0.5 whose one module is [`MODULE`], under a directory of its
    /// own named by `name`.
    fn package(name: &str) -> PathBuf {
        package_of(name, &[("m.una", MODULE)])
    }

    /// A locked package of edition 0.5 whose modules are `modules`, each a path under `src/`
    /// and its text, under a directory of its own named by `name`.
    fn package_of(name: &str, modules: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("una-2606-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("ita.una"), manifest("0.5")).unwrap();
        for (path, text) in modules {
            std::fs::write(root.join("src").join(path), text).unwrap();
        }
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = crate::run(
            ["una", "ita", "lock", root.to_str().unwrap()],
            &mut out,
            &mut err,
            false,
            &|_| Ok(None),
            crate::Heap::unmeasured(),
        );
        assert_eq!(
            status,
            ExitStatus::Success,
            "{}",
            String::from_utf8_lossy(&err)
        );
        root
    }

    /// `una fix --json` of `root` at tier 0, with `change` called before each load after the
    /// first with its count from 1: its exit status, its document and its stderr.
    fn fix(root: &Path, change: &mut dyn FnMut(usize)) -> (ExitStatus, serde_json::Value, String) {
        let (status, out, err) = fix_in(root, true, None, change);
        let document = serde_json::from_slice(out.as_bytes()).unwrap_or(serde_json::Value::Null);
        (status, document, err)
    }

    /// `una fix` of `root` at tier 0, with `--json` when `json`, with `change` called before
    /// each load after the first, and with the write of the module `src/<fails>` failing when
    /// `fails` names one: its exit status, its stdout and its stderr.
    fn fix_in(
        root: &Path,
        json: bool,
        fails: Option<&str>,
        change: &mut dyn FnMut(usize),
    ) -> (ExitStatus, String, String) {
        let options = FixOptions {
            tier: Tier::Zero,
            dry_run: false,
            json,
            color: false,
            solving: Solving::new(Duration::from_secs(60)),
        };
        let mut loads = 0;
        let mut before_load = || {
            loads += 1;
            change(loads);
        };
        let failing = fails.map(|name| Path::new("src").join(name));
        let mut write = |disk: &Path, text: &str| {
            if failing
                .as_deref()
                .is_some_and(|failing| disk.ends_with(failing))
            {
                return Err(std::io::Error::other("no space left on the test's device"));
            }
            crate::write_through_rename(root, disk, text)
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = fix_with(
            root,
            options,
            &mut before_load,
            &mut write,
            &mut out,
            &mut err,
        )
        .unwrap();
        (
            status,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    /// `una fix --json` of `path` at tier 0 for the call `served`, with `change` called as for
    /// [`fix`] and `before_write` before each write: its exit status, its stdout and its stderr.
    fn fix_served(
        path: &Path,
        served: &Arc<Served>,
        change: &mut dyn FnMut(usize),
        before_write: &mut dyn FnMut(),
    ) -> (ExitStatus, String, String) {
        let mut solving = Solving::new(Duration::from_secs(60));
        solving.served = Some(Arc::clone(served));
        let options = FixOptions {
            tier: Tier::Zero,
            dry_run: false,
            json: true,
            color: false,
            solving,
        };
        let mut loads = 0;
        let mut before_load = || {
            loads += 1;
            change(loads);
        };
        let mut write = |disk: &Path, text: &str| {
            before_write();
            served.write(disk, text)
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = fix_with(
            path,
            options,
            &mut before_load,
            &mut write,
            &mut out,
            &mut err,
        )
        .unwrap();
        (
            status,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    /// ADR 0150 rule 5.2: a call cancelled before any load after the first ends there, before
    /// the tier 0 of the round, and writes nothing; at the final check it says what it wrote.
    #[test]
    fn a_cancelled_call_ends_at_its_next_round() {
        for at in 1..=5 {
            let root = package(&format!("cancelled-{at}"));
            let cancel = Arc::new(AtomicBool::new(false));
            let served = Arc::new(Served::new(&Confinement::new(&root).unwrap(), &cancel));
            let mut last = 0;
            let (status, out, err) = fix_served(
                &root,
                &served,
                &mut |count| {
                    last = count;
                    if count == at {
                        cancel.store(true, Ordering::Relaxed);
                    }
                },
                &mut || {},
            );
            assert_eq!(status, ExitStatus::Usage, "load {at}: {err}");
            assert_eq!(err, "error: the call was cancelled\n", "load {at}");
            assert_eq!(last, at, "a load after the cancellation");
            if at < 5 {
                assert_eq!(module(&root), MODULE, "load {at}");
                assert_eq!(out, "", "load {at}");
            } else {
                assert_eq!(module(&root), FIXED);
                let document: serde_json::Value = serde_json::from_str(&out).unwrap();
                assert_eq!(applied_edits(MODULE, &document), FIXED);
            }
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    /// ADR 0150 rule 2.7: the package directory replaced between the load and the write by a
    /// link, out of the server's root or to another package in it. No file is written.
    #[cfg(unix)]
    #[test]
    fn a_package_replaced_before_the_write_is_not_written() {
        for target in ["../outside", "other"] {
            let base = std::env::temp_dir().join(format!("una-3422-swap-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let root = base.join("root");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::rename(package("swapped"), root.join("pkg")).unwrap();
            let other = root.join(target);
            std::fs::create_dir_all(other.join("src")).unwrap();
            std::fs::write(other.join("src/m.una"), MODULE).unwrap();
            let cancel = Arc::new(AtomicBool::new(false));
            let served = Arc::new(Served::new(&Confinement::new(&root).unwrap(), &cancel));
            let (status, out, err) =
                fix_served(&root.join("pkg"), &served, &mut |_| {}, &mut || {
                    std::fs::rename(root.join("pkg"), root.join("moved")).unwrap();
                    std::os::unix::fs::symlink(target, root.join("pkg")).unwrap();
                });
            assert_eq!(status, ExitStatus::Usage, "{target}: {err}");
            assert!(err.contains("cannot write `"), "{target}: {err}");
            assert_eq!(out, "", "{target}");
            assert_eq!(served.refusal(), Some("outside-root"), "{target}");
            assert_eq!(module(&other), MODULE, "{target}");
            assert_eq!(module(&root.join("moved")), MODULE, "{target}");
            std::fs::remove_dir_all(&base).unwrap();
        }
    }

    /// `text` with the `edits` of `document` (`src/m.una` only, ASCII text) applied in one
    /// pass, from the last to the first (#2625).
    fn applied_edits(text: &str, document: &serde_json::Value) -> String {
        let offset = |at: &serde_json::Value| {
            let line = usize::try_from(at["line"].as_u64().unwrap()).unwrap();
            let col = usize::try_from(at["col"].as_u64().unwrap()).unwrap();
            let start: usize = text
                .split_inclusive('\n')
                .take(line - 1)
                .map(str::len)
                .sum();
            start + col - 1
        };
        let mut out = text.to_owned();
        for edit in document["edits"].as_array().unwrap().iter().rev() {
            assert_eq!(edit["file"], "src/m.una");
            let (start, end) = (offset(&edit["start"]), offset(&edit["end"]));
            out.replace_range(start..end, edit["replacement"].as_str().unwrap());
        }
        out
    }

    fn module(root: &Path) -> String {
        std::fs::read_to_string(root.join("src/m.una")).unwrap()
    }

    /// The codes of a document's diagnostics.
    fn codes(document: &serde_json::Value) -> Vec<String> {
        document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| diagnostic["code"].as_str().unwrap().to_owned())
            .collect()
    }

    /// #2606: a valid manifest that stays the same works across the rounds. The run loads the
    /// package five times after its first load: three rounds, the format and the final check.
    #[test]
    fn a_manifest_that_stays_the_same_is_fixed_across_rounds() {
        let root = package("same");
        let mut loads = 0;
        let (status, document, stderr) = fix(&root, &mut |count| loads = count);
        assert_eq!(status, ExitStatus::Success, "{document} {stderr}");
        assert_eq!(document["rounds"], 2);
        assert_eq!(module(&root), FIXED);
        assert_eq!(loads, 5);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// #2606: a manifest that gets errors during the run, before any load after the first,
    /// stops the run with its diagnostics and exit code 1, and nothing is written; when the
    /// errors come at the final check, the files were already written, and the run reports
    /// what it wrote with the errors and checks nothing in another edition.
    #[test]
    fn a_manifest_that_breaks_between_rounds_stops_the_run_with_its_errors() {
        for at in 1..=5 {
            let root = package(&format!("broken-{at}"));
            let manifest_path = root.join("ita.una");
            let (status, document, stderr) = fix(&root, &mut |count| {
                if count == at {
                    // No `edition` line: U7008 (#2535).
                    std::fs::write(&manifest_path, "ita waits\n  version 0.1.0\n").unwrap();
                }
            });
            assert_eq!(status, ExitStatus::Errors, "load {at}: {document} {stderr}");
            assert_eq!(codes(&document), ["U7008"], "load {at}: {document}");
            if at < 5 {
                assert_eq!(module(&root), MODULE, "load {at}: a file was written");
                assert_eq!(document["rounds"], 0, "load {at}");
                assert_eq!(document["applied"], serde_json::json!([]), "load {at}");
                assert_eq!(document["formatted"], serde_json::json!([]), "load {at}");
                assert_eq!(document["edits"], serde_json::json!([]), "load {at}");
            } else {
                assert_eq!(module(&root), FIXED);
                assert_eq!(document["rounds"], 2);
                // #2625: the composed edits of what was written, against the file as read.
                assert_eq!(applied_edits(MODULE, &document), FIXED);
            }
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    /// #2606: a manifest that changes during the run but stays valid, here to another edition,
    /// stops it as a usage error that names it, before anything more is written.
    #[test]
    fn a_manifest_that_changes_between_rounds_stops_the_run() {
        for at in 1..=5 {
            let root = package(&format!("changed-{at}"));
            let manifest_path = root.join("ita.una");
            let (status, document, stderr) = fix(&root, &mut |count| {
                if count == at {
                    std::fs::write(&manifest_path, manifest("0.4")).unwrap();
                }
            });
            assert_eq!(status, ExitStatus::Usage, "load {at}: {stderr}");
            assert!(
                stderr.contains("`ita.una` changed while `una fix` ran"),
                "load {at}: {stderr}"
            );
            let expected = if at < 5 { MODULE } else { FIXED };
            assert_eq!(module(&root), expected, "load {at}");
            if at < 5 {
                // Nothing was written: a usage error prints no document.
                assert_eq!(document, serde_json::Value::Null, "load {at}");
            } else {
                // The files were written: the document says what was, with its composed edits
                // (#2625), and no diagnostics, since no check ran.
                assert_eq!(document["rounds"], 2, "{document}");
                assert_eq!(document["diagnostics"], serde_json::json!([]));
                assert_eq!(applied_edits(MODULE, &document), FIXED);
            }
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    /// #2606, #2625: in human mode, a stop after the files were written lists what was
    /// written, as a finished run does: its `fixed` lines, then its `formatted` lines.
    #[test]
    fn a_stop_after_the_writes_lists_what_was_written() {
        for (name, text) in [
            ("human-changed", manifest("0.4")),
            ("human-broken", "ita waits\n  version 0.1.0\n".to_owned()),
        ] {
            let root = package(name);
            let manifest_path = root.join("ita.una");
            let (status, stdout, stderr) = fix_in(&root, false, None, &mut |count| {
                if count == 5 {
                    std::fs::write(&manifest_path, &text).unwrap();
                }
            });
            assert_ne!(status, ExitStatus::Success, "{name}: {stderr}");
            assert_eq!(module(&root), FIXED, "{name}");
            let fixed: Vec<&str> = stdout
                .lines()
                .filter(|line| line.starts_with("fixed src/m.una:"))
                .collect();
            assert_eq!(fixed.len(), 2, "{name}: {stdout}");
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    /// #2666: the modules of [`MODULE`] as `src/a.una` and `src/m.una`, which `una fix` writes
    /// in path order.
    fn two_modules(name: &str) -> PathBuf {
        let a = MODULE.replace("module m", "module a");
        package_of(name, &[("a.una", a.as_str()), ("m.una", MODULE)])
    }

    fn module_a(root: &Path) -> String {
        std::fs::read_to_string(root.join("src/a.una")).unwrap()
    }

    /// #2666: a write that fails after files were written is a usage error (exit code 2) that
    /// still reports what was written, as a stop after the writes does: with `--json`, the
    /// document whose `applied`, `formatted` and `edits` hold only the files written, and in
    /// human mode their `fixed` and `formatted` lines. The file that failed and every file after
    /// it are left as they were.
    #[test]
    fn a_write_that_fails_after_writes_reports_the_files_written() {
        let root = two_modules("write-fails-json");
        let (status, out, stderr) = fix_in(&root, true, Some("m.una"), &mut |_| {});
        assert_eq!(status, ExitStatus::Usage, "{stderr}");
        assert!(
            stderr.contains("cannot write `") && stderr.contains("no further file is written"),
            "{stderr}"
        );
        let document: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(module_a(&root), FIXED.replace("module m", "module a"));
        assert_eq!(module(&root), MODULE);
        assert_eq!(document["rounds"], 2, "{document}");
        assert_eq!(document["diagnostics"], serde_json::json!([]));
        assert_eq!(document["skipped"], serde_json::json!([]));
        let files = |key: &str| -> Vec<String> {
            document[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|entry| entry["file"].as_str().unwrap().to_owned())
                .collect()
        };
        let applied = files("applied");
        assert_eq!(applied.len(), 2, "{document}");
        assert!(applied.iter().all(|file| file == "src/a.una"), "{document}");
        let edits = files("edits");
        assert!(!edits.is_empty(), "{document}");
        assert!(edits.iter().all(|file| file == "src/a.una"), "{document}");
        for file in document["formatted"].as_array().unwrap() {
            assert_eq!(file, "src/a.una", "{document}");
        }
        std::fs::remove_dir_all(&root).unwrap();

        let root = two_modules("write-fails-human");
        let (status, stdout, stderr) = fix_in(&root, false, Some("m.una"), &mut |_| {});
        assert_eq!(status, ExitStatus::Usage, "{stderr}");
        let fixed: Vec<&str> = stdout
            .lines()
            .filter(|line| line.starts_with("fixed "))
            .collect();
        assert_eq!(fixed.len(), 2, "{stdout}");
        assert!(
            fixed
                .iter()
                .all(|line| line.starts_with("fixed src/a.una:")),
            "{stdout}"
        );
        assert!(!stdout.contains("src/m.una"), "{stdout}");
        assert_eq!(module(&root), MODULE);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// #2666: a write that fails at the first file wrote nothing, so it reports no edit: a
    /// usage error with no document, as a stop before the writes; a run whose writes all
    /// succeed reports both files.
    #[test]
    fn a_write_that_fails_at_the_first_file_reports_nothing_written() {
        let root = two_modules("write-fails-first");
        let (status, out, stderr) = fix_in(&root, true, Some("a.una"), &mut |_| {});
        assert_eq!(status, ExitStatus::Usage, "{stderr}");
        assert!(stderr.contains("cannot write `"), "{stderr}");
        assert_eq!(out, "", "nothing was written: no document");
        assert_eq!(module_a(&root), MODULE.replace("module m", "module a"));
        assert_eq!(module(&root), MODULE);
        std::fs::remove_dir_all(&root).unwrap();

        let root = two_modules("write-succeeds");
        let (status, out, stderr) = fix_in(&root, true, None, &mut |_| {});
        assert_eq!(status, ExitStatus::Success, "{stderr}");
        let document: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            document["applied"].as_array().unwrap().len(),
            4,
            "{document}"
        );
        assert_eq!(module_a(&root), FIXED.replace("module m", "module a"));
        assert_eq!(module(&root), FIXED);
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn files(lock: &str) -> Files {
        [
            ("src/m.una", "module m\n"),
            ("una.toml", "[package]\nname = \"c\"\n"),
            ("verification.lock", lock),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .collect()
    }

    fn found() -> Vec<Diagnostic> {
        let at = Position { line: 1, col: 1 };
        vec![Diagnostic::error(
            Code::U5001,
            "refuted".to_owned(),
            Location {
                file: "src/m.una".to_owned(),
                start: at,
                end: at,
            },
        )]
    }

    #[test]
    fn a_round_s_tier_one_is_reused_only_for_the_same_files() {
        let round = files("step_budget = 5000000\n");
        assert_eq!(
            reused(Some((round.clone(), found())), &round),
            Some(found())
        );
        // Only `verification.lock` changed since the round: the final check solves again.
        assert_eq!(
            reused(Some((round, found())), &files("step_budget = 1\n")),
            None
        );
        assert_eq!(reused(None, &files("step_budget = 1\n")), None);
    }

    #[test]
    fn a_boundary_edit_is_applied_only_as_one_narrowed_grant_of_u3020() {
        // ADR 0093 rule 6: the edit the checker writes within the ceiling.
        assert!(keeps_ceiling(Code::U3020, " with @files = @files[read]"));
        assert!(keeps_ceiling(Code::U3020, ", @net = @user_net[post, get]"));
        // A whole binding, a handler, a second binding, or no operation is never applied.
        for text in [
            " with @files = @files",
            " with @files = read_only()",
            " with @files = @files[read], @net = @net[post]",
            " with @files = @files[]",
            " with @files = @files[read] ",
            "with @files = @files[read]",
            "uses @files: Files[read, write]",
        ] {
            assert!(!keeps_ceiling(Code::U3020, text), "{text}");
        }
        // U3021 and U3024 never carry an applicable edit, whatever its text.
        assert!(!keeps_ceiling(Code::U3021, " with @files = @files[read]"));
        assert!(!keeps_ceiling(Code::U3024, " with @files = @files[read]"));
        // Other codes are not this rule's.
        assert!(keeps_ceiling(Code::U3002, " with @files = @store"));
    }
}
