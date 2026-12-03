//! Diagnostics name the settings of the package's own manifest (#2626): a package of `una.toml`
//! keeps the words of its tables and keys, as `[escape_budget] checked_per_module`, and a
//! package of `ita.una`, editions `0.4` and `0.5`, and a file checked on its own under one, name
//! its sections and lines, as `checked per module` in `escapes` (`spec/30 §2`). Only the words
//! change: each case reports the same code at the same place in both manifest kinds.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;
use una_diag::{Code, Diagnostic, Escape, ManifestKind};

const TOML_LOCK: &str = "encoding_version = \"una-smt-1\"\nsolver = \"z3\"\nsolver_version = \"5.1.0\"\nlogic = \"QF_UFLIA\"\nstep_budget = 5000000\nrandom_seed = 0\n";

/// A manifest kind under test, with the edition its package is written in.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// `una.toml`, edition `0.3`.
    Toml,
    /// `ita.una`, of the edition given.
    Ita(&'static str),
}

/// Every manifest kind under test.
const KINDS: [Kind; 3] = [Kind::Toml, Kind::Ita("0.4"), Kind::Ita("0.5")];

impl Kind {
    fn tag(self) -> String {
        match self {
            Kind::Toml => "toml".to_owned(),
            Kind::Ita(edition) => format!("ita-{}", edition.replace('.', "_")),
        }
    }

    fn manifest(self) -> ManifestKind {
        match self {
            Kind::Toml => ManifestKind::Toml,
            Kind::Ita(_) => ManifestKind::Ita,
        }
    }
}

/// The settings of a package in both manifests: the tables of `una.toml` after `[package]`, and
/// the sections of `ita.una` after its head.
struct Settings<'a> {
    toml: &'a str,
    ita: &'a str,
}

const NO_SETTINGS: Settings<'static> = Settings { toml: "", ita: "" };

