//! `--timings <FILE>` of `una check` and `una build` (#3144): the wall time of each phase of
//! the command and the proof cache's hits and misses, written to a file of its own, so that
//! the command's stdout, stderr, exit code and artifacts are those of a run without the flag.
//!
//! With `--json` the file holds one `una.timings/1` document, otherwise a table for people.
//! The schema and the phases are documented in `docs/compiler/timings.md`; the schema follows
//! the rules of ADR 0076: a phase is a key of `phases`, so a new phase is an added key and
//! keeps the version, and every key of a version is always written.
//!
//! The recorder costs two reads of the monotonic clock and one uncontended lock per phase, and
//! nothing when the flag is absent: every hook takes `Option<&Timings>` and reads no clock
//! when it is `None`.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::ExitStatus;

/// The schema of the document.
pub(crate) const SCHEMA: &str = "una.timings/1";

/// A phase of `una check` or `una build`, in the order they run. The order of the variants is
/// the order of the keys of `phases` and of the rows of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Phase {
    /// Reading the package from disk: the manifest, the lock, the modules and the path and
    /// registry dependencies.
    Load,
    /// The manifest's settings, the floating-point probes, and the lexing, parsing, recovery
    /// and canonical-form check (U7001) of every module.
    Parse,
    /// The locked clauses of `[contracts]`, and the resolution of modules and names.
    Names,
    /// The type checker: kinds, types, effects, capabilities, failures, information flow,
    /// timing labels and the elaboration to Core IR, which it runs in the same passes; then the
    /// diagnostics withheld after a broken declaration and the binding words of edition 0.5.
    Types,
    /// Each mounted path package against `ita.lock` (#2952).
    Lock,
    /// Tier 1: the proof obligations generated over Core IR.
    Obligations,
    /// Tier 1: the encoding to SMT-LIB, the proof cache, the solver children and the
    /// obligations' diagnostics.
    Smt,
    /// `una build`: the entry, the program's description, and the lowering of Core IR to
    /// machine code in an object.
    Codegen,
    /// `una build`: the link with the runtime library, and the executable put in place.
    Link,
}

impl Phase {
    /// Every phase, in order.
    pub(crate) const ALL: [Phase; 9] = [
        Phase::Load,
        Phase::Parse,
        Phase::Names,
        Phase::Types,
        Phase::Lock,
        Phase::Obligations,
        Phase::Smt,
        Phase::Codegen,
        Phase::Link,
    ];

    /// Its key in `phases` and its row in the table.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Phase::Load => "load",
            Phase::Parse => "parse",
            Phase::Names => "names",
            Phase::Types => "types",
            Phase::Lock => "lock",
            Phase::Obligations => "obligations",
            Phase::Smt => "smt",
            Phase::Codegen => "codegen",
            Phase::Link => "link",
        }
    }
}

/// The command a document times, with the tier it checked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timed {
    /// `una check`, at tier 0 or 1.
    Check(u8),
    /// `una build`, which checks at tier 1.
    Build,
}

impl Timed {
    fn command(self) -> &'static str {
        match self {
            Timed::Check(_) => "check",
            Timed::Build => "build",
        }
    }

    fn tier(self) -> u8 {
        match self {
            Timed::Check(tier) => tier,
            Timed::Build => 1,
        }
    }
}

/// What tier 1 found about the proof cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cache {
    enabled: bool,
    hits: usize,
    misses: usize,
}

/// What a run recorded so far.
#[derive(Debug, Default)]
struct Recorded {
    phases: BTreeMap<Phase, Duration>,
    obligations: Option<usize>,
    cache: Option<Cache>,
}

impl Recorded {
    /// Adds `took` to `phase`, saturating.
    fn add(&mut self, phase: Phase, took: Duration) {
        let total = self.phases.entry(phase).or_default();
        *total = total.saturating_add(took);
    }
}

/// The recorder of one command: when it started, and what each phase took. It is shared with
/// the thread that checks on a large stack, so it is `Sync`.
#[derive(Debug)]
pub(crate) struct Timings {
    started: Instant,
    recorded: Mutex<Recorded>,
}

impl Timings {
    /// A recorder whose total starts now.
    pub(crate) fn start() -> Timings {
        Timings {
            started: Instant::now(),
            recorded: Mutex::new(Recorded::default()),
        }
    }

    fn with<T>(&self, work: impl FnOnce(&mut Recorded) -> T) -> T {
        // A panic while the lock was held leaves times that are still times: keep them.
        let mut recorded = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        work(&mut recorded)
    }

