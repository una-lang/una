//! `una migrate` (ADR 0122 rules 63 and 64): the text of `ita.una` and `ita.lock` for a package
//! of editions `0.1` to `0.4` described by `una.toml` and `verification.lock`.
//!
//! Pure: it reads texts and returns texts, and the command writes them. O(n) in the files'
//! size, and O(c log c) for the c comments it carries.

use std::collections::{BTreeMap, BTreeSet};

use una_diag::Code;

use crate::document::parse;
use crate::ita::{check_package_name, parse_ita_lock, parse_ita_manifest, write_lock};
use crate::lock::{Lock, parse_lock_file};
use crate::manifest::{Edition, Manifest, Profile, parse_manifest_file};
use crate::version::Version;
use una_syntax::SourceFile;
use una_syntax::ita::PkgName;

/// The result of a migration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    /// The text of `ita.una`.
    pub manifest: String,
    /// The text of `ita.lock`.
    pub lock: String,
    /// The package's name in `una.toml`, and in `ita.una` when it changed.
    pub name: (String, String),
    /// The edition `una.toml` named.
    pub edition: Edition,
    /// The comments of `una.toml` that precede no key or table, or that hold a character the
    /// lexer of `ita.una` refuses, as written, by line: listed in the command's output, since
    /// `ita.una` has no place for them (#2636).
    pub comments_left: Vec<(usize, String)>,
    /// Whether `verification.lock` was missing, so the default solver section was written.
    pub default_lock: bool,
}

/// Why a package cannot be migrated: one sentence each.
pub type Refusal = Vec<String>;

