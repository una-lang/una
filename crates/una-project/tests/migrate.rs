//! `una migrate`'s texts (ADR 0122 rules 63 and 64): every row of the mapping, names with
//! `-`, comments carried and left, and refusals.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use pretty_assertions::assert_eq;
use una_project::Edition;
use una_project::ita::{parse_ita_lock, parse_ita_manifest};
use una_project::migrate::{Migration, Refusal, Settings, grant_line, text};
use una_syntax::SourceFile;

/// `una migrate` of `una.toml` written as `toml`.
fn migrate(toml: &str, lock: Option<&str>, name: Option<&str>) -> Result<Migration, Refusal> {
    migrate_bytes(toml.as_bytes(), lock, name)
}

/// `una migrate` of `una.toml` holding `bytes`, decoded once as a file read from disk.
fn migrate_bytes(
    bytes: &[u8],
    lock: Option<&str>,
    name: Option<&str>,
) -> Result<Migration, Refusal> {
    migrate_files(bytes, lock.map(str::as_bytes), name)
}

/// `una migrate` of `una.toml` and `verification.lock` holding these bytes, each decoded once
/// as a file read from disk.
fn migrate_files(
    toml: &[u8],
    lock: Option<&[u8]>,
    name: Option<&str>,
) -> Result<Migration, Refusal> {
    let lock = lock.map(|bytes| SourceFile::new("verification.lock", bytes));
    una_project::migrate::migrate(&SourceFile::new("una.toml", toml), lock.as_ref(), name)
}

const LOCK: &str = "encoding_version = \"una-smt-1\"\nsolver = \"z3\"\nsolver_version = \"5.1.0\"\nlogic = \"QF_UFLIA\"\nstep_budget = 7\nrandom_seed = 3\n";

#[test]
fn every_row_of_the_mapping() {
    let toml = r#"# The events package.
[package]
name = "events-example"
version = "0.1.0"
# The edition before migration.
edition = "0.3"
profile = "systems"

[labels]
categories = ["PII", "Location"]

[trusted]
modules = ["events.keys"]

[escape_budget]
checked_per_module = 1  # one checked escape

[boundaries]
"gallery.thumbnailer" = ["Files[read]"]
"webhooks.template" = []

[contracts]
"pricing.update.update_prices" = ["@catalog: Catalog[price, set_price where not dry_run]"]

[run]
entry = "events.main"
max_memory = 256
grants = ["console", "files:data/:read,write", "keys:keys.toml", "http:https://api.example.com:8443:get,post", "http:https://other.example"]
"#;
    let migration = migrate(toml, Some(LOCK), None).unwrap();
    assert_eq!(
        migration.manifest,
        r#"-- The events package.
ita events_example
  version 0.1.0
  -- The edition before migration.
  edition 0.4
  profile systems

labels
  PII
  Location

trusted
  events.keys

escapes
  checked per module 1

boundaries
  gallery.thumbnailer
    may Files[read]
  webhooks.template

contracts
  pricing.update.update_prices
    @catalog: Catalog[price, set_price where not dry_run]

run
  entry events.main
  max_memory 256
  grants
    console
    files "data/" read, write
    keys "keys.toml"
    http "https://api.example.com:8443" get, post
    http "https://other.example"
"#
    );
    assert_eq!(
        migration.name,
        ("events-example".to_owned(), "events_example".to_owned())
    );
    assert_eq!(migration.edition, Edition::V0_3);
    assert_eq!(
        migration.comments_left,
        [(16, "# one checked escape".to_owned())]
    );
    assert!(!migration.default_lock);
    // The texts read back with no error, and the lock keeps the pin.
    let (manifest, errors) = parse_ita_manifest(&migration.manifest);
    assert_eq!(errors, []);
    assert_eq!(manifest.grants.len(), 5);
    // ADR 0109 rules 2 and 4: the profile and the budget move with the package.
    assert_eq!(manifest.profile, una_project::Profile::Systems);
    assert_eq!(manifest.max_memory, Some(256));
    let (lock, errors) = parse_ita_lock(&migration.lock);
    assert_eq!(errors, []);
    assert_eq!(lock.solver.step_budget, 7);
    assert_eq!(lock.solver.random_seed, 3);
}

