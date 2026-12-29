//! The edition ledger (ADR 0121 rule 9): its shape, its words against the lexer's tables, and
//! the guide's list of the constructs of the preview editions against it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;

use una_diag::Code;
use una_project::Edition;
use una_project::ledger::{Construct, Entry, LEDGER, in_edition};

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn each_entry_is_at_the_index_of_its_construct() {
    // `Construct::entry` is an index into the table, so the order of the two must agree.
    for (index, entry) in LEDGER.iter().enumerate() {
        assert_eq!(entry.id as usize, index, "{}", entry.name);
        assert!(std::ptr::eq(entry.id.entry(), entry), "{}", entry.name);
    }
    assert_eq!(Construct::ReflectWhen as usize, LEDGER.len() - 1);
}

#[test]
fn the_ledger_is_ordered_and_well_formed() {
    let mut names = BTreeSet::new();
    let mut clashes = BTreeSet::new();
    let changelog = std::fs::read_to_string(repository().join("CHANGELOG.md")).unwrap();
    for pair in LEDGER.windows(2) {
        assert!(
            (pair[0].edition, pair[0].record) <= (pair[1].edition, pair[1].record),
            "{} before {}: the ledger is ordered by edition, then record",
            pair[0].name,
            pair[1].name
        );
    }
    for entry in &LEDGER {
        // Only a construct of a preview edition after `0.3` has an entry (ADR 0121 rule 13).
        assert!(
            entry.edition.is_preview() && entry.edition >= Edition::V0_4,
            "{}",
            entry.name
        );
        assert!(names.insert(entry.name), "{} twice", entry.name);
        let number = entry.record.strip_prefix("ADR ").unwrap();
        assert!(
            number.len() == 4 && number.chars().all(|c| c.is_ascii_digit()),
            "{}: {}",
            entry.name,
            entry.record
        );
        assert!(
            repository().join("docs/adr").read_dir().unwrap().any(|f| f
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(number)),
            "{}: no record {number}",
            entry.name
        );
        assert!(entry.spec.starts_with("spec/"), "{}", entry.name);
        for clash in entry.clashes {
            assert!(
                clash.id.starts_with(&format!("{number}-")),
                "{}: the clash id {} names another record",
                entry.name,
                clash.id
            );
            assert!(clashes.insert(clash.id), "{} twice", clash.id);
        }
        for code in entry.codes {
            assert!(Code::from_str(code).is_ok(), "{}: {code}", entry.name);
        }
        for release in std::iter::once(&entry.landed).chain(entry.changed) {
            // The release that lands `const` and `var` is the one U7007 names (ADR 0137 rule
            // 1), and the first construct of edition 0.6 lands in v0.6.1; until a release is
            // cut, its entries are under the changelog's `Unreleased`.
            let pending = (*release == una_syntax::keywords::LET_CHANGED_IN
                || *release == "v0.6.1")
                && changelog.contains("\n## Unreleased\n");
            assert!(
                pending || changelog.contains(&format!("\n## {release}\n")),
                "{}: {release} is no release of the changelog",
                entry.name
            );
        }
    }
}

#[test]
fn const_and_var_landed_in_the_release_that_u7007_names() {
    // ADR 0137 rules 1 and 12: the entry names `const` and `var` as reserved keywords, `let` as
    // the changed form, and the release of U7007's message.
    let entry = Construct::ConstVar.entry();
    assert_eq!(entry.edition, Edition::V0_5);
    assert_eq!(entry.reserved, &["const", "var"]);
    assert_eq!(entry.landed, una_syntax::keywords::LET_CHANGED_IN);
    assert!(entry.clashes.iter().any(|clash| clash.id == "0137-let"
        && clash.program.contains("`let`")
        && clash.diagnostic.starts_with("U7007")));
    for word in entry.reserved {
        assert_eq!(
            una_syntax::Keyword::from_word_in(word, una_syntax::KeywordSet::V0_5)
                .map(una_syntax::Keyword::as_str),
            Some(*word)
        );
    }
}

#[test]
fn the_reserved_words_of_edition_0_4_are_those_of_the_lexer() {
    // ADR 0121 rule 11: a keyword the lexer reserves for edition 0.4 has its ledger entry. The
    // rows of `async` and `await` change only their message, so they are no construct's.
    let lexer: BTreeSet<&str> = una_syntax::keywords::RESERVED_IN_0_4
        .iter()
        .filter(|(_, message)| message.starts_with("reserved for edition 0.4"))
        .map(|(word, _)| *word)
        .collect();
    let ledger: BTreeSet<&str> = in_edition(Edition::V0_4)
        .flat_map(|entry| entry.reserved.iter().copied())
        .collect();
    assert_eq!(lexer, ledger);
}

