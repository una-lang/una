//! A manifest above the build or the checkout does not change the tests (#1560): an `ita.una`
//! of edition 0.4 planted above a temporary fixture changes the edition of an unsealed single
//! file, as the upward search of `spec/30` says, and changes nothing below a seal of
//! `common/hermetic.rs`, for the two failures the stray manifest caused: the U3014 example of
//! `explain_examples` (a single file of edition 0.1, kept here since that text moved to edition
//! 0.5) and the verifier's corpus cross-check on `verification/fn_type_join_not_refined.una`,
//! whose two lists of sites agree in every edition now; `join_whole_function_refuted.una`, whose
//! sites depend on the edition, shows there that the plant is effective. The call sites keep
//! their seals: each test file that writes single files under a temporary directory or reads the
//! corpus calls the helpers as often as it did when #1560 was fixed.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

#[path = "common/hermetic.rs"]
mod hermetic;

use std::path::{Path, PathBuf};

use una_cli::Tier;
use una_diag::Code;

/// The stray manifest of #1560: an `ita.una` of edition 0.4.
const PLANTED: &str = "ita leak\n  version 0.1.0\n  edition 0.4\n";

/// A fresh directory under `CARGO_TARGET_TMPDIR` with [`PLANTED`] in it.
fn planted(name: &str) -> PathBuf {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("ancestor-manifests")
        .join(name);
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("ita.una"), PLANTED).unwrap();
    base
}

/// The failing example of U3014 as its explain text gave it when #1560 was fixed: a single file
/// of edition 0.1, whose `example` declaration needs a host capability. The explain text now
/// shows a package of edition 0.5 (#2648), so the single file is kept here.
const FAILING: &str = "module demo

pub greet(name: Text) -> Unit
  uses @console: Console[print]