/// Migrates `una.toml` (`file`, as read from disk and decoded once) and `verification.lock`
/// (`lock`, when the package has one, read in the same way). `name` replaces the package's name when given. Refused
/// when either file is invalid, when the name is not a package name after `-` becomes `_`, when
/// the version is not a full one, when a setting has no `ita.una` form, or when the `ita.una`
/// written does not read back to the same settings (#2627): a migration never drops, widens or
/// defaults a setting. `una.toml` is read by [`parse_manifest_file`], so a byte order mark at
/// its start or an ill-formed UTF-8 sequence anywhere in it is U7002 and refuses the migration
/// (#2737): decoding replaced the sequence by U+FFFD, which `ita.una` would otherwise hold as a
/// real character, a silent change of the value or the comment it was in. `verification.lock`
/// is read by [`parse_lock_file`], so the same in it is U7004 and refuses the migration
/// (#2743): a U+FFFD in `solver_version` would otherwise be written into `ita.lock`.
pub fn migrate(
    file: &SourceFile,
    lock: Option<&SourceFile>,
    name: Option<&str>,
) -> Result<Migration, Refusal> {
    let toml = file.text();
    let mut refusal = Vec::new();
    let (manifest, errors) = parse_manifest_file(file);
    // Edition 0.4 or later in `una.toml` is the one invalid setting migration exists for. It is
    // told apart by its code, its whole message and its place, the value of `[package] edition`,
    // never by a part of a message, which may quote text of `una.toml` (#2627).
    let edition_error = |e: &&crate::ProjectError| {
        manifest.edition >= Edition::V0_4
            && e.code == Code::U7002
            && Some(&e.range) == edition_value(toml).as_ref()
            && e.message
                == format!(
                    "edition {} is described by ita.una, not una.toml; run `una migrate`",
                    manifest.edition.name()
                )
    };
    for error in errors.iter().filter(|e| !edition_error(e)) {
        let at = file.position(error.range.start);
        refusal.push(format!(
            "una.toml:{}:{}: {} ({})",
            at.line, at.col, error.message, error.code
        ));
    }
    let solver = match lock {
        Some(lock) => {
            let (read, errors) = parse_lock_file(lock);
            for error in &errors {
                let at = lock.position(error.range.start);
                refusal.push(format!(
                    "verification.lock:{}:{}: {} ({})",
                    at.line, at.col, error.message, error.code
                ));
            }
            read
        }
        None => Lock::default(),
    };
    // The pin moves with the package, under the encoding of the edition that ita.una will name.
    let solver = solver.with_encoding(manifest.edition.max(Edition::V0_4));
    let written = manifest
        .name
        .as_ref()
        .map(|n| n.value.clone())
        .unwrap_or_default();
    let target = match name {
        Some(name) => name.to_owned(),
        None => written.replace('-', "_"),
    };
    let parsed = match target.split_once('/') {
        Some((owner, name)) => PkgName {
            owner: Some(owner.to_owned()),
            name: name.to_owned(),
        },
        None => PkgName {
            owner: None,
            name: target.clone(),
        },
    };
    if let Err(message) = check_package_name(&parsed) {
        refusal.push(format!("{message}; give the package a name with `--name`"));
    }
    let version = manifest
        .version
        .as_ref()
        .map(|v| v.value.clone())
        .unwrap_or_default();
    if let Err(message) = Version::parse_full(&version) {
        refusal.push(format!("una.toml: [package] version {message}"));
    }
    // Only a valid `una.toml` is asked what it cannot write: a list whose every entry was
    // refused is not an empty list.
    if refusal.is_empty() {
        inexpressible(&manifest, &mut refusal);
    }
    if !refusal.is_empty() {
        return Err(quoted(refusal));
    }
    let comments = Comments::read(toml);
    let mut out = Writer::default();
    out.comments(&comments.before_table("package"));
    out.comments(&comments.before_key("package", "name"));
    out.line(0, &format!("ita {target}"));
    out.comments_at(1, &comments.before_key("package", "version"));
    out.line(1, &format!("version {version}"));
    out.comments_at(1, &comments.before_key("package", "edition"));
    // Edition 0.4, or the later edition `una.toml` named, which no migration lowers.
    out.line(
        1,
        &format!("edition {}", manifest.edition.max(Edition::V0_4).name()),
    );
    // The profile and the budget move with the package: dropping either would check a
    // `systems` package as `app` or widen its budget (ADR 0109 rules 2 and 4).
    if manifest.profile != Profile::App {
        out.comments_at(1, &comments.before_key("package", "profile"));
        out.line(1, &format!("profile {}", manifest.profile.name()));
    }
    sections(&manifest, budget_written(toml), &comments, &mut out);
    // The file written must read back to the settings it was written from, so a setting that
    // `ita.una` would read otherwise, or not at all, refuses the migration instead of changing
    // the package's guarantees.
    let (read, errors) = parse_ita_manifest(&out.text);
    for error in &errors {
        refusal.push(format!(
            "ita.una: {} ({}), in the file the migration would write",
            // The message may hold text of `una.toml`: its hidden characters are escaped.
            una_diag::text::quoted(&error.message, QUOTED_MESSAGE),
            error.code
        ));
    }
    if errors.is_empty() {
        // The name and the edition change on purpose, to what was written above.
        if read.name.as_ref().map(|n| n.value.as_str()) != Some(target.as_str())
            || read.edition != manifest.edition.max(Edition::V0_4)
        {
            refusal.push(
                "una.toml: `[package] name` or `edition` would not read as written in ita.una"
                    .to_owned(),
            );
        }
        for setting in Settings::of(&manifest).differences(&Settings::of(&read)) {
            refusal.push(format!(
                "una.toml: {setting} would not read the same in ita.una, so the migration would change it"
            ));
        }
    }
    if !refusal.is_empty() {
        return Err(quoted(refusal));
    }
    // The lock too reads back to the pin it was written from, every field of it.
    let lock_text = write_lock(&solver);
    let (read_lock, errors) = parse_ita_lock(&lock_text);
    for error in &errors {
        refusal.push(format!(
            "ita.lock: {} ({}), in the file the migration would write",
            error.message, error.code
        ));
    }
    if errors.is_empty() && read_lock.solver != solver {
        refusal.push(
            "verification.lock: the solver pin would not read the same in ita.lock, so the migration would change it"
                .to_owned(),
        );
    }
    if !refusal.is_empty() {
        return Err(quoted(refusal));
    }
    Ok(Migration {
        manifest: out.text,
        lock: lock_text,
        name: (written, target),
        edition: manifest.edition,
        comments_left: comments.left(&out.used),
        default_lock: lock.is_none(),
    })
}