#[test]
fn a_package_sees_the_constructs_of_its_preview_and_those_before() {
    for edition in [Edition::V0_1, Edition::V0_2, Edition::V0_3] {
        assert_eq!(in_edition(edition).count(), 0, "{edition:?}");
    }
    let four: Vec<&str> = in_edition(Edition::V0_4).map(|e| e.name).collect();
    assert!(
        four.contains(&"for ever") && !four.contains(&"sum"),
        "{four:?}"
    );
    let five = in_edition(Edition::V0_5).count();
    let six: Vec<&str> = in_edition(Edition::V0_6)
        .skip(five)
        .map(|e| e.name)
        .collect();
    assert_eq!(six, ["when in reflect"]);
    assert_eq!(in_edition(Edition::V0_6).count(), LEDGER.len());
    // ADR 0120's amendment of 2026-12-10 settled the accumulation order (L, KB), the ledger's
    // last unsettled point, as ADR 0121 rule 15 requires before the edition becomes stable.
    for construct in [Construct::Sum, Construct::Dot, Construct::MatrixKernels] {
        assert!(construct.entry().unsettled.is_empty(), "{construct:?}");
    }
    let unsettled: Vec<&str> = LEDGER
        .iter()
        .flat_map(|entry| entry.unsettled.iter().map(|point| point.name))
        .collect();
    assert_eq!(unsettled, Vec::<&str>::new());
}

/// A row of the guide's list: edition, construct, record and unsettled points.
type Row = (String, String, String, Vec<String>);

fn row(entry: &Entry) -> Row {
    (
        entry.edition.name().to_owned(),
        entry.name.to_owned(),
        entry.record.to_owned(),
        entry.unsettled.iter().map(|u| u.name.to_owned()).collect(),
    )
}