/// A fresh package named `name` of manifest kind `kind`, with `settings` and the module files
/// `modules`, each a path under `src/` and its text.
fn package(name: &str, kind: Kind, settings: &Settings<'_>, modules: &[(&str, &str)]) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("manifest_wording")
        .join(format!("{name}-{}", kind.tag()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    match kind {
        Kind::Toml => {
            std::fs::write(
                dir.join("una.toml"),
                format!(
                    "[package]\nname = \"case\"\nversion = \"0.1.0\"\nedition = \"0.3\"\n\n{}",
                    settings.toml
                ),
            )
            .unwrap();
            std::fs::write(dir.join("verification.lock"), TOML_LOCK).unwrap();
        }
        Kind::Ita(edition) => {
            std::fs::write(
                dir.join("ita.una"),
                format!(
                    "ita case\n  version 0.1.0\n  edition {edition}\n\n{}",
                    settings.ita
                ),
            )
            .unwrap();
            std::fs::write(
                dir.join("ita.lock"),
                format!(
                    "-- Written by `una ita`; do not edit.\nlock 1\n\nsolver\n  encoding \"una-smt-1\"\n  name \"z3\"\n  version \"{}\"\n  logic \"QF_UFLIA\"\n  steps 5000000\n  seed 0\n",
                    una_project::DEFAULT_SOLVER_VERSION
                ),
            )
            .unwrap();
        }
    }
    for (path, text) in modules {
        let file = dir.join("src").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    dir
}

/// The diagnostics of checking `path` at `tier`.
fn check(path: &Path, tier: una_cli::Tier) -> Vec<Diagnostic> {
    una_cli::check(path, tier).unwrap().diagnostics
}

/// The only diagnostic with `code`.
fn only(diagnostics: &[Diagnostic], code: Code) -> Diagnostic {
    let found: Vec<&Diagnostic> = diagnostics.iter().filter(|d| d.code == code).collect();
    match found.as_slice() {
        [one] => (*one).clone(),
        _ => panic!("expected one {code:?} in {diagnostics:#?}"),
    }
}

/// The description of each repair, in reporting order.
fn repairs(diagnostic: &Diagnostic) -> Vec<String> {
    diagnostic
        .repairs
        .iter()
        .map(|repair| repair.description.clone())
        .collect()
}

/// The cost of the repair that takes the `checked` escape.
fn checked_cost(diagnostic: &Diagnostic) -> &'static str {
    let escape = diagnostic
        .repairs
        .iter()
        .find_map(|repair| repair.escape.filter(|e| matches!(e, Escape::Checked(_))))
        .unwrap_or_else(|| panic!("no `checked` repair in {diagnostic:#?}"));
    escape.cost()
}

const CHECKED_COST_TOML: &str = "a runtime test replaces the static proof: the program fails at run time where the proof would have rejected it; it counts against [escape_budget] and is listed in the build report";
const CHECKED_COST_ITA: &str = "a runtime test replaces the static proof: the program fails at run time where the proof would have rejected it; it counts against `checked per module` in the `escapes` section of ita.una and is listed in the build report";

fn expected_checked_cost(kind: Kind) -> &'static str {
    match kind.manifest() {
        ManifestKind::Toml => CHECKED_COST_TOML,
        ManifestKind::Ita => CHECKED_COST_ITA,
    }
}

#[test]
fn u7003_names_the_budget_of_the_manifest() {
    let module = "module app\n\npub kind ParseError = Empty | TooLong\n\npub nonempty(raw: Text) -> Text\n  fails ParseError\n=\n  checked(raw, raw.len > 0) else fail Empty\n\npub short(raw: Text) -> Text\n  fails ParseError\n=\n  checked(raw, raw.len < 80) else fail TooLong\n";
    let settings = Settings {
        toml: "[escape_budget]\nchecked_per_module = 1\n",
        ita: "escapes\n  checked per module 1\n",
    };
    for kind in KINDS {
        let dir = package("u7003", kind, &settings, &[("app.una", module)]);
        let diagnostic = only(&check(&dir, una_cli::Tier::Zero), Code::U7003);
        let (message, raise) = match kind.manifest() {
            ManifestKind::Toml => (
                "module `app` uses `checked` 2 times, and `[escape_budget] checked_per_module` allows 1",
                "raise `checked_per_module` in `[escape_budget]` of `una.toml`",
            ),
            ManifestKind::Ita => (
                "module `app` uses `checked` 2 times, and `checked per module` in the `escapes` section allows 1",
                "raise `checked per module` in the `escapes` section of `ita.una`",
            ),
        };
        assert_eq!(diagnostic.message, message, "{kind:?}");
        assert_eq!(repairs(&diagnostic).last().unwrap(), raise, "{kind:?}");
        // The repair is advice: no edit of either manifest.
        assert!(
            diagnostic
                .repairs
                .iter()
                .all(|repair| repair.edit.is_none()),
            "{kind:?}"
        );
    }
}

#[test]
fn u2016_checked_escape_names_the_budget_of_the_manifest() {
    let module = "module app\n\npredicate opaque short(t: Text) -> Bool = t.len < 20\n\npub in_if(raw: Text) -> Int = if short(raw) then 1 else 0\n";
    for kind in KINDS {
        let dir = package("u2016", kind, &NO_SETTINGS, &[("app.una", module)]);
        let diagnostic = only(&check(&dir, una_cli::Tier::Zero), Code::U2016);
        assert_eq!(
            checked_cost(&diagnostic),
            expected_checked_cost(kind),
            "{kind:?}"
        );
    }
}

#[test]
fn u5001_checked_escape_names_the_budget_of_the_manifest() {
    let module =
        "module app\n\npub kind Small = Int where it < 10\n\npub make(x: Int) -> Small = x\n";
    for kind in KINDS {
        let dir = package("u5001", kind, &NO_SETTINGS, &[("app.una", module)]);
        let diagnostic = only(&check(&dir, una_cli::Tier::One), Code::U5001);
        assert_eq!(
            checked_cost(&diagnostic),
            expected_checked_cost(kind),
            "{kind:?}"
        );
    }
}

#[test]
fn u4007_names_the_labels_of_the_manifest() {
    let module = "module app\n\npub keep(x: secret[PII] Int) -> secret[PII] Int = x\n";
    let settings = Settings {
        toml: "[labels]\ncategories = [\"PIN\"]\n",
        ita: "labels\n  PIN\n",
    };
    for kind in KINDS {
        let dir = package("u4007", kind, &settings, &[("app.una", module)]);
        let diagnostics = check(&dir, una_cli::Tier::Zero);
        let first = diagnostics
            .iter()
            .find(|d| d.code == Code::U4007)
            .unwrap_or_else(|| panic!("no U4007 in {diagnostics:#?}"));
        let message = match kind.manifest() {
            ManifestKind::Toml => {
                "label category `PII` is not declared in `[labels] categories` of `una.toml`"
            }
            ManifestKind::Ita => {
                "label category `PII` is not declared in the `labels` section of `ita.una`"
            }
        };
        assert_eq!(first.message, message, "{kind:?}");
    }
}

#[test]
fn a_contract_of_no_public_function_names_the_contracts_of_the_manifest() {
    let module = "module app\n\npub one() -> Int = 1\n";
    let settings = Settings {
        toml: "[contracts]\n\"app.missing\" = [\"@console: Console[print]\"]\n",
        ita: "contracts\n  app.missing\n    @console: Console[print]\n",
    };
    for kind in KINDS {
        let dir = package("contracts", kind, &settings, &[("app.una", module)]);
        let diagnostics = check(&dir, una_cli::Tier::Zero);
        let (code, message) = match kind.manifest() {
            ManifestKind::Toml => (
                Code::U7002,
                "[contracts] locks `app.missing`, which is not a public function of this package",
            ),
            ManifestKind::Ita => (
                Code::U7008,
                "`contracts` locks `app.missing`, which is not a public function of this package",
            ),
        };
        assert_eq!(only(&diagnostics, code).message, message, "{kind:?}");
    }
}

#[test]
fn a_boundary_of_no_module_names_the_boundaries_of_the_manifest() {
    let module = "module app\n\npub one() -> Int = 1\n";
    let settings = Settings {
        toml: "[boundaries]\n\"gallery\" = [\"Files[read]\"]\n",
        ita: "boundaries\n  gallery\n    may Files[read]\n",
    };
    for kind in KINDS {
        let dir = package("boundaries", kind, &settings, &[("app.una", module)]);
        let diagnostics = check(&dir, una_cli::Tier::Zero);
        let (code, message) = match kind.manifest() {
            ManifestKind::Toml => (
                Code::U7002,
                "[boundaries] lists `gallery`, which is not a module of this package",
            ),
            ManifestKind::Ita => (
                Code::U7008,
                "`boundaries` lists `gallery`, which is not a module of this package",
            ),
        };
        assert_eq!(only(&diagnostics, code).message, message, "{kind:?}");
    }
}

/// The module of the lock cases: a capability of the package, and two locked functions.
const LOCKED: &str = "module m\n\npub capability Files\n  op owner(file: Text) -> Text\n  op role(file: Text) -> Text\n\npub refusal(file: Text) -> Text\n  uses @service_files: Files[owner, role]\n=\n  @service_files.owner(file)\n\npub renamed(file: Text) -> Text\n  uses @files: Files[owner]\n=\n  @files.owner(file)\n";

#[test]
fn u3023_names_the_manifest_that_locks_the_header() {
    let settings = Settings {
        toml: "[contracts]\n\"m.refusal\" = [\"@service_files: Files[owner]\"]\n\"m.renamed\" = [\"@service_files: Files[owner]\"]\n",
        ita: "contracts\n  m.refusal\n    @service_files: Files[owner]\n  m.renamed\n    @service_files: Files[owner]\n",
    };
    for kind in KINDS {
        let dir = package("u3023", kind, &settings, &[("m.una", LOCKED)]);
        let diagnostics = check(&dir, una_cli::Tier::Zero);
        let file = kind.manifest().file();
        let mut messages: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.code == Code::U3023)
            .map(|d| d.message.clone())
            .collect();
        messages.sort();
        assert_eq!(
            messages,
            [
                format!(
                    "the header of `refusal` lets `@service_files.role` run, which its lock in `{file}` does not list"
                ),
                format!(
                    "the header of `renamed` has `@files: m.Files`, which its lock in `{file}` does not name"
                ),
            ],
            "{kind:?}"
        );
    }
}