#[test]
fn a_package_without_a_lock_gets_the_default_solver() {
    let toml = "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"0.1\"\n";
    let migration = migrate(toml, None, None).unwrap();
    assert!(migration.default_lock);
    assert_eq!(
        migration.manifest,
        "ita a\n  version 1.0.0\n  edition 0.4\n"
    );
    assert!(migration.lock.contains("  steps 5000000\n"));
}

#[test]
fn edition_0_4_in_una_toml_migrates() {
    let toml = "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"0.4\"\n";
    let migration = migrate(toml, Some(LOCK), None).unwrap();
    assert_eq!(migration.edition, Edition::V0_4);
}

#[test]
fn refusals() {
    let refused = |toml: &str, name: Option<&str>| migrate(toml, Some(LOCK), name).unwrap_err();
    let reasons = refused(
        "[package]\nname = \"9lives\"\nversion = \"1.0.0\"\nedition = \"0.1\"\n",
        None,
    );
    assert!(reasons[0].contains("--name"), "{reasons:?}");
    assert!(
        migrate(
            "[package]\nname = \"9lives\"\nversion = \"1.0.0\"\nedition = \"0.1\"\n",
            Some(LOCK),
            Some("lives")
        )
        .is_ok()
    );
    let reasons = refused(
        "[package]\nname = \"a\"\nversion = \"1.0\"\nedition = \"0.1\"\n",
        None,
    );
    assert!(reasons[0].contains("full version"), "{reasons:?}");
    let reasons = refused("[package]\nname = \"a\"\n", None);
    assert!(reasons.iter().any(|r| r.contains("U7002")), "{reasons:?}");
    let reasons = migrate(
        "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"0.1\"\n",
        Some("solver = \"cvc5\"\n"),
        None,
    )
    .unwrap_err();
    assert!(
        reasons.iter().any(|r| r.starts_with("verification.lock")),
        "{reasons:?}"
    );
}

#[test]
fn grants_and_texts() {
    assert_eq!(grant_line("console"), "console");
    assert_eq!(grant_line("files:a:b/c:read"), "files \"a:b/c\" read");
    assert_eq!(grant_line("http:http://h:80"), "http \"http://h:80\"");
    assert_eq!(
        text("a\"b\\c{d}\u{202e}"),
        "\"a\\\"b\\\\c\\{d\\}\\u{202E}\""
    );
}

/// The settings `una.toml` states, and those of the `ita.una` that `una migrate` writes from it,
/// read back by `ita.una`'s reader: equal, compared as loaded, not as text (#2627).
fn round_trip(toml: &str) -> String {
    let (before, errors) = una_project::parse_manifest(toml);
    assert_eq!(errors, [], "{toml}");
    let migration = migrate(toml, Some(LOCK), None).unwrap();
    let (after, errors) = parse_ita_manifest(&migration.manifest);
    assert_eq!(errors, [], "{}", migration.manifest);
    assert_eq!(Settings::of(&before), Settings::of(&after), "{toml}");
    assert_eq!(after.edition, before.edition.max(Edition::V0_4));
    migration.manifest
}

const HEAD_0_3: &str = "[package]\nname = \"a\"\nversion = \"1.2.3\"\nedition = \"0.3\"\n";

