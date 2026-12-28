//! The snapshot header of a package (`spec/32 §17.2`, ADR 0128 rule 2): its tool, its package,
//! its `source_digest` and its symbols, each with its kind, qualified name and body fingerprint,
//! collected from the package as `una check` reads it at tier 0.
//!
//! What is collected:
//! - the package must check clean: with any diagnostic, Core IR leaves out the declarations
//!   that have one (ADR 0091), so their symbols would be missing and read as `removed`. A
//!   package with a diagnostic is refused, never collected in part;
//! - the symbols are those of the package's own modules, the files under `src/`: the modules
//!   Core IR adds for the prelude's and the standard library's kinds are not the package's;
//! - a package with dependencies is refused, as `una core --json` refuses it, until a program of
//!   several packages has its document (`una.core/2`, ADR 0122 rule 59); so is a single file,
//!   which has no manifest to name it;
//! - every symbol comes from a declaration of the source. Core IR makes no function of its own
//!   in a package's module: each `Decl::Fun` is elaborated from one written function, examples
//!   and tests are kept apart from the declarations (`Module.examples`), and so are the checks
//!   of module constants (`Module.constants`). A declaration whose name holds `%`, `#`, `.` or
//!   `$` could not have been written, and would make a qualified name ambiguous: one is an
//!   internal error, never a symbol. Examples and tests are not symbols.
//!
//! The fingerprints are computed on the thread of large stack that checks the package
//! (`una_core::depth::STACK_BYTES`): the walk of a body is iterative, but the encoder of
//! `una.core/1` recurses once per nested Core node, which the checker bounds for that stack.
//!
//! Cost: the check, then O(n log b) per body of n encoded bytes and b binders, the runs of
//! [`super::fingerprint`], O(M log M) for the source digest of M modules plus the bytes hashed,
//! and O(V log V) to sort V symbols.

use std::collections::BTreeSet;
use std::fmt;

use sha2::{Digest, Sha256};
use una_core::{Decl, Program};

use super::fingerprint::{FingerprintError, module_symbols};
use super::header::{Header, HeaderError, PackageId, SymbolEntry, Tool, source_digest};
use super::identity::Symbol;
use crate::Package;

/// Why a package's snapshot header could not be collected.
#[derive(Debug)]
pub enum CollectError {
    /// The package is a single file, with no manifest to name it.
    SingleFile,
    /// The package has dependencies, whose programs of several packages have no snapshot yet.
    Dependencies,
    /// The manifest does not give this key (`name` or `version`).
    Manifest(&'static str),
    /// The package does not check clean: it has this many diagnostics.
    NotChecked(usize),
    /// The text `una` reads from this file is not its bytes (a `\r\n`, a sequence that is not
    /// UTF-8, or a file left unread past its bound), so its digest would not be that of the file.
    NotBytes(String),
    /// A declaration of Core IR has a name no source declaration can have.
    Generated(String),
    /// A fingerprint could not be computed.
    Fingerprint(FingerprintError),
    /// The header could not be made.
    Header(HeaderError),
}

impl fmt::Display for CollectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CollectError::SingleFile => {
                write!(
                    f,
                    "a snapshot is of a package, and a single file is not one"
                )
            }
            CollectError::Dependencies => write!(
                f,
                "the package has dependencies, whose snapshot this release does not write yet"
            ),
            CollectError::Manifest(key) => {
                write!(f, "the package's manifest does not give its `{key}`")
            }
            CollectError::NotChecked(count) => write!(
                f,
                "the package does not check clean ({count} diagnostics), so its Core IR is not complete"
            ),
            CollectError::NotBytes(path) => write!(
                f,
                "`{path}` is not read as it is written (a `\\r\\n`, bytes that are not UTF-8, or a file past its bound), so its digest would not be the file's"
            ),
            CollectError::Generated(name) => write!(
                f,
                "internal error: Core IR declares `{name}`, which no source declaration can be named"
            ),
            CollectError::Fingerprint(error) => write!(f, "internal error: {error}"),
            CollectError::Header(error) => write!(f, "internal error: {error}"),
        }
    }
}

impl std::error::Error for CollectError {}

impl From<FingerprintError> for CollectError {
    fn from(error: FingerprintError) -> Self {
        CollectError::Fingerprint(error)
    }
}

impl From<HeaderError> for CollectError {
    fn from(error: HeaderError) -> Self {
        CollectError::Header(error)
    }
}