    /// Adds `took` to `phase`, which a command may run more than once.
    fn add(&self, phase: Phase, took: Duration) {
        self.with(|recorded| recorded.add(phase, took));
    }

    /// The number of obligations that tier 1 generated.
    pub(crate) fn obligations(&self, count: usize) {
        self.with(|recorded| recorded.obligations = Some(count));
    }

    /// The outcomes of tier 1: `hits` came from the proof cache, `misses` did not.
    pub(crate) fn proof_cache(&self, enabled: bool, hits: usize, misses: usize) {
        self.with(|recorded| {
            recorded.cache = Some(Cache {
                enabled,
                hits,
                misses,
            });
        });
    }

    /// The document of the run, whose total ends now.
    fn document(&self, timed: Timed, status: ExitStatus) -> Document {
        let total = self.started.elapsed();
        self.with(|recorded| Document::of(recorded, timed, status, total))
    }
}

/// The start of a phase: the current instant when `timings` records, and no clock read when it
/// does not.
pub(crate) fn lap(timings: Option<&Timings>) -> Option<Instant> {
    timings.map(|_| Instant::now())
}

/// Records the time from `since` to now as `phase`, and returns now, the start of the next
/// phase, so that phases run back to back are timed without a gap.
pub(crate) fn split(
    timings: Option<&Timings>,
    phase: Phase,
    since: Option<Instant>,
) -> Option<Instant> {
    let (Some(timings), Some(since)) = (timings, since) else {
        return None;
    };
    let now = Instant::now();
    timings.add(phase, now.saturating_duration_since(since));
    Some(now)
}

/// Runs `work` as `phase`.
pub(crate) fn timed<T>(timings: Option<&Timings>, phase: Phase, work: impl FnOnce() -> T) -> T {
    let since = lap(timings);
    let result = work();
    split(timings, phase, since);
    result
}

/// Microseconds, saturated at `u64::MAX`.
fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// `una.timings/1`, with keys in this order (`docs/compiler/timings.md`).
#[derive(Debug, Serialize)]
struct Document {
    schema: &'static str,
    command: &'static str,
    tier: u8,
    exit_code: u8,
    total_us: u64,
    phases: Phases,
    obligations: Option<usize>,
    proof_cache: Option<CacheDocument>,
}

/// Every phase, `null` when it did not run, in the order of [`Phase::ALL`].
#[derive(Debug, Serialize)]
struct Phases {
    load: Option<PhaseDocument>,
    parse: Option<PhaseDocument>,
    names: Option<PhaseDocument>,
    types: Option<PhaseDocument>,
    lock: Option<PhaseDocument>,
    obligations: Option<PhaseDocument>,
    smt: Option<PhaseDocument>,
    codegen: Option<PhaseDocument>,
    link: Option<PhaseDocument>,
}

impl Phases {
    /// The time of `phase`, when it ran.
    fn get(&self, phase: Phase) -> Option<PhaseDocument> {
        match phase {
            Phase::Load => self.load,
            Phase::Parse => self.parse,
            Phase::Names => self.names,
            Phase::Types => self.types,
            Phase::Lock => self.lock,
            Phase::Obligations => self.obligations,
            Phase::Smt => self.smt,
            Phase::Codegen => self.codegen,
            Phase::Link => self.link,
        }
    }
}

/// A phase that ran.
#[derive(Clone, Copy, Debug, Serialize)]
struct PhaseDocument {
    wall_us: u64,
}

/// The proof cache of tier 1.
#[derive(Debug, Serialize)]
struct CacheDocument {
    enabled: bool,
    hits: usize,
    misses: usize,
}

impl Document {
    fn of(recorded: &Recorded, timed: Timed, status: ExitStatus, total: Duration) -> Document {
        let phase = |phase: Phase| {
            recorded.phases.get(&phase).map(|took| PhaseDocument {
                wall_us: micros(*took),
            })
        };
        Document {
            schema: SCHEMA,
            command: timed.command(),
            tier: timed.tier(),
            exit_code: status.code(),
            total_us: micros(total),
            phases: Phases {
                load: phase(Phase::Load),
                parse: phase(Phase::Parse),
                names: phase(Phase::Names),
                types: phase(Phase::Types),
                lock: phase(Phase::Lock),
                obligations: phase(Phase::Obligations),
                smt: phase(Phase::Smt),
                codegen: phase(Phase::Codegen),
                link: phase(Phase::Link),
            },
            obligations: recorded.obligations,
            proof_cache: recorded.cache.map(|cache| CacheDocument {
                enabled: cache.enabled,
                hits: cache.hits,
                misses: cache.misses,
            }),
        }
    }

