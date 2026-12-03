//! `una lsp` (ADR 0063): the language server over the checks of the CLI, so an editor shows
//! what `una check` reports, through the same lock and proof cache.

use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use una_lsp::{Checked, Workspace};

use crate::package::{load_in, load_with};
use crate::{ExitStatus, analyze, check_files, keyword_set, on_large_stack, verification};

/// The CLI's checks and formatter, as the server needs them.
pub(crate) struct CliWorkspace {
    /// How tier 1 runs the solver, with the user's key of the proof cache (ADR 0064).
    pub(crate) solving: verification::Solving,
}

impl Workspace for CliWorkspace {
    fn check_stack_bytes(&self) -> usize {
        una_core::depth::STACK_BYTES
    }

    /// The directory of the manifest above `file`, `ita.una` (editions 0.4 and later) or
    /// `una.toml`, which [`load_in`] reads as `una check` does (ADR 0122 rule 2, #2298), found
    /// by the search that gives a loose file its edition in `una check`, with its rules (ADR
    /// 0063 rule 8, #2536): it stops at a directory that others can write, such as `/tmp`, so a
    /// manifest another user left there makes no package. With no manifest found, the root is
    /// the file itself, checked alone with the default edition, as `una check` checks it. When
    /// the search refuses, as for a manifest with errors (#2535) or one that others can write
    /// (#2420), the root is the file itself too: loading it repeats the refusal, and the
    /// editor checks nothing under any edition, as `una check` of the file checks nothing.
    fn root(&self, file: &Path) -> PathBuf {
        match crate::package::enclosing_root(file) {
            Ok(Some(dir)) => dir,
            Ok(None) | Err(_) => file.to_path_buf(),
        }
    }

    fn check(
        &self,
        root: &Path,
        overlay: &BTreeMap<PathBuf, String>,
        solve: bool,
        cancel: &Arc<AtomicBool>,
    ) -> Checked {
        let Ok(package) = load_in(root, overlay, self.solving.itaoca.as_ref()) else {
            return Checked::default();
        };
        let mut analysis = on_large_stack(|| analyze(&package, None));
        let mut diagnostics = std::mem::take(&mut analysis.diagnostics);
        // Tier 1 runs once tier 0 reports nothing, as in `una check` (`spec/12 §3`).
        let mut verification = None;
        if solve && diagnostics.is_empty() {
            let found = verification::tier_one_cancellable(
                &package,
                &analysis.program,
                &self.solving,
                Some(Arc::clone(cancel)),
            );
            diagnostics.extend(found.diagnostics);
            verification = found.verification;
        }
        let mut checked = Checked {
            diagnostics,
            texts: package.sources.texts(),
            ..Checked::default()
        };
        index(
            &package.sources,
            &analysis,
            verification.as_ref(),
            verification::source_layout(&package),
            &mut checked,
        );
        checked
    }

    fn format(
        &self,
        root: &Path,
        file: &Path,
        overlay: &BTreeMap<PathBuf, String>,
    ) -> Option<String> {
        let package = load_with(root, overlay).ok()?;
        let id = package
            .disk_paths
            .iter()
            .find(|(_, path)| path.as_path() == file)
            .map(|(id, _)| *id)?;
        // A manifest with errors chooses no edition to format in (#2535).
        if !crate::package::manifest_errors(&package).is_empty() {
            return None;
        }
        let (manifest, _) = crate::package::project(&package);
        let mut interner = una_syntax::Interner::new();
        let keywords = keyword_set(manifest.edition);
        check_files(
            &package.sources,
            &crate::with_keywords(&package.modules, keywords),
            &mut interner,
        )
        .into_iter()
        .find(|checked| checked.id == id)
        .and_then(|checked| checked.canonical)
    }
}

/// Serves the language server on the process's stdin and on `stdout`, until the client
/// sends `exit` or closes the input. A frame the server refuses is a U7016 diagnostic on
/// `stderr`, one line of text, or with `json` one `una.diagnostic/1` document a line, since
/// stdout carries the protocol (#2100, #2156, `spec/13 §5`). A session that reported one,
/// whether it dropped the frame and went on or read no further, exits with code 1, as for
/// any diagnostic with a code (ADR 0036); an error of reading the input or of writing the
/// output is returned, exit code 2.
pub(crate) fn serve(
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    json: bool,
    solving: verification::Solving,
) -> std::io::Result<ExitStatus> {
    let input = Box::new(BufReader::new(std::io::stdin()));
    let form = if json {
        una_lsp::LogForm::Json
    } else {
        una_lsp::LogForm::Text
    };
    let ended = una_lsp::serve(input, stdout, stderr, form, CliWorkspace { solving })?;
    Ok(if ended.reported() {
        ExitStatus::Errors
    } else {
        ExitStatus::Success
    })
}