/// Each reason as a message may quote it: the text of `una.toml` and `verification.lock` that
/// a reason holds has its hidden characters escaped, so it never reaches a terminal raw.
fn quoted(refusal: Refusal) -> Refusal {
    refusal
        .iter()
        .map(|reason| una_diag::text::quoted(reason, QUOTED_MESSAGE))
        .collect()
}

/// Where the value of `[package] edition` is written, when it is a text.
fn edition_value(toml: &str) -> Option<std::ops::Range<usize>> {
    let mut errors = Vec::new();
    let document = parse(toml, Code::U7002, &mut errors)?;
    let package = document.get_ref().get("package")?;
    match package.get_ref() {
        toml::de::DeValue::Table(table) => {
            let edition = table.get("edition")?;
            matches!(edition.get_ref(), toml::de::DeValue::String(_)).then(|| edition.span())
        }
        _ => None,
    }
}

/// The most characters of a name of `una.toml` that a refusal quotes.
const QUOTED_NAME: usize = 200;

/// The most characters of a message about the file read back that a refusal quotes.
const QUOTED_MESSAGE: usize = 1000;

/// The settings of `una.toml` that `ita.una` cannot write (#2627): each refuses the migration,
/// since writing nothing in their place would give the package a looser default. `[run]
/// grants = []` is not one: it is written `grants none` (ADR 0122 amendment of 2026-12-06).
fn inexpressible(manifest: &Manifest, refusal: &mut Refusal) {
    for contract in &manifest.contracts {
        if contract.clauses.is_empty() {
            refusal.push(format!(
                "una.toml: `[contracts]` locks `{}` to no `uses` clause, which ita.una cannot write, since each function of its `contracts` locks at least one clause",
                una_diag::text::quoted(&contract.function.value, QUOTED_NAME)
            ));
        }
    }
}

/// Whether `una.toml` writes `[escape_budget] checked_per_module`, 0 included: a budget the
/// package states is carried as stated (#2627), not left to the default.
fn budget_written(toml: &str) -> bool {
    let mut errors = Vec::new();
    parse(toml, Code::U7002, &mut errors).is_some_and(|document| {
        document
            .get_ref()
            .get("escape_budget")
            .is_some_and(|table| match table.get_ref() {
                toml::de::DeValue::Table(table) => table.contains_key("checked_per_module"),
                _ => false,
            })
    })
}

/// One capability of a boundary's ceiling, with its operations in the order written.
pub type CeilingSetting = (String, Vec<String>);

/// The settings of a package that its manifest states, in either format: what `una check`,
/// `una run` and `una build` read from `una.toml` or `ita.una`, without positions. The name and
/// the edition, which a migration changes on purpose, are not part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// `[package] version`, the head line `version`.
    pub version: Option<String>,
    /// `[package] profile`, the head line `profile`.
    pub profile: Profile,
    /// `[labels] categories`, the `labels` section.
    pub categories: Vec<String>,
    /// `[trusted] modules`, the `trusted` section.
    pub trusted: Vec<String>,
    /// `[escape_budget] checked_per_module`, the `escapes` section.
    pub checked_per_module: u64,
    /// `[boundaries]`: each module with its ceiling, each capability with its operations.
    pub boundaries: Vec<(String, Vec<CeilingSetting>)>,
    /// `[contracts]`: each function with its locked clauses, white space around them aside.
    pub contracts: Vec<(String, Vec<String>)>,
    /// `[run] entry`.
    pub entry: Option<String>,
    /// `[run] max_memory`.
    pub max_memory: Option<u64>,
    /// `[run] grants`, each in the text form of `spec/13 §5`.
    pub grants: Vec<String>,
    /// Whether the grants are listed, which makes them the final set of `una check` (#925).
    pub grants_listed: bool,
    /// Whether the manifest has a `drive` or a `serve` section, which `una.toml` never has.
    pub driven: bool,
}

