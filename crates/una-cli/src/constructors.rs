//! The constructors from outside a package that the canonical form orders from edition 0.3
//! (ADR 0020, amendment of 2026-12-04, item 4): those of the prelude and the standard modules
//! of each edition, read from the sources the checker embeds (`una_check::standard_source`),
//! and those of the modules of the mounted dependencies, from the package graph that
//! `una check` loads. `una check`, `una fmt`, `una fix` and the editor build the table the same
//! way, through `check_files`, so the three never disagree.

use std::collections::BTreeSet;

use una_project::Edition;
use una_syntax::ast::File;
use una_syntax::{FileId, Interner, KeywordSet, SourceDb, lex_in, parse};

use crate::package::{self, Package};

/// A module of a mounted dependency: its file, the keyword set of the dependency's edition and
/// the local name the root mounts it under (ADR 0122 rules 48 and 49).
pub(crate) type Mounted = (FileId, KeywordSet, String);

/// The modules of the dependencies that the root of `package` mounts, in the order of its
/// dependencies, each under its mount's local name and edition. A dependency that is not
/// mounted adds none. Linear in the number of modules, times the number of mounts.
pub(crate) fn mounted_modules(package: &Package) -> Vec<Mounted> {
    if package.dependencies.is_empty() {
        return Vec::new();
    }
    let (manifest, _) = package::project(package);
    package
        .dependencies
        .iter()
        .flat_map(|dependency| {
            let src = format!("{}/src/", dependency.dir);
            manifest
                .mounts
                .iter()
                .find(|mount| mount.src == src)
                .into_iter()
                .flat_map(|mount| {
                    dependency
                        .modules
                        .iter()
                        .map(|&id| (id, crate::keyword_set(mount.edition), mount.local.clone()))
                })
        })
        .collect()
}

/// The edition whose keyword set is `keywords`.
fn edition_of(keywords: KeywordSet) -> Edition {
    match keywords {
        KeywordSet::V0_1 => Edition::V0_1,
        KeywordSet::V0_2 => Edition::V0_2,
        KeywordSet::V0_3 => Edition::V0_3,
        KeywordSet::V0_4 => Edition::V0_4,
        KeywordSet::V0_5 => Edition::V0_5,
    }
}

/// A standard module's source parsed with `interner`, or `None` if it does not parse, which a
/// test of the checker rules out.
fn parse_standard(
    path: &str,
    text: &str,
    keywords: KeywordSet,
    interner: &mut Interner,
) -> Option<File> {
    let mut sources = SourceDb::new();
    let id = sources.add(path, text.as_bytes());
    let lexed = lex_in(sources.file(id), id, interner, keywords);
    if !lexed.errors.is_empty() {
        return None;
    }
    let parsed = parse(&lexed, id, interner);
    parsed.errors.is_empty().then_some(parsed.file)
}

/// Adds to `constructors` the standard library of each keyword set in `editions` from edition
/// 0.3, as the checker loads it in that edition (`una_check::standard_source`), and the modules
/// of `mounted`, each parsed in its own edition, unless it is one of `parsed`, whose tree is
/// taken. A module that does not parse adds nothing: `una check` reports it. Linear in the
/// standard text and the mounted modules.
pub(crate) fn add_outside(
    constructors: &mut una_fmt::Constructors,
    editions: &BTreeSet<KeywordSet>,
    sources: &SourceDb,
    mounted: &[Mounted],
    parsed: &[(FileId, &File)],
    interner: &mut Interner,
) {
    for &keywords in editions
        .iter()
        .filter(|&&keywords| keywords >= KeywordSet::V0_3)
    {
        let edition = edition_of(keywords);
        let standard = una_check::standard_source(edition);
        let Some(prelude) = parse_standard(
            "std/prelude.una",
            &standard.prelude,
            standard.keywords,
            interner,
        ) else {
            continue;
        };
        let mut modules = Vec::new();
        modules.extend(parse_standard(
            "std/testing.una",
            &standard.testing,
            standard.keywords,
            interner,
        ));
        // As the checker reads them: the later modules in edition 0.4's keywords or later,
        // `std.collections` in edition 0.2's and `std.limit` in edition 0.4's.
        let later = standard.keywords.max(KeywordSet::V0_4);
        for (path, text) in &standard.later {
            modules.extend(parse_standard(path, text, later, interner));
        }
        for (path, text) in una_check::importable_sources() {
            let importable = !una_check::std_module_names(path, edition).is_empty();
            let loaded = standard.later.iter().any(|(later, _)| *later == path);
            if importable && !loaded {
                let keywords = if path == "std.collections" {
                    KeywordSet::V0_2
                } else {
                    KeywordSet::V0_4
                };
                modules.extend(parse_standard(path, text, keywords, interner));
            }
        }
        // The server's kinds are in scope only through an import from `std.host` (ADR 0123
        // rule 0).
        let hidden: BTreeSet<_> = if edition >= Edition::V0_4 {
            una_check::server_names()
                .iter()
                .map(|name| interner.intern(name))
                .collect()
        } else {
            BTreeSet::new()
        };
        let host = [interner.intern("std"), interner.intern("host")];
        constructors.add_standard(keywords, &prelude, &hidden, &host, &modules);
    }
    let mut own: Vec<(String, Vec<File>)> = Vec::new();
    for (id, keywords, local) in mounted {
        let tree = match parsed.iter().find(|(parsed, _)| parsed == id) {
            Some((_, tree)) => Some((*tree).clone()),
            None => {
                let lexed = lex_in(sources.file(*id), *id, interner, *keywords);
                let tree = parse(&lexed, *id, interner);
                (lexed.errors.is_empty() && tree.errors.is_empty()).then_some(tree.file)
            }
        };
        let Some(tree) = tree else {
            continue;
        };
        match own.iter_mut().find(|(name, _)| name == local) {
            Some((_, files)) => files.push(tree),
            None => own.push((local.clone(), vec![tree])),
        }
    }
    for (local, files) in own {
        let local = interner.intern(&local);
        constructors.add_mounted(local, &files);
    }
}