#[test]
fn u3023_of_a_locked_label_names_the_manifest() {
    let module = "module m\n\npub capability Files\n  op owner(file: Text) -> Text\n  op role(file: Text) -> Text\n\npub refusal(file: Text) -> Text\n  uses @service_files: Files[role gives internal[Service], owner]\n=\n  @service_files.owner(file)\n";
    let settings = Settings {
        toml: "[labels]\ncategories = [\"Service\"]\n\n[contracts]\n\"m.refusal\" = [\"@service_files: Files[role gives internal[Service], owner gives internal[Service]]\"]\n",
        ita: "labels\n  Service\n\ncontracts\n  m.refusal\n    @service_files: Files[role gives internal[Service], owner gives internal[Service]]\n",
    };
    for kind in KINDS {
        let dir = package("u3023_label", kind, &settings, &[("m.una", module)]);
        let diagnostic = only(&check(&dir, una_cli::Tier::Zero), Code::U3023);
        assert_eq!(
            diagnostic.message,
            format!(
                "the header of `refusal` reads `@service_files.owner` at `public`, which `{}` locks at `internal[Service]`",
                kind.manifest().file()
            ),
            "{kind:?}"
        );
    }
}

#[test]
fn a_lock_of_an_undeclared_category_names_the_labels_of_the_manifest() {
    let module = "module m\n\npub capability Files\n  op owner(file: Text) -> Text\n\npub refusal(file: Text) -> internal[Service] Text\n  uses @service_files: Files[owner gives internal[Service]]\n=\n  @service_files.owner(file)\n";
    let settings = Settings {
        toml: "[labels]\ncategories = [\"Service\"]\n\n[contracts]\n\"m.refusal\" = [\"@service_files: Files[owner gives internal[Servcie]]\"]\n",
        ita: "labels\n  Service\n\ncontracts\n  m.refusal\n    @service_files: Files[owner gives internal[Servcie]]\n",
    };
    for kind in KINDS {
        let dir = package("lock_category", kind, &settings, &[("m.una", module)]);
        let diagnostics = check(&dir, una_cli::Tier::Zero);
        let (code, message) = match kind.manifest() {
            ManifestKind::Toml => (
                Code::U7002,
                "the lock of `refusal` labels `owner` with the category `Servcie`, which `[labels] categories` of `una.toml` does not declare",
            ),
            ManifestKind::Ita => (
                Code::U7008,
                "the lock of `refusal` labels `owner` with the category `Servcie`, which the `labels` section of `ita.una` does not declare",
            ),
        };
        assert_eq!(only(&diagnostics, code).message, message, "{kind:?}");
    }
}