impl Settings {
    /// The settings `manifest` states. O(n) in its size.
    pub fn of(manifest: &Manifest) -> Settings {
        let values = |list: &[crate::Located]| list.iter().map(|l| l.value.clone()).collect();
        Settings {
            version: manifest.version.as_ref().map(|v| v.value.clone()),
            profile: manifest.profile,
            categories: values(&manifest.categories),
            trusted: values(&manifest.trusted),
            checked_per_module: manifest.checked_per_module,
            boundaries: manifest
                .boundaries
                .iter()
                .map(|b| {
                    let ceiling = b
                        .ceiling
                        .iter()
                        .map(|c| (c.capability.clone(), c.ops.clone()))
                        .collect();
                    (b.module.value.clone(), ceiling)
                })
                .collect(),
            contracts: manifest
                .contracts
                .iter()
                .map(|c| {
                    let clauses = c.clauses.iter().map(|l| l.value.trim().to_owned());
                    (c.function.value.clone(), clauses.collect())
                })
                .collect(),
            entry: manifest.entry.as_ref().map(|e| e.value.clone()),
            max_memory: manifest.max_memory,
            grants: values(&manifest.grants),
            grants_listed: manifest.grants_listed,
            driven: manifest.drive.is_some() || manifest.serve.is_some(),
        }
    }

    /// The settings that differ between `self` and `other`, each named as `una.toml` writes it.
    pub fn differences(&self, other: &Settings) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut differ = |same: bool, name: &'static str| {
            if !same {
                out.push(name);
            }
        };
        differ(self.version == other.version, "`[package] version`");
        differ(self.profile == other.profile, "`[package] profile`");
        differ(self.categories == other.categories, "`[labels] categories`");
        differ(self.trusted == other.trusted, "`[trusted] modules`");
        differ(
            self.checked_per_module == other.checked_per_module,
            "`[escape_budget] checked_per_module`",
        );
        differ(self.boundaries == other.boundaries, "`[boundaries]`");
        differ(self.contracts == other.contracts, "`[contracts]`");
        differ(self.entry == other.entry, "`[run] entry`");
        differ(self.max_memory == other.max_memory, "`[run] max_memory`");
        differ(
            self.grants == other.grants && self.grants_listed == other.grants_listed,
            "`[run] grants`",
        );
        differ(
            self.driven == other.driven,
            "the `drive` or `serve` section",
        );
        out
    }
}