    /// The phases with their times, in order, `None` for one that did not run.
    fn rows(&self) -> [(Phase, Option<PhaseDocument>); 9] {
        Phase::ALL.map(|phase| (phase, self.phases.get(phase)))
    }

    /// One compact line of JSON, and a line end.
    fn json(&self) -> io::Result<String> {
        una_diag::json_text(self)
            .map(|text| format!("{text}\n"))
            .map_err(io::Error::other)
    }

    /// The table for people: a header, one row per phase with its wall time in milliseconds
    /// and its share of the total, the total, and the proof cache. Integers only, so the
    /// same times always print the same text.
    fn table(&self) -> String {
        let mut text = format!(
            "una {} timings ({SCHEMA}), tier {}, exit code {}\n",
            self.command, self.tier, self.exit_code
        );
        text.push_str(&format!(
            "{:<12} {:>12} {:>7}\n",
            "phase", "wall ms", "share"
        ));
        let mut counted: u64 = 0;
        for (phase, took) in self.rows() {
            let row = match took {
                Some(took) => {
                    counted = counted.saturating_add(took.wall_us);
                    format!(
                        "{:<12} {:>12} {:>7}\n",
                        phase.as_str(),
                        milliseconds(took.wall_us),
                        share(took.wall_us, self.total_us)
                    )
                }
                None => format!("{:<12} {:>12} {:>7}\n", phase.as_str(), "-", "-"),
            };
            text.push_str(&row);
        }
        let other = self.total_us.saturating_sub(counted);
        text.push_str(&format!(
            "{:<12} {:>12} {:>7}\n",
            "other",
            milliseconds(other),
            share(other, self.total_us)
        ));
        text.push_str(&format!(
            "{:<12} {:>12} {:>7}\n",
            "total",
            milliseconds(self.total_us),
            share(self.total_us, self.total_us)
        ));
        let cache = match (&self.obligations, &self.proof_cache) {
            (None, _) => "obligations: none generated (tier 1 did not run)".to_owned(),
            (Some(count), None) => format!("obligations: {count}; no outcome (tier 1 stopped)"),
            (Some(count), Some(cache)) => format!(
                "obligations: {count}; proof cache {}: {} hits, {} misses",
                if cache.enabled { "on" } else { "off" },
                cache.hits,
                cache.misses
            ),
        };
        text.push_str(&cache);
        text.push('\n');
        text
    }
}

/// `us` microseconds as milliseconds with three decimals.
fn milliseconds(us: u64) -> String {
    format!("{}.{:03}", us / 1000, us % 1000)
}

/// `part` of `whole` as a percentage with one decimal, rounded down; `-` for a whole of 0.
fn share(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "-".to_owned();
    }
    let per_mille = u128::from(part) * 1000 / u128::from(whole);
    format!("{}.{}%", per_mille / 10, per_mille % 10)
}

/// The root that the writes of `--timings <file>` stay inside (#1160), as for `una build
/// --out`: for an absolute path, or a relative one with `..`, which only the user can type on
/// the command line, the file's own directory; for a plain relative path, the current
/// directory, often the package itself, so that a symbolic link the package committed cannot
/// redirect the file out of it.
fn write_root(path: &Path) -> PathBuf {
    let typed = path.is_absolute()
        || path
            .components()
            .any(|component| component == std::path::Component::ParentDir);
    match path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        Some(parent) if typed => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Writes `bytes` to the timings file through `una_diag::safe_write`: a fresh temporary file
/// renamed onto it, never through a symbolic link that leads outside [`write_root`].
fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    una_diag::safe_write::write_atomically(&write_root(path), path, bytes, true, false)
}

