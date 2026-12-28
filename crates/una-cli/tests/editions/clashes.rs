//! The generated clash checks of ADR 0121 rule 11 (#2901), for the pairs of editions `0.3` to
//! `0.4` and `0.4` to `0.5`. A clash is a program that the earlier edition accepts and the later
//! one refuses or reads differently. The checks take what the later edition adds from the tables
//! that the compiler itself reads, never from a list kept here:
//!
//! - the words, as the lexer reads each in both editions;
//! - the names of the prelude, as the resolver lists them, and the built-in methods by receiver;
//! - the variants of the closed kinds, from the source of the prelude in each edition.
//!
//! Each addition must be in the ledger (`una_project::ledger`). Then a program that uses each
//! new word, name, method and variant as its own is generated and checked at tier 0 in both
//! editions: where the later edition refuses what the earlier one accepts, a clash of the ledger
//! must say so, with that code. Every check is a function of its tables, so the tests at the end
//! show that each fails when a table holds one thing more or the ledger one clash less.
//!
//! The programs of one edition are modules of one package, checked in this process with no
//! solver, so the whole file costs a few checks of a package.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use una_cli::Tier;
use una_project::Edition;
use una_project::ledger::{self, COLLECTION, Clash, Entry};
use una_syntax::ast::{DeclKind, KindBody};
use una_syntax::{Interner, Keyword, KeywordSet, SourceDb, TokenKind, keywords};

/// An edition and the one after it.
#[derive(Clone, Copy)]
pub struct Pair {
    pub before: Edition,
    pub after: Edition,
}

pub const TO_0_4: Pair = Pair {
    before: Edition::V0_3,
    after: Edition::V0_4,
};
pub const TO_0_5: Pair = Pair {
    before: Edition::V0_4,
    after: Edition::V0_5,
};

impl Pair {
    /// The ledger entries of the constructs that the later edition adds. `ledger::in_edition`
    /// gives those of the editions before it too, which are no difference of this pair.
    pub fn added(self) -> impl Iterator<Item = &'static Entry> {
        ledger::LEDGER
            .iter()
            .filter(move |entry| entry.edition == self.after)
    }

    /// The same entries, as the checks read them.
    fn entries(self) -> Vec<Listed> {
        self.added().map(Listed::of).collect()
    }
}

/// What the checks read of a ledger entry, with lists a test can change.
pub struct Listed {
    entry: &'static Entry,
    clashes: Vec<&'static Clash>,
}

impl Listed {
    fn of(entry: &'static Entry) -> Listed {
        Listed {
            entry,
            clashes: entry.clashes.iter().collect(),
        }
    }
}

/// How the lexer of an edition reads a word at the start of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    Name,
    Keyword,
    Reserved,
    /// A keyword of the edition before, refused with U7007 (ADR 0137 rule 1).
    Changed,
}

/// What an edition holds, from the compiler's own tables.
#[derive(Clone)]
struct Tables {
    words: BTreeMap<String, Reading>,
    /// The names of the prelude that a program can write.
    prelude: BTreeSet<String>,
    /// The functions, kinds, capabilities and measures that the source of the prelude declares,
    /// those that a program must import or cannot name too.
    declared: BTreeSet<String>,
    /// The variants of each sum kind of the prelude, in order.
    kinds: BTreeMap<String, Vec<String>>,
    /// The receivers of built-in methods that the edition has.
    receivers: BTreeSet<String>,
    /// The built-in methods, as (receiver, name), the fixed-width integers under `Int`.
    methods: BTreeSet<(String, String)>,
    /// Those of `methods` that are read without parentheses, such as `.len`.
    properties: BTreeSet<(String, String)>,
    /// The types of `std.collections`.
    collections: BTreeSet<String>,
}

/// The tables of `edition`, built once in a process.
fn tables(edition: Edition) -> &'static Tables {
    static V0_3: OnceLock<Tables> = OnceLock::new();
    static V0_4: OnceLock<Tables> = OnceLock::new();
    static V0_5: OnceLock<Tables> = OnceLock::new();
    let (cell, set) = match edition {
        Edition::V0_3 => (&V0_3, KeywordSet::V0_3),
        Edition::V0_4 => (&V0_4, KeywordSet::V0_4),
        Edition::V0_5 => (&V0_5, KeywordSet::V0_5),
        other => panic!("edition {} is in no pair of these checks", other.name()),
    };
    cell.get_or_init(|| build_tables(edition, set))
}

fn build_tables(edition: Edition, set: KeywordSet) -> Tables {
    let (declared, kinds) = prelude_declarations(edition);
    let mut out = Tables {
        words: every_word()
            .into_iter()
            .map(|word| {
                let reading = reading(&word, set);
                (word, reading)
            })
            .collect(),
        prelude: una_check::prelude_names(edition)
            .into_iter()
            .map(str::to_owned)
            .collect(),
        declared,
        kinds,
        receivers: BTreeSet::new(),
        methods: BTreeSet::new(),
        properties: BTreeSet::new(),
        collections: una_check::std_module_names("std.collections", edition)
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
    };
    for method in una_cli::builtins() {
        if method.since > edition {
            continue;
        }
        let base = method.receiver.split('[').next().unwrap_or_default();
        let key = (receiver(base).to_owned(), method.name.to_owned());
        out.receivers.insert(key.0.clone());
        if method.property {
            out.properties.insert(key.clone());
        }
        out.methods.insert(key);
    }
    numeric_methods(edition, &mut out);
    out
}

