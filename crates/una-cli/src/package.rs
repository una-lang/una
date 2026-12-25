//! Loading a package into a source database, and the diagnostics of its project files
//! (ADR 0021, ADR 0022).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use una_diag::{Code, Diagnostic};
use una_project::ita::{check_consent, check_lock_consistency, parse_ita_lock, parse_ita_manifest};
use una_project::itaoca::Itaoca;
use una_project::tree::{EntryId, entry_id};
use una_project::vendor::Problem;
use una_project::{
    Confinement, Edition, Format, Manifest, ProjectError, Role, parse_lock_file,
    parse_manifest_file,
};
use una_syntax::ita;
use una_syntax::{FileId, SourceDb, SourceFile, Span};

pub use una_project::LoadError;

/// A loaded package: its files in a source database, by role.
#[derive(Debug)]
pub struct Package {
    /// Every file of the package: `una.toml`, `verification.lock`, then the modules.
    pub sources: SourceDb,
    /// Whether the package is a single file checked on its own (ADR 0021 rule 1).
    pub single: bool,
    /// Which manifest the package has (ADR 0122 rule 2).
    pub format: Format,
    /// Whether the directory holds both `ita.una` and `una.toml` (U7008).
    pub both_manifests: bool,
    /// `una.toml` or `ita.una`, for a package directory.
    pub manifest: Option<FileId>,
    /// `verification.lock` or `ita.lock`, when the package has one.
    pub lock: Option<FileId>,
    /// The lock's bytes exactly as they were read, which `una ita add` and `remove` put back
    /// when `ita.una` cannot be written after the lock.
    pub lock_bytes: Option<Vec<u8>>,
    /// The modules, in path order.
    pub modules: Vec<FileId>,
    /// Where each file is on disk, for `una fmt`.
    pub disk_paths: BTreeMap<FileId, PathBuf>,
    /// For a single file, the edition of the nearest enclosing package manifest, when some
    /// directory above the file has an `ita.una` or `una.toml` (#1175). Only the edition is
    /// taken: the file stays its own package for imports and module paths (ADR 0021 rule 1),
    /// so that `una fmt` and `una check` of a named file read it as the package reads it.
    pub enclosing_edition: Option<Edition>,
    /// The path dependencies of `ita.una`, loaded or not (ADR 0122 rule 7). Their modules are
    /// checked with the root's only once `project` mounts them.
    pub dependencies: Vec<Dependency>,
    /// The registry packages of `ita.lock`, each loaded and verified, or why not (ADR 0122
    /// rule 17), which `project` reports at its line of the lock.
    pub registry: Vec<RegistryPackage>,
}

impl Package {
    /// The manifest that messages name: the package's own, or for a single file the one its
    /// edition is described by (#2626). Only words follow it, never what is checked.
    pub fn message_format(&self) -> Format {
        match self.manifest {
            Some(_) => self.format,
            None => Format::of_edition(self.enclosing_edition.unwrap_or_default()),
        }
    }
}

/// A registry package of the lock, by its index among the lock's packages, and the problem of
/// its verified load, if any: U7011 when it is in neither the vendor directory nor Itaoca,
/// U7010 when it does not verify.
#[derive(Debug)]
pub struct RegistryPackage {
    /// Its index among the lock's packages.
    pub index: usize,
    /// The problem, with its code, or `None` when it loads verified.
    pub problem: Option<(Code, String)>,
}

/// A dependency of the root: a path dependency, or a registry release of the lock that loaded
/// verified; the need that names it, and its files, or why they could not be read.
#[derive(Debug)]
pub struct Dependency {
    /// The need's index in the root's `needs`.
    pub need: usize,
    /// The directory as `ita.una` writes it, without a trailing `/`: the prefix of its files'
    /// names in the source database.
    pub dir: String,
    /// Its `ita.una`.
    pub manifest: Option<FileId>,
    /// Its modules, in path order.
    pub modules: Vec<FileId>,
    /// Why it could not be loaded.
    pub error: Option<String>,
    /// Each of its files, by its path in the package, with its bytes exactly as they were read
    /// once and loaded: its content digest is computed from these (ADR 0122 rule 28), so the
    /// code checked and the content consented to are the same bytes, never a file read again
    /// by its path.
    pub files: Vec<una_project::content::File>,
    /// For a registry release, where it comes from; `None` for a path dependency.
    pub registry: Option<RegistryOrigin>,
}

impl Dependency {
    /// The edition its `ita.una` names, under which its modules are lexed, parsed and formatted
    /// (ADR 0122 rules 48 and 49); `None` when it has no manifest.
    pub fn edition(&self, sources: &SourceDb) -> Option<Edition> {
        let manifest = self.manifest?;
        Some(parse_ita_manifest(sources.file(manifest)).0.edition)
    }
}

/// Where a mounted registry release comes from (ADR 0122 rules 16 and 58).
#[derive(Clone, Debug)]
pub struct RegistryOrigin {
    /// The source.
    pub source: String,
    /// Its index among the lock's packages.
    pub lock: usize,
    /// The `authority` its stored release statement gives, read from the provenance verified
    /// when it was loaded; `None` when the statement could not be read (#2952).
    pub stated: Option<std::collections::BTreeMap<String, std::collections::BTreeSet<String>>>,
}

/// Loads the package at `path` (ADR 0021 rule 1). Its registry packages are looked for in its
/// vendor directory only: a command that knows Itaoca loads with `load_in`.
pub fn load(path: &Path) -> Result<Package, LoadError> {
    load_in(path, &BTreeMap::new(), None)
}

/// Loads the package at `path`, with the text of `overlay` in place of the files it names:
/// the unsaved buffers of an editor (ADR 0063 rule 4).
pub fn load_with(path: &Path, overlay: &BTreeMap<PathBuf, String>) -> Result<Package, LoadError> {
    load_in(path, overlay, None)
}

/// [`load_with`], with the registry packages of the lock looked for in the vendor directory,
/// then in `itaoca`, and each verified as it is read (ADR 0122 rules 17, 30 and 32). No
/// connection is opened. O(bytes of the packages read).
pub fn load_in(
    path: &Path,
    overlay: &BTreeMap<PathBuf, String>,
    itaoca: Option<&Itaoca>,
) -> Result<Package, LoadError> {
    load_served(path, overlay, itaoca, None)
}

/// [`load_in`], for a call of `una mcp` when `served` is given: the load is then confined to the
/// root of the session (ADR 0150 rules 2.3 and 2.4), and a refusal of the confinement is noted
/// for the call's result.
pub(crate) fn load_served(
    path: &Path,
    overlay: &BTreeMap<PathBuf, String>,
    itaoca: Option<&Itaoca>,
    served: Option<&crate::mcp::Served>,
) -> Result<Package, LoadError> {
    if let Some(served) = served {
        served.pin(path);
    }
    let confinement = served.map(crate::mcp::Served::confinement);
    let bound = una_project::content::MAX_BYTES;
    let loaded = load_within(path, overlay, itaoca, bound, confinement);
    if let (Some(served), Err(error)) = (served, &loaded) {
        served.note(error);
    }
    loaded
}

/// [`load_in`], with the root's manifest and modules and its path dependencies sharing the
/// bound `total` (spec/30 §1 rule 4, 256 MiB): what the root holds is taken first, and the
/// path dependency whose files would pass what is left is refused at its need.
fn load_within(
    path: &Path,
    overlay: &BTreeMap<PathBuf, String>,
    itaoca: Option<&Itaoca>,
    total: u64,
    confinement: Option<&Confinement>,
) -> Result<Package, LoadError> {
    let mut loaded = una_project::discover_within(path, confinement)?;
    let mut left = total.saturating_sub(
        loaded
            .files
            .iter()
            .filter(|file| file.role != Role::Lock)
            .map(|file| file.bytes.len() as u64)
            .sum(),
    );
    for file in &mut loaded.files {
        if let Some(text) = overlay.get(&file.path) {
            file.bytes = text.as_bytes().to_vec();
            file.unread = None;
        }
    }
    let mut package = Package {
        sources: SourceDb::new(),
        single: loaded.single,
        format: loaded.format,
        both_manifests: loaded.both_manifests,
        manifest: None,
        lock: None,
        lock_bytes: None,
        modules: Vec::new(),
        disk_paths: BTreeMap::new(),
        enclosing_edition: if loaded.single {
            enclosing_edition(path, loaded.single_id, confinement)?
        } else {
            None
        },
        dependencies: Vec::new(),
        registry: Vec::new(),
    };
    for file in loaded.files {
        confinement.map_or(Ok(()), Confinement::going)?;
        // A project file over its bound was left unread and keeps only its length, which its
        // reader refuses (spec/30 §1 rule 4).
        let id = package.sources.insert(file.decode());
        package.disk_paths.insert(id, file.path);
        match file.role {
            Role::Manifest => package.manifest = Some(id),
            Role::Lock => {
                package.lock = Some(id);
                package.lock_bytes = Some(file.bytes);
            }
            Role::Module => package.modules.push(id),
        }
    }
    if package.format == Format::Ita
        && let Some(id) = package.manifest
    {
        // The files as decoded once, by the source database (#2252).
        let manifest = package.sources.file(id).clone();
        if let Some(confinement) = confinement {
            dependencies_inside(path, &manifest, confinement)?;
        }
        load_dependencies(
            path,
            &manifest,
            overlay,
            &mut package,
            &mut left,
            confinement,
        );
        if let Some(lock) = package.lock {
            let lock = package.sources.file(lock).clone();
            load_registry(path, &manifest, &lock, itaoca, &mut package, confinement);
        }
    }
    // A stopped load of the dependencies left some of them out, so it is no package.
    confinement.map_or(Ok(()), Confinement::going)?;
    Ok(package)
}

/// Loads and verifies each registry package of the lock (ADR 0122 rule 17), when the lock reads
/// without an error: a lock that does not read is U7009 already, and names nothing to trust.
/// A release that loads verified and that a need of the root names is added to the package as
/// a dependency, its files the verified bytes read once, under `vendor/ita/<source>/<release>/`
/// or `itaoca/<source>/<release>/` in the source database, which [`project`] mounts.
fn load_registry(
    root: &Path,
    manifest: &SourceFile,
    lock: &SourceFile,
    itaoca: Option<&Itaoca>,
    package: &mut Package,
    confinement: Option<&Confinement>,
) {
    let (read, errors) = parse_ita_lock(lock);
    if !errors.is_empty() {
        return;
    }
    let (manifest, _) = una_syntax::ita::parse_manifest(manifest);
    let mut registry = Vec::new();
    for (index, locked) in read.read.packages.iter().enumerate() {
        if confinement.is_some_and(|confinement| confinement.going().is_err()) {
            return;
        }
        let Some(ita::At {
            value: ita::LockOrigin::Source(source),
            ..
        }) = &locked.from
        else {
            continue;
        };
        // Until the root of `itaty` is built into `una` (ADR 0122 rule 35), a package of it can
        // be neither verified nor needed: its need is refused already (U7008, `spec/30 §3`
        // rule 4), so it never loads. Every other source is checked.
        if source == una_project::ita::ITATY {
            continue;
        }
        let problem = match una_project::vendor::load_locked(
            root,
            itaoca,
            &read.read,
            Some(&manifest),
            locked,
        ) {
            Ok(loaded) => {
                mount_registry(package, &manifest, locked, source, index, &loaded);
                None
            }
            Err(Problem::Absent(message)) => Some((Code::U7011, message)),
            Err(Problem::Refused(message)) => Some((Code::U7010, message)),
            Err(Problem::Unavailable(message)) => Some((Code::U7013, message)),
        };
        registry.push(RegistryPackage { index, problem });
    }
    package.registry = registry;
}

/// Adds the verified release `loaded`, the lock's package `index` of `source`, as a dependency
/// of the root, when a need of the root names it: its name, its source, and its major line.
fn mount_registry(
    package: &mut Package,
    manifest: &ita::Manifest,
    locked: &ita::LockPackage,
    source: &str,
    index: usize,
    loaded: &una_project::vendor::Loaded,
) {
    let Ok(version) = una_project::version::Version::parse_full(&locked.version.value) else {
        return;
    };
    let need = manifest.needs.iter().position(|need| {
        need.name.value == locked.name.value
            && matches!(
                need.origin.as_ref().map(|o| &o.value),
                Some(ita::Origin::Source(s)) if s == source
            )
            && need
                .version
                .as_ref()
                .and_then(|v| una_project::version::Version::parse(&v.value).ok())
                .is_some_and(|written| written.version.line() == version.line())
    });
    let Some(need) = need else {
        return;
    };
    let Ok(release) =
        una_project::vendor::release_dir(&locked.name.value.to_string(), &locked.version.value)
    else {
        return;
    };
    let place = match loaded.place {
        una_project::vendor::Place::Vendor => "vendor/ita",
        una_project::vendor::Place::Itaoca => "itaoca",
    };
    let dir = format!("{place}/{source}/{release}");
    let mut dependency = Dependency {
        need,
        dir: dir.clone(),
        manifest: None,
        modules: Vec::new(),
        error: None,
        // The verified release's files, as read once: its content digest is the one verified.
        files: loaded.tree.files().to_vec(),
        registry: Some(RegistryOrigin {
            source: source.to_owned(),
            lock: index,
            stated: stated_authority(&loaded.provenance),
        }),
    };
    for file in loaded.tree.files() {
        if file.path == "ita.una" {
            let id = package.sources.add(format!("{dir}/ita.una"), &file.bytes);
            dependency.manifest = Some(id);
        } else if file.path.starts_with("src/") && file.path.ends_with(".una") {
            let id = package
                .sources
                .add(format!("{dir}/{}", file.path), &file.bytes);
            dependency.modules.push(id);
        }
    }
    package.dependencies.push(dependency);
}