=
  @console.print(\"hello {name}\")

example \"a greeting\"
  do greet(\"Ana\")
  expect true
";

/// The fixed example that went with [`FAILING`].
const FIXED: &str = "module demo

handler quiet() for Console
  op print(line) = unit

pub greet(name: Text) -> Unit
  uses @console: Console[print]
=
  @console.print(\"hello {name}\")

example \"a greeting\"
  given @console = quiet()
  do greet(\"Ana\")
  expect performed @console.print
";

/// The codes of `una check` on `file` at tier 0.
fn codes(file: &Path) -> Vec<Code> {
    una_cli::check(file, Tier::Zero)
        .unwrap()
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect()
}

/// The sites where the checker records an obligation and those where tier 1 generates one, for
/// the single file at `path`, as `verification.rs` compares them. The layout that tier 1 is given
/// is edition 0.1's; it normalizes the text of the goals, and no site depends on it.
fn sites(path: &Path) -> (Vec<String>, Vec<String>) {
    let checked = una_cli::check(path, Tier::Zero).unwrap();
    assert_eq!(checked.diagnostics, [], "{}", path.display());
    let obligations = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, || {
                una_verify::obligations(
                    &checked.program,
                    &checked.sources,
                    una_verify::SourceLayout::Joined,
                )
            })
            .unwrap()
            .join()
            .unwrap()
    })
    .unwrap();
    let key = |kind: una_diag::ObligationKind, location: una_diag::Location| {
        format!(
            "{} {}:{}:{}",
            kind.as_str(),
            location.file,
            location.start.line,
            location.start.col
        )
    };
    let mut pending: Vec<String> = checked
        .pending
        .iter()
        .map(|p| key(p.kind, p.location.clone()))
        .collect();
    let mut generated: Vec<String> = Vec::new();
    for obligation in &obligations {
        let spans = if obligation.paths.is_empty() {
            vec![obligation.source]
        } else {
            obligation.paths.clone()
        };
        for span in spans {
            generated.push(key(obligation.kind, checked.sources.location(span)));
        }
    }
    pending.sort();
    pending.dedup();
    generated.sort();
    generated.dedup();
    (pending, generated)
}

#[test]
fn a_planted_manifest_reaches_an_unsealed_file_and_no_sealed_one() {
    let base = planted("explain");
    // Unsealed, the file takes the planted edition 0.4, where the test declaration is written
    // `test` and `example` is an identifier (ADR 0105, amendment of 2026-11-05), so its
    // `example "..."` line is the syntax error U0101 in place of the U3014 of edition 0.1: the
    // failure of #1560, which shows that the plant is effective.
    let unsealed = base.join("unsealed").join("failing.una");
    std::fs::create_dir_all(unsealed.parent().unwrap()).unwrap();
    std::fs::write(&unsealed, FAILING).unwrap();
    let found = codes(&unsealed);
    assert!(found.contains(&Code::U0101), "{found:?}");
    assert!(!found.contains(&Code::U3014), "{found:?}");
    // Sealed, as `explain_examples` writes its examples, it keeps edition 0.1.
    let sealed = base.join("sealed");
    hermetic::seal(&sealed);
    let file = sealed.join("U3014").join("failing.una");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, FAILING).unwrap();
    assert_eq!(codes(&file), [Code::U3014]);
    let file = sealed.join("U3014").join("fixed.una");
    std::fs::write(&file, FIXED).unwrap();
    assert_eq!(codes(&file), []);
    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_sealed_copy_of_the_corpus_ignores_a_planted_manifest() {
    let base = planted("corpus");
    let root = hermetic::checkout_under(&base.join("sealed"), &["tests/conformance"]);
    // Each copy's sites, once the checker and tier 1 agree on them, without the file, whose
    // path is another in each copy: the kind, the line and the column.
    let agreed = |path: &Path| {
        let (pending, generated) = sites(path);
        assert!(!pending.is_empty(), "{}", path.display());
        assert_eq!(pending, generated, "{}", path.display());
        let place = |site: &String| {
            let (kind, at) = site.split_once(' ').unwrap();
            let mut at = at.rsplitn(3, ':');
            let (column, line) = (at.next().unwrap(), at.next().unwrap());
            format!("{kind} {line}:{column}")
        };
        generated.iter().map(place).collect::<Vec<String>>()
    };
    let copies = |name: &str| {
        let case = format!("tests/conformance/verification/{name}.una");
        // Unsealed, the case takes the planted edition 0.4.
        let unsealed = base.join("unsealed").join(format!("{name}.una"));
        std::fs::create_dir_all(unsealed.parent().unwrap()).unwrap();
        std::fs::copy(hermetic::repository().join(&case), &unsealed).unwrap();
        // Sealed, as the runner and `verification.rs` read the corpus, it keeps edition 0.1.
        assert_eq!(
            hermetic::manifest_above(&root.join(&case)),
            Some(base.join("sealed").join("una.toml").canonicalize().unwrap())
        );
        (agreed(&unsealed), agreed(&root.join(&case)))
    };
    // The case of #1560 binds its join to a name with no type, which no edition compares with
    // another type: its sites are the same in both.
    let (unsealed, sealed) = copies("fn_type_join_not_refined");
    assert_eq!(unsealed, sealed);
    // A join in a field has its obligations at the branches from edition 0.3, and at the whole
    // join in edition 0.1 (ADR 0103, amendments of 2026-12-08 and 2026-12-20): the sites show
    // that the plant reaches the unsealed copy and not the sealed one.
    let (unsealed, sealed) = copies("join_whole_function_refuted");
    assert_ne!(unsealed, sealed);
    let of_the_join = "refinement 19:41".to_owned();
    assert!(sealed.contains(&of_the_join), "{sealed:?}");
    assert!(!unsealed.contains(&of_the_join), "{unsealed:?}");
    std::fs::remove_dir_all(&base).unwrap();
}

/// The test files that seal a temporary directory or read a sealed copy of the corpus, with
/// how many calls of `hermetic::seal(`, of `hermetic::checkout(` and of
/// `hermetic::checkout_case(` (a sealed copy of one case, #1652) each holds (#1560). A file
/// that drops one fails here; a new call site is added to the table with the file.
const CALL_SITES: [(&str, usize, usize, usize); 13] = [
    ("cli.rs", 0, 0, 1),
    ("conformance/main.rs", 0, 0, 1),
    ("core_symbols.rs", 0, 0, 1),
    ("demo_scripts.rs", 0, 1, 0),
    ("explain_examples.rs", 1, 0, 0),
    ("native.rs", 3, 0, 0),
    ("recovery.rs", 1, 0, 0),
    ("runtime.rs", 0, 1, 0),
    ("serve_grants.rs", 1, 0, 0),
    ("test_declaration.rs", 1, 1, 0),
    ("unknown_names.rs", 1, 0, 0),
    ("verification.rs", 0, 1, 0),
    ("widening_repairs.rs", 0, 1, 0),
];

#[test]
fn every_call_site_keeps_its_seal() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for (file, seals, checkouts, case_checkouts) in CALL_SITES {
        let text = std::fs::read_to_string(tests.join(file)).unwrap();
        assert_eq!(
            (
                text.matches("hermetic::seal(").count(),
                text.matches("hermetic::checkout(").count(),
                text.matches("hermetic::checkout_case(").count()
            ),
            (seals, checkouts, case_checkouts),
            "{file}: calls of hermetic::seal, hermetic::checkout and hermetic::checkout_case"
        );
    }
}