/// A receiver as the ledger names it: it writes the fixed-width integers, `F` in the compiler's
/// tables, as `Int`.
fn receiver(name: &str) -> &str {
    if name == "F" { "Int" } else { name }
}

/// Adds the numeric types of `edition` and their methods. The compiler's table of them has no
/// editions, so the checker is asked: a type exists when a parameter can have it, and a method
/// when a call of it is not U1001. A shape field, such as `.rows`, is no method: a call of it is
/// U1001 too, so it is left out.
fn numeric_methods(edition: Edition, out: &mut Tables) {
    let methods = una_check::numeric_methods();
    let receivers: BTreeSet<&str> = methods.iter().map(|(receiver, _)| *receiver).collect();
    let types: Vec<&str> = receivers.into_iter().collect();
    let probes: Vec<String> = types
        .iter()
        .map(|name| {
            format!(
                "pub kept(value: {}) -> Unit = unit\n",
                written_numeric(name)
            )
        })
        .collect();
    let exists: BTreeSet<&str> = types
        .iter()
        .zip(checked("types", edition, &probes))
        .filter(|(_, codes)| codes.is_empty())
        .map(|(name, _)| *name)
        .collect();
    let methods: Vec<&(&str, String)> = methods
        .iter()
        .filter(|(receiver, _)| exists.contains(receiver))
        .collect();
    let probes: Vec<String> = methods
        .iter()
        .map(|(receiver, name)| {
            format!(
                "pub probed(value: {}) -> Unit = value.{name}()\n",
                written_numeric(receiver)
            )
        })
        .collect();
    for (method, codes) in methods.iter().zip(checked("methods", edition, &probes)) {
        if codes.iter().any(|at| at.starts_with("U1001")) {
            continue;
        }
        out.methods
            .insert((receiver(method.0).to_owned(), method.1.clone()));
    }
    out.receivers
        .extend(exists.into_iter().map(|name| receiver(name).to_owned()));
}

/// A type of the numeric receiver `name`, as a program writes it.
fn written_numeric(name: &str) -> &str {
    match name {
        "Int" | "F64" | "F32" => name,
        "F" => "I32",
        "Decimal" => "Decimal[2]",
        "Complex" => "Complex[F64]",
        "Array" => "Array[F64]",
        "Matrix" => "Matrix[F64]",
        "Tensor" => "Tensor[F64]",
        "Lu" => "Lu[F64]",
        other => panic!("write a type here for the new numeric receiver `{other}`"),
    }
}

/// Every word of the keyword tables, and those that the ledger names.
fn every_word() -> BTreeSet<String> {
    let mut words: BTreeSet<&str> = BTreeSet::new();
    for table in [
        &Keyword::ALL[..],
        &Keyword::EDITION_0_2[..],
        &Keyword::EDITION_0_3[..],
        &Keyword::EDITION_0_5[..],
        &Keyword::REMOVED_IN_0_4[..],
    ] {
        words.extend(table.iter().map(|keyword| keyword.as_str()));
    }
    words.extend(keywords::CONTEXTUAL);
    for table in [
        &keywords::RESERVED_FOR_LATER[..],
        &keywords::RESERVED_IN_0_2[..],
        &keywords::RESERVED_IN_0_4[..],
    ] {
        words.extend(table.iter().map(|(word, _)| *word));
    }
    for entry in &ledger::LEDGER {
        words.extend(entry.reserved);
        words.extend(entry.contextual);
    }
    words.into_iter().map(str::to_owned).collect()
}

/// How the lexer reads `word` with the keywords `set`, before an `=`.
fn reading(word: &str, set: KeywordSet) -> Reading {
    let mut sources = SourceDb::new();
    let file = sources.add("word.una", format!("{word} = 1\n").as_bytes());
    let mut interner = Interner::new();
    let lexed = una_syntax::lex_in(sources.file(file), file, &mut interner, set);
    if lexed.errors.iter().any(|e| e.code.as_str() == "U7007") {
        return Reading::Changed;
    }
    match lexed.tokens.first().map(|token| &token.kind) {
        Some(TokenKind::Keyword(_)) => Reading::Keyword,
        Some(TokenKind::Reserved(_)) => Reading::Reserved,
        Some(TokenKind::LowerIdent(_) | TokenKind::UpperIdent(_)) => Reading::Name,
        other => panic!("the lexer reads `{word}` as {other:?}"),
    }
}