/// The `authority` of the release statement held in the provenance document `bytes`, which
/// loading verified (#2952). O(n) for n bytes.
fn stated_authority(
    bytes: &[u8],
) -> Option<std::collections::BTreeMap<String, std::collections::BTreeSet<String>>> {
    let document = una_project::provenance::parse(bytes).ok()?;
    let note = una_project::tlog::note::parse_note(&document.statement).ok()?;
    una_project::tlog::release::parse_statement(&note.text)
        .ok()
        .map(|statement| statement.authority)
}

/// A package of edition 0.4 from its files in memory, by their paths in the package: its
/// `ita.una` and its modules under `src/`, in path order, with no lock and no dependency. It
/// checks the code of a verified archive (ADR 0122 rule 37) from the bytes that were verified,
/// never read from disk again.
pub fn load_files(files: &[(String, String)]) -> Result<Package, LoadError> {
    let mut package = Package {
        sources: SourceDb::new(),
        single: false,
        format: Format::Ita,
        both_manifests: false,
        manifest: None,
        lock: None,
        lock_bytes: None,
        modules: Vec::new(),
        disk_paths: BTreeMap::new(),
        enclosing_edition: None,
        dependencies: Vec::new(),
        registry: Vec::new(),
    };
    let mut sorted: Vec<&(String, String)> = files.iter().collect();
    sorted.sort();
    for (path, text) in sorted {
        if path == "ita.una" {
            package.manifest = Some(package.sources.add(path.clone(), text.as_bytes()));
        } else if path.starts_with("src/") && path.ends_with(".una") {
            let id = package.sources.add(path.clone(), text.as_bytes());
            package.modules.push(id);
        }
    }
    if package.manifest.is_none() {
        return Err(LoadError::NotAPackage(PathBuf::from("ita.una")));
    }
    Ok(package)
}

/// The edition of the nearest manifest above the file `path`: the first directory among its
/// ancestors holding `ita.una` (read as such) or else `una.toml`. `None` for a loose file with
/// no manifest in the ancestors searched, which keeps the ADR 0021 default, edition 0.1
/// (#1175). A manifest that is there, a link that names nothing included, but does not read
/// (not a regular file, past its bound, unreadable) is an error naming it, never the default
/// edition (#2402); so is an entry whose presence cannot be told (an error other than "not
/// found"). A manifest that reads but has errors, such as an `ita.una` with a syntax error or
/// no `edition` line, or a `una.toml` that is not TOML, is an error naming the manifest's own
/// diagnostics, never an edition (#2535).
///
/// The search stops, with no manifest, at the first ancestor that its group or all users can
/// write into (mode `0o022`), such as `/tmp` or a shared `2775` directory, sticky or not (#2410,
/// #2419), so a manifest that another user could leave there neither chooses the edition of a
/// loose file below it nor makes its check fail. A manifest that its group or all users can
/// write, or, for a link, whose resolution passes through a directory so, link by link, or ends
/// at an entry so (#2419), is in a directory only its owner writes, so its owner put it there:
/// it is an error naming it, never the default edition (#2420). A path whose absolute form
/// cannot be made is an error too.
/// No owner is read: a manifest in a directory owned by another user, such as a checkout
/// mounted in a container under another uid, gives its edition (#2427). No ACL is read either
/// (spec/30 §1 rule 4). Off Unix, where `una` reads no mode, every ancestor is searched. The
/// manifest is read only for its edition.
///
/// The search runs in two passes (#2449): the first records the identity of each directory
/// from the file's own up to the one where it stops, and whether each is searched, before any
/// manifest is looked at; the second looks at the manifests of the directories searched; then
/// [`unchanged`] checks that nothing the result rests on changed meanwhile, and an error
/// naming what changed is returned otherwise. O(depth of the path), and O(links × components)
/// for a manifest that is a link.
///
/// A search confined to a directory (ADR 0150 rule 2.3) reads no manifest above it: one that is
/// there refuses the file, whatever it holds.
fn enclosing_edition(
    path: &Path,
    file: Option<EntryId>,
    confinement: Option<&Confinement>,
) -> Result<Option<Edition>, LoadError> {
    Ok(enclosing_manifest(path, file, confinement)?.map(|(_, edition)| edition))
}

/// The root of the package that the file `path` belongs to, for the language server (ADR
/// 0063 rules 8 and 10, #2536): the directory of the manifest that [`enclosing_edition`] finds
/// above it, by the same search and so the same rules, or `None` when that search finds none,
/// and the file is checked alone as `una check` checks it. The search's refusals are returned
/// as they are, a manifest with errors (#2535) or one that others can write (#2420) among them,
/// and a manifest beyond a directory that others can write, such as `/tmp`, is never found
/// (#2410). The directory is given in the form of `path` when one of `path`'s ancestors names
/// it, so that the files loaded from it carry the names the editor knows them by, and in its
/// canonical form otherwise. `path` need not exist, as an unsaved document's need not; its
/// identity is not pinned, which a later load of the root or of the file does again.
///
/// The search walks real directories, as for a file `una check` has read, whose path is
/// canonical (review 1 of #2615, M1): a path that does not resolve is searched from its
/// directory's canonical form, its file name joined to it, and a path whose directory does not
/// resolve either, or that names no file, is refused. A directory that does not exist could
/// only be refused by the search's first pass, which reads each directory above the file, so
/// the directory's canonical form is the deepest one the search could use.
/// O(depth of the path) searches, and O(depth) canonical forms for the directory's name.
pub fn enclosing_root(path: &Path) -> Result<Option<PathBuf>, LoadError> {
    let real = match std::fs::canonicalize(path) {
        Ok(real) => real,
        Err(_) => {
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(refused(path, "it names no file in a directory".to_owned()));
            };
            let parent = std::fs::canonicalize(parent).map_err(|error| {
                refused(
                    path,
                    format!("the canonical path of its directory cannot be formed: {error}"),
                )
            })?;
            parent.join(name)
        }
    };
    let Some((dir, _)) = enclosing_manifest(&real, None, None)? else {
        return Ok(None);
    };
    let named = path.ancestors().skip(1).find(|ancestor| {
        *ancestor == dir || std::fs::canonicalize(ancestor).is_ok_and(|canonical| canonical == dir)
    });
    Ok(Some(named.map_or(dir, Path::to_path_buf)))
}

/// [`enclosing_edition`], with the directory, as the search names it, whose manifest gave the
/// edition.
fn enclosing_manifest(
    path: &Path,
    file: Option<EntryId>,
    confinement: Option<&Confinement>,
) -> Result<Option<(PathBuf, Edition)>, LoadError> {
    #[cfg(test)]
    walk_hook::fire(&walk_hook::Step::Started);
    // A path whose absolute form cannot be made is refused, never given the default edition
    // (#2420).
    let absolute = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .map_err(|error| refused(path, format!("its absolute path cannot be formed: {error}")))?;
    // The file the path names now must be the one whose bytes were read, so that the
    // directories pinned are the ones it was read from (#2449, review 1 of #2503, L1).
    let pinned_file = PinnedFile {
        path: absolute.clone(),
        identity: file,
    };
    pinned_file.holds()?;
    // Pass 1, before any manifest is looked at: the directories from the file's own up to the
    // first that others can write, each with its identity and whether it is searched (#2449).
    let mut chain = Vec::new();
    for dir in absolute.ancestors().skip(1) {
        let meta = std::fs::symlink_metadata(dir).map_err(|e| refused(dir, e.to_string()))?;
        let searched = searched(&meta);
        chain.push(Pinned {
            path: dir.to_path_buf(),
            identity: entry_id(&meta),
            searched,
        });
        if !searched {
            break;
        }
    }
    #[cfg(test)]
    walk_hook::fire(&walk_hook::Step::Pinned);
    // Pass 2: the manifests of the directories searched, nearest first.
    let mut seen = Vec::new();
    let found = search_manifests(&chain, &mut seen, confinement)?;
    // Whatever was found holds only if nothing it rests on changed meanwhile.
    unchanged(&pinned_file, &chain, &seen)?;
    Ok(found)
}

/// The loose file whose enclosing manifest [`enclosing_edition`] searches for.
struct PinnedFile {
    /// Its path, canonical when it could be made so.
    path: PathBuf,
    /// The identity of the file whose bytes were read, from the opened descriptor; `None` off
    /// Unix, where no identity is read, or when the caller read none.
    identity: Option<EntryId>,
}

impl PinnedFile {
    /// Whether `path` still names, with no link followed, the file whose bytes were read; true
    /// when no identity is known. O(1).
    fn holds(&self) -> Result<(), LoadError> {
        let Some(identity) = self.identity else {
            return Ok(());
        };
        match std::fs::symlink_metadata(&self.path) {
            Ok(meta) if entry_id(&meta) == Some(identity) => Ok(()),
            Ok(_) => Err(changed(&self.path)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(changed(&self.path)),
            Err(error) => Err(refused(&self.path, error.to_string())),
        }
    }
}

/// A directory above a loose file, as the first pass of [`enclosing_edition`] found it.
struct Pinned {
    /// Its path.
    path: PathBuf,
    /// Its identity, read with no link followed; `None` off Unix, where only its presence is
    /// checked again.
    identity: Option<EntryId>,
    /// Whether the search looks into it ([`searched`]).
    searched: bool,
}

/// What a manifest's path listed, with no link followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listed {
    /// Nothing ("not found").
    Nothing,
    /// An entry, with its identity; `None` off Unix, where only its presence is compared.
    Entry(Option<EntryId>),
}

/// A manifest's path that the second pass of [`enclosing_edition`] looked at.
struct Observed {
    /// The path, `ita.una` or `una.toml` of a directory searched.
    path: PathBuf,
    /// What it listed.
    listed: Listed,
    /// The identity of the file whose bytes were read through it, from the opened descriptor,
    /// when it was read and an identity is known (never off Unix).
    read: Option<EntryId>,
}

/// The refusal of the search for an enclosing manifest at `file`.
fn refused(file: &Path, reason: String) -> LoadError {
    LoadError::Unreadable {
        path: file.to_path_buf(),
        reason,
    }
}

/// The refusal of the search for an enclosing manifest at the manifest `at`, which is there but
/// [`Entry::Foreign`] (#2420): another user could have written it, or what it names, so it does
/// not choose the edition, and the loose file below it is not given the default one either.
fn foreign(at: &Path) -> LoadError {
    refused(
        at,
        "it is a manifest that its group or all users can write, or a link that resolves \
         through a directory or to an entry they can write, so it cannot choose the edition of \
         the loose file below it, and the default edition is not assumed either"
            .to_owned(),
    )
}

/// The most errors of a manifest that [`invalid`] names; the others are counted.
const MAX_LISTED_ERRORS: usize = 10;

/// The refusal of the search for an enclosing manifest at the manifest `at`, read as `file`,
/// which has `errors` (#2535): a manifest that does not read without errors, such as an
/// `ita.una` with no `edition` line or a `una.toml` that is not TOML, chooses no edition, and
/// the loose file below it is not given the default one either. The refusal names the
/// manifest's own diagnostics, each with its code and position, the first
/// [`MAX_LISTED_ERRORS`] of them. O(errors listed × line of each).
fn invalid(at: &Path, file: &SourceFile, errors: &[ProjectError]) -> LoadError {
    let mut listed: Vec<String> = errors
        .iter()
        .take(MAX_LISTED_ERRORS)
        .map(|error| {
            let position = file.position(error.range.start);
            format!(
                "{}:{}: {} ({})",
                position.line, position.col, error.message, error.code
            )
        })
        .collect();
    if errors.len() > MAX_LISTED_ERRORS {
        listed.push(format!("and {} more", errors.len() - MAX_LISTED_ERRORS));
    }
    refused(
        at,
        format!(
            "it is a manifest with errors, so it cannot choose the edition of the loose file \
             below it, and the default edition is not assumed either: {}",
            listed.join("; ")
        ),
    )
}

/// The refusal of the search for an enclosing manifest when `at` changed while it ran (#2449).
fn changed(at: &Path) -> LoadError {
    refused(
        at,
        "it changed while the search for the manifest above a loose file ran".to_owned(),
    )
}

/// The second pass of [`enclosing_edition`]: in each directory of `chain` that is searched,
/// nearest first, `ita.una` and then `una.toml`; each path looked at is recorded in `seen`.
/// The directory of the first manifest found, with its edition. O(depth).
fn search_manifests(
    chain: &[Pinned],
    seen: &mut Vec<Observed>,
    confinement: Option<&Confinement>,
) -> Result<Option<(PathBuf, Edition)>, LoadError> {
    for dir in chain.iter().filter(|dir| dir.searched) {
        if let Some(confinement) = confinement {
            let inside = confinement.holds(&dir.path);
            for name in ["ita.una", "una.toml"] {
                let manifest = dir.path.join(name);
                if inside {
                    // A link out of the directory is refused before it is read.
                    confinement.admits(&manifest)?;
                } else if observe(&manifest, seen)? != Entry::Absent {
                    return Err(LoadError::ManifestAbove(manifest));
                }
            }
            if !inside {
                continue;
            }
        }
        let ita = dir.path.join("ita.una");
        match observe(&ita, seen)? {
            Entry::Absent => {}
            Entry::Foreign => return Err(foreign(&ita)),
            Entry::Present => {
                #[cfg(test)]
                walk_hook::fire(&walk_hook::Step::Listed(&ita));
                // Read within its bound (spec/30 §1 rule 4).
                let (file, read) = una_project::read_project_file_identified(
                    &ita,
                    "ita.una",
                    ita::MAX_MANIFEST_BYTES,
                )
                .map_err(|error| refused(&ita, error.to_string()))?;
                mark_read(seen, read);
                #[cfg(test)]
                walk_hook::fire(&walk_hook::Step::Read(&ita));
                if file.unread_len().is_some() {
                    return Err(refused(
                        &ita,
                        format!(
                            "it holds more than the {} bytes an `ita.una` may hold",
                            ita::MAX_MANIFEST_BYTES
                        ),
                    ));
                }
                // A manifest with errors, its `edition` line missing among them, chooses no
                // edition, and the default one is not assumed either (#2535).
                let (manifest, errors) = parse_ita_manifest(&file);
                if !errors.is_empty() {
                    return Err(invalid(&ita, &file, &errors));
                }
                return Ok(Some((dir.path.clone(), manifest.edition)));
            }
        }
        let toml = dir.path.join("una.toml");
        match observe(&toml, seen)? {
            Entry::Absent => {}
            Entry::Foreign => return Err(foreign(&toml)),
            Entry::Present => {
                #[cfg(test)]
                walk_hook::fire(&walk_hook::Step::Listed(&toml));
                let (text, read) = read_toml(&toml).map_err(|reason| refused(&toml, reason))?;
                mark_read(seen, read);
                #[cfg(test)]
                walk_hook::fire(&walk_hook::Step::Read(&toml));
                // Decoded as the package's own `una.toml` is (#2535).
                let file = SourceFile::new("una.toml", &text);
                let (manifest, errors) = parse_manifest_file(&file);
                if !errors.is_empty() {
                    return Err(invalid(&toml, &file, &errors));
                }
                return Ok(Some((dir.path.clone(), manifest.edition)));
            }
        }
        #[cfg(test)]
        walk_hook::fire(&walk_hook::Step::Searched(&dir.path));
    }
    Ok(None)
}