#[test]
fn a_refuted_locked_condition_names_the_manifest() {
    let module = "module m\n\npub capability Files\n  op owner(file: Text) -> Text\n\npub refusal(file: Text, dry_run: Bool) -> Text\n  uses @service_files: Files[owner]\n=\n  @service_files.owner(file)\n";
    let settings = Settings {
        toml: "[contracts]\n\"m.refusal\" = [\"@service_files: Files[owner where not dry_run]\"]\n",
        ita: "contracts\n  m.refusal\n    @service_files: Files[owner where not dry_run]\n",
    };
    for kind in KINDS {
        let dir = package("locked_condition", kind, &settings, &[("m.una", module)]);
        let diagnostic = only(&check(&dir, una_cli::Tier::One), Code::U3023);
        assert_eq!(
            diagnostic.message,
            format!(
                "the header of `refusal` lets `@service_files.owner` run where `not dry_run` does not hold, which `{}` locks",
                kind.manifest().file()
            ),
            "{kind:?}"
        );
    }
}

#[test]
fn u4004_trust_escape_names_the_trusted_list_of_the_manifest() {
    let module = "module app\n\npub policy reveal\n  from secret Text\n  to Text\n  via shown\n  purpose \"test\"\n  owner team\n\nshown(t: secret Text) -> Text = t\n";
    for kind in KINDS {
        let dir = package("u4004", kind, &NO_SETTINGS, &[("app.una", module)]);
        let diagnostic = only(&check(&dir, una_cli::Tier::Zero), Code::U4004);
        let escape = match kind.manifest() {
            ManifestKind::Toml => {
                "declare `trusted module app` in its header and list `app` under `[trusted] modules` in `una.toml`"
            }
            ManifestKind::Ita => {
                "declare `trusted module app` in its header and list `app` under `trusted` in `ita.una`"
            }
        };
        assert_eq!(repairs(&diagnostic).last().unwrap(), escape, "{kind:?}");
    }
}