/// The names that the source of the prelude declares in `edition`, and its sum kinds.
fn prelude_declarations(edition: Edition) -> (BTreeSet<String>, BTreeMap<String, Vec<String>>) {
    let standard = una_check::standard_source(edition);
    let mut sources = SourceDb::new();
    let file = sources.add("prelude.una", standard.prelude.as_bytes());
    let mut interner = Interner::new();
    let lexed = una_syntax::lex_in(sources.file(file), file, &mut interner, standard.keywords);
    let parsed = una_syntax::parse(&lexed, file, &interner);
    let mut declared = BTreeSet::new();
    let mut kinds = BTreeMap::new();
    for decl in &parsed.file.decls {
        match &decl.kind {
            DeclKind::Function(function) => {
                declared.insert(interner.resolve(function.name.name).to_owned());
            }
            DeclKind::Capability(capability) => {
                declared.insert(interner.resolve(capability.name.name).to_owned());
            }
            DeclKind::Measure(measure) => {
                declared.insert(interner.resolve(measure.name.name).to_owned());
            }
            DeclKind::Kind(kind) => {
                declared.insert(interner.resolve(kind.name.name).to_owned());
                if let KindBody::Sum(variants) = &kind.body {
                    kinds.insert(
                        interner.resolve(kind.name.name).to_owned(),
                        variants
                            .iter()
                            .map(|variant| interner.resolve(variant.name.name).to_owned())
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }
    assert!(
        kinds.contains_key("HttpError"),
        "the source of the prelude no longer declares the closed kind `HttpError`"
    );
    (declared, kinds)
}

/// The words that the later edition takes and the ledger does not name, and the words that the
/// ledger names and the lexer does not take.
fn word_problems(before: &Tables, after: &Tables, listed: &[Listed]) -> Vec<String> {
    let mut problems = Vec::new();
    let reserved: BTreeSet<&str> = listed
        .iter()
        .flat_map(|l| l.entry.reserved)
        .copied()
        .collect();
    let contextual: BTreeSet<&str> = listed
        .iter()
        .flat_map(|l| l.entry.contextual)
        .copied()
        .collect();
    for (word, now) in &after.words {
        let was = before.words.get(word).copied().unwrap_or(Reading::Name);
        // A word the later edition frees is an identifier there: a program can only gain by it.
        let taken = was != *now && *now != Reading::Name;
        if *now == Reading::Changed {
            let told = listed.iter().flat_map(|l| &l.clashes).any(|clash| {
                clash.program.contains(&format!("`{word}`")) && clash.diagnostic.contains("U7007")
            });
            if taken && !told {
                problems.push(format!("no clash gives U7007 for the word `{word}`"));
            }
        } else if taken && !reserved.contains(word.as_str()) {
            problems.push(format!(
                "`{word}` was {was:?} and is {now:?}: no ledger entry reserves it"
            ));
        } else if !taken && reserved.contains(word.as_str()) {
            problems.push(format!(
                "the ledger reserves `{word}`, which the lexer reads as {now:?} in both editions"
            ));
        }
        if contextual.contains(word.as_str()) && was != *now {
            problems.push(format!(
                "the ledger has `{word}` as a contextual word, and it was {was:?} and is {now:?}"
            ));
        }
    }
    problems
}

/// The names that the later edition adds to the prelude.
fn new_names<'a>(before: &'a Tables, after: &'a Tables) -> BTreeSet<&'a str> {
    after
        .prelude
        .difference(&before.prelude)
        .map(String::as_str)
        .collect()
}

/// The names that the later edition adds to the prelude and the ledger does not hold, and the
/// names of the ledger that it does not add.
fn name_problems(before: &Tables, after: &Tables, listed: &[Listed]) -> Vec<String> {
    let names: BTreeSet<&str> = listed
        .iter()
        .flat_map(|l| l.entry.prelude)
        .copied()
        .collect();
    let mut held = names.clone();
    held.extend(
        listed
            .iter()
            .flat_map(|l| l.entry.variants)
            .map(|(_, variant)| *variant),
    );
    // A kind brings its variants.
    for name in &names {
        held.extend(
            after
                .kinds
                .get(*name)
                .into_iter()
                .flatten()
                .map(String::as_str),
        );
    }
    let mut problems: Vec<String> = new_names(before, after)
        .into_iter()
        .filter(|name| !held.contains(name))
        .map(|name| format!("the prelude gains `{name}`, which no ledger entry holds"))
        .collect();
    for name in names {
        // `Array` and `Decimal` were variants of `Json` alone before they were types.
        let only_a_variant = before
            .kinds
            .values()
            .flatten()
            .any(|variant| variant == name);
        if !after.prelude.contains(name) {
            problems.push(format!("the ledger holds `{name}`, not in the prelude"));
        } else if before.prelude.contains(name) && !only_a_variant {
            problems.push(format!("the ledger adds `{name}`, already in the prelude"));
        }
    }
    problems
}

/// The built-in methods that the later edition adds and the ledger does not hold, and those of
/// the ledger that it does not add. A method of a type that both editions have, and one of a
/// collection, must be listed by name, since a package's own function can have that name; the
/// methods of a new type of the prelude come with the type, which must be listed.
fn method_problems(before: &Tables, after: &Tables, listed: &[Listed]) -> Vec<String> {
    let methods: BTreeSet<(&str, &str)> = listed
        .iter()
        .flat_map(|l| l.entry.methods)
        .copied()
        .collect();
    let types: BTreeSet<&str> = listed
        .iter()
        .flat_map(|l| l.entry.prelude)
        .copied()
        .collect();
    let mut problems = Vec::new();
    for key in after.methods.difference(&before.methods) {
        let (receiver, name) = (key.0.as_str(), key.1.as_str());
        let held = if before.receivers.contains(receiver) {
            methods.contains(&(receiver, name))
        } else if after.collections.contains(receiver) {
            after.properties.contains(key) || methods.contains(&(COLLECTION, name))
        } else {
            types.contains(receiver)
        };
        if !held {
            problems.push(format!(
                "`{receiver}` gains the method `{name}`, which no ledger entry holds"
            ));
        }
    }
    for (receiver, name) in methods {
        let has = |tables: &Tables| {
            tables.methods.iter().any(|(on, method)| {
                method == name
                    && (on == receiver
                        || (receiver == COLLECTION && tables.collections.contains(on)))
            })
        };
        if !has(after) || has(before) {
            problems.push(format!(
                "the ledger adds the method `{name}` of `{receiver}`, which the edition does not"
            ));
        }
    }
    problems
}

/// The variants that the later edition adds to a kind both have, as (kind, variant).
fn new_variants<'a>(before: &Tables, after: &'a Tables) -> BTreeSet<(&'a str, &'a str)> {
    after
        .kinds
        .iter()
        .filter_map(|(kind, variants)| Some((kind, variants, before.kinds.get(kind)?)))
        .flat_map(|(kind, variants, old)| {
            variants
                .iter()
                .filter(move |variant| !old.contains(variant))
                .map(move |variant| (kind.as_str(), variant.as_str()))
        })
        .collect()
}

/// The variants that the later edition adds to a closed kind and the ledger does not hold with a
/// U2007 clash, the variants it removes, and those of the ledger that it does not add.
fn variant_problems(before: &Tables, after: &Tables, listed: &[Listed]) -> Vec<String> {
    let mut problems = Vec::new();
    let added = new_variants(before, after);
    for (kind, variant) in &added {
        let Some(holder) = listed
            .iter()
            .find(|l| l.entry.variants.contains(&(*kind, *variant)))
        else {
            problems.push(format!(
                "`{kind}` gains the variant `{variant}`, which no ledger entry holds"
            ));
            continue;
        };
        let told = holder.clashes.iter().any(|clash| {
            clash.program.contains(&format!("`{kind}`")) && clash.diagnostic.contains("U2007")
        });
        if !told {
            problems.push(format!(
                "no clash gives U2007 for the variant `{variant}` of `{kind}`"
            ));
        }
    }
    for (kind, variants) in &before.kinds {
        let now = after.kinds.get(kind);
        for variant in variants {
            if !now.is_some_and(|now| now.contains(variant)) {
                problems.push(format!("`{kind}` loses the variant `{variant}`"));
            }
        }
    }
    for (kind, variant) in listed.iter().flat_map(|l| l.entry.variants) {
        if !added.contains(&(*kind, *variant)) {
            problems.push(format!(
                "the ledger adds `{variant}` to `{kind}`, which the edition does not"
            ));
        }
    }
    problems
}

/// How a generated program uses its word or name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Function,
    Parameter,
    Field,
    Kind,
    Variant,
    Capability,
    Unit,
    /// The value of a parameter, alone on the last line of a block.
    Line,
    /// A binding statement.
    Binding,
    /// A module value written with the word `let`.
    ModuleValue,
    /// A `when` with an arm for each variant that the earlier edition has.
    Exhaustive,
    /// A `when` with an arm for one variant and an `else`.
    WithElse,
    /// A function of that name whose first parameter is an integer, and so on.
    OnInteger,
    OnFloat,
    OnDecimal,
    OnMap,
    OnTypeParameter,
}

const NAME: &[Form] = &[Form::Function, Form::Parameter, Form::Field, Form::Line];

/// The forms of a program that each clash of the ledger is about. Its `program` is a sentence;
/// this says the same to the generator, which reads the names from the sentence. A clash with no
/// row has no generated program, and needs a `Stricter` package (`super::uncovered`).
const FORMS: &[(&str, &[Form])] = &[
    ("0116-stop-skip-statement", &[Form::Line]),
    ("0116-diverges-name", NAME),
    ("0116-interrupted-when", &[Form::Exhaustive]),
    ("0116-within-name", NAME),
    ("0117-rate-limited-when", &[Form::Exhaustive]),
    ("0119-method-names", &[Form::OnTypeParameter]),
    ("0119-map-update", &[Form::OnMap]),
    ("0120-to-decimal-integer", &[Form::OnInteger]),
    ("0120-to-decimal-float", &[Form::OnFloat]),
    ("0120-to-decimal-parameter", &[Form::OnTypeParameter]),
    (
        "0120-type-names",
        &[Form::Kind, Form::Variant, Form::Capability, Form::Unit],
    ),
    ("0120-to-f32-integer", &[Form::OnInteger]),
    ("0120-to-f32-f64", &[Form::OnFloat]),
    ("0120-to-f32-parameter", &[Form::OnTypeParameter]),
    ("0120-to-f32-decimal", &[Form::OnDecimal]),
    ("0120-to-finite-dense", &[Form::OnTypeParameter]),
    (
        "0120-prelude-names",
        &[
            Form::Function,
            Form::Parameter,
            Form::Field,
            Form::Kind,
            Form::Variant,
            Form::Capability,
            Form::Unit,
        ],
    ),
    ("0120-simd-word", NAME),
    ("0126-top-level-let", &[Form::ModuleValue]),
    ("0137-let", &[Form::Binding]),
    ("0137-const-name", NAME),
];

/// The clashes whose program the earlier edition refuses too, with another diagnostic, and why.
const REFUSED_BEFORE: &[(&str, &str)] = &[
    (
        "0120-to-f32-decimal",
        "no package of edition 0.4 can write the type `Decimal[s]`",
    ),
    (
        "0126-top-level-let",
        "edition 0.4 has no module values: the clash is one of messages",
    ),
];

/// A generated program: a module without its header, and the clashes that say what it gives.
pub struct Case {
    form: Form,
    name: String,
    source: String,
    clashes: Vec<&'static Clash>,
}

/// The ids of the clashes of `pair` that a generated program shows.
pub fn generated_clashes(pair: Pair) -> BTreeSet<&'static str> {
    let listed = pair.entries();
    cases(tables(pair.before), tables(pair.after), &listed)
        .iter()
        .flat_map(|case| &case.clashes)
        .map(|clash| clash.id)
        .collect()
}

/// The clashes of the ledger that a program with `name` in `form` is about: those that name it,
/// or else the ones about every new method or every new name.
fn clashes_of(form: Form, name: &str, listed: &[Listed], prelude: bool) -> Vec<&'static Clash> {
    let about: Vec<(&Listed, &'static Clash)> = listed
        .iter()
        .flat_map(|l| l.clashes.iter().map(move |clash| (l, *clash)))
        .filter(|(_, clash)| {
            FORMS
                .iter()
                .any(|(id, forms)| *id == clash.id && forms.contains(&form))
        })
        .collect();
    let (quoted, dashed) = (format!("`{name}`"), name.replace('_', "-"));
    let named: Vec<&'static Clash> = about
        .iter()
        .filter(|(_, clash)| {
            clash.program.contains(&quoted)
                // "The same" of `0120-to-f32-f64`: the clash before it names the function.
                || (clash.program.starts_with("the same") && clash.id.contains(&dashed))
        })
        .map(|(_, clash)| *clash)
        .collect();
    if !named.is_empty() {
        return named;
    }
    about
        .iter()
        .filter(|(l, clash)| match clash.id {
            "0119-method-names" => l.entry.methods.contains(&(COLLECTION, name)),
            "0120-prelude-names" => prelude,
            _ => false,
        })
        .map(|(_, clash)| *clash)
        .collect()
}

/// The programs of a pair: one for each new thing in each form a package can use it in.
fn cases(before: &Tables, after: &Tables, listed: &[Listed]) -> Vec<Case> {
    let mut out = Vec::new();
    let mut add = |form: Form, name: &str, prelude: bool, source: String| {
        out.push(Case {
            form,
            name: name.to_owned(),
            source,
            clashes: clashes_of(form, name, listed, prelude),
        });
    };

    // The words: those read differently, and the contextual words of the ledger.
    let contextual: BTreeSet<&str> = listed
        .iter()
        .flat_map(|l| l.entry.contextual)
        .copied()
        .collect();
    for (word, now) in &after.words {
        let changed = before.words.get(word) != Some(now);
        if changed || contextual.contains(word.as_str()) {
            for (form, source) in word_programs(word) {
                add(form, word, false, source);
            }
        }
        if *now == Reading::Changed && changed {
            for (form, source) in changed_word_programs(word) {
                add(form, word, false, source);
            }
        }
    }

    // The names of the prelude, and what its source declares under no name a program can write
    // without an import.
    let mut names = new_names(before, after);
    names.extend(listed.iter().flat_map(|l| l.entry.prelude));
    for name in &names {
        for (form, source) in name_programs(name) {
            add(form, name, true, source);
        }
    }
    for name in after.declared.difference(&before.declared) {
        if !names.contains(name.as_str()) {
            for (form, source) in name_programs(name) {
                add(form, name, false, source);
            }
        }
    }

    // The methods: one on each type that both editions have, and each name on a type parameter.
    let mut on_parameter = BTreeSet::new();
    for (receiver, name) in after.methods.difference(&before.methods) {
        if after.words.get(name).is_some_and(|r| *r != Reading::Name) {
            continue; // `with` is a keyword: no function has that name.
        }
        on_parameter.insert(name.as_str());
        if !before.receivers.contains(receiver) {
            continue;
        }
        let types: &[(Form, &str)] = match receiver.as_str() {
            "Int" => &[(Form::OnInteger, "Int"), (Form::OnInteger, "I32")],
            "F64" => &[(Form::OnFloat, "F64")],
            "Map" => &[(Form::OnMap, "Map[Text, Int]")],
            other => panic!("write a type here for the new method `{name}` of `{other}`"),
        };
        for (form, ty) in types {
            add(*form, name, false, on_type(name, ty));
        }
    }
    // The one clash of a method on a type of the later edition alone.
    for clash in listed.iter().flat_map(|l| &l.clashes) {
        if clash.program.contains("`Decimal[s]`") {
            for name in ["to_f32", "to_decimal"] {
                if clash.id.contains(&name.replace('_', "-")) {
                    add(Form::OnDecimal, name, false, on_type(name, "Decimal[2]"));
                }
            }
        }
    }
    for name in on_parameter {
        add(
            Form::OnTypeParameter,
            name,
            false,
            format!("pub {name}[T](value: T) -> Text = \"kept\"\n"),
        );
    }

    // The closed kinds that gain a variant.
    let kinds: BTreeSet<&str> = new_variants(before, after)
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    for kind in kinds {
        let old = &before.kinds[kind];
        let arms: String = old
            .iter()
            .enumerate()
            .map(|(at, variant)| format!("    is {variant} -> {at}\n"))
            .collect();
        let head = format!("pub reported(failure: {kind}) -> Int\n=\n  when failure\n");
        add(Form::Exhaustive, kind, false, format!("{head}{arms}"));
        let first = &old[0];
        add(
            Form::WithElse,
            kind,
            false,
            format!("{head}    is {first} -> 0\n    else -> 1\n"),
        );
    }
    out
}

/// The programs that use `word` as a name.
///
/// One form is not generated yet: a line of a loop body that is a `Unit` value named `stop` or
/// `skip` alone, which edition `0.4` reads as the statement with no diagnostic (#3585).
fn word_programs(word: &str) -> [(Form, String); 4] {
    [
        (
            Form::Function,
            format!("pub {word}(count: Int) -> Int = count + 1\n"),
        ),
        (
            Form::Parameter,
            format!("pub total({word}: Int) -> Int = {word} + 1\n"),
        ),
        (Form::Field, format!("pub kind Step\n  {word}: Int\n")),
        (
            Form::Line,
            format!(
                "pub settle(count: Int, {word}: Int) -> Int\n=\n  if count > 0\n    {word}\n  \
                 else\n    count\n"
            ),
        ),
    ]
}

/// The programs that bind with `word`, a binding word of the edition before.
fn changed_word_programs(word: &str) -> [(Form, String); 3] {
    [
        (
            Form::Binding,
            format!("pub area(side: Int) -> Int\n=\n  {word} square = side * side\n  square + 1\n"),
        ),
        (
            Form::Binding,
            format!(
                "pub area(side: Int) -> Int\n=\n  {word} edit square = side\n  square = square * \
                 side\n  square\n"
            ),
        ),
        (Form::ModuleValue, format!("{word} limit: Int = 3\n")),
    ]
}

/// The programs that declare `name`, a name of the prelude, as their own.
fn name_programs(name: &str) -> Vec<(Form, String)> {
    if name.starts_with(|c: char| c.is_ascii_uppercase()) {
        upper_programs(name).into()
    } else {
        lower_programs(name).into()
    }
}

/// The programs that declare the lower-case `name` as their own. The function returns `Text`, so
/// a call that reached a function of the prelude instead would be a type error.
fn lower_programs(name: &str) -> [(Form, String); 3] {
    [
        (
            Form::Function,
            format!(
                "pub {name}(count: Int) -> Text = \"kept {{count}}\"\n\npub called(count: Int) \
                 -> Text = {name}(count)\n\npub received(count: Int) -> Text = count.{name}()\n"
            ),
        ),
        (
            Form::Parameter,
            format!("pub total({name}: Int) -> Int = {name} + 1\n"),
        ),
        (
            Form::Field,
            format!("pub kind Step\n  {name}: Int\n\npub read(step: Step) -> Int = step.{name}\n"),
        ),
    ]
}

/// The programs that declare the upper-case `name` as their own.
///
/// One form is not generated yet: a type parameter. Edition `0.5` refuses one named `Array`,
/// `Matrix`, `Tensor` or `Lu`, U1002, and the ledger's `0120-type-names` does not say so (#3586).
fn upper_programs(name: &str) -> [(Form, String); 4] {
    let matched = |state: &str, waiting: &str| {
        format!(
            "pub settled(state: {state}) -> Bool\n=\n  when state\n    is {waiting} -> false\n    \
             is Settled -> true\n"
        )
    };
    [
        (
            Form::Kind,
            format!(
                "pub kind {name} = Waiting | Settled\n\n{}",
                matched(name, "Waiting")
            ),
        ),
        (
            Form::Variant,
            format!(
                "pub kind State = {name} | Settled\n\n{}\npub opened() -> State = {name}\n",
                matched("State", name)
            ),
        ),
        (
            Form::Capability,
            format!(
                "pub capability {name}\n  op total(count: Int) -> Int\n\npub read(count: Int) -> \
                 Int\n  uses @source: {name}[total]\n=\n  @source.total(count)\n"
            ),
        ),
        (
            Form::Unit,
            format!(
                "pub measure {name}\n\npub width(count: Int of {name}) -> Int of {name} = count\n"
            ),
        ),
    ]
}

/// A function `name` on `ty` that a call by method syntax reaches. It returns `Text`, so a call
/// that reached a built-in method instead would be a type error.
fn on_type(name: &str, ty: &str) -> String {
    format!(
        "pub {name}(value: {ty}) -> Text = \"kept\"\n\npub received(value: {ty}) -> Text = \
         value.{name}()\n"
    )
}

/// The first code in the text of a clash's `diagnostic`; `None` when it says that the program is
/// accepted.
pub fn first_code(diagnostic: &str) -> Option<&str> {
    diagnostic
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|word| {
            word.len() == 5
                && word.starts_with('U')
                && word.chars().skip(1).all(|c| c.is_ascii_digit())
        })
}