#[test]
fn every_setting_of_una_toml_reads_back_the_same_after_migration() {
    // One fixture per table, each key written, and the defaults left unwritten.
    for edition in ["0.1", "0.2", "0.3"] {
        round_trip(&format!(
            "[package]\nname = \"a\"\nversion = \"0.0.1\"\nedition = \"{edition}\"\n"
        ));
    }
    round_trip(&format!(
        "{HEAD_0_3}profile = \"systems\"\n\n[run]\nentry = \"a\"\nmax_memory = 64\n"
    ));
    round_trip(&format!("{HEAD_0_3}profile = \"app\"\n"));
    round_trip(&format!(
        "{HEAD_0_3}\n[labels]\ncategories = [\"PII\", \"Location\", \"Secret\"]\n"
    ));
    round_trip(&format!("{HEAD_0_3}\n[labels]\ncategories = []\n"));
    round_trip(&format!(
        "{HEAD_0_3}\n[trusted]\nmodules = [\"a.keys\", \"a.raw.io\"]\n"
    ));
    round_trip(&format!(
        "{HEAD_0_3}\n[boundaries]\n\"a.thumbs\" = [\"Files[read]\", \"Http[get, post]\"]\n\"a.template\" = []\n"
    ));
    round_trip(&format!(
        "{HEAD_0_3}\n[contracts]\n\"a.update\" = [\"@catalog: Catalog[price, set_price where not dry_run]\", \"  @console: Console[print]  \"]\n"
    ));
    round_trip(&format!("{HEAD_0_3}\n[run]\nentry = \"a.main\"\n"));
    round_trip(&format!("{HEAD_0_3}\n[run]\nmax_memory = 4096\n"));
    round_trip(&format!(
        "{HEAD_0_3}\n[run]\ngrants = [\"console\", \"clock\", \"env\", \"keys:k.toml\", \"files:a:b/c:read\", \"files:data/:write\", \"files:d/:read,write\", \"http:https://api.example.com:8443:get,post\", \"http:http://h:80\"]\n"
    ));
    for budget in [1, 7, 1_000_000] {
        round_trip(&format!(
            "{HEAD_0_3}\n[escape_budget]\nchecked_per_module = {budget}\n"
        ));
    }
}

#[test]
fn a_budget_of_0_is_carried_as_written() {
    // #2627: `checked_per_module = 0` forbids `checked`; the migrated file states it, with its
    // comment, instead of leaving it to the default.
    let toml = "[package]\nname = \"store\"\nversion = \"0.2.0\"\nedition = \"0.2\"\n\n# How many uses of `checked` each module may have.\n[escape_budget]\nchecked_per_module = 0\n";
    let migrated = round_trip(toml);
    assert_eq!(
        migrated,
        "ita store\n  version 0.2.0\n  edition 0.4\n\n-- How many uses of `checked` each module may have.\nescapes\n  checked per module 0\n"
    );
    assert_eq!(migrate(toml, Some(LOCK), None).unwrap().comments_left, []);
    // Unwritten, the budget is the default 0 in both files, and no section is written.
    let migrated = round_trip("[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"0.2\"\n");
    assert!(!migrated.contains("escapes"), "{migrated}");
}

#[test]
fn an_empty_grant_list_migrates_to_grants_none() {
    // ADR 0122 amendment of 2026-12-06, item 5: `grants = []` is the final set of `una check`
    // (#925), written `grants none`, with its comment, and read back as the same listed empty
    // set; a `run` section is written for it alone.
    let migrated = round_trip(&format!(
        "{HEAD_0_3}\n[run]\nentry = \"a\"\n# No host capability.\ngrants = []\n"
    ));
    assert!(
        migrated.ends_with("\nrun\n  entry a\n  -- No host capability.\n  grants none\n"),
        "{migrated}"
    );
    let migrated = round_trip(&format!("{HEAD_0_3}\n[run]\ngrants = []\n"));
    assert!(migrated.ends_with("\nrun\n  grants none\n"), "{migrated}");
    let (after, errors) = parse_ita_manifest(&migrated);
    assert_eq!(errors, []);
    assert!(after.grants_listed);
    assert!(after.grants.is_empty());
    let migrated = round_trip(&format!(
        "{HEAD_0_3}\n[run]\nentry = \"a\"\nmax_memory = 64\ngrants = []\n"
    ));
    assert!(
        migrated.ends_with("\nrun\n  entry a\n  max_memory 64\n  grants none\n"),
        "{migrated}"
    );
    // An absent key writes no `grants` line, and no `run` section with nothing else in it.
    let migrated = round_trip(&format!("{HEAD_0_3}\n[run]\nentry = \"a\"\n"));
    assert!(!migrated.contains("grants"), "{migrated}");
    let migrated = round_trip(&format!("{HEAD_0_3}\n[run]\n"));
    assert!(!migrated.contains("run"), "{migrated}");
    let (after, _) = parse_ita_manifest(&migrated);
    assert!(!after.grants_listed);
}

