//! `una diff` and `una diff snapshot` (`spec/33 §2.1`).
//!
//! The command reads the package's files and the paths it is given, and starts only the solver
//! children of `una check`. It runs no version-control system and uses no network
//! (`spec/33 §11` rule 2).

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::compare::compare;
use super::document::{MAX_BYTES, Sealed, read};
use super::gather::gather;
use super::output::{Origin, human, report as build_report};
use crate::report::trivial_clauses;
use crate::snapshot::{Schema, is_date, this_tool};
use crate::verification::{Solving, problem_diagnostic, report_unverified, tier_one};
use crate::{ExitStatus, analyze, on_large_stack, report};

/// What every form of the command takes.
#[derive(Clone, Debug)]
pub(crate) struct DiffOptions {
    pub(crate) json: bool,
    pub(crate) color: bool,
    /// The run's date, `--date`, or `None` for the day the run starts, in UTC.
    pub(crate) date: Option<String>,
    /// How tier 1 runs the solver.
    pub(crate) solving: Solving,
}

/// What `una diff` compares, as the command line gives it.
#[derive(Clone, Debug)]
pub(crate) struct Sides {
    pub(crate) path: Option<PathBuf>,
    pub(crate) baseline: Option<PathBuf>,
    pub(crate) from: Option<PathBuf>,
    pub(crate) to: Option<PathBuf>,
}

/// The day of the Gregorian calendar that holds `seconds` after the Unix epoch, in UTC, as
/// `YYYY-MM-DD`.
fn day(seconds: u64) -> String {
    let leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    // Past the year 9999 a date has no such form; the clock is then wrong.
    let mut days = (seconds / 86_400).min(2_932_896);
    // 400 years are 146,097 days from any 1 January, so the loops below run few times.
    let mut year = 1970 + days / 146_097 * 400;
    days %= 146_097;
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let february = 28 + u64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!("{year:04}-{month:02}-{:02}", days + 1)
}

/// The run's date, or the message of a usage error.
fn run_date(given: Option<&str>) -> Result<String, String> {
    match given {
        Some(date) if is_date(date) => Ok(date.to_owned()),
        Some(date) => Err(format!("`--date {date}` is not a day written YYYY-MM-DD")),
        None => Ok(day(crate::local_clock())),
    }
}

/// A usage error: its message on stderr, exit code 2.
fn usage(message: &str, stderr: &mut dyn Write) -> io::Result<ExitStatus> {
    writeln!(stderr, "error: {}", una_diag::text::escaped(message))?;
    Ok(ExitStatus::Usage)
}

/// The snapshot in the file at `path`, or the message of a usage error.
fn read_file(path: &Path) -> Result<Sealed, String> {
    let failed =
        |error: String| format!("the snapshot `{}` cannot be read: {error}", path.display());
    let file = std::fs::File::open(path).map_err(|error| failed(error.to_string()))?;
    let mut bytes = Vec::new();
    // One byte past the bound tells a file that is too large from one that just fits.
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| failed(error.to_string()))?;
    // The checks compare and write nested values, one call per level.
    on_large_stack(|| read(bytes.clone())).map_err(|error| failed(error.to_string()))
}

/// A package's snapshot, or how the command ends without one.
enum Checked {
    Snapshot { sealed: Box<Sealed> },
    Ended(ExitStatus),
}