/// [`entry`] of `path`, recorded in `seen` with what was listed there.
fn observe(path: &Path, seen: &mut Vec<Observed>) -> Result<Entry, LoadError> {
    let (found, listed) = listed_entry(path).map_err(|e| refused(path, e))?;
    seen.push(Observed {
        path: path.to_path_buf(),
        listed,
        read: None,
    });
    Ok(found)
}

/// Records `read`, the identity of the file just read, on the last path observed.
fn mark_read(seen: &mut [Observed], read: Option<EntryId>) {
    if let Some(last) = seen.last_mut() {
        last.read = read;
    }
}

/// Whether the search of [`enclosing_edition`] can stand (#2449): the loose file's path still
/// names the file read, every directory of `chain` still has its identity and is still
/// searched or not as it was, every path of `seen` still lists the same entry or still none,
/// and a path read still names the file whose bytes were read. The file and the directories
/// are checked before the paths and again after them, so a directory swapped for another and
/// swapped back while the search ran is seen by a path that names another entry, and one left
/// swapped by its own identity. Anything else is an error naming what changed, never an
/// edition: the search fails closed. The chain runs up to the first directory that is not
/// searched, or the root, even when the manifest is found below it, so a rename or a mode
/// change of any of these directories while the search runs is an error too. Off Unix, where
/// no identity is read, only that each directory still exists and still is searched, and the
/// presence of each manifest entry, are compared. O(depth).
fn unchanged(file: &PinnedFile, chain: &[Pinned], seen: &[Observed]) -> Result<(), LoadError> {
    let chain_holds = || -> Result<(), LoadError> {
        file.holds()?;
        for dir in chain {
            let meta = match std::fs::symlink_metadata(&dir.path) {
                Ok(meta) => meta,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(changed(&dir.path));
                }
                Err(error) => return Err(refused(&dir.path, error.to_string())),
            };
            if entry_id(&meta) != dir.identity || searched(&meta) != dir.searched {
                return Err(changed(&dir.path));
            }
        }
        Ok(())
    };
    chain_holds()?;
    for observed in seen {
        let now = match std::fs::symlink_metadata(&observed.path) {
            Ok(meta) => Listed::Entry(entry_id(&meta)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Listed::Nothing,
            Err(error) => return Err(refused(&observed.path, error.to_string())),
        };
        if now != observed.listed {
            return Err(changed(&observed.path));
        }
        if let Some(read) = observed.read {
            let named = std::fs::metadata(&observed.path)
                .map_err(|e| refused(&observed.path, e.to_string()))?;
            if entry_id(&named) != Some(read) {
                return Err(changed(&observed.path));
            }
        }
    }
    chain_holds()
}

/// A seam of the tests (#2449): a closure that runs at each [`walk_hook::Step`] of
/// [`enclosing_edition`], so that a test can change the tree at that instant, as a racing
/// writer would.
#[cfg(test)]
mod walk_hook {
    use std::cell::RefCell;
    use std::path::Path;

    /// A step of the search.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Step<'a> {
        /// The search starts: the loose file was read before, and nothing is pinned yet.
        Started,
        /// The first pass pinned the file and its directories.
        Pinned,
        /// A manifest was listed as present, and is not read yet.
        Listed(&'a Path),
        /// A manifest was read.
        Read(&'a Path),
        /// A directory was searched and holds no manifest.
        Searched(&'a Path),
    }

    type Hook = Box<dyn FnMut(&Step<'_>)>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// Runs `hook` at each step of the walks this thread makes until [`clear`].
    pub(super) fn set(hook: impl FnMut(&Step<'_>) + 'static) {
        HOOK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    }

    /// Removes the hook of this thread.
    pub(super) fn clear() {
        HOOK.with(|slot| *slot.borrow_mut() = None);
    }

    /// Runs the hook of this thread, if any, at `step`.
    pub(super) fn fire(step: &Step<'_>) {
        HOOK.with(|slot| {
            if let Some(hook) = slot.borrow_mut().as_mut() {
                hook(step);
            }
        });
    }
}

/// What the search for an enclosing manifest finds at a manifest's path.
#[derive(Debug, PartialEq, Eq)]
enum Entry {
    /// Nothing: the search goes on.
    Absent,
    /// An entry, which is read, or refused when it does not read.
    Present,
    /// An entry that another user could have written (#2419): unread, and an error naming it,
    /// never the default edition (#2420).
    Foreign,
}

/// The entry at `path`: only "not found" is absent, and any other error is returned, never
/// taken for no manifest (#2410). An entry that its group or all users can write is
/// [`Entry::Foreign`], and so is a link whose resolution passes through a directory, or ends
/// at an entry, that its group or all users can write (#2419, [`resolves_in_trust`]); a link
/// whose resolution needs more than 40 links, or meets an error other than "not found", is an
/// error. O(1), or
/// O(links × components) for a link.
#[cfg(test)]
fn entry(path: &Path) -> Result<Entry, String> {
    listed_entry(path).map(|(found, _)| found)
}

/// [`entry`], with what is listed at `path` (with no link followed): nothing, or an entry with
/// its identity (#2449).
fn listed_entry(path: &Path) -> Result<(Entry, Listed), String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((Entry::Absent, Listed::Nothing));
        }
        Err(error) => return Err(error.to_string()),
    };
    let listed = Listed::Entry(entry_id(&meta));
    if !meta.file_type().is_symlink() {
        let found = if writable_by_others(&meta) {
            Entry::Foreign
        } else {
            Entry::Present
        };
        return Ok((found, listed));
    }
    Ok((resolves_in_trust(path)?, listed))
}

/// The most symbolic links that the resolution of a manifest that is a link follows, Linux's
/// own limit (`MAXSYMLINKS`); past it the manifest is refused (#2419).
#[cfg(unix)]
const MAX_MANIFEST_LINKS: usize = 40;

/// How the link at `path` resolves, followed hop by hop (`read_link`) and component by
/// component, as the kernel would: [`Entry::Foreign`] when a directory looked into on the way,
/// or the entry it ends at, can be written by its group or all users, since another user could
/// then change what the link names; [`Entry::Present`] otherwise, also when the resolution
/// names nothing ("not found") in a directory no other user writes, or reaches a path below a
/// file there (the manifest's read then refuses it). Any other error of a lookup or of
/// `read_link`, a name too long for the path this walk joins included (the kernel resolves
/// relative links component by component, so it could reach what this walk cannot see), is an
/// error, never taken for a manifest (review 2 of #2446, M2). A link's own mode means nothing
/// (0o777 on Linux). Past [`MAX_MANIFEST_LINKS`] links, an error. A `..` goes to the directory
/// above, which is checked when it is looked into. O(links × components).
#[cfg(unix)]
fn resolves_in_trust(path: &Path) -> Result<Entry, String> {
    use std::collections::VecDeque;
    use std::path::Component;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(Entry::Present);
    };
    let mut at = dir.to_path_buf();
    let mut left: VecDeque<std::ffi::OsString> = VecDeque::from([name.to_os_string()]);
    let mut links = 0usize;
    while let Some(part) = left.pop_front() {
        if part == "." {
            continue;
        }
        if part == ".." {
            at.pop();
            if left.is_empty() {
                // The resolution ends at a directory: its own mode decides.
                return judged(&at);
            }
            continue;
        }
        // A lookup in `at`: an entry of a directory another user writes could be anything.
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if writable_by_others(&meta) => return Ok(Entry::Foreign),
            Ok(_) => {}
            Err(error) => return Err(unresolved(&at, &error)),
        }
        let next = at.join(&part);
        let meta = match std::fs::symlink_metadata(&next) {
            Ok(meta) => meta,
            // Nothing there, in a directory only its owner writes: the read refuses it.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Entry::Present);
            }
            Err(error) => return Err(unresolved(&next, &error)),
        };
        if meta.file_type().is_symlink() {
            links += 1;
            if links > MAX_MANIFEST_LINKS {
                return Err(format!(
                    "its resolution follows more than {MAX_MANIFEST_LINKS} symbolic links"
                ));
            }
            let target = std::fs::read_link(&next).map_err(|error| unresolved(&next, &error))?;
            let mut parts = Vec::new();
            for component in target.components() {
                match component {
                    Component::RootDir | Component::Prefix(_) => {
                        at = std::path::PathBuf::from("/");
                        parts.clear();
                    }
                    Component::CurDir => parts.push(".".into()),
                    Component::ParentDir => parts.push("..".into()),
                    Component::Normal(part) => parts.push(part.to_os_string()),
                }
            }
            for part in parts.into_iter().rev() {
                left.push_front(part);
            }
            if left.is_empty() {
                // A link to "/" or "": the directory reached decides.
                return judged(&at);
            }
            continue;
        }
        if left.is_empty() {
            return Ok(if writable_by_others(&meta) {
                Entry::Foreign
            } else {
                Entry::Present
            });
        }
        if !meta.is_dir() {
            // A path below a file: the read refuses it.
            return Ok(Entry::Present);
        }
        at = next;
    }
    judged(&at)
}

/// Off Unix, where `una` reads no mode, a link is present and read as its target.
#[cfg(not(unix))]
fn resolves_in_trust(_: &Path) -> Result<Entry, String> {
    Ok(Entry::Present)
}

/// The entry for a resolution that ends at the directory `at`: foreign when another user
/// can write it, else present (its read refuses a directory); an error when it cannot be told.
#[cfg(unix)]
fn judged(at: &Path) -> Result<Entry, String> {
    match std::fs::symlink_metadata(at) {
        Ok(meta) if writable_by_others(&meta) => Ok(Entry::Foreign),
        Ok(_) => Ok(Entry::Present),
        Err(error) => Err(unresolved(at, &error)),
    }
}

/// Why the resolution of a manifest that is a link stopped at `at`.
#[cfg(unix)]
fn unresolved(at: &Path, error: &std::io::Error) -> String {
    format!(
        "its resolution as a symbolic link cannot be checked at {}: {error}",
        at.display()
    )
}

/// Whether the search for an enclosing manifest looks into the directory of `meta`, read with
/// no link followed: one that neither its group nor all users can write into, whoever owns it;
/// off Unix, where no mode is read, any directory that is not a symbolic link. A symbolic link
/// is never searched (review 1 of #2615, M1): its own mode,
/// 0o755 on macOS, says nothing of the directory it names, as `/tmp` names `/private/tmp`
/// (1777), so the search stops there with no manifest, as at a directory others can write. A
/// path made canonical has no link among its ancestors, so this changes nothing for a file
/// whose path resolves.
fn searched(meta: &std::fs::Metadata) -> bool {
    !meta.file_type().is_symlink() && !writable_by_others(meta)
}

/// Whether the mode of `meta` lets a user other than its owner write: the group-write or the
/// world-write bit (`0o022`). ACLs are not read (spec/30 §1 rule 4). Never off Unix, where
/// `una` reads no mode.
#[cfg(unix)]
fn writable_by_others(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.mode() & 0o022 != 0
}

#[cfg(not(unix))]
fn writable_by_others(_: &std::fs::Metadata) -> bool {
    false
}

/// The bytes of `una.toml` at `path`, read as every file of a package is (spec/30 §1 rule 4):
/// a regular file, checked before and after a non-blocking open, of at most 256 MiB, never held
/// whole past it; with the identity of the file read, from the opened descriptor (#2449).
/// O(min(n, 256 MiB)).
fn read_toml(path: &Path) -> Result<(Vec<u8>, Option<EntryId>), String> {
    una_project::tree::read_regular_identified(path, una_project::content::MAX_BYTES)
}

/// Refuses the package at `root` when a path dependency that its `ita.una` names leads outside
/// the directory of `confinement`: the load would read it there (ADR 0150 rule 2.4). It is a
/// refusal of the load, since a diagnostic would be one that the CLI does not report. One
/// canonicalization for each dependency read, at most [`MAX_PATH_DEPENDENCIES`].
fn dependencies_inside(
    root: &Path,
    manifest: &SourceFile,
    confinement: &Confinement,
) -> Result<(), LoadError> {
    let (read, _) = una_syntax::ita::parse_manifest(manifest);
    let paths = read.needs.iter().filter_map(|need| match &need.origin {
        Some(una_syntax::ita::At {
            value: una_syntax::ita::Origin::Path(dir),
            ..
        }) => Some(dir.trim_end_matches('/')),
        _ => None,
    });
    for dir in paths.take(MAX_PATH_DEPENDENCIES) {
        // Any other directory is a diagnostic of the need, and is not read.
        if una_project::ita::is_relative_dir(dir) {
            confinement.admits(&root.join(dir))?;
        }
    }
    Ok(())
}