#[test]
fn grants_none_reads_as_an_empty_grant_list_in_una_toml() {
    // ADR 0122 amendment of 2026-12-06, item 3: the reader gives `grants none` the settings
    // `[run] grants = []` has, and tells both from an absent key and from a malformed line.
    let (toml, errors) =
        una_project::parse_manifest(&format!("{HEAD_0_3}\n[run]\nentry = \"a\"\ngrants = []\n"));
    assert_eq!(errors, []);
    let head = "ita a\n  version 1.2.3\n  edition 0.4\n\nrun\n  entry a\n";
    let (ita, errors) = parse_ita_manifest(&format!("{head}  grants none\n"));
    assert_eq!(errors, []);
    assert_eq!(Settings::of(&ita), Settings::of(&toml));
    let (absent, errors) = parse_ita_manifest(head);
    assert_eq!(errors, []);
    assert_eq!(
        Settings::of(&absent).differences(&Settings::of(&toml)),
        ["`[run] grants`"]
    );
    for malformed in [
        "  grants\n",
        "  grants none\n    console\n",
        "  grants none console\n",
        "  grants\n    none\n",
        "  grants None\n",
        "  grants none\n  grants none\n",
    ] {
        let (read, errors) = parse_ita_manifest(&format!("{head}{malformed}"));
        assert!(
            errors.iter().all(|e| e.code == una_diag::Code::U7008) && !errors.is_empty(),
            "{malformed:?}: {errors:?}"
        );
        assert!(!read.grants_listed, "{malformed:?}");
    }
}

#[test]
fn a_setting_that_ita_una_cannot_write_refuses_the_migration() {
    let refused = |toml: &str| migrate(toml, Some(LOCK), None).unwrap_err();
    // A function locked to no clause.
    let reasons = refused(&format!("{HEAD_0_3}\n[contracts]\n\"a.f\" = []\n"));
    assert!(reasons[0].contains("`a.f`"), "{reasons:?}");
    // A line break inside a key or a clause would write lines of its own, such as a `trusted`
    // section: the file read back differs, or does not read, and nothing is written.
    let reasons = refused(&format!(
        "{HEAD_0_3}\n[contracts]\n\"a.f\" = [\"@c: Console[print]\\ntrusted\\n  a.evil\"]\n"
    ));
    assert!(!reasons.is_empty());
    let reasons = refused(&format!(
        "{HEAD_0_3}\n[contracts]\n\"a.f\\ntrusted\\n  a.evil\\ncontracts\\n  a.g\" = [\"@c: Console[print]\"]\n"
    ));
    assert!(!reasons.is_empty());
    // In the order of the sections, such a line reads as a setting: the read-back differs.
    let reasons = refused(&format!(
        "{HEAD_0_3}\n[contracts]\n\"a.f\" = [\"@c: Console[print]\\nrun\\n  grants\\n    files \\\"/\\\" read, write\"]\n"
    ));
    assert_eq!(
        reasons,
        [
            "una.toml: `[contracts]` would not read the same in ita.una, so the migration would change it",
            "una.toml: `[run] grants` would not read the same in ita.una, so the migration would change it"
        ]
    );
}

#[test]
fn settings_name_what_differs() {
    let (one, _) = una_project::parse_manifest(&format!(
        "{HEAD_0_3}\n[escape_budget]\nchecked_per_module = 2\n[run]\ngrants = []\n"
    ));
    let (two, _) = una_project::parse_manifest(HEAD_0_3);
    assert_eq!(
        Settings::of(&one).differences(&Settings::of(&two)),
        ["`[escape_budget] checked_per_module`", "`[run] grants`"]
    );
}