fn sections(manifest: &Manifest, budget_written: bool, comments: &Comments, out: &mut Writer) {
    if !manifest.categories.is_empty() {
        out.section(comments, "labels", "labels");
        for category in &manifest.categories {
            out.line(1, &category.value);
        }
    }
    if !manifest.trusted.is_empty() {
        out.section(comments, "trusted", "trusted");
        for module in &manifest.trusted {
            out.line(1, &module.value);
        }
    }
    // The budget as `una.toml` states it, 0 included (#2627): ADR 0122 rule 63 maps the key.
    if budget_written || manifest.checked_per_module > 0 {
        out.section(comments, "escape_budget", "escapes");
        out.line(
            1,
            &format!("checked per module {}", manifest.checked_per_module),
        );
    }
    if !manifest.boundaries.is_empty() {
        out.section(comments, "boundaries", "boundaries");
        for boundary in &manifest.boundaries {
            out.comments_at(
                1,
                &comments.before_key("boundaries", &boundary.module.value),
            );
            out.line(1, &boundary.module.value);
            for ceiling in &boundary.ceiling {
                out.line(
                    2,
                    &format!("may {}[{}]", ceiling.capability, ceiling.ops.join(", ")),
                );
            }
        }
    }
    if !manifest.contracts.is_empty() {
        out.section(comments, "contracts", "contracts");
        for contract in &manifest.contracts {
            out.comments_at(
                1,
                &comments.before_key("contracts", &contract.function.value),
            );
            out.line(1, &contract.function.value);
            for clause in &contract.clauses {
                out.line(2, clause.value.trim());
            }
        }
    }
    // A listed `grants`, an empty list included, writes the section (ADR 0122 amendment of
    // 2026-12-06, item 5); an absent key writes no `grants` line.
    let grants_listed = manifest.grants_listed || !manifest.grants.is_empty();
    if manifest.entry.is_some() || manifest.max_memory.is_some() || grants_listed {
        out.section(comments, "run", "run");
        if let Some(entry) = &manifest.entry {
            out.comments_at(1, &comments.before_key("run", "entry"));
            out.line(1, &format!("entry {}", entry.value));
        }
        if let Some(budget) = manifest.max_memory {
            out.comments_at(1, &comments.before_key("run", "max_memory"));
            out.line(1, &format!("max_memory {budget}"));
        }
        if grants_listed && manifest.grants.is_empty() {
            // `grants = []`: the listed empty set, never an empty `grants` line.
            out.comments_at(1, &comments.before_key("run", "grants"));
            out.line(1, "grants none");
        } else if grants_listed {
            out.comments_at(1, &comments.before_key("run", "grants"));
            out.line(1, "grants");
            for grant in &manifest.grants {
                out.line(2, &grant_line(&grant.value));
            }
        }
    }
}

/// The `ita.una` line of a grant spec of `spec/13 §5`: `files:data/:read` becomes
/// `files "data/" read`. The spec was checked by `una.toml`'s reader.
pub fn grant_line(spec: &str) -> String {
    if let Some(file) = spec.strip_prefix("keys:") {
        return format!("keys {}", text(file));
    }
    if let Some(rest) = spec.strip_prefix("files:")
        && let Some((path, modes)) = rest.rsplit_once(':')
    {
        return format!("files {} {}", text(path), modes.replace(',', ", "));
    }
    if let Some(rest) = spec.strip_prefix("http:") {
        // The methods, when written, are the last `:` part, of letters and commas.
        if let Some((origin, methods)) = rest.rsplit_once(':')
            && !methods.is_empty()
            && methods
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || b == b',')
            && origin.contains("//")
        {
            return format!("http {} {}", text(origin), methods.replace(',', ", "));
        }
        return format!("http {}", text(rest));
    }
    spec.to_owned()
}