#[test]
fn the_guide_lists_the_constructs_of_the_ledger() {
    // ADR 0121 rule 9: "A test checks that the guide's list and the ledger agree."
    let page =
        std::fs::read_to_string(repository().join("docs/guide/configure/package/edition.md"))
            .unwrap();
    let edition = page
        .split("\n## Edition\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("the guide's edition page has an Edition part");
    let header = "| Edition | Construct | Record | Unsettled points |";
    let table = edition
        .split_once(header)
        .map(|(_, rest)| rest)
        .expect("the Edition part has the list of the constructs");
    let mut guide: Vec<Row> = Vec::new();
    for line in table.lines().skip(2) {
        if !line.starts_with('|') {
            break;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        assert_eq!(cells.len(), 4, "{line}");
        let unquote = |cell: &str| cell.trim_matches('`').to_owned();
        let unsettled = if cells[3] == "none" {
            Vec::new()
        } else {
            cells[3].split("; ").map(str::to_owned).collect()
        };
        guide.push((
            unquote(cells[0]),
            unquote(cells[1]),
            cells[2].to_owned(),
            unsettled,
        ));
    }
    let ledger: Vec<Row> = LEDGER.iter().map(row).collect();
    assert_eq!(guide, ledger, "the guide's list and the ledger disagree");
}

/// The entries whose guide page is not yet on `main`, or is on `main` without an `## Edition`
/// part, with the cards that write it (ADR 0121 rule 15, item 2). The list only shrinks: an
/// entry leaves it in the change that makes its page pass, and no entry may join it.
const PENDING_GUIDE_PAGES: &[(Construct, &str)] = &[
    // `docs/guide/tasks-and-time.md` has no `## Edition` part (N13a, #2915); #2932 adds the
    // `limiter` section to it.
    (Construct::StdTime, "#2915"),
    (Construct::Within, "#2915"),
    (Construct::FirstOf, "#2915"),
    (Construct::TasksStart, "#2915"),
    (Construct::Limiter, "#2932, #2915"),
    // `docs/guide/serving-http.md` has no `## Edition` part (N13b, #2917).
    (Construct::HttpServer, "#2917"),
    // `docs/guide/language/types/collections.md` is on `dev/guide-collections-0-5` (#2930; N13c,
    // #2918).
    // `docs/guide/language/types/numbers.md` is on `dev/guide-numeric-0-5` (#2931; N13c, #2918).
];

/// The pending list when the check landed (2026-12-10, #2916). `PENDING_GUIDE_PAGES` stays a
/// subset of it; this list is never edited.
const PENDING_WHEN_THE_CHECK_LANDED: &[Construct] = &[
    Construct::StdTime,
    Construct::Within,
    Construct::FirstOf,
    Construct::TasksStart,
    Construct::Limiter,
    Construct::HttpServer,
    Construct::Collections,
    Construct::MapUpdate,
    Construct::Dense,
    Construct::ArgumentLabels,
    Construct::Decimal,
    Construct::Sum,
    Construct::Dot,
    Construct::MatrixKernels,
    Construct::SimdName,
    Construct::F32,
    Construct::Complex,
];

/// Why the guide page `page`, a path under `guide`, does not serve as an entry's page: it is
/// not named, it does not exist, or it has no `## Edition` part outside a code block.
fn guide_page_fault(guide: &std::path::Path, page: &str) -> Option<String> {
    if page.is_empty() {
        return Some("names no guide page".to_owned());
    }
    if !page.ends_with(".md") || page.starts_with('/') || page.split('/').any(|p| p == "..") {
        return Some(format!("names `{page}`, not a page under docs/guide/"));
    }
    let Ok(text) = std::fs::read_to_string(guide.join(page)) else {
        return Some(format!("names `{page}`, which does not exist"));
    };
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if !in_code && line.trim_end() == "## Edition" {
            return None;
        }
    }
    Some(format!("names `{page}`, which has no `## Edition` part"))
}

#[test]
fn each_entry_names_a_guide_page_with_an_edition_part() {
    // ADR 0121 rule 15, item 2: "every ledger entry has ... its guide page with its Edition
    // part". Every entry names its page, pending or not.
    let guide = repository().join("docs/guide");
    let pending: BTreeSet<Construct> = PENDING_GUIDE_PAGES.iter().map(|(c, _)| *c).collect();
    let mut faults = Vec::new();
    let mut stale = Vec::new();
    for entry in &LEDGER {
        assert!(
            !entry.guide.is_empty(),
            "{}: names no guide page",
            entry.name
        );
        match (
            guide_page_fault(&guide, entry.guide),
            pending.contains(&entry.id),
        ) {
            (Some(fault), false) => faults.push(format!("{}: {fault}", entry.name)),
            (None, true) => stale.push(entry.name),
            _ => {}
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
    assert!(
        stale.is_empty(),
        "the guide pages of {stale:?} now pass: remove them from PENDING_GUIDE_PAGES"
    );
}

#[test]
fn the_pending_guide_pages_only_shrink() {
    let baseline: BTreeSet<Construct> = PENDING_WHEN_THE_CHECK_LANDED.iter().copied().collect();
    assert_eq!(baseline.len(), 17, "the baseline is never edited");
    let mut seen = BTreeSet::new();
    for (construct, cards) in PENDING_GUIDE_PAGES {
        assert!(seen.insert(*construct), "{construct:?} twice");
        assert!(
            baseline.contains(construct),
            "{construct:?} joined the pending guide pages: write its page instead"
        );
        assert!(cards.starts_with('#'), "{construct:?}: cite its cards");
    }
    assert!(PENDING_GUIDE_PAGES.len() <= baseline.len());
}

#[test]
fn a_guide_page_fails_when_missing_or_without_its_edition_part() {
    // The seeded faults: no page named, a missing page, a page without `## Edition` (only in a
    // code block, or under another heading), and a page that passes.
    let guide = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ledger-guide-pages");
    let _ = std::fs::remove_dir_all(&guide);
    std::fs::create_dir_all(guide.join("language")).unwrap();
    std::fs::write(
        guide.join("language/plain.md"),
        "# Plain\n\n## Forms\n\n### Edition\n\nEdition `0.5`.\n",
    )
    .unwrap();
    std::fs::write(
        guide.join("language/fenced.md"),
        "# Fenced\n\n```markdown\n## Edition\n```\n",
    )
    .unwrap();
    std::fs::write(
        guide.join("language/good.md"),
        "# Good\n\n## Forms\n\n## Edition\n\nEdition `0.5`, a preview.\n",
    )
    .unwrap();
    let fault = |page| guide_page_fault(&guide, page);
    assert!(fault("").unwrap().contains("names no guide page"));
    assert!(
        fault("language/missing.md")
            .unwrap()
            .contains("does not exist")
    );
    assert!(
        fault("language/plain.md")
            .unwrap()
            .contains("no `## Edition`")
    );
    assert!(
        fault("language/fenced.md")
            .unwrap()
            .contains("no `## Edition`")
    );
    assert!(
        fault("../guide/language/good.md")
            .unwrap()
            .contains("not a page")
    );
    assert_eq!(fault("language/good.md"), None);
    std::fs::remove_dir_all(&guide).unwrap();
}