/// A package's snapshot header, and its symbols with the runs of `let`s that
/// [`super::match_symbols`] reads (step 3 of `spec/32 §3` rule 4), which the header does not
/// write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collected {
    header: Header,
    symbols: Vec<Symbol>,
}

impl Collected {
    /// The header.
    #[must_use]
    pub fn header(&self) -> &Header {
        &self.header
    }

    /// The symbols, sorted by qualified name: the header's, each with its runs.
    #[must_use]
    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }
}

/// The tool of this `una`: its version, and the SHA-256 of the solver library linked into it
/// (ADR 0124 rule 20), `None` in a build without the solver.
#[must_use]
pub fn this_tool() -> Tool {
    let build = una_z3::BUILD;
    Tool {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        solver: (build.linked && !build.library_sha256.is_empty())
            .then(|| build.library_sha256.to_owned()),
    }
}

/// The module path of the file at `path` in a package without dependencies: `src/a/b.una` holds
/// `a.b` (ADR 0021 rule 1, U1008).
fn module_path(path: &str) -> Option<String> {
    let rest = path.strip_prefix("src/")?.strip_suffix(".una")?;
    Some(rest.replace('/', "."))
}

/// Whether `una` reads the file as its bytes: no `\r\n`, no ill-formed UTF-8, not left unread.
pub(crate) fn read_as_written(file: &una_syntax::SourceFile) -> bool {
    file.unread_len().is_none()
        && file.first_crlf().is_none()
        && file.raw_len() == file.text().len()
        && !file
            .text()
            .char_indices()
            .any(|(offset, c)| c == char::REPLACEMENT_CHARACTER && file.is_invalid_sequence(offset))
}

/// Whether a declaration's name could have been written: not empty, and without the characters
/// that Core IR's own names (`%t0`, `x%2`) or a qualified name (`m.f`, `m.f#1`) use.
fn written_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['%', '#', '.', '$'])
}

/// The symbols of the modules of `program` whose paths are in `own`.
fn program_symbols(program: &Program, own: &BTreeSet<String>) -> Result<Vec<Symbol>, CollectError> {
    let mut symbols = Vec::new();
    for module in program.modules.iter().filter(|m| own.contains(&m.path)) {
        for decl in &module.decls {
            let mut names: Vec<&str> = Vec::new();
            match decl {
                Decl::Fun(fun) => names.push(&fun.name),
                Decl::Handler { name, ops, .. } => {
                    names.push(name);
                    names.extend(ops.iter().map(|op| op.name.as_str()));
                }
                Decl::Pred { name, .. } => names.push(name),
                Decl::Alias { .. } | Decl::Data { .. } | Decl::Cap { .. } | Decl::Policy { .. } => {
                }
            }
            if let Some(name) = names.into_iter().find(|name| !written_name(name)) {
                return Err(CollectError::Generated(format!("{}.{name}", module.path)));
            }
        }
        symbols.extend(module_symbols(module)?);
    }
    Ok(symbols)
}

/// The snapshot header of `package`, checked at tier 0 here, with `tool` and `date` (`--date`,
/// or the day the run starts, as `YYYY-MM-DD`).
///
/// # Errors
///
/// [`CollectError`]: a single file, a package with dependencies or whose manifest has no name
/// or version, a package that does not check clean, a module not read as written, or an
/// internal error.
pub fn collect(package: &Package, tool: Tool, date: String) -> Result<Collected, CollectError> {
    let analysis = crate::on_large_stack(|| crate::analyze(package, None));
    collect_analyzed(package, &analysis, tool, date)
}