/// The most path dependencies a package names (spec/30 §1 rule 4): a need past them is refused
/// and its directory not read.
const MAX_PATH_DEPENDENCIES: usize = 1_000;

/// Loads the path dependencies that the root's `ita.una` names (ADR 0122 rule 7). A directory
/// that is not relative, that is the root, lies under the root's `src/`, or is named by two
/// needs is not read; nor is one that does not load, one past the [`MAX_PATH_DEPENDENCIES`]th,
/// or one whose files would take the root's package and the dependencies before it past the
/// `left` bytes they share. Each keeps the reason, which [`project`] reports at its need.
/// O(needs + files of the dependencies).
fn load_dependencies(
    root: &Path,
    manifest: &SourceFile,
    overlay: &BTreeMap<PathBuf, String>,
    package: &mut Package,
    left: &mut u64,
    confinement: Option<&Confinement>,
) {
    let (read, _) = una_syntax::ita::parse_manifest(manifest);
    let canonical_root = std::fs::canonicalize(root).ok();
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut paths = 0usize;
    for (index, need) in read.needs.iter().enumerate() {
        let Some(una_syntax::ita::At {
            value: una_syntax::ita::Origin::Path(dir),
            ..
        }) = &need.origin
        else {
            continue;
        };
        let written = dir.trim_end_matches('/').to_owned();
        let mut dependency = Dependency {
            need: index,
            dir: written.clone(),
            manifest: None,
            modules: Vec::new(),
            error: None,
            files: Vec::new(),
            registry: None,
        };
        paths += 1;
        if confinement.is_some_and(|confinement| confinement.going().is_err()) {
            return;
        }
        let refusal = (|| {
            if paths > MAX_PATH_DEPENDENCIES {
                return Some(format!(
                    "a package names at most {MAX_PATH_DEPENDENCIES} path dependencies"
                ));
            }
            if !una_project::ita::is_relative_dir(&written) || written == "." {
                return Some(
                    "its directory is not a relative path to another directory".to_owned(),
                );
            }
            let place = root.join(&written);
            let canonical = std::fs::canonicalize(&place).ok()?;
            if let Some(root) = &canonical_root
                && (canonical == *root || canonical.starts_with(root.join("src")))
            {
                return Some(
                    "its directory is the package itself, or inside its `src/`".to_owned(),
                );
            }
            if !seen.insert(canonical) {
                return Some("another need names the same directory".to_owned());
            }
            None
        })();
        if let Some(reason) = refusal {
            dependency.error = Some(reason);
            package.dependencies.push(dependency);
            continue;
        }
        let place = root.join(&written);
        match una_project::discover_dependency_confined(&place, &written, left, confinement) {
            Ok(loaded) => {
                for mut file in loaded.files {
                    if let Some(text) = overlay.get(&file.path) {
                        file.bytes = text.as_bytes().to_vec();
                        file.unread = None;
                    }
                    let relative = file
                        .name
                        .strip_prefix(&format!("{written}/"))
                        .unwrap_or(&file.name)
                        .to_owned();
                    let id = package.sources.insert(file.decode());
                    package.disk_paths.insert(id, file.path);
                    match file.role {
                        Role::Manifest => dependency.manifest = Some(id),
                        Role::Module => dependency.modules.push(id),
                        Role::Lock => {}
                    }
                    if file.role != Role::Lock {
                        dependency.files.push(una_project::content::File {
                            path: relative,
                            bytes: file.bytes,
                        });
                    }
                }
            }
            Err(error) => dependency.error = Some(error.to_string()),
        }
        package.dependencies.push(dependency);
    }
}

/// The errors of the package's own manifest, `ita.una` or `una.toml`, as [`project`] reports
/// them; none for a single file. A command that rewrites the package's modules, `una fmt` and
/// `una fix`, reports these and writes nothing while there are any (#2535): the edition the
/// modules are read in comes from the manifest, so a manifest with errors, such as one with no
/// `edition` line, chooses none, and the default edition is not assumed. O(n) in the size of
/// the manifest.
pub fn manifest_errors(package: &Package) -> Vec<Diagnostic> {
    let Some(id) = package.manifest else {
        return Vec::new();
    };
    let file = package.sources.file(id);
    let errors = match package.format {
        Format::Ita => parse_ita_manifest(file).1,
        Format::Toml => parse_manifest_file(file).1,
    };
    errors
        .into_iter()
        .map(|error| {
            let span = Span::new(id, error.range.start, error.range.end);
            Diagnostic::error(error.code, error.message, package.sources.location(span))
        })
        .collect()
}

/// The settings of the package and the diagnostics of its project files. A single file has
/// the default settings and lock (ADR 0021); an invalid `una.toml` still yields its settings
/// that parsed.
pub fn project(package: &Package) -> (Manifest, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let mut located = |file: FileId, errors: Vec<ProjectError>| {
        for error in errors {
            let span = Span::new(file, error.range.start, error.range.end);
            diagnostics.push(Diagnostic::error(
                error.code,
                error.message,
                package.sources.location(span),
            ));
        }
    };
    if package.format == Format::Ita {
        let mut manifest = match package.manifest {
            Some(id) => {
                let (manifest, errors) = parse_ita_manifest(package.sources.file(id));
                located(id, errors);
                if package.both_manifests {
                    located(
                        id,
                        vec![ProjectError {
                            code: Code::U7008,
                            range: 0..0,
                            message: "the package has both ita.una and una.toml; remove una.toml, whose settings ita.una replaces".to_owned(),
                        }],
                    );
                }
                manifest
            }
            None => Manifest::default(),
        };
        let Some(manifest_id) = package.manifest else {
            return (manifest, diagnostics);
        };
        let read = manifest.ita.clone();
        let needs: &[ita::Need] = read.as_deref().map_or(&[], |read| read.needs.as_slice());
        let root_name = read
            .as_deref()
            .and_then(|read| read.name.as_ref())
            .map(|name| name.value.to_string())
            .unwrap_or_default();
        // The lock as written, for the consents to trust; its errors are reported below.
        let lock_read = package
            .lock
            .map(|id| parse_ita_lock(package.sources.file(id)).0);
        // The path dependencies: checked, then mounted with their package extents.
        let mut versions: BTreeMap<String, String> = BTreeMap::new();
        // The needs seen so far by package name and major line (spec/30 §3 rule 1).
        let mut taken = TakenLines::new();
        for (index, need) in needs.iter().enumerate() {
            let refuse = |message: String| ProjectError {
                code: Code::U7008,
                range: need.range.clone(),
                message,
            };
            // A path dependency, or a release of a source of `sources` that the lock pins and
            // that loaded verified (`spec/30 §14`). A need of `itaty`, whose root is not built
            // into this release, or of a workspace member is refused, so no import reaches a
            // package that is not checked. A registry need whose release did not load is
            // reported at its line of the lock (U7009, U7010, U7011), and is not mounted.
            let registry_need = match need.origin.as_ref().map(|o| &o.value) {
                Some(ita::Origin::Path(_)) => false,
                Some(ita::Origin::Source(source))
                    if source != una_project::ita::ITATY
                        && read
                            .as_deref()
                            .is_some_and(|r| r.sources.iter().any(|s| s.name.value == *source)) =>
                {
                    true
                }
                _ => {
                    located(
                        manifest_id,
                        vec![refuse(format!(
                            "this release loads path dependencies and the packages of the sources of `sources`, so `{}` cannot be needed",
                            need.name.value
                        ))],
                    );
                    continue;
                }
            };
            // A registry need's line is the one it writes, known whether or not its release
            // loaded.
            if registry_need
                && let Some(twice) = need
                    .version
                    .as_ref()
                    .and_then(|v| una_project::version::Version::parse(&v.value).ok())
                    .and_then(|written| needed_twice(&mut taken, need, &written.version, None))
            {
                located(manifest_id, vec![twice]);
                continue;
            }
            let Some(dependency) = package
                .dependencies
                .iter()
                .find(|d| d.need == index && d.registry.is_some() == registry_need)
            else {
                continue;
            };
            if let Some(reason) = &dependency.error {
                located(
                    manifest_id,
                    vec![refuse(format!(
                        "the path dependency `{}` cannot be loaded: {reason}",
                        dependency.dir
                    ))],
                );
                continue;
            }
            let Some(dependency_manifest) = dependency.manifest else {
                continue;
            };
            let (settings, errors) = parse_ita_manifest(package.sources.file(dependency_manifest));
            let invalid = !errors.is_empty();
            located(dependency_manifest, errors);
            let mut problems =
                dependency_problems(need, &settings, &manifest, dependency.registry.is_none());
            if dependency.registry.is_some() && !settings.trusted.is_empty() {
                problems.push(refuse(format!(
                    "`{}` has trusted modules, which this release does not load for a registry package yet",
                    need.name.value
                )));
            }
            if invalid {
                problems.push(refuse(format!(
                    "the path dependency `{}` has an invalid ita.una",
                    dependency.dir
                )));
            }
            if !problems.is_empty() {
                located(manifest_id, problems);
                continue;
            }
            // A path need's line is the one of its dependency's own version.
            if !registry_need
                && let Some(twice) = settings
                    .version
                    .as_ref()
                    .and_then(|v| una_project::version::Version::parse_full(&v.value).ok())
                    .and_then(|version| {
                        needed_twice(&mut taken, need, &version, Some(dependency.dir.as_str()))
                    })
            {
                located(manifest_id, vec![twice]);
                continue;
            }
            if let Some(version) = &settings.version
                && dependency.registry.is_none()
            {
                versions.insert(dependency.dir.clone(), version.value.clone());
            }
            let local = una_project::ita::local_name(need);
            // Never mounted under a name that is not a local name, that is reserved or has the
            // skeleton of one, or that another need already mounts: a dependency's module must
            // never take the path of a standard module such as `std.host`, or of another
            // package's (rule 7). `ita.una` reports each as U7008 already.
            let unusable = !una_project::names::is_name_word(&local.value, 1, 64)
                || una_project::names::reserved_like(&local.value).is_some()
                || manifest
                    .mounts
                    .iter()
                    .any(|mount| mount.local == local.value);
            if unusable {
                located(
                    manifest_id,
                    vec![refuse(format!(
                        "`{}` cannot be the local name of a dependency",
                        local.value
                    ))],
                );
                continue;
            }
            manifest.mounts.push(una_project::Mount {
                local: local.value.clone(),
                src: format!("{}/src/", dependency.dir),
                edition: settings.edition,
                // ADR 0122 rule 50: the dependency is checked under its own profile.
                profile: settings.profile,
                // `spec/06 §6`, `spec/30 §12` (Owner decision 178, #3212): its own budget of
                // `checked`, which its `escapes` section gives; its modules are held to the
                // smaller of this and the root's.
                checked_per_module: settings.checked_per_module,
                manifest: package.sources.file(dependency_manifest).path().to_owned(),
            });
            let manifest_text = package.sources.file(manifest_id).text();
            manifest.boundaries.push(una_project::Boundary {
                module: una_project::Located {
                    value: local.value.clone(),
                    range: need.name.range.clone(),
                },
                ceiling: need
                    .may
                    .iter()
                    .map(|cap| una_project::Ceiling {
                        capability: cap.capability.clone(),
                        ops: cap.ops.iter().map(|op| op.value.clone()).collect(),
                        at: una_project::Located {
                            value: manifest_text
                                .get(cap.range.clone())
                                .unwrap_or("")
                                .to_owned(),
                            range: cap.range.clone(),
                        },
                    })
                    .collect(),
                package: true,
            });
            // A dependency's trusted modules (rule 53): each needs a trust line of the root by
            // identity and module path, and the lock's consent to the package's whole content.
            if !settings.trusted.is_empty() {
                let problems = trust_dependency(
                    dependency,
                    need,
                    &settings,
                    read.as_deref(),
                    lock_read.as_ref(),
                    &local.value,
                    manifest_text,
                    &mut manifest,
                );
                located(manifest_id, problems);
            }
        }
        // The root's own settings never reach into a dependency: a dependency's module is
        // trusted only by a trust line (ADR 0122 rule 53), and its boundaries, contracts and
        // entry are its own.
        let inside = |path: &str| {
            manifest.mounts.iter().any(|mount| {
                path.strip_prefix(mount.local.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
        };
        let mut reaching: Vec<ProjectError> = Vec::new();
        for entry in &manifest.trusted {
            if inside(&entry.value) && !manifest.dependency_trusted.contains(&entry.value) {
                reaching.push(ProjectError {
                    code: Code::U7008,
                    range: entry.range.clone(),
                    message: format!(
                        "`{}` is a dependency's module, which only a trust line of the root can trust",
                        entry.value
                    ),
                });
            }
        }
        for boundary in manifest.boundaries.iter().filter(|b| !b.package) {
            if inside(&boundary.module.value) {
                reaching.push(ProjectError {
                    code: Code::U7008,
                    range: boundary.module.range.clone(),
                    message: format!(
                        "`{}` is inside a dependency, whose package extent already bounds it",
                        boundary.module.value
                    ),
                });
            }
        }
        for contract in &manifest.contracts {
            if inside(&contract.function.value) {
                reaching.push(ProjectError {
                    code: Code::U7008,
                    range: contract.function.range.clone(),
                    message: format!(
                        "`{}` is a dependency's function, which the root's contracts cannot lock",
                        contract.function.value
                    ),
                });
            }
        }
        if let Some(entry) = &manifest.entry
            && inside(&entry.value)
        {
            reaching.push(ProjectError {
                code: Code::U7008,
                range: entry.range.clone(),
                message: format!(
                    "the run entry `{}` is a dependency's module; only the root is run",
                    entry.value
                ),
            });
        }
        // The modules the host drives get the run's grants by name, as the entry does.
        let driven = [
            ("drive", manifest.drive.as_ref().map(|drive| &drive.module)),
            ("serve", manifest.serve.as_ref().map(|serve| &serve.module)),
        ];
        for (section, module) in driven {
            if let Some(module) = module
                && inside(&module.value)
            {
                reaching.push(ProjectError {
                    code: Code::U7008,
                    range: module.range.clone(),
                    message: format!(
                        "the `{section}` module `{}` is a dependency's module; only the root's modules are run with the run's grants",
                        module.value
                    ),
                });
            }
        }
        located(manifest_id, reaching);
        match package.lock {
            Some(id) => {
                let (lock, errors) = parse_ita_lock(package.sources.file(id));
                let invalid = !errors.is_empty();
                located(id, errors);
                if !invalid && let Some(read) = read.as_deref() {
                    let consistency = check_lock_consistency(read, &lock, &versions);
                    located(manifest_id, consistency.in_manifest);
                    located(id, consistency.in_lock);
                    located(manifest_id, check_consent(read, &lock, &root_name));
                }
                // Each registry package: present, and verified as it was read (rule 17).
                let registry: Vec<ProjectError> = package
                    .registry
                    .iter()
                    .filter_map(|registered| {
                        let (code, message) = registered.problem.clone()?;
                        let range = lock.read.packages.get(registered.index)?.range.clone();
                        Some(ProjectError {
                            code,
                            range,
                            message,
                        })
                    })
                    .collect();
                located(id, registry);
            }
            None => located(
                manifest_id,
                vec![ProjectError {
                    code: Code::U7009,
                    range: 0..0,
                    message: "the package has no ita.lock; run `una ita lock`".to_owned(),
                }],
            ),
        }
        return (manifest, diagnostics);
    }
    let manifest = match package.manifest {
        Some(id) => {
            let (manifest, errors) = parse_manifest_file(package.sources.file(id));
            located(id, errors);
            manifest
        }
        // A single file has the default settings, except the edition of the package that
        // encloses it, when there is one (#1175), and the manifest its messages name, the one
        // that edition is described by (#2626).
        None => Manifest {
            edition: package.enclosing_edition.unwrap_or_default(),
            format: package.message_format(),
            ..Manifest::default()
        },
    };
    match (package.lock, package.manifest) {
        // Read as the file on disk: a byte order mark or an ill-formed UTF-8 sequence is U7004
        // where it is (#2743).
        (Some(id), _) => located(id, parse_lock_file(package.sources.file(id)).1),
        // A missing lock is located at the start of the package manifest.
        (None, Some(manifest)) => diagnostics.push(Diagnostic::error(
            Code::U7004,
            "the package has no verification.lock; add one next to una.toml",
            package.sources.location(Span::at(manifest, 0)),
        )),
        (None, None) => {}
    }
    (manifest, diagnostics)
}

/// Why a loaded dependency may not be used as the root writes it (ADR 0122 rules 42, 49 and 53,
/// and what this release does not load yet), each at the root's need. `local` is a path
/// dependency, whose name the root accepts with `accept name`.
pub(crate) fn dependency_problems(
    need: &ita::Need,
    dependency: &Manifest,
    root: &Manifest,
    local: bool,
) -> Vec<ProjectError> {
    let mut problems = Vec::new();
    let mut problem = |code: Code, message: String| {
        problems.push(ProjectError {
            code,
            range: need.range.clone(),
            message,
        });
    };
    let Some(read) = dependency.ita.as_deref() else {
        return problems;
    };
    if let Some(name) = &read.name
        && name.value != need.name.value
    {
        problem(
            Code::U7008,
            format!(
                "the package at this path is `{}`, not `{}`",
                name.value, need.name.value
            ),
        );
    }
    // Rule 42: a local package carries a name that a registry may hold (an unscoped name is
    // Itaúna's, and an owner may be any registry's, which no client can tell offline), so the
    // root accepts it by name.
    if local && need.accept_name.is_none() {
        problem(
            Code::U7012,
            format!(
                "`{}` is a local package with a name a registry may hold; write `accept name` under the need to use it",
                need.name.value
            ),
        );
    }
    // Rule 49: a dependency's edition is its dependent's or earlier.
    if dependency.edition > root.edition {
        problem(
            Code::U7012,
            format!(
                "`{}` is of edition {}, later than this package's {}",
                need.name.value,
                dependency.edition.name(),
                root.edition.name()
            ),
        );
    }
    let unsupported = [
        (!read.needs.is_empty(), "needs of its own"),
        (!read.labels.is_empty(), "label categories"),
        (!read.boundaries.is_empty(), "boundaries"),
        (!read.contracts.is_empty(), "contracts"),
    ];
    for (present, what) in unsupported {
        if present {
            problem(
                Code::U7008,
                format!(
                    "`{}` has {what}, which this release does not load for a dependency yet",
                    need.name.value
                ),
            );
        }
    }
    for cap in &need.may {
        if cap.capability.contains('.') {
            problem(
                Code::U7008,
                format!(
                    "the ceiling `{}` names a dependency's own capability, which this release does not load yet; a ceiling names host capabilities",
                    cap.capability
                ),
            );
        }
    }
    problems
}

/// The root's needs taken so far, by package name and major line, each with where it comes
/// from (`path "<dir>"` or `source <name>`) and whether it is a path need.
pub(crate) type TakenLines = BTreeMap<(String, una_project::version::Line), (String, bool)>;

/// Two root needs of one package on one major line where either is a path need (spec/30 §3
/// rule 1): `ita.lock` holds each package once on its major line (§4 rules 2 and 3), so the
/// second is U7008 at its need, before anything is mounted or written. Two registry needs are
/// left to the manifest check, which refuses the second one the same way. `version` is the
/// dependency's own full version for a path need, or the need's least version for a registry
/// need; `dir` is the path need's directory. O(log n) for n needs taken.
pub(crate) fn needed_twice(
    taken: &mut TakenLines,
    need: &ita::Need,
    version: &una_project::version::Version,
    dir: Option<&str>,
) -> Option<ProjectError> {
    let line = version.line();
    let here = match (dir, need.origin.as_ref().map(|o| &o.value)) {
        (Some(dir), _) => format!("path \"{dir}\""),
        (None, Some(ita::Origin::Source(source))) => format!("source {source}"),
        (None, _) => format!("source {}", una_project::ita::ITATY),
    };
    match taken.entry((need.name.value.to_string(), line)) {
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert((here, dir.is_some()));
            None
        }
        std::collections::btree_map::Entry::Occupied(occupied) => {
            let (first, path) = occupied.get();
            (*path || dir.is_some()).then(|| ProjectError {
                code: Code::U7008,
                range: need.range.clone(),
                message: format!(
                    "`{}` is needed twice on the major line {line}, from {here} and from {first}; ita.lock holds a package once on its major line, so keep one of the needs",
                    need.name.value
                ),
            })
        }
    }
}

/// The digest of a path dependency's content (ADR 0122 rule 28), its `ita.una` and its
/// modules, computed only from the bytes loaded, the same ones checked: no file is read again,
/// so content changed on disk after the load can never be what a consent is bound to, and
/// nothing stands in for a file that was not loaded.
pub(crate) fn dependency_digest(dependency: &Dependency) -> Result<String, String> {
    if dependency.manifest.is_none() || dependency.files.is_empty() {
        return Err(format!("`{}` was not loaded", dependency.dir));
    }
    let mut files = dependency.files.clone();
    una_project::content::digest_of(&mut files)
}

/// The trust line of the root that names the dependency of `need` at `version`: its name, its
/// major line when written, and no registry source, since a path package has none.
pub(crate) fn trust_line<'r>(
    root: &'r ita::Manifest,
    need: &ita::Need,
    version: Option<&str>,
) -> Option<&'r ita::TrustLine> {
    let line = version
        .and_then(|v| una_project::version::Version::parse_full(v).ok())
        .map(|v| v.line());
    root.trust.iter().find(|trust| {
        trust.name.value == need.name.value
            && trust.from.is_none()
            && trust.major.as_ref().is_none_or(|major| {
                una_project::version::Line::parse(&major.value) == line && line.is_some()
            })
    })
}