/// A text literal of `ita.una` for `value`: quotes, backslashes and braces escaped, and every
/// control or bidirectional character written as `\u{...}` (ADR 0122 rule 4).
pub fn text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                out.push_str(&format!("\\u{{{:X}}}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text being written, with the comments it carried.
#[derive(Default)]
struct Writer {
    text: String,
    /// The lines of `una.toml` whose comments were carried.
    used: BTreeSet<usize>,
}

impl Writer {
    fn line(&mut self, depth: usize, line: &str) {
        self.text.push_str(&"  ".repeat(depth));
        self.text.push_str(line);
        self.text.push('\n');
    }

    fn comments(&mut self, comments: &[(usize, String)]) {
        self.comments_at(0, comments);
    }

    /// Carries each comment that the lexer of `ita.una` reads as written; one that holds a
    /// character it refuses, such as a direction override, is left out whole, never escaped,
    /// and so is listed as not carried (#2636).
    fn comments_at(&mut self, depth: usize, comments: &[(usize, String)]) {
        for (line, comment) in comments {
            let carried = format!("--{}", comment.strip_prefix('#').unwrap_or(comment));
            if !readable_comment(&carried) {
                continue;
            }
            self.used.insert(*line);
            self.line(depth, &carried);
        }
    }

    /// A blank line, the comments before the table, and the section's header.
    fn section(&mut self, comments: &Comments, table: &str, name: &str) {
        self.text.push('\n');
        self.comments(&comments.before_table(table));
        self.line(0, name);
    }
}

/// Whether `comment`, a `--` comment of one line, lexes in `ita.una` without an error: the
/// lexer of `spec/01` is the one judge of the characters a comment may hold (ADR 0017). O(n)
/// in its length.
fn readable_comment(comment: &str) -> bool {
    if comment.contains('\n') {
        return false;
    }
    let mut sources = una_syntax::SourceDb::new();
    let id = sources.add("ita.una", format!("{comment}\n").as_bytes());
    let mut interner = una_syntax::Interner::new();
    let lexed = una_syntax::lex_project(sources.file(id), id, &mut interner);
    lexed.errors.is_empty() && lexed.comments.len() == 1
}

/// The comments of `una.toml`, by what follows them.
struct Comments {
    /// Each comment line: its index and text from `#`.
    all: Vec<(usize, String)>,
    /// The comment lines just before a table header, by table.
    tables: BTreeMap<String, Vec<(usize, String)>>,
    /// The comment lines just before a key, by table and key.
    keys: BTreeMap<(String, String), Vec<(usize, String)>>,
}

impl Comments {
    /// Reads the comments line by line: a run of comment lines belongs to the table header or
    /// key line that follows it directly. A blank line ends a run. O(n).
    fn read(toml: &str) -> Comments {
        let mut comments = Comments {
            all: Vec::new(),
            tables: BTreeMap::new(),
            keys: BTreeMap::new(),
        };
        let mut run: Vec<(usize, String)> = Vec::new();
        let mut table = String::new();
        for (index, line) in toml.lines().enumerate() {
            let trimmed = line.trim();
            if let Some(at) = trimmed.find('#').filter(|_| trimmed.starts_with('#')) {
                let comment = trimmed.get(at..).unwrap_or("").to_owned();
                comments.all.push((index, comment.clone()));
                run.push((index, comment));
                continue;
            }
            if trimmed.is_empty() {
                run.clear();
                continue;
            }
            if let Some(comment) = trailing_comment(trimmed) {
                comments.all.push((index, comment));
            }
            if let Some(name) = trimmed
                .strip_prefix('[')
                .and_then(|rest| rest.split(']').next())
            {
                table = name.trim().to_owned();
                comments
                    .tables
                    .insert(table.clone(), std::mem::take(&mut run));
            } else if let Some((key, _)) = trimmed.split_once('=') {
                let key = key.trim().trim_matches('"').to_owned();
                comments
                    .keys
                    .insert((table.clone(), key), std::mem::take(&mut run));
            } else {
                run.clear();
            }
        }
        comments
    }

    fn before_table(&self, table: &str) -> Vec<(usize, String)> {
        self.tables.get(table).cloned().unwrap_or_default()
    }

    fn before_key(&self, table: &str, key: &str) -> Vec<(usize, String)> {
        self.keys
            .get(&(table.to_owned(), key.to_owned()))
            .cloned()
            .unwrap_or_default()
    }

    /// The comments that were not carried, in line order.
    fn left(&self, used: &BTreeSet<usize>) -> Vec<(usize, String)> {
        self.all
            .iter()
            .filter(|(line, _)| !used.contains(line))
            .map(|(line, text)| (line + 1, text.clone()))
            .collect()
    }
}

/// The comment after a value on the same line, outside any string: `key = "a#b" # note`.
fn trailing_comment(line: &str) -> Option<String> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, c) in line.char_indices() {
        match (quote, c) {
            (Some('"'), '\\') if !escaped => {
                escaped = true;
                continue;
            }
            (Some(q), c) if c == q && !escaped => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '#') => return line.get(index..).map(str::to_owned),
            _ => {}
        }
        escaped = false;
    }
    None
}