/// Runs a command with the recorder of `--timings <file>` when `file` is given, then writes
/// the document there: JSON with `--json`, the table otherwise.
///
/// The file is first written empty, through `una_diag::safe_write` as every write the command
/// makes, before the command starts, so a file that cannot be made, or one whose name or
/// directory is a symbolic link that leads outside [`write_root`], is a usage error (exit
/// code 2) and nothing runs, as for `--trace` (ADR 0117 rule 10). One that cannot be written
/// at the end is reported on stderr after the command's own output, and the exit code is 2,
/// or the command's when that is higher. A command whose output could not be written returns
/// that failure, and no timings are written.
pub(crate) fn with_timings(
    file: Option<&Path>,
    timed: Timed,
    json: bool,
    stderr: &mut dyn Write,
    command: impl FnOnce(Option<&Timings>, &mut dyn Write) -> io::Result<ExitStatus>,
) -> io::Result<ExitStatus> {
    let Some(path) = file else {
        return command(None, stderr);
    };
    if let Err(error) = write_file(path, b"") {
        writeln!(
            stderr,
            "error: cannot write the timings to `{}`: {error}",
            path.display()
        )?;
        return Ok(ExitStatus::Usage);
    }
    let timings = Timings::start();
    let status = command(Some(&timings), stderr)?;
    let document = timings.document(timed, status);
    let written = if json {
        document.json()
    } else {
        Ok(document.table())
    }
    .and_then(|text| write_file(path, text.as_bytes()));
    match written {
        Ok(()) => Ok(status),
        Err(error) => {
            writeln!(
                stderr,
                "error: cannot write the timings to `{}`: {error}",
                path.display()
            )?;
            Ok(if status.code() > ExitStatus::Usage.code() {
                status
            } else {
                ExitStatus::Usage
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document of fixed times: the `n`th phase of `ran` took `n` x 1.25 ms, of a total of
    /// 100 ms.
    fn fixed(timed: Timed, ran: &[Phase], cache: Option<Cache>) -> Document {
        let mut recorded = Recorded::default();
        for (n, phase) in ran.iter().enumerate() {
            let n = u64::try_from(n).unwrap() + 1;
            recorded
                .phases
                .insert(*phase, Duration::from_micros(n * 1_250));
        }
        if ran.contains(&Phase::Obligations) {
            recorded.obligations = Some(5);
        }
        recorded.cache = cache;
        Document::of(
            &recorded,
            timed,
            ExitStatus::Success,
            Duration::from_micros(100_000),
        )
    }

    #[test]
    fn the_phases_are_the_pipeline_s_in_order() {
        let names: Vec<&str> = Phase::ALL.iter().map(|phase| phase.as_str()).collect();
        assert_eq!(
            names,
            [
                "load",
                "parse",
                "names",
                "types",
                "lock",
                "obligations",
                "smt",
                "codegen",
                "link"
            ]
        );
        // The enum's order is the order of `ALL`, which orders the recorder's map.
        let mut sorted = Phase::ALL;
        sorted.sort();
        assert_eq!(sorted, Phase::ALL);
        // The document's rows follow the same order.
        let document = fixed(Timed::Build, &Phase::ALL, None);
        let rows: Vec<Phase> = document.rows().iter().map(|(phase, _)| *phase).collect();
        assert_eq!(rows, Phase::ALL);
    }

    #[test]
    fn the_document_has_every_key_in_order_and_null_for_a_phase_that_did_not_run() {
        let ran = [
            Phase::Load,
            Phase::Parse,
            Phase::Names,
            Phase::Types,
            Phase::Lock,
            Phase::Obligations,
            Phase::Smt,
        ];
        let cache = Cache {
            enabled: true,
            hits: 3,
            misses: 2,
        };
        let text = fixed(Timed::Check(1), &ran, Some(cache)).json().unwrap();
        assert_eq!(
            text,
            "{\"schema\":\"una.timings/1\",\"command\":\"check\",\"tier\":1,\"exit_code\":0,\
             \"total_us\":100000,\"phases\":{\"load\":{\"wall_us\":1250},\
             \"parse\":{\"wall_us\":2500},\"names\":{\"wall_us\":3750},\
             \"types\":{\"wall_us\":5000},\"lock\":{\"wall_us\":6250},\
             \"obligations\":{\"wall_us\":7500},\"smt\":{\"wall_us\":8750},\
             \"codegen\":null,\"link\":null},\"obligations\":5,\
             \"proof_cache\":{\"enabled\":true,\"hits\":3,\"misses\":2}}\n"
        );
        let tier_zero = fixed(Timed::Check(0), &ran[..5], None).json().unwrap();
        assert!(
            tier_zero.contains(
                "\"obligations\":null,\"smt\":null,\"codegen\":null,\"link\":null},\
                 \"obligations\":null,\"proof_cache\":null}"
            ),
            "{tier_zero}"
        );
        let build = fixed(Timed::Build, &Phase::ALL, None).json().unwrap();
        assert!(
            build.starts_with("{\"schema\":\"una.timings/1\",\"command\":\"build\",\"tier\":1,"),
            "{build}"
        );
        assert!(
            build.contains("\"codegen\":{\"wall_us\":10000},\"link\":{\"wall_us\":11250}}"),
            "{build}"
        );
    }

    #[test]
    fn the_table_lists_every_phase_the_rest_and_the_cache() {
        let ran = [
            Phase::Load,
            Phase::Parse,
            Phase::Names,
            Phase::Types,
            Phase::Lock,
        ];
        let table = fixed(Timed::Check(0), &ran, None).table();
        assert_eq!(
            table,
            "una check timings (una.timings/1), tier 0, exit code 0\n\
             phase             wall ms   share\n\
             load                1.250    1.2%\n\
             parse               2.500    2.5%\n\
             names               3.750    3.7%\n\
             types               5.000    5.0%\n\
             lock                6.250    6.2%\n\
             obligations             -       -\n\
             smt                     -       -\n\
             codegen                 -       -\n\
             link                    -       -\n\
             other              81.250   81.2%\n\
             total             100.000  100.0%\n\
             obligations: none generated (tier 1 did not run)\n"
        );
        let cache = Cache {
            enabled: false,
            hits: 0,
            misses: 5,
        };
        let ran = [
            Phase::Load,
            Phase::Parse,
            Phase::Names,
            Phase::Types,
            Phase::Lock,
            Phase::Obligations,
            Phase::Smt,
        ];
        let table = fixed(Timed::Check(1), &ran, Some(cache)).table();
        assert!(
            table.ends_with("obligations: 5; proof cache off: 0 hits, 5 misses\n"),
            "{table}"
        );
    }

    #[test]
    fn times_add_up_and_no_clock_is_read_without_a_recorder() {
        // Durations are fed in, so this test reads no clock.
        let mut recorded = Recorded::default();
        recorded.add(Phase::Smt, Duration::from_micros(7));
        recorded.add(Phase::Smt, Duration::from_micros(5));
        recorded.add(Phase::Load, Duration::MAX);
        recorded.add(Phase::Load, Duration::from_micros(1));
        let document = Document::of(
            &recorded,
            Timed::Check(1),
            ExitStatus::Errors,
            Duration::from_micros(20),
        );
        assert_eq!(document.phases.smt.map(|p| p.wall_us), Some(12));
        assert_eq!(document.phases.load.map(|p| p.wall_us), Some(u64::MAX));
        assert_eq!(document.phases.parse.map(|p| p.wall_us), None);
        assert_eq!(document.exit_code, 1);
        // Without a recorder, nothing is timed and the work still runs.
        assert_eq!(lap(None), None);
        assert_eq!(split(None, Phase::Load, None), None);
    }

    #[test]
    fn a_recorder_reads_the_clock_for_each_phase() {
        let timings = Timings::start();
        let since = lap(Some(&timings));
        assert!(since.is_some());
        assert!(split(Some(&timings), Phase::Load, since).is_some());
        let document = timings.document(Timed::Check(1), ExitStatus::Errors);
        assert!(document.phases.load.is_some());
        assert_eq!(document.phases.smt.map(|p| p.wall_us), None);
        // `timed` matches the audit's clock pattern, so its no-recorder case lives here.
        assert_eq!(timed(None, Phase::Load, || 41 + 1), 42);
    }

    #[test]
    fn the_write_root_is_the_typed_directory_or_the_current_one() {
        assert_eq!(write_root(Path::new("/tmp/t.json")), Path::new("/tmp"));
        assert_eq!(write_root(Path::new("../out/t.json")), Path::new("../out"));
        assert_eq!(write_root(Path::new("t.json")), Path::new("."));
        assert_eq!(write_root(Path::new("target/t.json")), Path::new("."));
    }

    #[test]
    fn shares_and_milliseconds_are_exact_integers() {
        assert_eq!(milliseconds(0), "0.000");
        assert_eq!(milliseconds(1), "0.001");
        assert_eq!(milliseconds(12_345_678), "12345.678");
        assert_eq!(share(1, 3), "33.3%");
        assert_eq!(share(2, 3), "66.6%");
        assert_eq!(share(5, 5), "100.0%");
        assert_eq!(share(0, 0), "-");
        assert_eq!(share(u64::MAX, u64::MAX), "100.0%");
    }
}