/// Rule 53 for one mounted dependency with trusted modules: every one of them covered by the
/// root's trust line, and the lock's `consented` digest the package's content now, with each
/// trusted module recorded. Then each is listed as trusted in the program, as an extent of its
/// own (rule 53.1). Until a crossing's ceiling depends on its direction, the package extent
/// and its trusted extents share one ceiling, the intersection of the root's `may` lines and
/// the trust line's: never wider than either. Problems are U7012 at the need.
#[allow(clippy::too_many_arguments)]
fn trust_dependency(
    dependency: &Dependency,
    need: &ita::Need,
    settings: &Manifest,
    root: Option<&ita::Manifest>,
    lock: Option<&una_project::ita::ItaLock>,
    local: &str,
    manifest_text: &str,
    manifest: &mut Manifest,
) -> Vec<ProjectError> {
    let refuse = |message: String| {
        vec![ProjectError {
            code: Code::U7012,
            range: need.range.clone(),
            message,
        }]
    };
    let version = settings.version.as_ref().map(|v| v.value.as_str());
    let Some(line) = root.and_then(|root| trust_line(root, need, version)) else {
        return refuse(format!(
            "`{}` has trusted modules, which no trust line of the root names; write `trust` with `{} modules ...` after reviewing them",
            need.name.value, need.name.value
        ));
    };
    let uncovered: Vec<&str> = settings
        .trusted
        .iter()
        .map(|t| t.value.as_str())
        .filter(|t| !line.modules.iter().any(|m| m.value == *t))
        .collect();
    if !uncovered.is_empty() {
        return refuse(format!(
            "the trust line of `{}` does not name its trusted module `{}`",
            need.name.value,
            uncovered.join("`, `")
        ));
    }
    let digest = match dependency_digest(dependency) {
        Ok(digest) => digest,
        Err(reason) => {
            return refuse(format!(
                "`{}` holds what a package may not: {reason}",
                need.name.value
            ));
        }
    };
    let consented = lock.and_then(|lock| {
        lock.read.packages.iter().find(|p| {
            p.name.value == need.name.value
                && matches!(
                    p.from.as_ref().map(|f| &f.value),
                    Some(ita::LockOrigin::Path(dir)) if dir.trim_end_matches('/') == dependency.dir
                )
        })
    });
    let consented_ok = consented.is_some_and(|p| {
        p.consented.as_ref().is_some_and(|c| c.value == digest)
            && settings
                .trusted
                .iter()
                .all(|t| p.trusted.iter().any(|m| m.value == t.value))
    });
    if !consented_ok {
        return refuse(format!(
            "the trust of `{}` is not consented for its content as it is now, {digest}; review its trusted modules and the code they run, then run `una ita lock --accept-trust {}@{digest}`",
            need.name.value, need.name.value
        ));
    }
    // One ceiling for the package and its trusted extents: the root's `may` ∩ the trust line's.
    let ceiling: Vec<una_project::Ceiling> = need
        .may
        .iter()
        .filter_map(|cap| {
            let ops: Vec<String> = cap
                .ops
                .iter()
                .map(|op| op.value.clone())
                .filter(|op| {
                    line.may.iter().any(|t| {
                        t.capability == cap.capability && t.ops.iter().any(|o| o.value == *op)
                    })
                })
                .collect();
            (!ops.is_empty()).then(|| una_project::Ceiling {
                capability: cap.capability.clone(),
                ops,
                at: una_project::Located {
                    value: manifest_text
                        .get(cap.range.clone())
                        .unwrap_or("")
                        .to_owned(),
                    range: cap.range.clone(),
                },
            })
        })
        .collect();
    if let Some(extent) = manifest
        .boundaries
        .iter_mut()
        .find(|b| b.package && b.module.value == local)
    {
        extent.ceiling.clone_from(&ceiling);
    }
    // Only the modules the dependency itself declares trusted: a trust line never makes
    // trusted a module its own package does not (rule 53).
    for module in line
        .modules
        .iter()
        .filter(|m| settings.trusted.iter().any(|t| t.value == m.value))
    {
        let path = format!("{local}.{}", module.value);
        manifest.trusted.push(una_project::Located {
            value: path.clone(),
            range: module.range.clone(),
        });
        manifest.boundaries.push(una_project::Boundary {
            module: una_project::Located {
                value: path.clone(),
                range: module.range.clone(),
            },
            ceiling: ceiling.clone(),
            package: true,
        });
        manifest.dependency_trusted.push(path);
    }
    Vec::new()
}