/// What is wrong with the results of `case` in the two editions, if anything.
fn judge(case: &Case, before: &[String], after: &[String]) -> Option<String> {
    let found = format!(
        "`{}` as {:?}: {before:?}, then {after:?}:",
        case.name, case.form
    );
    if case.clashes.is_empty() {
        return (before.is_empty() && !after.is_empty())
            .then(|| format!("{found} no ledger clash covers it\n{}", case.source));
    }
    for clash in &case.clashes {
        let id = clash.id;
        let Some(code) = first_code(clash.diagnostic) else {
            if after.is_empty() {
                continue;
            }
            return Some(format!("{found} `{id}` says it is accepted"));
        };
        if !after.iter().any(|at| at.starts_with(code)) {
            return Some(format!("{found} `{id}` says {code}"));
        }
        let refused = REFUSED_BEFORE.iter().any(|(known, _)| *known == id);
        if before.is_empty() == refused {
            return Some(format!(
                "{found} `REFUSED_BEFORE` says otherwise of `{id}` in the earlier edition"
            ));
        }
    }
    None
}

/// What is wrong with the results of `cases`, checked in both editions of `pair`.
fn case_problems(label: &str, pair: Pair, cases: &[Case]) -> Vec<String> {
    let sources: Vec<String> = cases.iter().map(|case| case.source.clone()).collect();
    let before = checked(label, pair.before, &sources);
    let after = checked(label, pair.after, &sources);
    cases
        .iter()
        .zip(before.iter().zip(&after))
        .filter_map(|(case, (before, after))| judge(case, before, after))
        .collect()
}