#[test]
fn a_refusal_escapes_the_hidden_characters_of_una_toml() {
    let reasons = migrate(
        &format!("{HEAD_0_3}\n[contracts]\n\"a.f\\u001b[2J\" = []\n"),
        Some(LOCK),
        None,
    )
    .unwrap_err();
    assert!(reasons.iter().all(|r| !r.contains('\u{1b}')), "{reasons:?}");
    assert!(reasons[0].contains("a.f\\u{1b}[2J"), "{reasons:?}");
}

#[test]
fn the_lock_reads_back_as_the_pin_it_was_written_from() {
    // Review 1 of #2634: a `solver_version` with `"` and a line break wrote lines of its own
    // into `ita.lock`. Its texts are now escaped and the lock is read back before anything is
    // written.
    let toml = "[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"0.2\"\n";
    let lock = LOCK.replace(
        "solver_version = \"5.1.0\"",
        "solver_version = \"5.1.0\\\"\\n  steps 1\\n  seed 7\\n\\nx\\n  y \\\"\"",
    );
    let migration = migrate(toml, Some(&lock), None).unwrap();
    let (read, errors) = parse_ita_lock(&migration.lock);
    assert_eq!(errors, [], "{}", migration.lock);
    assert_eq!(
        read.solver.solver_version,
        "5.1.0\"\n  steps 1\n  seed 7\n\nx\n  y \""
    );
    assert_eq!((read.solver.step_budget, read.solver.random_seed), (7, 3));
    // A plain pin is written as before, so the proof cache's key does not change.
    let plain = migrate(toml, Some(LOCK), None).unwrap();
    assert!(
        plain.lock.contains("\n  version \"5.1.0\"\n"),
        "{}",
        plain.lock
    );
}

#[test]
fn only_the_edition_error_itself_is_not_a_refusal() {
    // Review 1 of #2634: a value that quotes the edition error's words is still refused.
    for setting in [
        "profile = \"systems run `una migrate`\"\n",
        "\n[run]\nentry = \"x run `una migrate`\"\n",
        "\n[run]\n\"grants run `una migrate`\" = [\"console\"]\n",
    ] {
        let toml = format!("{HEAD_0_3}{setting}");
        let reasons = migrate(&toml, Some(LOCK), None).unwrap_err();
        assert!(reasons.iter().any(|r| r.contains("U7002")), "{reasons:?}");
    }
    for edition in ["0.5", "0.6"] {
        let toml =
            format!("[package]\nname = \"a\"\nversion = \"1.0.0\"\nedition = \"{edition}\"\n");
        let migration = migrate(&toml, Some(LOCK), None).unwrap();
        // The pin moves under the encoding of the edition (`spec/12 §9`).
        let encoding = if edition == "0.6" {
            "  encoding \"una-smt-2\"\n"
        } else {
            "  encoding \"una-smt-1\"\n"
        };
        assert!(migration.lock.contains(encoding), "{}", migration.lock);
    }
}

#[test]
fn every_refusal_escapes_hidden_characters() {
    // Review 1 of #2634: the reasons of the readers quote `una.toml` and `verification.lock`.
    let reasons = migrate(
        &format!("{HEAD_0_3}\n[run]\ngrants = [\"x\\u001b]0;pwned\\u0007\"]\n"),
        Some("solver = \"z\\u001b[2J\"\n"),
        None,
    )
    .unwrap_err();
    assert!(
        reasons.iter().all(|r| !r.chars().any(char::is_control)),
        "{reasons:?}"
    );
    assert!(
        reasons.iter().any(|r| r.contains("\\u{1b}]0;pwned\\u{7}")),
        "{reasons:?}"
    );
}