/// What the editor asks about, from a check: definitions, hovers, the outline and the proof
/// counts (ADR 0063 rule 3).
fn index(
    sources: &una_syntax::SourceDb,
    analysis: &crate::Analysis,
    verification: Option<&verification::Verification>,
    layout: una_verify::SourceLayout,
    checked: &mut Checked,
) {
    use una_syntax::ast::DeclKind;

    let location = |span: una_syntax::Span| sources.location(span);
    for (from, to) in analysis
        .references
        .iter()
        .chain(&analysis.index.definitions)
    {
        checked.definitions.push((location(*from), location(*to)));
    }
    // A type's hover is printed when the editor shows it, not here (ADR 0080).
    for (span, ty) in &analysis.index.types {
        let ty = ty.clone();
        checked.hovers.push((
            location(*span),
            una_lsp::HoverText::Lazy(std::sync::Arc::new(move || format!("```una\n{ty}\n```"))),
        ));
    }
    // A module constant's type and value (ADR 0126 rule 11).
    // The text is shared by the constant's references, and copied only when shown (#2316).
    for (span, text) in &analysis.index.constants {
        let text = std::sync::Arc::clone(text);
        checked.hovers.push((
            location(*span),
            una_lsp::HoverText::Lazy(std::sync::Arc::new(move || text.to_string())),
        ));
    }
    // The contract of each function a call or a name refers to, as `una contract` prints it.
    let modules = crate::contract::Modules {
        sources,
        interner: &analysis.interner,
        trees: &analysis.trees,
        mounts: &analysis.mounts,
    };
    let mut contracts: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (span, module, name) in &analysis.index.functions {
        let qualified = format!("{module}.{name}");
        let text = contracts
            .entry(qualified.clone())
            .or_insert_with(|| {
                let (module, decl, function) = modules.function(&qualified)?;
                let header = analysis
                    .headers
                    .iter()
                    .find(|h| h.module == module && h.name == name.as_str());
                let contract =
                    crate::contract::contract(&modules, &module, decl, function, header, layout);
                Some(format!("```una\n{}\n```", contract.lines().join("\n")))
            })
            .clone();
        if let Some(text) = text {
            checked.hovers.push((location(*span), text.into()));
        }
    }
    // Obligations: their status after tier 1, or their kind before it.
    match verification {
        Some(verification) => {
            for (obligation, outcome) in verification.obligations.iter().zip(&verification.outcomes)
            {
                checked.hovers.push((
                    location(obligation.source),
                    format!(
                        "**{}** {}: `{}`",
                        outcome.status.as_str(),
                        obligation.kind.as_str(),
                        obligation.goal
                    )
                    .into(),
                ));
            }
        }
        None => {
            for pending in &analysis.pending {
                checked.hovers.push((
                    pending.location.clone(),
                    format!("{} obligation, proven on save", pending.kind.as_str()).into(),
                ));
            }
        }
    }
    // The outline, and the proof counts of each function after tier 1.
    let mut counts: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    if let Some(verification) = verification {
        for (obligation, outcome) in verification.obligations.iter().zip(&verification.outcomes) {
            let slot = match outcome.status {
                una_diag::ObligationStatus::Proven => 0,
                una_diag::ObligationStatus::Refuted => 1,
                una_diag::ObligationStatus::Unknown => 2,
            };
            if let Some(count) = counts
                .entry(obligation.declaration.clone())
                .or_default()
                .get_mut(slot)
            {
                *count += 1;
            }
        }
    }
    for (_, tree) in &analysis.trees {
        let path = modules.path(tree).unwrap_or_default();
        for decl in &tree.decls {
            let named =
                |ident: &una_syntax::ast::Ident| analysis.interner.resolve(ident.name).to_owned();
            // LSP `SymbolKind`: Class 5, Method 6, Enum 10, Interface 11, Function 12,
            // Constant 14, Object 19, Struct 23, Event 24, TypeParameter 26.
            let (name, selection, kind) = match &decl.kind {
                // A unit of measure (ADR 0104): no LSP kind names it; a type-level name.
                DeclKind::Measure(measure) => (named(&measure.name), measure.name.span, 26),
                // A module constant (ADR 0126 rule 11).
                DeclKind::Const(constant) => (named(&constant.name), constant.name.span, 14),
                DeclKind::Kind(kind) => (named(&kind.name), kind.name.span, 23),
                DeclKind::Predicate(predicate) => (named(&predicate.name), predicate.name.span, 6),
                DeclKind::Function(function) => (named(&function.name), function.name.span, 12),
                DeclKind::Capability(capability) => {
                    (named(&capability.name), capability.name.span, 11)
                }
                DeclKind::Handler(handler) => (named(&handler.name), handler.name.span, 5),
                DeclKind::Policy(policy) => (named(&policy.name), policy.name.span, 19),
                DeclKind::Requirement(requirement) => {
                    (named(&requirement.id), requirement.id.span, 14)
                }
                DeclKind::Example(example) => (
                    sources
                        .file(example.name.span.file)
                        .text()
                        .get(example.name.span.start..example.name.span.end)
                        .unwrap_or("example")
                        .to_owned(),
                    example.name.span,
                    24,
                ),
            };
            if let DeclKind::Function(_) = &decl.kind
                && let Some([proven, refuted, unknown]) = counts.get(&format!("{path}.{name}"))
            {
                checked.lenses.push((
                    location(selection),
                    format!("{proven} proven, {refuted} refuted, {unknown} unknown"),
                ));
            }
            checked.symbols.push(una_lsp::Symbol {
                name,
                kind,
                range: location(decl.span),
                selection: location(selection),
            });
        }
    }
}