/// Checks `modules`, each a module without its header, as the modules of one package of
/// `edition`, at tier 0 and in this process: the `code line:col` of each diagnostic, by module.
fn checked(label: &str, edition: Edition, modules: &[String]) -> Vec<Vec<String>> {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "clashes-{}-{:?}-{label}-{}",
        std::process::id(),
        std::thread::current().id(),
        edition.name()
    ));
    std::fs::create_dir_all(root.join("src")).unwrap();
    super::write_project(&root, edition, "");
    for (at, module) in modules.iter().enumerate() {
        std::fs::write(
            root.join(format!("src/c{at:04}.una")),
            format!("module c{at:04}\n\n{module}"),
        )
        .unwrap();
    }
    let diagnostics = una_cli::check(&root, Tier::Zero).unwrap().diagnostics;
    std::fs::remove_dir_all(&root).unwrap();
    let mut out = vec![Vec::new(); modules.len()];
    for d in diagnostics {
        let at = Path::new(&d.primary.file)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.strip_prefix('c'))
            .and_then(|at| at.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("a diagnostic outside the modules: {d:?}"));
        let start = &d.primary.start;
        out[at].push(format!("{} {}:{}", d.code, start.line, start.col));
    }
    out
}

/// Fails with `problems`, one a line.
fn none(problems: &[String]) {
    assert!(
        problems.is_empty(),
        "{} problem(s); a clash needs its row in `una_project::ledger` and its record (ADR 0121 \
         rule 11):\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// The tables of both editions and the ledger's entries of `pair`.
fn of(pair: Pair) -> (&'static Tables, &'static Tables, Vec<Listed>) {
    (tables(pair.before), tables(pair.after), pair.entries())
}

/// Editions are cumulative (`spec/13 §7`), so the entries of a pair are those that its later
/// edition has and its earlier one has not.
#[test]
fn the_entries_of_a_pair_are_those_its_later_edition_adds() {
    for pair in [TO_0_4, TO_0_5] {
        let before: BTreeSet<&str> = ledger::in_edition(pair.before).map(|e| e.name).collect();
        let after: BTreeSet<&str> = ledger::in_edition(pair.after).map(|e| e.name).collect();
        let added: BTreeSet<&str> = pair.added().map(|e| e.name).collect();
        assert!(!added.is_empty());
        assert_eq!(added, &after - &before);
    }
}

#[test]
fn every_word_an_edition_takes_is_in_the_ledger() {
    for pair in [TO_0_4, TO_0_5] {
        let (before, after, listed) = of(pair);
        none(&word_problems(before, after, &listed));
    }
    // The checks above compare the lexer's readings: these are the ones the editions are known
    // by, so a reading that took every word for a name would fail here.
    let word = |edition, word: &str| tables(edition).words[word];
    assert_eq!(word(Edition::V0_4, "within"), Reading::Reserved);
    assert_eq!(word(Edition::V0_4, "let"), Reading::Keyword);
    assert_eq!(word(Edition::V0_5, "let"), Reading::Changed);
    assert_eq!(word(Edition::V0_5, "const"), Reading::Keyword);
    assert_eq!(word(Edition::V0_5, "var"), Reading::Keyword);
}

#[test]
fn every_name_an_edition_adds_to_the_prelude_is_in_the_ledger() {
    for pair in [TO_0_4, TO_0_5] {
        let (before, after, listed) = of(pair);
        none(&name_problems(before, after, &listed));
    }
}

#[test]
fn every_built_in_method_an_edition_adds_is_in_the_ledger() {
    for pair in [TO_0_4, TO_0_5] {
        let (before, after, listed) = of(pair);
        none(&method_problems(before, after, &listed));
    }
}

#[test]
fn every_variant_an_edition_adds_to_a_closed_kind_is_in_the_ledger() {
    for pair in [TO_0_4, TO_0_5] {
        let (before, after, listed) = of(pair);
        none(&variant_problems(before, after, &listed));
    }
}

/// Checks the generated programs of `pair`.
fn generated(label: &str, pair: Pair) {
    let (before, after, listed) = of(pair);
    let cases = cases(before, after, &listed);
    none(&case_problems(label, pair, &cases));
}

#[test]
fn every_generated_clash_of_edition_0_4_is_in_the_ledger() {
    generated("to-0-4", TO_0_4);
}

#[test]
fn every_generated_clash_of_edition_0_5_is_in_the_ledger() {
    generated("to-0-5", TO_0_5);
}

#[test]
fn every_row_of_the_generator_names_a_clash_of_the_ledger() {
    let ids: BTreeSet<&str> = ledger::LEDGER
        .iter()
        .flat_map(|entry| entry.clashes)
        .map(|clash| clash.id)
        .collect();
    for (id, _) in FORMS {
        assert!(ids.contains(id), "`FORMS` names `{id}`, not in the ledger");
    }
    for (id, reason) in REFUSED_BEFORE {
        assert!(
            ids.contains(id),
            "`REFUSED_BEFORE` names `{id}` ({reason}), not in the ledger"
        );
    }
}

/// Fails unless `problems` is one problem that names `part`.
fn one(problems: &[String], part: &str) {
    assert!(
        problems.len() == 1 && problems[0].contains(part),
        "expected one problem with `{part}`, found {problems:#?}"
    );
}

#[test]
fn a_seeded_word_fails_the_check() {
    let (before, after, listed) = of(TO_0_4);
    let mut seeded = after.clone();
    seeded.words.insert("settle".to_owned(), Reading::Reserved);
    one(&word_problems(before, &seeded, &listed), "`settle`");
    // A contextual word that became reserved, and a reserved word that is a name again.
    let mut seeded = after.clone();
    seeded.words.insert("until".to_owned(), Reading::Reserved);
    let problems = word_problems(before, &seeded, &listed);
    assert_eq!(problems.len(), 2, "{problems:#?}");
    let mut seeded = after.clone();
    seeded.words.insert("within".to_owned(), Reading::Name);
    one(&word_problems(before, &seeded, &listed), "`within`");
}

#[test]
fn a_binding_word_without_its_clash_fails_the_check() {
    let (before, after, mut listed) = of(TO_0_5);
    for l in &mut listed {
        l.clashes
            .retain(|clash| !clash.diagnostic.contains("U7007"));
    }
    one(&word_problems(before, after, &listed), "`let`");
}

#[test]
fn a_seeded_name_fails_the_check() {
    let (before, after, listed) = of(TO_0_5);
    let mut seeded = after.clone();
    seeded.prelude.insert("parse_ratio".to_owned());
    one(&name_problems(before, &seeded, &listed), "`parse_ratio`");
    let mut seeded = after.clone();
    seeded.prelude.remove("parse_f32");
    one(&name_problems(before, &seeded, &listed), "`parse_f32`");
}

#[test]
fn a_seeded_method_fails_the_check() {
    let (before, after, listed) = of(TO_0_5);
    for (receiver, name) in [("Text", "folded"), ("Stack", "drained"), ("Ratio", "abs")] {
        let mut seeded = after.clone();
        seeded
            .methods
            .insert((receiver.to_owned(), name.to_owned()));
        one(
            &method_problems(before, &seeded, &listed),
            &format!("`{receiver}` gains the method `{name}`"),
        );
    }
    let mut seeded = after.clone();
    seeded
        .methods
        .remove(&("Map".to_owned(), "update".to_owned()));
    one(&method_problems(before, &seeded, &listed), "`update`");
}

#[test]
fn a_seeded_variant_fails_the_check() {
    let (before, after, mut listed) = of(TO_0_4);
    let mut seeded = after.clone();
    seeded
        .kinds
        .get_mut("HttpError")
        .unwrap()
        .push("Redirected".to_owned());
    one(
        &variant_problems(before, &seeded, &listed),
        "gains the variant `Redirected`",
    );
    for l in &mut listed {
        l.clashes
            .retain(|clash| clash.id != "0116-interrupted-when");
    }
    one(
        &variant_problems(before, after, &listed),
        "no clash gives U2007 for the variant `Interrupted`",
    );
}

/// The generated programs find a clash that the ledger lost, and one whose code it gets wrong.
#[test]
fn a_generated_program_without_its_clash_fails_the_check() {
    let (before, after, mut listed) = of(TO_0_5);
    for l in &mut listed {
        l.clashes.retain(|clash| clash.id != "0120-type-names");
    }
    let mut lost = cases(before, after, &listed);
    lost.retain(|case| case.name == "Lu" && case.form == Form::Capability);
    // `0120-prelude-names` is left, and it says that the declaration is accepted.
    one(
        &case_problems("lost", TO_0_5, &lost),
        "`0120-prelude-names` says it is accepted",
    );
    for case in &mut lost {
        case.clashes.clear();
    }
    one(
        &case_problems("lost-both", TO_0_5, &lost),
        "no ledger clash covers it",
    );
    static WRONG: Clash = Clash {
        id: "0120-type-names",
        program: "a capability named `Lu`",
        diagnostic: "U0101",
    };
    for case in &mut lost {
        case.clashes = vec![&WRONG];
    }
    one(
        &case_problems("wrong-code", TO_0_5, &lost),
        "`0120-type-names` says U0101",
    );
}

/// A name added to the tables is a program of its own, checked in both editions.
#[test]
fn a_seeded_name_is_a_generated_program() {
    let (before, after, listed) = of(TO_0_5);
    let mut seeded = after.clone();
    seeded.prelude.insert("Ratio".to_owned());
    let made = cases(before, &seeded, &listed);
    let forms = made.iter().filter(|case| case.name == "Ratio").count();
    assert_eq!(forms, 4, "one program for each form of an upper-case name");
}