/// [`collect`], of a package already checked at tier 0 as `analysis`: a command that verifies
/// the package too checks it once.
///
/// # Errors
///
/// Those of [`collect`].
pub(crate) fn collect_analyzed(
    package: &Package,
    analysis: &crate::Analysis,
    tool: Tool,
    date: String,
) -> Result<Collected, CollectError> {
    if package.single {
        return Err(CollectError::SingleFile);
    }
    let (manifest, _) = crate::package::project(package);
    if !manifest.mounts.is_empty() {
        return Err(CollectError::Dependencies);
    }
    let name = manifest
        .name
        .as_ref()
        .map(|name| name.value.clone())
        .ok_or(CollectError::Manifest("name"))?;
    let version = manifest
        .version
        .as_ref()
        .map(|version| version.value.clone())
        .ok_or(CollectError::Manifest("version"))?;
    let mut files: Vec<(String, [u8; 32])> = Vec::with_capacity(package.modules.len());
    let mut own = BTreeSet::new();
    for &id in &package.modules {
        let file = package.sources.file(id);
        if !read_as_written(file) {
            return Err(CollectError::NotBytes(file.path().to_owned()));
        }
        let digest: [u8; 32] = Sha256::digest(file.text().as_bytes()).into();
        files.push((file.path().to_owned(), digest));
        if let Some(path) = module_path(file.path()) {
            own.insert(path);
        }
    }
    let source_digest = source_digest(&files)?;
    if !analysis.diagnostics.is_empty() {
        return Err(CollectError::NotChecked(analysis.diagnostics.len()));
    }
    let program = &analysis.program;
    let mut symbols = crate::on_large_stack(|| program_symbols(program, &own))?;
    symbols.sort_by(|a, b| a.name.cmp(&b.name));
    let entries = symbols
        .iter()
        .map(|symbol| SymbolEntry {
            kind: symbol.kind,
            name: symbol.name.clone(),
            fingerprint: symbol.fingerprint,
        })
        .collect();
    let header = Header::new(
        tool,
        PackageId {
            name,
            version,
            edition: manifest.edition.name().to_owned(),
        },
        source_digest,
        date,
        entries,
    )?;
    Ok(Collected { header, symbols })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::{CollectError, collect, module_path, written_name};
    use crate::snapshot::header::Tool;

    /// The lock of a package with no dependency, as `una ita lock` writes it: a package of
    /// `ita.una` without one is U7009, and `load_files` reads no lock.
    const LOCK: &str = "-- Written by `una ita`; do not edit.\nlock 1\n\nsolver\n  encoding \"una-smt-1\"\n  name \"z3\"\n  version \"5.1.0\"\n  logic \"QF_UFLIA\"\n  steps 5000000\n  seed 0\n";

    fn tool() -> Tool {
        Tool {
            version: "0.0.0".to_owned(),
            solver: None,
        }
    }

    fn package(module: &str) -> crate::Package {
        let mut package = crate::package::load_files(&[
            (
                "ita.una".to_owned(),
                "ita collect\n  version 0.1.0\n  edition 0.5\n".to_owned(),
            ),
            ("src/m.una".to_owned(), module.to_owned()),
        ])
        .unwrap();
        package.lock = Some(package.sources.add("ita.lock", LOCK.as_bytes()));
        package
    }

    #[test]
    fn module_paths_follow_the_files() {
        assert_eq!(module_path("src/a/b.una").as_deref(), Some("a.b"));
        assert_eq!(module_path("src/m.una").as_deref(), Some("m"));
        assert_eq!(module_path("ita.una"), None);
        assert_eq!(module_path("src/m.txt"), None);
    }

    #[test]
    fn names_core_makes_are_not_written_names() {
        assert!(written_name("refund"));
        for name in ["", "%t0", "x%2", "f#1", "m.f", "f$"] {
            assert!(!written_name(name), "{name:?}");
        }
    }

    #[test]
    fn a_package_that_does_not_check_clean_is_refused() {
        let broken = "module m\n\npub f(a: Int) -> Int = a + missing\n";
        match collect(&package(broken), tool(), "2026-12-10".to_owned()) {
            Err(CollectError::NotChecked(count)) => assert!(count > 0),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_file_not_read_as_written_is_refused() {
        let crlf = "module m\r\n\r\npub f(a: Int) -> Int = a + 1\r\n";
        match collect(&package(crlf), tool(), "2026-12-10".to_owned()) {
            Err(CollectError::NotBytes(path)) => assert_eq!(path, "src/m.una"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_symbols_are_the_modules_own_and_sorted() {
        let source = "module m\n\npub g(a: Int) -> Int = a + 1\n\npub f(xs: List[Int]) -> List[Int] = xs.filter(keep: fn(x) -> x > 0)\n";
        let collected = collect(&package(source), tool(), "2026-12-10".to_owned()).unwrap();
        let names: Vec<&str> = collected
            .header()
            .symbols()
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, ["m.f", "m.f#1", "m.g"]);
        let with_runs: Vec<&str> = collected
            .symbols()
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(with_runs, names);
        assert_eq!(collected.header().package().name, "collect");
        assert_eq!(collected.header().package().edition, "0.5");
    }
}