// Tests may unwrap freely (compiler/conventions.md §1); the fixtures set Unix modes (#2536).
#[allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]
#[cfg(unix)]
#[cfg(test)]
mod tests {

    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use una_lsp::Workspace;
    use una_project::Edition;

    use super::CliWorkspace;
    use crate::package::{LoadError, load, project};

    /// The edition a check of the file or package at `path` reads its modules in, or the
    /// refusal of its load.
    fn edition_of(path: &Path) -> Result<Edition, LoadError> {
        load(path).map(|package| project(&package).0.edition)
    }

    fn workspace() -> CliWorkspace {
        CliWorkspace {
            solving: crate::verification::Solving::new(std::time::Duration::from_secs(30)),
        }
    }

    /// The editor and `una check` agree on `file` (ADR 0063 rule 8, #2536): the editor's root
    /// is `root`, the package's directory, or the file itself when `root` is `None`; the
    /// editor reads its modules in `expected`, which `una check` of the file gives it too, or
    /// both refuse it alike, with a reason holding the text of `expected`'s error; and the
    /// editor's diagnostics of tier 0 are those of `una check` of its root, none on a refusal.
    fn agree(file: &Path, root: Option<&Path>, expected: Result<Edition, &str>) {
        let workspace = workspace();
        let editor_root = workspace.root(file);
        assert_eq!(editor_root, root.unwrap_or(file), "{}", file.display());
        let editor = edition_of(&editor_root);
        let cli = edition_of(file);
        match expected {
            Ok(edition) => {
                assert_eq!(editor, Ok(edition), "{}", file.display());
                assert_eq!(cli, Ok(edition), "{}", file.display());
            }
            Err(listed) => {
                assert_eq!(editor, cli, "{}", file.display());
                assert!(
                    matches!(&cli, Err(LoadError::Unreadable { reason, .. }) if reason.contains(listed)),
                    "{}: {cli:?}",
                    file.display()
                );
            }
        }
        let checked = workspace.check(
            &editor_root,
            &BTreeMap::new(),
            false,
            &Arc::new(AtomicBool::new(false)),
        );
        match crate::check(&editor_root, crate::Tier::Zero) {
            Ok(cli) => assert_eq!(
                format!("{:?}", checked.diagnostics),
                format!("{:?}", cli.diagnostics),
                "{}",
                file.display()
            ),
            Err(_) => assert!(checked.diagnostics.is_empty(), "{}", file.display()),
        }
    }

    /// A package at `dir` with the manifest `name` holding `text` and the module `src/app.una`,
    /// which it returns; every directory and file of mode 0755 or 0644.
    fn package_at(dir: &Path, name: &str, text: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir.join("src")).unwrap();
        for at in [dir.to_path_buf(), dir.join("src")] {
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        crate::package::manifest_at(&dir.join(name), text);
        let app = dir.join("src/app.una");
        crate::package::manifest_at(&app, "module app\n\npub four() -> Int = 4\n");
        app
    }