/// Checks the package at `path` at tier 1 and gathers its snapshot. The diagnostics that stop
/// it, and those of obligations that are not proven, are printed as `una check` prints them.
fn check(
    path: &Path,
    options: &DiffOptions,
    date: &str,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<Checked> {
    let (json, color) = (options.json, options.color);
    let itaoca = options.solving.itaoca.as_ref();
    let package = match crate::package::load_in(path, &BTreeMap::new(), itaoca) {
        Ok(package) => package,
        Err(error) => return usage(&error.to_string(), stderr).map(Checked::Ended),
    };
    let analysis = on_large_stack(|| analyze(&package, None));
    if !analysis.diagnostics.is_empty() {
        let sources = &package.sources;
        return report(&analysis.diagnostics, sources, json, color, stdout, stderr)
            .map(Checked::Ended);
    }
    let found = tier_one(
        &package,
        &analysis.program,
        &analysis.pending,
        &options.solving,
    );
    let Some(verification) = found.verification else {
        return report_unverified(&found.diagnostics, &package, json, color, stdout, stderr)
            .map(Checked::Ended);
    };
    let trivial = match trivial_clauses(&package, &analysis, &options.solving) {
        Ok(trivial) => trivial,
        Err(problem) => {
            let diagnostics = [problem_diagnostic(&package, problem)];
            return report_unverified(&diagnostics, &package, json, color, stdout, stderr)
                .map(Checked::Ended);
        }
    };
    let gathered = on_large_stack(|| {
        gather(
            &package,
            &analysis,
            &verification,
            &trivial,
            this_tool(),
            date.to_owned(),
        )
    });
    let sealed = match gathered {
        Ok(sealed) => sealed,
        Err(error) => {
            writeln!(
                stderr,
                "error: {}",
                una_diag::text::escaped(&error.to_string())
            )?;
            return Ok(Checked::Ended(error.status()));
        }
    };
    if !json && !found.diagnostics.is_empty() {
        write!(
            stderr,
            "{}",
            una_diag::render_human(&found.diagnostics, &package.sources.texts(), color)
        )?;
    }
    Ok(Checked::Snapshot {
        sealed: Box::new(sealed),
    })
}

/// Says on stderr, in every mode, that `snapshot` has obligations that are not proven: the
/// comparison and the snapshot are made whatever the proofs, so neither may read as a check
/// that passed.
fn note_unproven(
    snapshot: &super::document::Snapshot,
    made: &str,
    stderr: &mut dyn Write,
) -> io::Result<()> {
    if let Some(note) = snapshot.unproven_note() {
        writeln!(stderr, "warning: {note}; {made}")?;
    }
    Ok(())
}

/// `una diff [path] --baseline <snapshot>` and `una diff --from <snapshot> --to <snapshot>`.
/// Without a gate the report is the result: the run exits with 0 whatever it lists
/// (`spec/33 §9` rule 4).
pub(crate) fn diff_command(
    sides: &Sides,
    options: &DiffOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    let date = match run_date(options.date.as_deref()) {
        Ok(date) => date,
        Err(message) => return usage(&message, stderr),
    };
    let from_file = |path: &Path| Origin {
        path: path.display().to_string(),
        kind: "snapshot",
    };
    let (baseline, current) = match (&sides.baseline, &sides.from, &sides.to) {
        (Some(baseline), None, None) => (baseline, None),
        (None, Some(from), Some(to)) if sides.path.is_none() => (from, Some(to)),
        _ => {
            return usage(
                "`una diff` takes `[path] --baseline <snapshot>`, or `--from <snapshot> --to <snapshot>` and no path",
                stderr,
            );
        }
    };
    // The baseline is read first: a wrong path is told before the package is verified.
    let before = match read_file(baseline) {
        Ok(sealed) => sealed,
        Err(message) => return usage(&message, stderr),
    };
    let (after, origin) = match current {
        Some(to) => match read_file(to) {
            Ok(sealed) => (sealed, from_file(to)),
            Err(message) => return usage(&message, stderr),
        },
        None => {
            let path = sides.path.as_deref().unwrap_or(Path::new("."));
            match check(path, options, &date, stdout, stderr)? {
                Checked::Snapshot { sealed } => (
                    *sealed,
                    Origin {
                        path: path.display().to_string(),
                        kind: "package",
                    },
                ),
                Checked::Ended(status) => return Ok(status),
            }
        }
    };
    let compared = on_large_stack(|| compare(&before.snapshot, &after.snapshot));
    let comparison = match compared {
        Ok(comparison) => comparison,
        Err(error) => {
            writeln!(
                stderr,
                "internal compiler error (U8001): {}",
                una_diag::text::escaped(&error.to_string())
            )?;
            return Ok(ExitStatus::Internal);
        }
    };
    let baseline_origin = from_file(baseline);
    let document = build_report(
        &comparison,
        (&before, &baseline_origin),
        (&after, &origin),
        this_tool(),
        &date,
    );
    if options.json {
        match una_diag::json_text(&document) {
            Ok(text) => writeln!(stdout, "{text}")?,
            Err(error) => {
                writeln!(
                    stderr,
                    "internal compiler error (U8001): rendering the diff as JSON failed: {error}"
                )?;
                return Ok(ExitStatus::Internal);
            }
        }
    } else {
        // `human` escapes each line: escaping the whole text would keep a name's line feeds.
        write!(stdout, "{}", human(&document, &comparison))?;
    }
    stdout.flush()?;
    note_unproven(
        &after.snapshot,
        "exit code 0 says only that the report was made",
        stderr,
    )?;
    Ok(ExitStatus::Success)
}

/// Whether a snapshot may be written at `out`: nothing is there, or an earlier snapshot is. A
/// wrong path never replaces a source or a project file.
fn replaceable(out: &Path) -> io::Result<bool> {
    let file = match std::fs::File::open(out) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    };
    let start = format!("{{\"schema\":\"{}\"", Schema::Guarantee.as_str());
    let mut bytes = Vec::new();
    file.take(u64::try_from(start.len()).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)?;
    Ok(bytes == start.as_bytes())
}