/// The fixtures of these tests that the language server's tests share (#2536).
#[cfg(all(test, unix))]
pub(crate) use tests::{manifest_at, owner_only_fixture};

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

    use super::*;

    /// Only "not found" makes a manifest absent: any other error, such as a path below a
    /// file, is returned, never taken for no manifest (#2410). A directory that its group or all
    /// users can write into is not searched (#2410, #2419); any other is, whoever owns it
    /// (#2427).
    #[cfg(unix)]
    #[test]
    fn the_search_for_a_manifest_skips_directories_others_can_write() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("una-cli-entry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = dir.join("una.toml");
        std::fs::write(&file, "[package]\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(entry(&dir.join("ita.una")), Ok(Entry::Absent));
        assert_eq!(entry(&file), Ok(Entry::Present));
        let error = entry(&file.join("ita.una"));
        assert!(error.is_err(), "{error:?}");
        assert!(searched(&std::fs::metadata(&dir).unwrap()));
        for mode in [0o1777, 0o777, 0o757, 0o775, 0o2775, 0o770, 0o720, 0o1775] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            let meta = std::fs::metadata(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(
                !searched(&meta),
                "a directory of mode {mode:o} was searched"
            );
        }
        for mode in [0o755, 0o750, 0o700, 0o1755, 0o2755, 0o555] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            let meta = std::fs::metadata(&dir).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(
                searched(&meta),
                "a directory of mode {mode:o} was not searched"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A symbolic link is never searched, whatever its own mode (review 1 of #2615, M1): on
    /// macOS it is 0o755, whatever the directory it names.
    #[cfg(unix)]
    #[test]
    fn a_link_is_never_searched() {
        let dir = owner_only_fixture("link-not-searched");
        let link = dir.join("link");
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        assert!(searched(&std::fs::symlink_metadata(&dir).unwrap()));
        assert!(!searched(&std::fs::symlink_metadata(&link).unwrap()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory for a fixture whose every ancestor only its owner writes: one below the test
    /// binary's directory, under the target directory, never below a shared temporary
    /// directory such as Linux's `/tmp` (1777), where every link would be foreign anyway.
    #[cfg(unix)]
    pub(crate) fn owner_only_fixture(name: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let exe = std::env::current_exe().unwrap();
        let base = std::fs::canonicalize(exe.parent().unwrap()).unwrap();
        let dir = base.join(format!("una-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        use std::os::unix::fs::MetadataExt;
        let open = dir.ancestors().find_map(|at| {
            let meta = std::fs::symlink_metadata(at).unwrap();
            (!searched(&meta)).then(|| (at.to_path_buf(), meta.mode() & 0o7777))
        });
        if let Some((at, mode)) = open {
            panic!(
                "{} (mode {mode:o}), above the fixture {}, can be written by its group or all \
                 users, so no link below it can be trusted; put CARGO_TARGET_DIR under a \
                 directory that only its owner writes",
                at.display(),
                dir.display()
            );
        }
        dir
    }

    /// A manifest that its group or all users can write is foreign, and refused unread: it gives
    /// no edition (#2419), and the loose file below it is refused, never given the default
    /// edition (#2420). One that only its owner writes gives its edition.
    #[cfg(unix)]
    #[test]
    fn a_manifest_others_can_write_is_foreign() {
        use std::os::unix::fs::PermissionsExt;
        let dir = owner_only_fixture("writable");
        std::fs::create_dir_all(dir.join("pkg/src")).unwrap();
        let ita = dir.join("pkg/ita.una");
        std::fs::write(&ita, "ita a\n  version 0.1.0\n  edition 0.4\n").unwrap();
        let loose = dir.join("pkg/src/x.una");
        std::fs::write(&loose, "module x\n").unwrap();
        for (bits, expected) in [
            (0o644, Entry::Present),
            (0o600, Entry::Present),
            (0o444, Entry::Present),
            (0o666, Entry::Foreign),
            (0o664, Entry::Foreign),
            (0o646, Entry::Foreign),
        ] {
            std::fs::set_permissions(&ita, std::fs::Permissions::from_mode(bits)).unwrap();
            assert_eq!(entry(&ita), Ok(expected), "a manifest of mode {bits:o}");
            let edition = enclosing(&loose);
            if bits & 0o022 == 0 {
                assert_eq!(edition.unwrap(), Some(Edition::V0_4), "mode {bits:o}");
            } else {
                // Never the default edition (#2420).
                assert!(
                    is_foreign(&edition),
                    "a manifest of mode {bits:o}: {edition:?}"
                );
            }
        }
        // A `una.toml` that its group can write, with no `ita.una`, is refused the same way.
        std::fs::remove_file(&ita).unwrap();
        let toml = dir.join("pkg/una.toml");
        std::fs::write(
            &toml,
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&toml, std::fs::Permissions::from_mode(0o664)).unwrap();
        let edition = enclosing(&loose);
        assert!(is_foreign(&edition), "{edition:?}");
        std::fs::set_permissions(&toml, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A manifest that is a link is judged by every directory its resolution passes through,
    /// hop by hop, and by the entry it ends at, never by the link's own mode (#2419, review 1
    /// of #2446, M1): an intermediate link in a directory the group writes, or a dangling link
    /// into one, is foreign, since a member of the group could make it name anything. A link
    /// that names nothing in directories only its owner writes is present, and its read refuses
    /// it; a loop is an error.
    #[cfg(unix)]
    #[test]
    fn a_manifest_link_is_judged_by_every_directory_it_resolves_through() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let mode = |path: &Path, mode: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let dir = owner_only_fixture("links");
        for at in ["pkg/src", "shared", "mine"] {
            std::fs::create_dir_all(dir.join(at)).unwrap();
            mode(&dir.join(at), 0o755);
        }
        mode(&dir.join("pkg"), 0o755);
        let ita = dir.join("pkg/ita.una");
        let loose = dir.join("pkg/src/x.una");
        std::fs::write(&loose, "module x\n").unwrap();
        let target = dir.join("mine/ita.una");
        std::fs::write(&target, "ita a\n  version 0.1.0\n  edition 0.4\n").unwrap();
        mode(&target, 0o644);
        // A direct link to an owner-only manifest gives its edition; to a 0666 one, a refusal.
        symlink(&target, &ita).unwrap();
        assert_eq!(entry(&ita), Ok(Entry::Present));
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        mode(&target, 0o666);
        assert_eq!(entry(&ita), Ok(Entry::Foreign));
        assert!(is_foreign(&enclosing(&loose)));
        mode(&target, 0o644);
        // The target's own directory, writable by the group: foreign.
        mode(&dir.join("mine"), 0o775);
        assert_eq!(entry(&ita), Ok(Entry::Foreign));
        mode(&dir.join("mine"), 0o755);
        // An intermediate link in a 0775 directory, which ends at the owner-only manifest:
        // the final target is fine, but a member of the group could replace the hop.
        std::fs::remove_file(&ita).unwrap();
        symlink(&target, dir.join("shared/hop")).unwrap();
        symlink(dir.join("shared/hop"), &ita).unwrap();
        assert_eq!(entry(&ita), Ok(Entry::Present));
        mode(&dir.join("shared"), 0o775);
        assert_eq!(entry(&ita), Ok(Entry::Foreign));
        assert!(is_foreign(&enclosing(&loose)));
        // A relative hop through `..` is checked the same way.
        std::fs::remove_file(&ita).unwrap();
        symlink("../shared/hop", &ita).unwrap();
        assert_eq!(entry(&ita), Ok(Entry::Foreign));
        mode(&dir.join("shared"), 0o755);
        assert_eq!(entry(&ita), Ok(Entry::Present));
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        // A directory reached through a link, writable by the group, is passed through too.
        std::fs::remove_file(&ita).unwrap();
        symlink(dir.join("shared"), dir.join("mine/via")).unwrap();
        std::fs::remove_file(dir.join("shared/hop")).unwrap();
        std::fs::write(
            dir.join("shared/ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        )
        .unwrap();
        mode(&dir.join("shared/ita.una"), 0o644);
        symlink(dir.join("mine/via/ita.una"), &ita).unwrap();
        assert_eq!(entry(&ita), Ok(Entry::Present));
        mode(&dir.join("shared"), 0o775);
        assert_eq!(entry(&ita), Ok(Entry::Foreign));
        mode(&dir.join("shared"), 0o755);
        // A dangling link into a 0775 directory: foreign; into an owner-only one: present, and
        // refused by its read.
        std::fs::remove_file(&ita).unwrap();
        symlink(dir.join("shared/missing"), &ita).unwrap();
        assert_eq!(entry(&ita), Ok(Entry::Present));
        assert!(enclosing(&loose).is_err());
        mode(&dir.join("shared"), 0o775);
        assert_eq!(entry(&ita), Ok(Entry::Foreign));
        assert!(is_foreign(&enclosing(&loose)));
        mode(&dir.join("shared"), 0o755);
        // A loop is refused, never followed forever.
        std::fs::remove_file(&ita).unwrap();
        symlink(dir.join("mine/b"), dir.join("mine/a")).unwrap();
        symlink(dir.join("mine/a"), dir.join("mine/b")).unwrap();
        symlink(dir.join("mine/a"), &ita).unwrap();
        let error = entry(&ita);
        assert!(error.is_err(), "{error:?}");
        assert!(enclosing(&loose).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A resolution longer than this walk can join (macOS's 1,024 bytes), reached through
    /// relative links that the kernel follows component by component, is never taken for a
    /// manifest (review 2 of #2446, M2): `pkg/ita.una -> ../mine/D/D/D/D/hop -> D/D/shared/
    /// ita.una`, with names of 200 characters and `shared` of mode 0775, holds an edition-0.4
    /// manifest the kernel reads; the search refuses it, or on a platform whose paths are
    /// longer finds it foreign, and never gives its edition.
    #[cfg(unix)]
    #[test]
    fn a_manifest_link_past_the_path_length_is_never_trusted() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let mode = |path: &Path, mode: u32| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        let dir = owner_only_fixture("long");
        // Removes the fixture when the test ends, also when an assertion fails (#2454).
        let guard = Removed(dir.clone());
        let d = "d".repeat(200);
        std::fs::create_dir_all(dir.join("pkg/src")).unwrap();
        std::fs::create_dir_all(dir.join(format!("mine/{d}/{d}/{d}"))).unwrap();
        // The deep part is made at a short path, `t` (the fourth `D`), then moved into place,
        // since a path this long cannot be named whole.
        let shared = dir.join(format!("t/{d}/{d}/shared"));
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(
            shared.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        )
        .unwrap();
        mode(&shared.join("ita.una"), 0o644);
        mode(&shared, 0o775);
        symlink(format!("{d}/{d}/shared/ita.una"), dir.join("t/hop")).unwrap();
        let deep = dir.join(format!("mine/{d}/{d}/{d}/{d}"));
        std::fs::rename(dir.join("t"), &deep).unwrap();
        let ita = dir.join("pkg/ita.una");
        symlink(format!("../mine/{d}/{d}/{d}/{d}/hop"), &ita).unwrap();
        let loose = dir.join("pkg/src/x.una");
        std::fs::write(&loose, "module x\n").unwrap();
        assert!(
            std::fs::read_to_string(&ita).is_ok_and(|t| t.contains("edition 0.4")),
            "the kernel does not reach the manifest"
        );
        let found = entry(&ita);
        assert!(
            matches!(found, Err(_) | Ok(Entry::Foreign)),
            "a manifest in a 0775 directory, past the path length, was trusted: {found:?}"
        );
        // Refused either way, never an edition, the default one included (#2420).
        let edition = enclosing(&loose);
        assert!(
            edition.is_err(),
            "a manifest in a 0775 directory gave an edition: {edition:?}"
        );
        drop(guard);
        assert!(
            !dir.exists(),
            "the fixture {} was not removed",
            dir.display()
        );
    }

    /// Removes the fixture it holds when dropped, also when a test fails (#2454). The removal
    /// works relative to open directories, so a tree past the path length, which a tool that
    /// names whole paths cannot remove, goes too.
    struct Removed(PathBuf);

    impl Drop for Removed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The guard of #2454 removes a fixture whose deep part lies past the path length when its
    /// test panics: the panic of a failed assertion, caught here, leaves nothing behind.
    #[cfg(unix)]
    #[test]
    fn a_long_path_fixture_is_removed_when_its_test_fails() {
        let dir = owner_only_fixture("long-guard");
        let d = "d".repeat(200);
        let deep = dir.join(format!("{d}/{d}/{d}/{d}"));
        let caught = std::panic::catch_unwind(|| {
            let _guard = Removed(dir.clone());
            std::fs::create_dir_all(dir.join(format!("{d}/{d}/{d}"))).unwrap();
            std::fs::create_dir_all(dir.join(format!("t/{d}/{d}"))).unwrap();
            std::fs::rename(dir.join("t"), &deep).unwrap();
            assert!(deep.join(&d).join(&d).exists());
            panic!("an assertion that fails, as this test intends");
        });
        assert!(caught.is_err());
        assert!(!dir.exists(), "the fixture {} was left", dir.display());
    }

    /// The user that owns a file this process makes in `dir`: its effective user, read with no
    /// call of the system's user database.
    #[cfg(unix)]
    fn own_uid(dir: &Path) -> u32 {
        use std::os::unix::fs::MetadataExt;
        let probe = dir.join(".uid-probe");
        std::fs::write(&probe, b"").unwrap();
        let uid = std::fs::metadata(&probe).unwrap().uid();
        std::fs::remove_file(&probe).unwrap();
        uid
    }

    /// A package whose directories and manifest another user owns gives its edition (#2427,
    /// #2429): the search reads no owner, so a checkout mounted in a container under another
    /// uid keeps its edition. Only a privileged user can give a file to another user, so the
    /// package is made and handed to uid 65534 (`nobody`), and an owner check of the
    /// directories or of the manifest, such as the rule of #2416 that trusted only this user
    /// and root, fails it. It needs root, so it is ignored and runs only with `--ignored` as
    /// root; run so as another user, it fails, never passes with nothing checked. No leg runs
    /// it today: as an ordinary user, the macOS test
    /// `on_macos_the_search_trusts_a_directory_and_a_manifest_of_another_user` is the case, on a
    /// disk image whose entries another user owns.
    #[cfg(unix)]
    #[test]
    #[ignore = "needs root: run with --ignored as root"]
    fn as_root_a_package_of_another_user_gives_its_edition() {
        use std::os::unix::fs::MetadataExt;
        let dir = owner_only_fixture("other-user");
        let _guard = Removed(dir.clone());
        assert_eq!(
            own_uid(&dir),
            0,
            "only root can make a package that another user owns: run this test as root"
        );
        let pkg = dir.join("pkg");
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        manifest_at(
            &pkg.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        let loose = pkg.join("src/x.una");
        std::fs::write(&loose, "module x\n").unwrap();
        for at in [&pkg, &pkg.join("src"), &pkg.join("ita.una"), &loose] {
            std::os::unix::fs::chown(at, Some(65534), Some(65534)).unwrap();
            assert_eq!(
                std::fs::metadata(at).unwrap().uid(),
                65534,
                "{}",
                at.display()
            );
        }
        assert_eq!(entry(&pkg.join("ita.una")), Ok(Entry::Present));
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
    }

    /// The search trusts a directory and a manifest of another user (#2427, #2429), on a disk
    /// image whose every entry another user owns (`crate::tests::other_user_image`, kept out of
    /// this file, which starts no program, `tests/ita.rs` rule 31):
    /// - a file of that user, in a directory of that user, taken as a manifest, and a link of
    ///   this user to it, are [`Entry::Present`], so an owner check of a manifest, in
    ///   [`listed_entry`] or where a link's resolution ends in [`resolves_in_trust`], fails the
    ///   test;
    /// - the same file taken as a loose file: the search looks for a manifest in its directory
    ///   and in every one above it, up to the root, and finds none, so an owner check of the
    ///   directories searched stops at the first and fails it;
    /// - a package of that user gives its loose file the edition its manifest names.
    ///
    /// The image needs `hdiutil`, which macOS has: the macOS legs run it, the Linux legs do not
    /// build it, and [`as_root_a_package_of_another_user_gives_its_edition`] is the case as root.
    #[cfg(target_os = "macos")]
    #[test]
    fn on_macos_the_search_trusts_a_directory_and_a_manifest_of_another_user() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = owner_only_fixture("other-dir");
        let _guard = Removed(dir.clone());
        let me = own_uid(&dir);
        let stage = dir.join("stage");
        std::fs::create_dir_all(stage.join("theirs")).unwrap();
        std::fs::create_dir_all(stage.join("pkg/src")).unwrap();
        manifest_at(&stage.join("theirs/clients.plist"), "not a manifest\n");
        manifest_at(
            &stage.join("pkg/ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        manifest_at(&stage.join("pkg/src/x.una"), "module x\n");
        for at in ["", "theirs", "pkg", "pkg/src"] {
            std::fs::set_permissions(stage.join(at), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        let (mnt, _detached) = crate::tests::other_user_image::mount(&dir);
        let theirs = mnt.join("theirs");
        let file = theirs.join("clients.plist");
        let pkg = mnt.join("pkg");
        let loose = pkg.join("src/x.una");
        for at in [
            &mnt,
            &theirs,
            &file,
            &pkg,
            &pkg.join("src"),
            &pkg.join("ita.una"),
            &loose,
        ] {
            let meta = std::fs::symlink_metadata(at).unwrap();
            assert!(
                meta.uid() == 65534 && meta.uid() != me && meta.mode() & 0o022 == 0,
                "the fixture {} (uid {}, mode {:o}) is not another user's, writable by its owner \
                 only",
                at.display(),
                meta.uid(),
                meta.mode() & 0o7777
            );
        }
        assert!(std::fs::symlink_metadata(&file).unwrap().is_file());
        assert!(std::fs::symlink_metadata(&theirs).unwrap().is_dir());
        for at in theirs.ancestors().skip(1) {
            let meta = std::fs::symlink_metadata(at).unwrap();
            assert_eq!(
                meta.mode() & 0o022,
                0,
                "{} can be written by others",
                at.display()
            );
        }
        // The file, taken as a manifest, is trusted whoever owns it.
        assert_eq!(entry(&file), Ok(Entry::Present));
        // A link to it, in a directory of this user, is too: the link's resolution ends at a
        // file of another user, so an owner check where it ends ([`resolves_in_trust`]) fails
        // here (review 2 of #2533, L1).
        let link = dir.join("link-to-theirs.una");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(entry(&link), Ok(Entry::Present), "{}", link.display());
        // The directory, and every one above it, is searched.
        let _unhooked = Unhooked;
        let searched_dirs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = std::rc::Rc::clone(&searched_dirs);
        walk_hook::set(move |step| {
            if let walk_hook::Step::Searched(at) = step {
                record.borrow_mut().push(at.to_path_buf());
            }
        });
        let found = enclosing(&file);
        walk_hook::clear();
        assert_eq!(found.unwrap(), None, "{}", file.display());
        let wanted: Vec<PathBuf> = theirs.ancestors().map(Path::to_path_buf).collect();
        assert_eq!(
            *searched_dirs.borrow(),
            wanted,
            "the search did not look into {} and every directory above it",
            theirs.display()
        );
        // A package of another user gives its edition.
        assert_eq!(entry(&pkg.join("ita.una")), Ok(Entry::Present));
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
    }

    /// The race fixture of #2449: `shared` (0775, where the search stops), `shared/mine`
    /// (0755) holding the loose file `x.una`, and `shared/fake` (0755), which a member of the
    /// group made. Returns the fixture, `mine`, `fake` and the loose file.
    #[cfg(unix)]
    fn race_fixture(name: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = owner_only_fixture(name);
        let shared = dir.join("shared");
        let mine = shared.join("mine");
        let fake = shared.join("fake");
        for at in [&mine, &fake] {
            std::fs::create_dir_all(at).unwrap();
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o775)).unwrap();
        let loose = mine.join("x.una");
        std::fs::write(&loose, "module x\n").unwrap();
        (dir, mine, fake, loose)
    }

    /// Writes a manifest of mode 0644 at `path`.
    #[cfg(unix)]
    pub(crate) fn manifest_at(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    /// Exchanges the directories `a` and `b` by three renames, as a member of the group that
    /// writes their parent could.
    fn swap(a: &Path, b: &Path) {
        let aside = a.with_extension("aside");
        std::fs::rename(a, &aside).unwrap();
        std::fs::rename(b, a).unwrap();
        std::fs::rename(&aside, b).unwrap();
    }

    /// Clears the walk hook of this thread when dropped, also when a test fails.
    struct Unhooked;

    impl Drop for Unhooked {
        fn drop(&mut self) {
            walk_hook::clear();
        }
    }

    /// Whether `result` is the refusal of a manifest that is [`Entry::Foreign`], naming the
    /// manifest (#2420).
    fn is_foreign(result: &Result<Option<Edition>, LoadError>) -> bool {
        matches!(
            result,
            Err(LoadError::Unreadable { path, reason })
                if reason.contains("its group or all users can write")
                    && reason.contains("the default edition is not assumed")
                    && path.file_name().is_some_and(|name| name == "ita.una" || name == "una.toml")
        )
    }

    /// Whether `result` is the refusal of a search whose tree changed (#2449).
    fn changed(result: &Result<Option<Edition>, LoadError>) -> bool {
        matches!(result, Err(LoadError::Unreadable { reason, .. }) if reason.contains("changed while the search"))
    }

    /// [`enclosing_edition`] of the loose file `path`, with the identity of the file as it is
    /// now, as [`load`] passes the one `discover` read.
    fn enclosing(path: &Path) -> Result<Option<Edition>, LoadError> {
        let read = std::fs::metadata(path)
            .ok()
            .and_then(|meta| entry_id(&meta));
        enclosing_edition(path, read, None)
    }

    /// The directory of the loose file swapped after its bytes were read and before the first
    /// pass, and left so, is an error (review 1 of #2503, L1): the first pass would otherwise
    /// pin the group member's directory, whose manifest says edition 0.4, as the file's own,
    /// and every later check would hold. Both with no `x.una` in the swapped-in directory and
    /// with one of its own. Through [`load`] too, whose read of the file gives the identity.
    #[cfg(unix)]
    #[test]
    fn the_file_directory_swapped_before_the_first_pass_is_an_error() {
        let (dir, mine, fake, loose) = race_fixture("race-gap");
        manifest_at(
            &fake.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        let read = entry_id(&std::fs::metadata(&loose).unwrap());
        assert!(read.is_some());
        for planted in [false, true] {
            if planted {
                std::fs::write(fake.join("x.una"), "module x\n").unwrap();
            }
            let _unhooked = Unhooked;
            let (a, b) = (mine.clone(), fake.clone());
            walk_hook::set(move |step| {
                if *step == walk_hook::Step::Started {
                    swap(&a, &b);
                }
            });
            let result = enclosing_edition(&loose, read, None);
            assert!(changed(&result), "planted {planted}: {result:?}");
            walk_hook::clear();
            swap(&mine, &fake);
            assert_eq!(enclosing(&loose).unwrap(), None, "planted {planted}");
        }
        // The same through `load`, which reads the file and passes its identity.
        let _unhooked = Unhooked;
        let (a, b) = (mine.clone(), fake.clone());
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Started {
                swap(&a, &b);
            }
        });
        let loaded = load(&loose);
        assert!(
            matches!(&loaded, Err(LoadError::Unreadable { reason, .. }) if reason.contains("changed while the search")),
            "{:?}",
            loaded.as_ref().map(|package| package.enclosing_edition)
        );
        walk_hook::clear();
        swap(&mine, &fake);
        assert_eq!(load(&loose).unwrap().enclosing_edition, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory swapped in between the listing of its manifest and the read, and swapped
    /// back after the read, is an error (review 1 of #2503, L2): the real `mine` holds its own
    /// manifest (`ita.una` of edition 0.4, `una.toml` of 0.3), so every directory and every listed entry is the same again
    /// after the swap back, and only the identity of the file read, from its descriptor, shows
    /// that the bytes read were the group member's (an edition one higher). For `ita.una` and
    /// `una.toml`.
    #[cfg(unix)]
    #[test]
    fn a_manifest_swapped_between_its_listing_and_its_read_is_an_error() {
        let (dir, mine, fake, loose) = race_fixture("race-listed");
        for (name, real, planted, edition) in [
            (
                "ita.una",
                "ita a\n  version 0.1.0\n  edition 0.4\n",
                "ita a\n  version 0.1.0\n  edition 0.5\n",
                Edition::V0_4,
            ),
            (
                "una.toml",
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.2\"\n",
                Edition::V0_3,
            ),
        ] {
            for at in [&mine, &fake] {
                let _ = std::fs::remove_file(at.join("ita.una"));
            }
            manifest_at(&mine.join(name), real);
            manifest_at(&fake.join(name), planted);
            assert_eq!(enclosing(&loose).unwrap(), Some(edition), "{name}");
            let _unhooked = Unhooked;
            let (a, b, manifest) = (mine.clone(), fake.clone(), mine.join(name));
            walk_hook::set(move |step| {
                if *step == walk_hook::Step::Listed(&manifest)
                    || *step == walk_hook::Step::Read(&manifest)
                {
                    swap(&a, &b);
                }
            });
            let result = enclosing(&loose);
            assert!(changed(&result), "{name}: {result:?}");
            walk_hook::clear();
            assert_eq!(enclosing(&loose).unwrap(), Some(edition), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory below one that others can write, swapped for another after the first pass
    /// and left so, is an error, never the other directory's edition (#2449): `shared/mine`
    /// becomes the group member's `shared/fake`, whose `ita.una` says edition 0.4. The control,
    /// with no swap, has no manifest and the default edition.
    #[cfg(unix)]
    #[test]
    fn a_directory_swapped_during_the_search_is_an_error() {
        let (dir, mine, fake, loose) = race_fixture("race-left");
        manifest_at(
            &fake.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        assert_eq!(enclosing(&loose).unwrap(), None);
        let _unhooked = Unhooked;
        let (a, b) = (mine.clone(), fake.clone());
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Pinned {
                swap(&a, &b);
            }
        });
        let result = enclosing(&loose);
        assert!(changed(&result), "{result:?}");
        walk_hook::clear();
        swap(&mine, &fake);
        assert_eq!(enclosing(&loose).unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory swapped in after the first pass and swapped back once its manifest is read,
    /// so that every directory has its first identity again, is still an error (#2449): the path
    /// read no longer names the file whose bytes were read. The same for `una.toml`.
    #[cfg(unix)]
    #[test]
    fn a_directory_swapped_back_after_its_manifest_is_read_is_an_error() {
        let (dir, mine, fake, loose) = race_fixture("race-back");
        for (name, text) in [
            ("ita.una", "ita a\n  version 0.1.0\n  edition 0.4\n"),
            (
                "una.toml",
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
            ),
        ] {
            let _ = std::fs::remove_file(fake.join("ita.una"));
            manifest_at(&fake.join(name), text);
            let _unhooked = Unhooked;
            let (a, b, read) = (mine.clone(), fake.clone(), mine.join(name));
            walk_hook::set(move |step| {
                if *step == walk_hook::Step::Pinned || *step == walk_hook::Step::Read(&read) {
                    swap(&a, &b);
                }
            });
            let result = enclosing(&loose);
            assert!(changed(&result), "{name}: {result:?}");
            walk_hook::clear();
            assert_eq!(enclosing(&loose).unwrap(), None, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other way round: the real directory holds an edition-0.4 manifest, and a directory
    /// with none is swapped in while `mine` is searched, then swapped back, which would give
    /// the default edition 0.1 to a file of edition 0.4 (#2449). It is an error: the manifest
    /// listed as absent is there again.
    #[cfg(unix)]
    #[test]
    fn a_manifest_hidden_while_it_is_searched_is_an_error() {
        let (dir, mine, fake, loose) = race_fixture("race-hide");
        manifest_at(
            &mine.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        let _unhooked = Unhooked;
        let (a, b, searched_dir) = (mine.clone(), fake.clone(), mine.clone());
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Pinned || *step == walk_hook::Step::Searched(&searched_dir)
            {
                swap(&a, &b);
            }
        });
        let result = enclosing(&loose);
        assert!(changed(&result), "{result:?}");
        walk_hook::clear();
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory replaced by a symbolic link to another after the first pass is an error,
    /// and so is one whose mode changes whether it is searched (#2449).
    #[cfg(unix)]
    #[test]
    fn a_directory_turned_into_a_link_or_opened_during_the_search_is_an_error() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (dir, mine, fake, loose) = race_fixture("race-link");
        manifest_at(
            &fake.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        let _unhooked = Unhooked;
        let (a, b) = (mine.clone(), fake.clone());
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Pinned {
                std::fs::rename(&a, a.with_extension("aside")).unwrap();
                symlink(&b, &a).unwrap();
            }
        });
        let result = enclosing(&loose);
        assert!(changed(&result), "{result:?}");
        walk_hook::clear();
        std::fs::remove_file(&mine).unwrap();
        std::fs::rename(mine.with_extension("aside"), &mine).unwrap();
        assert_eq!(enclosing(&loose).unwrap(), None);
        // `mine` made writable by the group after the first pass: the search it rests on no
        // longer holds.
        manifest_at(
            &mine.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        let a = mine.clone();
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Pinned {
                std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o775)).unwrap();
            }
        });
        let result = enclosing(&loose);
        assert!(changed(&result), "{result:?}");
        walk_hook::clear();
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Boundaries of the first pass (#2449): a loose file whose own directory others can write
    /// is not searched at all, with no error, whatever changes in it then; a sibling, which is
    /// not in the chain, renamed while the search runs is no error; and a walk with nothing to
    /// stop it pins every directory up to the root, even with the manifest found below them,
    /// so a mode change or a rename of an ancestor above the package while the search runs is
    /// an error (review 2 of #2503, L5), and with nothing changed it gives the edition found.
    #[cfg(unix)]
    #[test]
    fn the_first_pass_pins_every_directory_up_to_the_stop_or_the_root() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, mine, fake, loose) = race_fixture("race-bounds");
        // The file's own directory writable by the group: the chain is that directory alone.
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o775)).unwrap();
        manifest_at(
            &mine.join("ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        assert_eq!(enclosing(&loose).unwrap(), None);
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A sibling replaced while the search runs changes nothing it rests on.
        let _unhooked = Unhooked;
        let b = fake.clone();
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Pinned {
                std::fs::rename(&b, b.with_extension("gone")).unwrap();
            }
        });
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        walk_hook::clear();
        // No directory that others can write above: the first pass reaches the root.
        let open = dir.join("open/pkg/src");
        std::fs::create_dir_all(&open).unwrap();
        for at in ["open", "open/pkg", "open/pkg/src"] {
            std::fs::set_permissions(dir.join(at), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        manifest_at(
            &dir.join("open/pkg/ita.una"),
            "ita a\n  version 0.1.0\n  edition 0.4\n",
        );
        std::fs::write(open.join("y.una"), "module y\n").unwrap();
        // An ancestor above the package, `open`, made writable by its group, then renamed, while
        // the search runs (after the manifest is read): the edition does not rest on it, but
        // it was pinned, so the search fails closed.
        let manifest = dir.join("open/pkg/ita.una");
        let ancestor = dir.join("open");
        let (at, above) = (manifest.clone(), ancestor.clone());
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Read(&at) {
                std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o775)).unwrap();
            }
        });
        let result = enclosing(&open.join("y.una"));
        assert!(changed(&result), "{result:?}");
        walk_hook::clear();
        std::fs::set_permissions(&ancestor, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (at, above) = (manifest.clone(), ancestor.clone());
        walk_hook::set(move |step| {
            if *step == walk_hook::Step::Read(&at) {
                std::fs::rename(&above, above.with_extension("moved")).unwrap();
            }
        });
        let result = enclosing(&open.join("y.una"));
        assert!(changed(&result), "{result:?}");
        walk_hook::clear();
        std::fs::rename(ancestor.with_extension("moved"), &ancestor).unwrap();
        let steps = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = std::rc::Rc::clone(&steps);
        walk_hook::set(move |step| record.borrow_mut().push(format!("{step:?}")));
        assert_eq!(enclosing(&open.join("y.una")).unwrap(), Some(Edition::V0_4));
        walk_hook::clear();
        let expected = [
            walk_hook::Step::Started,
            walk_hook::Step::Pinned,
            walk_hook::Step::Searched(&open),
            walk_hook::Step::Listed(&manifest),
            walk_hook::Step::Read(&manifest),
        ]
        .map(|step| format!("{step:?}"));
        assert_eq!(steps.borrow().as_slice(), expected);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Whether `result` is the refusal of a manifest with errors (#2535), naming `at` and
    /// holding `listed`.
    fn invalid_manifest(
        result: &Result<Option<Edition>, LoadError>,
        at: &Path,
        listed: &str,
    ) -> bool {
        matches!(
            result,
            Err(LoadError::Unreadable { path, reason })
                if path == at
                    && reason.contains("it is a manifest with errors")
                    && reason.contains("the default edition is not assumed")
                    && reason.contains(listed)
        )
    }

    /// The nearest manifest with errors stops the search (#2535): a valid manifest further up
    /// never gives its edition in its place, an `ita.una` with errors is refused before a valid
    /// `una.toml` beside it, and a refusal lists the first ten errors and counts the others.
    /// Once the nearest manifest is valid, its edition is given.
    #[cfg(unix)]
    #[test]
    fn the_nearest_manifest_with_errors_is_refused_and_never_skipped() {
        let dir = owner_only_fixture("invalid-manifest");
        let inner = dir.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let loose = inner.join("x.una");
        std::fs::write(&loose, "module x\n").unwrap();
        manifest_at(
            &dir.join("ita.una"),
            "ita outer\n  version 0.1.0\n  edition 0.5\n",
        );
        manifest_at(
            &inner.join("una.toml"),
            "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
        );
        manifest_at(&inner.join("ita.una"), "ita inner\n  version 0.1.0\n");
        let result = enclosing(&loose);
        assert!(
            invalid_manifest(
                &result,
                &inner.join("ita.una"),
                "1:1: the head has no `edition` line (U7008)"
            ),
            "{result:?}"
        );
        std::fs::remove_file(inner.join("ita.una")).unwrap();
        manifest_at(&inner.join("una.toml"), "[package\n");
        let result = enclosing(&loose);
        assert!(
            invalid_manifest(&result, &inner.join("una.toml"), "(U7002)"),
            "{result:?}"
        );
        // Twelve unknown head lines: ten listed, two counted.
        std::fs::remove_file(inner.join("una.toml")).unwrap();
        let mut many = "ita inner\n  version 0.1.0\n  edition 0.4\n".to_owned();
        for line in 0..12 {
            many.push_str(&format!("  bogus{line} x\n"));
        }
        manifest_at(&inner.join("ita.una"), &many);
        let result = enclosing(&loose);
        assert!(
            invalid_manifest(&result, &inner.join("ita.una"), "; and 2 more"),
            "{result:?}"
        );
        if let Err(LoadError::Unreadable { reason, .. }) = &result {
            assert_eq!(reason.matches("(U7008)").count(), MAX_LISTED_ERRORS);
        }
        manifest_at(
            &inner.join("ita.una"),
            "ita inner\n  version 0.1.0\n  edition 0.4\n",
        );
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_4));
        std::fs::remove_file(inner.join("ita.una")).unwrap();
        assert_eq!(enclosing(&loose).unwrap(), Some(Edition::V0_5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `una.toml` is read for an enclosing edition as every file of a package is (#2398): a
    /// regular file within its bound is read, a sparse one past 256 MiB is not read at all, and
    /// a directory, which the path check would not catch here, is not read either.
    #[test]
    fn una_toml_is_read_within_its_bound_for_the_edition() {
        let dir = std::env::temp_dir().join(format!("una-cli-toml-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let toml = dir.join("una.toml");
        std::fs::write(&toml, "[package]\nedition = \"0.3\"\n").unwrap();
        assert_eq!(
            read_toml(&toml).ok().map(|(bytes, _)| bytes).as_deref(),
            Some(&b"[package]\nedition = \"0.3\"\n"[..])
        );
        let big = std::fs::File::create(&toml).unwrap();
        big.set_len((256 << 20) + 1).unwrap();
        drop(big);
        assert!(
            read_toml(&toml).is_err(),
            "a una.toml past its bound was read"
        );
        std::fs::remove_file(&toml).unwrap();
        std::fs::create_dir(&toml).unwrap();
        assert!(read_toml(&toml).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fresh package directory with the path dependency `deps/util`, whose module says `say`.
    fn with_dependency(name: &str, say: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("una-cli-package-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("deps/util/src")).unwrap();
        std::fs::write(
            dir.join("ita.una"),
            "ita demo\n  version 0.1.0\n  edition 0.4\n\nneeds\n  util from path \"deps/util\"\n    accept name\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("deps/util/ita.una"),
            "ita util\n  version 0.2.0\n  edition 0.4\n",
        )
        .unwrap();
        std::fs::write(dir.join("deps/util/src/say.una"), say).unwrap();
        std::fs::write(
            dir.join("src/demo.una"),
            "module demo\n\npub one() -> Int = 1\n",
        )
        .unwrap();
        dir
    }

    /// The root and its path dependencies share one bound (#2401): with room for the root and
    /// one dependency, the second is refused at its need, its module never read; and a need
    /// past the 1,000th path dependency is refused without reading its directory.
    #[test]
    fn path_dependencies_share_the_bound_and_are_counted() {
        let dir = with_dependency("shared-bound", "hi");
        let manifest = std::fs::read_to_string(dir.join("ita.una"))
            .unwrap()
            .replace(
                "    accept name\n",
                "    accept name\n  tool from path \"deps/tool\"\n    accept name\n",
            );
        std::fs::write(dir.join("ita.una"), manifest).unwrap();
        std::fs::create_dir_all(dir.join("deps/tool/src")).unwrap();
        std::fs::write(
            dir.join("deps/tool/ita.una"),
            "ita tool\n  version 0.1.0\n  edition 0.4\n",
        )
        .unwrap();
        std::fs::write(dir.join("deps/tool/src/t.una"), [b'-'; 4096]).unwrap();
        let whole = load(&dir).unwrap();
        assert_eq!(whole.dependencies.len(), 2);
        assert!(whole.dependencies.iter().all(|dep| dep.error.is_none()));
        // Room for all but the tool's module.
        let held: u64 = whole
            .dependencies
            .iter()
            .flat_map(|dep| dep.files.iter())
            .map(|file| file.bytes.len() as u64)
            .sum::<u64>()
            + whole
                .modules
                .iter()
                .chain(whole.manifest.iter())
                .map(|id| whole.sources.file(*id).raw_len() as u64)
                .sum::<u64>();
        let package = load_within(&dir, &BTreeMap::new(), None, held - 1, None).unwrap();
        let tool = &package.dependencies[1];
        let error = tool.error.as_deref().unwrap_or_default();
        assert!(error.contains("may hold together"), "{error}");
        assert!(package.dependencies[0].error.is_none());
        let package = load_within(&dir, &BTreeMap::new(), None, held, None).unwrap();
        assert!(package.dependencies.iter().all(|dep| dep.error.is_none()));
        // 1,001 path needs: the last is refused by the count.
        let mut many = "ita demo\n  version 0.1.0\n  edition 0.4\n\nneeds\n".to_owned();
        for at in 0..1_001 {
            many.push_str(&format!(
                "  d{at} from path \"deps/d{at}\"\n    accept name\n"
            ));
        }
        std::fs::write(dir.join("ita.una"), many).unwrap();
        let package = load(&dir).unwrap();
        assert_eq!(package.dependencies.len(), 1_001);
        let last = package.dependencies[1_000]
            .error
            .as_deref()
            .unwrap_or_default();
        assert!(last.contains("at most 1000 path dependencies"), "{last}");
        let first = package.dependencies[0].error.as_deref().unwrap_or_default();
        assert!(!first.contains("at most 1000"), "{first}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The digest of a path dependency is computed from the bytes loaded, never from its files
    /// read again: content B written after content A was loaded, as a swap between the load
    /// and the digest would be, leaves the digest A's, the digest of the code checked; and a
    /// dependency whose bytes were not kept has no digest at all.
    #[test]
    fn the_dependency_digest_is_of_the_bytes_loaded() {
        let a = "module say\n\npub one() -> Int = 1\n";
        let b = "module say\n\npub one() -> Int = 2\n";
        let dir = with_dependency("digest", a);
        let package = load(&dir).unwrap();
        let dependency = &package.dependencies[0];
        let digest_a = dependency_digest(dependency).unwrap();
        std::fs::write(dir.join("deps/util/src/say.una"), b).unwrap();
        assert_eq!(dependency_digest(dependency).unwrap(), digest_a);
        let reloaded = load(&dir).unwrap();
        let digest_b = dependency_digest(&reloaded.dependencies[0]).unwrap();
        assert_ne!(digest_a, digest_b);
        // The same as the digest of the bytes the module was checked from.
        let mut files = vec![
            una_project::content::File {
                path: "ita.una".to_owned(),
                bytes: b"ita util\n  version 0.2.0\n  edition 0.4\n".to_vec(),
            },
            una_project::content::File {
                path: "src/say.una".to_owned(),
                bytes: a.as_bytes().to_vec(),
            },
        ];
        assert_eq!(
            una_project::content::digest_of(&mut files).unwrap(),
            digest_a
        );
        let unkept = Dependency {
            need: dependency.need,
            dir: dependency.dir.clone(),
            manifest: dependency.manifest,
            modules: dependency.modules.clone(),
            error: None,
            files: Vec::new(),
            registry: None,
        };
        assert!(dependency_digest(&unkept).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