/// A comment holding a character the lexer of `ita.una` refuses, such as a direction override,
/// is not carried, whole, and is listed with its line; the migration goes on, its `ita.una`
/// reads back without an error, and a clean comment beside it is still carried (#2636).
#[test]
fn a_comment_ita_una_cannot_hold_is_left_out_and_listed() {
    let toml = "[package]\n# clean above name\n# evil \u{202e}gnp.exe\nname = \"a\"\n# tab\u{2066}isolate\nversion = \"0.1.0\"\nedition = \"0.3\"\n";
    let migration = migrate(toml, Some(LOCK), None).unwrap();
    assert!(
        migration.manifest.contains("-- clean above name\n"),
        "{}",
        migration.manifest
    );
    assert!(
        !migration
            .manifest
            .chars()
            .any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
        "{}",
        migration.manifest
    );
    assert!(
        !migration.manifest.contains("evil"),
        "{}",
        migration.manifest
    );
    assert_eq!(
        migration.comments_left,
        [
            (3, "# evil \u{202e}gnp.exe".to_owned()),
            (5, "# tab\u{2066}isolate".to_owned()),
        ]
    );
    let (_, errors) = parse_ita_manifest(&migration.manifest);
    assert!(errors.is_empty(), "{errors:?}");
}

/// `una.toml` is read as the file on disk (#2737): a byte order mark at its start, or an
/// ill-formed UTF-8 sequence in a comment, in a string value or cut off at the end of the file,
/// is U7002 at it and refuses the migration, which writes nothing. Decoded, the sequence is a
/// U+FFFD that `ita.una` would otherwise hold as a real character: a silent change of the value.
/// A CRLF file is placed on its normalized text, as every project file is (`spec/01 §1`).
#[test]
fn a_una_toml_with_a_byte_order_mark_or_invalid_utf8_refuses_the_migration() {
    let head = HEAD_0_3.as_bytes();
    let cases: [(&str, Vec<u8>, &str); 5] = [
        (
            "bom",
            [b"\xef\xbb\xbf", head].concat(),
            "una.toml:1:1: byte order mark at the start of una.toml (U7002)",
        ),
        (
            "comment",
            [head, b"# \xff\n"].concat(),
            "una.toml:5:3: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
        (
            "string",
            [head, b"\n[run]\nentry = \"a.main\"\ngrants = [\"files:d\xff/:read\"]\n"].concat(),
            "una.toml:8:19: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
        (
            "cut off at the end",
            [head, b"# \xe2\x82"].concat(),
            "una.toml:5:3: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
        (
            "crlf",
            b"[package]\r\nname = \"a\"\r\n# x \xff\r\nversion = \"1.2.3\"\r\nedition = \"0.3\"\r\n".to_vec(),
            "una.toml:3:5: invalid UTF-8 byte sequence in una.toml (U7002)",
        ),
    ];
    for (name, bytes, listed) in cases {
        let reasons = migrate_bytes(&bytes, Some(LOCK), None).unwrap_err();
        assert_eq!(reasons, [listed], "{name}");
    }
    // The controls: the same files without the mark or the sequence migrate.
    assert!(migrate_bytes(head, Some(LOCK), None).is_ok());
    assert!(
        migrate_bytes(
            &HEAD_0_3.replace('\n', "\r\n").into_bytes(),
            Some(LOCK),
            None
        )
        .is_ok()
    );
}

/// What is valid UTF-8 is not an ill-formed sequence (#2737): a literal U+FFFD (`EF BF BD`)
/// and a byte order mark inside a comment past the start of the file, which TOML admits, do
/// not refuse the migration.
#[test]
fn a_literal_replacement_character_or_a_mid_file_mark_in_a_comment_migrates() {
    for (name, comment) in [
        ("U+FFFD", "# \u{fffd} here\n"),
        ("mark", "# \u{feff} here\n"),
    ] {
        let toml = format!("{HEAD_0_3}{comment}");
        let migration = migrate(&toml, Some(LOCK), None);
        assert!(migration.is_ok(), "{name}: {migration:?}");
    }
    // The value the refused file above would have silently become: written as U+FFFD, it is
    // that character, and is carried.
    let toml =
        format!("{HEAD_0_3}\n[run]\nentry = \"a.main\"\ngrants = [\"files:d\u{fffd}/:read\"]\n");
    let migration = migrate(&toml, Some(LOCK), None).unwrap();
    assert!(
        migration.manifest.contains("d\u{fffd}/"),
        "{}",
        migration.manifest
    );
}

/// A comment that `ita.una` cannot hold is left out and listed with its line wherever it is
/// (#2636, #2731 review): before a table header, inside a multi-line array, and in a CRLF file,
/// whose lines are counted as written; the settings around it are carried intact.
#[test]
fn a_dropped_comment_is_listed_before_a_header_in_an_array_and_in_a_crlf_file() {
    let toml = format!(
        "{HEAD_0_3}\n# header \u{202e}x\n[run]\nentry = \"a.main\"\ngrants = [\n  # array \u{202e}y\n  \"console\",\n]\n"
    );
    let migration = migrate(&toml, Some(LOCK), None).unwrap();
    assert_eq!(
        migration.comments_left,
        [
            (6, "# header \u{202e}x".to_owned()),
            (10, "# array \u{202e}y".to_owned()),
        ]
    );
    assert!(
        !migration.manifest.contains('\u{202e}'),
        "{}",
        migration.manifest
    );
    assert!(
        migration.manifest.contains("console"),
        "{}",
        migration.manifest
    );
    let (_, errors) = parse_ita_manifest(&migration.manifest);
    assert_eq!(errors, [], "{}", migration.manifest);

    let crlf = "[package]\r\nname = \"a\"\r\n# clean\r\n# e\u{202e}x\r\nversion = \"1.2.3\"\r\nedition = \"0.3\"\r\n";
    let migration = migrate(crlf, Some(LOCK), None).unwrap();
    assert_eq!(migration.comments_left, [(4, "# e\u{202e}x".to_owned())]);
    assert!(
        migration.manifest.contains("  -- clean\n") && !migration.manifest.contains('\r'),
        "{:?}",
        migration.manifest
    );
}

/// `verification.lock` is read as the file on disk too (#2743): a byte order mark at its start,
/// or an ill-formed UTF-8 sequence in a value, in a comment or cut off at the end of the file,
/// is U7004 at it and refuses the migration, which writes nothing. Decoded, the sequence in
/// `solver_version` is a U+FFFD that `ita.lock` would otherwise pin as the solver's version: a
/// silent change of the value. The same lock without them migrates, and pins the version as
/// written.
#[test]
fn a_verification_lock_with_a_byte_order_mark_or_invalid_utf8_refuses_the_migration() {
    let lock = LOCK.as_bytes();
    // `text` with the byte 0xFF written after the solver's version, inside its string.
    let bad_version = |text: &str| -> Vec<u8> {
        let (before, after) = text.split_once("5.1.0\"").unwrap();
        [before.as_bytes(), b"5.1.0\xff\"", after.as_bytes()].concat()
    };
    let cases: [(&str, Vec<u8>, &str); 5] = [
        (
            "bom",
            [b"\xef\xbb\xbf", lock].concat(),
            "verification.lock:1:1: byte order mark at the start of verification.lock (U7004)",
        ),
        (
            "solver_version",
            bad_version(LOCK),
            "verification.lock:3:24: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
        (
            "comment",
            [lock, b"# \xff\n"].concat(),
            "verification.lock:7:3: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
        (
            "cut off at the end",
            [lock, b"# \xe2\x82"].concat(),
            "verification.lock:7:3: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
        (
            "crlf",
            bad_version(&LOCK.replace('\n', "\r\n")),
            "verification.lock:3:24: invalid UTF-8 byte sequence in verification.lock (U7004)",
        ),
    ];
    for (name, bytes, listed) in cases {
        let reasons = migrate_files(HEAD_0_3.as_bytes(), Some(&bytes), None).unwrap_err();
        assert_eq!(reasons, [listed], "{name}");
    }
    // The control: the same lock without them migrates, its version pinned as written.
    let migration = migrate_files(HEAD_0_3.as_bytes(), Some(lock), None).unwrap();
    assert!(
        migration.lock.contains("\"5.1.0\"") && !migration.lock.contains('\u{fffd}'),
        "{}",
        migration.lock
    );
}