/// `una diff snapshot [path] --out <file>`: writes the package's snapshot, and prints where, or
/// the document itself with `--json`. Exits with 1 when an obligation is not proven, as
/// `una report` does: the snapshot is written and records it.
pub(crate) fn snapshot_command(
    path: &Path,
    out: &Path,
    options: &DiffOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<ExitStatus> {
    let date = match run_date(options.date.as_deref()) {
        Ok(date) => date,
        Err(message) => return usage(&message, stderr),
    };
    let refused = match replaceable(out) {
        Ok(true) => None,
        Ok(false) => Some("it holds something other than a snapshot".to_owned()),
        Err(error) => Some(error.to_string()),
    };
    if let Some(problem) = refused {
        let message = format!("`{}` cannot be written: {problem}", out.display());
        return usage(&message, stderr);
    }
    let sealed = match check(path, options, &date, stdout, stderr)? {
        Checked::Snapshot { sealed } => sealed,
        Checked::Ended(status) => return Ok(status),
    };
    let directory = match out.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    if let Err(error) = crate::write_through_rename_or_create(directory, out, &sealed.text) {
        let message = format!("`{}` cannot be written: {error}", out.display());
        return usage(&message, stderr);
    }
    if options.json {
        write!(stdout, "{}", sealed.text)?;
    } else {
        let message = format!("wrote {} (sha256 {})", out.display(), sealed.digest);
        writeln!(stdout, "{}", una_diag::text::escaped(&message))?;
    }
    stdout.flush()?;
    note_unproven(&sealed.snapshot, "the snapshot records them", stderr)?;
    Ok(if sealed.snapshot.unproven() == 0 {
        ExitStatus::Success
    } else {
        ExitStatus::Errors
    })
}

#[cfg(test)]
mod tests {
    use super::{day, run_date};

    #[test]
    fn a_day_is_that_of_the_gregorian_calendar() {
        // Each checked with `date -u -r <seconds> +%F`.
        for (seconds, expected) in [
            (0, "1970-01-01"),
            (86_399, "1970-01-01"),
            (86_400, "1970-01-02"),
            (951_782_400, "2000-02-29"),
            (951_868_800, "2000-03-01"),
            (1_798_070_400, "2026-12-24"),
            (4_107_542_400, "2100-03-01"),
            (253_402_300_799, "9999-12-31"),
            (u64::MAX, "9999-12-31"),
        ] {
            assert_eq!(day(seconds), expected, "{seconds}");
        }
    }

    #[test]
    fn a_date_that_is_no_day_is_a_usage_error() {
        assert_eq!(run_date(Some("2026-12-24")).unwrap(), "2026-12-24");
        assert!(run_date(Some("2026-02-30")).is_err());
        assert!(run_date(Some("today")).is_err());
    }
}