    /// A valid package and a loose file: the editor checks the package from its manifest's
    /// directory, in the manifest's edition, which `una check` of a module gives the module
    /// too, and the loose file alone in the default edition, as `una check` does.
    #[test]
    fn the_editor_and_una_check_agree_on_a_package_and_a_loose_file() {
        let dir = crate::package::owner_only_fixture("lsp-root-valid");
        let ita = dir.join("ita");
        let app = package_at(&ita, "ita.una", "ita pkg\n  version 0.1.0\n  edition 0.5\n");
        agree(&app, Some(&ita), Ok(Edition::V0_5));
        let toml = dir.join("toml");
        let app = package_at(
            &toml,
            "una.toml",
            "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n",
        );
        agree(&app, Some(&toml), Ok(Edition::V0_3));
        let loose = dir.join("loose/x.una");
        std::fs::create_dir_all(loose.parent().unwrap()).unwrap();
        crate::package::manifest_at(&loose, "module x\n\npub four() -> Int = 4\n");
        agree(&loose, None, Ok(Edition::V0_1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A manifest in a directory that its group or all users can write, sticky or not, as
    /// another user could leave in `/tmp` (#2536, #2410): `una check` does not take it, and the
    /// editor makes no package of it either, both for a file in that directory and for one in
    /// an owner's directory below it; the file is checked alone in the default edition. Before
    /// #2536 the editor checked the directory as a package of edition 0.5.
    #[test]
    fn the_editor_takes_no_manifest_from_a_directory_others_can_write() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::package::owner_only_fixture("lsp-root-shared");
        for mode in [0o777, 0o1777, 0o775, 0o2775, 0o757] {
            let shared = dir.join(format!("shared-{mode:o}"));
            let app = package_at(
                &shared,
                "ita.una",
                "ita planted\n  version 0.1.0\n  edition 0.5\n",
            );
            let beside = shared.join("x.una");
            crate::package::manifest_at(&beside, "module x\n\npub four() -> Int = 4\n");
            std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(mode)).unwrap();
            agree(&app, None, Ok(Edition::V0_1));
            agree(&beside, None, Ok(Edition::V0_1));
            std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
            // Once only its owner writes it, both take its manifest.
            agree(&app, Some(&shared), Ok(Edition::V0_5));
            agree(&beside, Some(&shared), Ok(Edition::V0_5));
        }
        // A manifest that its group can write, in a directory only its owner writes: both refuse
        // it (#2420).
        let foreign = dir.join("foreign");
        let app = package_at(
            &foreign,
            "ita.una",
            "ita foreign\n  version 0.1.0\n  edition 0.5\n",
        );
        std::fs::set_permissions(
            foreign.join("ita.una"),
            std::fs::Permissions::from_mode(0o664),
        )
        .unwrap();
        agree(&app, None, Err("its group or all users can write"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A document reached through a symbolic link, saved and not yet saved (review 1 of #2615,
    /// M1): the editor searches the directories the link names, as `una check` of the saved
    /// file does. Through a link to a directory of mode 1777 holding a planted package, as
    /// macOS's `/tmp` names `/private/tmp`, an unsaved document is never in that package, and
    /// saved, both check it alone in the default edition. Through a link to a valid package in
    /// a directory only its owner writes, both take the package, whose root the editor names by
    /// the link, as the document's own path does.
    #[test]
    fn the_editor_searches_the_directories_a_link_names_also_before_a_save() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::package::owner_only_fixture("lsp-root-link");
        let shared = dir.join("shared");
        package_at(
            &shared,
            "ita.una",
            "ita planted\n  version 0.1.0\n  edition 0.5\n",
        );
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o1777)).unwrap();
        let tmp = dir.join("tmp");
        std::os::unix::fs::symlink(&shared, &tmp).unwrap();
        let workspace = workspace();
        for unsaved in [tmp.join("scratch.una"), tmp.join("src/scratch.una")] {
            assert_eq!(workspace.root(&unsaved), unsaved, "{}", unsaved.display());
            crate::package::manifest_at(&unsaved, "module scratch\n\npub four() -> Int = 4\n");
            agree(&unsaved, None, Ok(Edition::V0_1));
            std::fs::remove_file(&unsaved).unwrap();
        }
        // An unsaved document whose directory does not exist is refused: it is checked alone,
        // and its load names no package either.
        let nowhere = tmp.join("missing/scratch.una");
        assert_eq!(workspace.root(&nowhere), nowhere);
        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();

        let real = dir.join("real");
        package_at(
            &real,
            "ita.una",
            "ita pkg\n  version 0.1.0\n  edition 0.5\n",
        );
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        for unsaved in [link.join("src/new.una"), link.join("new.una")] {
            assert_eq!(workspace.root(&unsaved), link, "{}", unsaved.display());
        }
        agree(&link.join("src/app.una"), Some(&link), Ok(Edition::V0_5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A broken manifest, `ita.una` with no `edition` line or `una.toml` that is not TOML:
    /// `una check` of a file below it refuses it and assumes no edition (#2535), and the
    /// editor checks nothing below it either, rather than the package in the default edition.
    #[test]
    fn the_editor_and_una_check_refuse_a_broken_manifest_alike() {
        let dir = crate::package::owner_only_fixture("lsp-root-broken");
        let ita = dir.join("ita");
        let app = package_at(&ita, "ita.una", "ita pkg\n  version 0.1.0\n");
        agree(&app, None, Err("the head has no `edition` line (U7008)"));
        let toml = dir.join("toml");
        let app = package_at(&toml, "una.toml", "[package\n");
        agree(&app, None, Err("(U7002)"));
        // A broken manifest is never skipped for a valid one further up.
        crate::package::manifest_at(
            &dir.join("ita.una"),
            "ita outer\n  version 0.1.0\n  edition 0.5\n",
        );
        agree(&app, None, Err("it is a manifest with errors"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