/// A file checked on its own takes the words of the manifest that its enclosing package's
/// edition is described by, and those of `una.toml` with none (#1175, #2626).
#[test]
fn a_loose_file_names_the_manifest_of_its_enclosing_edition() {
    let trusted = "trusted module loose\n\npub one() -> Int = 1\n";
    let labeled = "module labeled\n\npub keep(x: secret[PII] Int) -> secret[PII] Int = x\n";
    for kind in KINDS {
        let dir = package("loose", kind, &NO_SETTINGS, &[]);
        std::fs::create_dir_all(dir.join("tools")).unwrap();
        let file = dir.join("tools/loose.una");
        std::fs::write(&file, trusted).unwrap();
        let diagnostic = only(&check(&file, una_cli::Tier::Zero), Code::U7005);
        let message = match kind.manifest() {
            ManifestKind::Toml => {
                "module `loose` is `trusted`, but a file checked on its own has no una.toml to list it in [trusted] modules"
            }
            ManifestKind::Ita => {
                "module `loose` is `trusted`, but a file checked on its own has no ita.una to list it in the `trusted` section"
            }
        };
        assert_eq!(diagnostic.message, message, "{kind:?}");
        let file = dir.join("tools/labeled.una");
        std::fs::write(&file, labeled).unwrap();
        let diagnostics = check(&file, una_cli::Tier::Zero);
        let first = diagnostics
            .iter()
            .find(|d| d.code == Code::U4007)
            .unwrap_or_else(|| panic!("no U4007 in {diagnostics:#?}"));
        let message = match kind.manifest() {
            ManifestKind::Toml => {
                "label category `PII` is not declared in `[labels] categories` of `una.toml`"
            }
            ManifestKind::Ita => {
                "label category `PII` is not declared in the `labels` section of `ita.una`"
            }
        };
        assert_eq!(first.message, message, "{kind:?}");
    }
}

/// Runs `una` with `args`: the exit code, stdout and stderr.
fn una(args: &[&str]) -> (u8, String, String) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let status = una_cli::run(
        args.iter().copied(),
        &mut stdout,
        &mut stderr,
        false,
        &|_| Ok(None),
        una_cli::Heap::unmeasured(),
    );
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

#[test]
fn run_without_an_entry_names_the_manifest() {
    let module = "module app\n\npub one() -> Int = 1\n";
    for kind in KINDS {
        let dir = package("no_entry", kind, &NO_SETTINGS, &[("app.una", module)]);
        let (code, _, stderr) = una(&["una", "run", dir.to_str().unwrap()]);
        let expected = match kind.manifest() {
            ManifestKind::Toml => {
                "error: una.toml has no `[run] entry`; name the module whose `main` runs\n"
            }
            ManifestKind::Ita => {
                "error: ita.una has no `entry` in its `run` section; name the module whose `main` runs\n"
            }
        };
        assert_eq!((code, stderr.as_str()), (2, expected), "{kind:?}");
    }
}
