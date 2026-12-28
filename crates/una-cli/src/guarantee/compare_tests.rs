//! The comparison over snapshots made by hand: one case per category of `spec/33 §4`, `§6` and
//! `§7` that it reports, what it leaves undecided, and the work it does as a package grows.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{Basis, Category, Change, Comparison, Part, Verdict, compare};
use crate::guarantee::STEPS;
use crate::guarantee::document::{
    Assumption, Authority, Body, Boundary, BoundaryGrant, BoundaryGrants, Ceiling, CheckedSite,
    Condition, Contract, CoreVersion, Coverage, Definition, Facts, Information, LabelFact, Lock,
    ObligationFact, Operation, Policy, PolicyCall, Premise, PremiseUse, Project, ProjectFile,
    Requirement, Sealed, Signature, Site, Snapshot, Tcb, Timing, TrustedModule, UseFact, read,
};
use crate::guarantee::output::{Origin, human, report};
use crate::snapshot::{Fingerprint, Header, PackageId, Symbol, SymbolEntry, SymbolKind, Tool};

fn site(line: u32) -> Site {
    Site {
        file: "src/m.una".to_owned(),
        start: [line, 1],
        end: [line, 9],
    }
}

/// A package whose symbols are the public functions `functions`, each with the fingerprint of
/// its byte.
fn package(functions: &[(&str, u8)]) -> Snapshot {
    let symbols: Vec<Symbol> = functions
        .iter()
        .map(|(name, byte)| symbol(name, [*byte; 32]))
        .collect();
    with_symbols(symbols)
}

fn symbol(name: &str, fingerprint: [u8; 32]) -> Symbol {
    Symbol {
        kind: SymbolKind::Function,
        name: name.to_owned(),
        fingerprint: Fingerprint(fingerprint),
        runs: Vec::new(),
    }
}

fn with_symbols(mut symbols: Vec<Symbol>) -> Snapshot {
    symbols.sort_by(|a, b| a.name.cmp(&b.name));
    let entries = symbols
        .iter()
        .map(|s| SymbolEntry {
            kind: s.kind,
            name: s.name.clone(),
            fingerprint: s.fingerprint,
        })
        .collect();
    let header = Header::new(
        Tool {
            version: "0.6.0".to_owned(),
            solver: None,
        },
        PackageId {
            name: "p".to_owned(),
            version: "1.0.0".to_owned(),
            edition: "0.5".to_owned(),
        },
        "0".repeat(64),
        "2026-12-24".to_owned(),
        entries,
    )
    .unwrap();
    let signatures = symbols
        .iter()
        .map(|s| Signature {
            symbol: s.name.clone(),
            public: true,
            implements: None,
            contract: Value::Null,
            site: site(1),
        })
        .collect();
    Snapshot {
        header,
        symbols,
        body: Body {
            project: Project {
                files: Vec::new(),
                profile: "app".to_owned(),
                max_memory: None,
                grants: Some(Vec::new()),
                boundaries: Vec::new(),
                contracts: Vec::new(),
                trusted: Vec::new(),
                checked_per_module: 0,
                categories: Vec::new(),
                lock: Lock {
                    encoding_version: "una-smt-1".to_owned(),
                    solver: "z3".to_owned(),
                    solver_version: "5.1.0".to_owned(),
                    logic: "QF_UFLIA".to_owned(),
                    step_budget: 5_000_000,
                    random_seed: 0,
                },
                dependencies: Vec::new(),
            },
            core: CoreVersion {
                schema: "una.core/1".to_owned(),
                encoding: "una-smt-1".to_owned(),
            },
            signatures,
            context: Vec::new(),
            obligations: Vec::new(),
            facts: Facts {
                authority: Vec::new(),
                handler_authority: Vec::new(),
                boundary_grants: Vec::new(),
                information: Information {
                    policy_calls: Vec::new(),
                    policies: Vec::new(),
                    timing: Vec::new(),
                },
                escapes: Vec::new(),
                assumptions: Vec::new(),
                premises: Vec::new(),
                tcb: Tcb {
                    trusted_modules: Vec::new(),
                    host_capabilities: Vec::new(),
                },
                requirements: Vec::new(),
                coverage: Coverage {
                    pub_functions: 0,
                    with_ensures: 0,
                    with_derived_from: 0,
                    trivial_ensures: 0,
                },
                out_of_model: Vec::new(),
            },
            approvals: Some(Vec::new()),
        },
    }
}

fn operation(name: &str) -> Operation {
    Operation {
        name: name.to_owned(),
        label: None,
        condition: None,
    }
}

/// The authority of `name`, public, over `@ledger: Ledger[operations]`.
fn authority(name: &str, operations: Vec<Operation>) -> Authority {
    Authority {
        name: name.to_owned(),
        public: true,
        inferred: false,
        uses: vec![UseFact {
            binding: "ledger".to_owned(),
            capability: "Ledger".to_owned(),
            host: false,
            operations,
        }],
        uses_of: Vec::new(),
    }
}

fn condition(term: &str) -> Option<Condition> {
    Some(Condition {
        term: json!({ "kind": "var", "value": term }),
        text: term.to_owned(),
    })
}

fn label(level: u8, text: &str, categories: &[&str]) -> Option<LabelFact> {
    Some(LabelFact {
        level,
        categories: categories.iter().map(|c| (*c).to_owned()).collect(),
        symbols: Vec::new(),
        text: text.to_owned(),
    })
}

fn obligation(declaration: &str, status: &str) -> ObligationFact {
    ObligationFact {
        declaration: declaration.to_owned(),
        id: "ob-1".to_owned(),
        kind: "overflow".to_owned(),
        goal: "x".to_owned(),
        status: status.to_owned(),
        reason: None,
        query: "0".repeat(64),
    }
}

fn checked(declaration: &str, predicate: &str, line: u32) -> CheckedSite {
    CheckedSite {
        declaration: declaration.to_owned(),
        predicate: json!(predicate),
        text: format!("checked(x, {predicate}) else fail Bad"),
        site: site(line),
    }
}

fn requirement(derived: &[&str]) -> Requirement {
    Requirement {
        id: "R_1".to_owned(),
        status: "proposed".to_owned(),
        text: "refunds are bounded".to_owned(),
        source: "human".to_owned(),
        owner: "billing".to_owned(),
        derived: derived.iter().map(|d| (*d).to_owned()).collect(),
        site: site(1),
    }
}

/// Compares, after checking that both sides are snapshots their reader takes.
fn compared(before: &Snapshot, after: &Snapshot) -> Comparison {
    for side in [before, after] {
        assert_eq!(&side.clone().seal().unwrap().snapshot, side);
    }
    compare(before, after).unwrap()
}

/// The part `name` of the analysis of `before` against `after`.
fn part(before: &Snapshot, after: &Snapshot, name: &str) -> Part {
    let parts = compared(before, after).parts;
    parts.into_iter().find(|part| part.part == name).unwrap()
}

/// What each change says, in the report's order: its category, verdict and subjects.
fn found(before: &Snapshot, after: &Snapshot) -> Vec<(&'static str, Verdict, Option<String>)> {
    compared(before, after)
        .changes
        .into_iter()
        .map(|c| (c.category.as_str(), c.verdict, c.current.or(c.baseline)))
        .collect()
}

/// `change` applied to `package`, and the changes of going there and of coming back.
#[track_caller]
fn both_ways(
    package: &Snapshot,
    change: impl FnOnce(&mut Snapshot),
    there: &[(&'static str, Verdict, &str)],
    back: &[(&'static str, Verdict, &str)],
) {
    let mut changed = package.clone();
    change(&mut changed);
    let expected = |rows: &[(&'static str, Verdict, &str)]| -> Vec<_> {
        rows.iter()
            .map(|(category, verdict, subject)| (*category, *verdict, Some((*subject).to_owned())))
            .collect()
    };
    assert_eq!(found(package, &changed), expected(there), "there");
    assert_eq!(found(&changed, package), expected(back), "back");
}

use Verdict::{Change as Reported, Regression, ReviewRequired};

/// An expected change: its category, verdict and subject.
type Row = (&'static str, Verdict, &'static str);

#[test]
fn equal_snapshots_have_no_change_and_the_open_parts_are_named() {
    let package = package(&[("m.f", 1)]);
    let comparison = compared(&package, &package);
    assert!(comparison.changes.is_empty());
    let open: Vec<&str> = comparison
        .parts
        .iter()
        .filter(|part| !part.is_complete())
        .map(|part| part.part)
        .collect();
    assert_eq!(
        open,
        [
            "contracts",
            "definitions",
            "assumptions",
            "contract_locks",
            "information",
            "obligations",
            "requirement.traceability",
            "requirement.tests",
            "specification_quality"
        ]
    );
    assert!(!comparison.passes(), "an open part never passes");
    assert!(comparison.parts.iter().all(|part| part.differs.is_empty()));
}

#[test]
fn a_public_function_that_goes_is_a_regression() {
    let one = package(&[("m.f", 1)]);
    let two = package(&[("m.f", 1), ("m.g", 2)]);
    assert_eq!(
        found(&two, &one),
        [("symbol.public.removed", Regression, Some("m.g".to_owned()))]
    );
    assert_eq!(
        found(&one, &two),
        [("symbol.public.added", Reported, Some("m.g".to_owned()))]
    );
}

#[test]
fn a_renamed_function_is_compared_as_one() {
    let mut before = package(&[("m.f", 1)]);
    let mut after = package(&[("n.g", 1)]);
    before.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    after.body.facts.authority = vec![authority(
        "n.g",
        vec![operation("credit"), operation("debit")],
    )];
    before.body.facts.escapes = vec![checked("m.f", "it > 0", 3)];
    after.body.facts.escapes = vec![checked("n.g", "it > 0", 8)];
    before.body.facts.requirements = vec![requirement(&["m.f"])];
    after.body.facts.requirements = vec![requirement(&["n.g"])];
    let comparison = compared(&before, &after);
    let rows: Vec<(&str, Basis, &str)> = comparison
        .changes
        .iter()
        .map(|c| (c.category.as_str(), c.basis, c.matched))
        .collect();
    assert_eq!(
        rows,
        [
            ("authority.footprint.widened", Basis::Fact, "new"),
            ("authority.uses.widened", Basis::Fact, "renamed"),
            ("symbol.renamed", Basis::Match, "renamed"),
        ]
    );
}

#[test]
fn an_extracted_function_is_reported_and_compared_as_new() {
    let mut before = with_symbols(vec![Symbol {
        runs: vec![Fingerprint([7; 32])],
        ..symbol("m.f", [1; 32])
    }]);
    let mut after = with_symbols(vec![symbol("m.f", [2; 32]), symbol("m.g", [7; 32])]);
    before.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    after.body.facts.authority = vec![
        authority("m.f", vec![operation("credit")]),
        authority("m.g", vec![operation("credit")]),
    ];
    let comparison = compared(&before, &after);
    let rows: Vec<(&str, Verdict, Basis)> = comparison
        .changes
        .iter()
        .map(|c| (c.category.as_str(), c.verdict, c.basis))
        .collect();
    assert_eq!(
        rows,
        [
            ("authority.uses.widened", Regression, Basis::Fact),
            ("symbol.extracted", Reported, Basis::Heuristic),
            ("symbol.public.added", Reported, Basis::Fact),
        ]
    );
}

/// A heuristic match pairs the new function with nothing, so what went is still reported.
#[test]
fn an_extraction_hides_no_function_that_went() {
    let before = with_symbols(vec![
        Symbol {
            runs: vec![Fingerprint([7; 32])],
            ..symbol("m.f", [1; 32])
        },
        symbol("m.h", [3; 32]),
    ]);
    let after = with_symbols(vec![symbol("m.f", [2; 32]), symbol("m.g", [7; 32])]);
    let mut rows = found(&before, &after);
    rows.sort_by_key(|row| row.0);
    assert_eq!(
        rows,
        [
            ("symbol.extracted", Reported, Some("m.g".to_owned())),
            ("symbol.public.added", Reported, Some("m.g".to_owned())),
            ("symbol.public.removed", Regression, Some("m.h".to_owned())),
        ]
    );
}

#[test]
fn authority_that_grows_is_a_regression() {
    let mut package = package(&[("m.f", 1)]);
    package.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    both_ways(
        &package,
        |p| {
            p.body.facts.authority[0].uses[0]
                .operations
                .push(operation("debit"));
        },
        &[
            (
                "authority.footprint.widened",
                Regression,
                "@footprint.Ledger.debit",
            ),
            ("authority.uses.widened", Regression, "m.f"),
        ],
        &[
            (
                "authority.footprint.narrowed",
                Reported,
                "@footprint.Ledger.debit",
            ),
            ("authority.uses.narrowed", Reported, "m.f"),
        ],
    );
    // All of it gone, and `uses of` alone.
    both_ways(
        &package,
        |p| p.body.facts.authority[0].uses_of.push("each".to_owned()),
        &[("authority.uses.widened", Regression, "m.f")],
        &[("authority.uses.narrowed", Reported, "m.f")],
    );
}

#[test]
fn a_private_function_s_authority_is_reported_and_its_exposure_is_a_regression() {
    let mut private = package(&[("m.f", 1)]);
    private.body.signatures[0].public = false;
    let mut wider = private.clone();
    private.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    private.body.facts.authority[0].public = false;
    assert_eq!(
        found(&wider, &private)
            .iter()
            .map(|row| (row.0, row.1))
            .collect::<Vec<_>>(),
        [
            ("authority.footprint.widened", Regression),
            ("authority.uses.widened", Reported)
        ]
    );
    // The same authority, now in reach of every caller.
    wider.body.signatures[0].public = true;
    wider.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    assert_eq!(
        found(&private, &wider)
            .iter()
            .map(|row| (row.0, row.1))
            .collect::<Vec<_>>(),
        [
            ("authority.uses.widened", Regression),
            ("symbol.public.added", Reported)
        ]
    );
}

#[test]
fn a_condition_removed_is_a_regression_and_one_replaced_is_never_unchanged() {
    let mut package = package(&[("m.f", 1)]);
    package.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    let set = |p: &mut Snapshot, term: Option<Condition>| {
        p.body.facts.authority[0].uses[0].operations[0].condition = term;
    };
    both_ways(
        &package,
        |p| set(p, condition("allowed")),
        &[("authority.condition.added", Reported, "m.f")],
        &[("authority.condition.relaxed", Regression, "m.f")],
    );
    set(&mut package, condition("allowed"));
    both_ways(
        &package,
        |p| set(p, condition("known")),
        &[("authority.condition.relaxed", ReviewRequired, "m.f")],
        &[("authority.condition.relaxed", ReviewRequired, "m.f")],
    );
    // The same term, laid out in another way.
    let mut laid_out = package.clone();
    laid_out.body.facts.authority[0].uses[0].operations[0]
        .condition
        .as_mut()
        .unwrap()
        .text = "( allowed )".to_owned();
    assert!(found(&package, &laid_out).is_empty());
}

/// ADR 0094 rule 1: the label is the least that the answers carry, so to lower or remove it
/// opens a flow, and to raise it answers on behalf of more.
#[test]
fn every_difference_of_a_label_is_a_regression() {
    let mut package = package(&[("m.f", 1)]);
    package.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    let set = |p: &mut Snapshot, label: Option<LabelFact>| {
        p.body.facts.authority[0].uses[0].operations[0].label = label;
    };
    both_ways(
        &package,
        |p| set(p, label(1, "internal", &[])),
        &[("authority.label.widened", Regression, "m.f")],
        &[("authority.label.lowered", Regression, "m.f")],
    );
    // A lower level with a new category is no lower label.
    set(&mut package, label(3, "secret", &[]));
    both_ways(
        &package,
        |p| set(p, label(1, "internal[PII]", &["PII"])),
        &[("authority.label.widened", Regression, "m.f")],
        &[("authority.label.widened", Regression, "m.f")],
    );
}

/// Two different weakenings never share an id, so an approval of one never covers the other.
#[test]
fn an_added_operation_s_condition_and_label_are_in_its_change() {
    let bare = package(&[("m.f", 1)]);
    let widened = |condition: Option<Condition>, label: Option<LabelFact>| {
        let mut head = bare.clone();
        let credit = Operation {
            condition,
            label,
            ..operation("credit")
        };
        head.body.facts.authority = vec![authority("m.f", vec![credit])];
        let changes = compared(&bare, &head).changes;
        let change = changes
            .into_iter()
            .find(|change| change.category == Category::UsesWidened);
        change.unwrap()
    };
    let changes = [
        widened(None, None),
        widened(condition("allowed"), None),
        widened(condition("known"), None),
        widened(None, label(1, "internal", &[])),
    ];
    for (index, change) in changes.iter().enumerate() {
        assert!(changes.iter().skip(index + 1).all(|o| o.id != change.id));
    }
    let text = changes[1].after.as_ref().unwrap().to_string();
    assert!(text.contains("allowed"), "{text}");
}

#[test]
fn a_renamed_binding_hides_neither_a_condition_nor_a_label() {
    for public in [true, false] {
        let mut before = package(&[("m.f", 1)]);
        before.body.signatures[0].public = public;
        let mut after = before.clone();
        let guarded = Operation {
            condition: condition("allowed"),
            label: label(1, "internal", &[]),
            ..operation("credit")
        };
        before.body.facts.authority = vec![authority("m.f", vec![guarded])];
        after.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
        after.body.facts.authority[0].uses[0].binding = "l".to_owned();
        before.body.facts.authority[0].public = public;
        after.body.facts.authority[0].public = public;
        let found = found(&before, &after);
        for category in ["authority.condition.relaxed", "authority.label.lowered"] {
            assert!(
                found.contains(&(category, Regression, Some("m.f".to_owned()))),
                "{category}, public {public}: {found:?}"
            );
        }
    }
}

/// A label as `una.core/1` writes it.
fn written(level: &str, categories: &[&str]) -> Value {
    json!({ "level": level, "categories": categories, "symbols": [] })
}

/// A type of the base `base` with `label`, as `una.core/1` writes it.
fn typed(base: &Value, label: &Value) -> Value {
    json!({ "kind": "base", "base": base, "refinements": [], "label": label })
}

fn text_type(label: &Value) -> Value {
    typed(&json!({ "kind": "text" }), label)
}

fn definition(name: &str, definition: Value) -> Definition {
    Definition {
        name: name.to_owned(),
        fingerprint: "0".repeat(64),
        definition,
    }
}

/// The record `m.Contact` of `fields`.
fn record(fields: &[(&str, Value)]) -> Definition {
    let fields: Vec<Value> = fields.iter().map(|(n, ty)| json!([n, ty])).collect();
    definition(
        "m.Contact",
        json!({
            "kind": "data", "name": "Contact", "params": [], "record": true,
            "variants": [{ "name": "Contact", "fields": fields }],
        }),
    )
}

/// The capability `m.Desk` with `op ask(file: param) -> result`, and its `accepts`.
fn desk(param: &Value, result: &Value, accepts: &Value) -> Definition {
    definition(
        "m.Desk",
        json!({
            "kind": "cap", "name": "Desk",
            "ops": [{
                "name": "ask", "params": [["file", param]], "result": result, "fails": null,
                "error": null, "requires": [], "ensures": [], "accepts": accepts,
            }],
        }),
    )
}

const LOWERED: &str = "information.label.lowered";
const RAISED: &str = "information.label.raised";

/// The categories of the changes, and the definitions that the part `information` names.
type Labels = (Vec<&'static str>, Vec<String>);

/// The changes from the definition `before` to `after`, there and back, by category, and the
/// definitions that the part `information` names.
#[track_caller]
fn labels(before: &Definition, after: &Definition) -> [Labels; 2] {
    let side = |definition: &Definition| {
        let mut side = package(&[]);
        side.body.context = vec![definition.clone()];
        side
    };
    let (before, after) = (side(before), side(after));
    [(&before, &after), (&after, &before)].map(|(from, to)| {
        let comparison = compared(from, to);
        for change in &comparison.changes {
            let verdict = if change.category.as_str() == RAISED {
                Reported
            } else {
                Regression
            };
            assert_eq!(change.verdict, verdict);
            assert_eq!(change.category.code(), "UQ9103");
            assert_eq!(change.baseline, change.current);
        }
        let categories = comparison.changes.iter().map(|c| c.category.as_str());
        let information = part(from, to, "information");
        // Labels in bodies and in handlers' parameters are not recorded.
        assert!(!information.is_complete());
        (categories.collect(), information.differs)
    })
}

/// A field's label is joined into every read (`spec/07 §3` rule 1), so removing it opens every
/// flow from the field.
#[test]
fn a_label_lowered_in_a_field_or_an_alias_is_a_regression_and_raised_is_a_change() {
    let public = written("public", &[]);
    let internal = written("internal", &[]);
    let secret = written("secret", &["PII"]);
    let (down, up): (Labels, Labels) = ((vec![LOWERED], vec![]), (vec![RAISED], vec![]));
    let field = |label: &Value| record(&[("phone", text_type(label))]);
    let alias = |label: &Value| {
        let target = text_type(label);
        definition(
            "m.Mobile",
            json!({ "kind": "alias", "name": "Mobile", "params": [], "target": target }),
        )
    };
    let listed = |label: &Value| {
        let list = json!({
            "kind": "named", "module": "std", "name": "List", "args": [text_type(label)],
        });
        record(&[("phones", typed(&list, &public))])
    };
    for (high, low) in [
        (&secret, &public),
        (&secret, &internal),
        (&internal, &public),
    ] {
        for side in [&field as &dyn Fn(&Value) -> Definition, &alias, &listed] {
            let expected = [down.clone(), up.clone()];
            assert_eq!(labels(&side(high), &side(low)), expected);
            assert_eq!(
                labels(&side(high), &side(high)),
                [Labels::default(), Labels::default()]
            );
        }
    }
    // Neither is within the other.
    let other = written("confidential", &["Location"]);
    assert_eq!(
        labels(&field(&secret), &field(&other)),
        [down.clone(), down.clone()]
    );
    // The change names the field, with both labels.
    let mut before = package(&[]);
    let mut after = before.clone();
    before.body.context = vec![field(&secret)];
    after.body.context = vec![field(&public)];
    let change = compared(&before, &after).changes.remove(0);
    assert_eq!(change.current.as_deref(), Some("m.Contact"));
    assert_eq!(
        (change.before, change.after),
        (
            Some(json!({ "position": "phone", "label": "secret[PII]" })),
            Some(json!({ "position": "phone", "label": "public" }))
        )
    );
}

/// What an operation takes and gives: its result as a field, its parameters and `accepts`
/// either way.
#[test]
fn a_label_of_an_operation_or_of_a_function_type_is_compared_by_its_direction() {
    let (public, secret) = (written("public", &[]), written("secret", &[]));
    let (low, high) = (text_type(&public), text_type(&secret));
    let null = Value::Null;
    let (down, up): (Labels, Labels) = ((vec![LOWERED], vec![]), (vec![RAISED], vec![]));
    assert_eq!(
        labels(&desk(&low, &high, &null), &desk(&low, &low, &null)),
        [down.clone(), up]
    );
    let both = [down.clone(), down.clone()];
    assert_eq!(
        labels(&desk(&low, &low, &null), &desk(&high, &low, &null)),
        both
    );
    assert_eq!(
        labels(&desk(&low, &low, &null), &desk(&low, &low, &public)),
        both
    );
    // A field that holds a function: its parameter, its result, and what its `uses` give.
    let function = |param: &Value, result: &Value, gives: Option<&Value>| {
        let mut uses = json!({ "cap": "d", "capability": "Desk", "ops": ["ask"] });
        if let Some(label) = gives {
            uses["gives"] = json!([{ "op": "ask", "label": label }]);
        }
        let ty = json!({
            "kind": "fn", "params": [param], "result": result, "uses": [uses], "fails": null,
            "label": public,
        });
        record(&[("render", ty)])
    };
    let plain = function(&low, &low, None);
    for changed in [
        function(&high, &low, None),
        function(&low, &high, None),
        function(&low, &low, Some(&secret)),
    ] {
        assert_eq!(labels(&plain, &changed), both);
    }
}

/// A label that has nothing to be compared with is named, never passed over.
#[test]
fn a_label_that_only_one_side_has_leaves_its_definition_named() {
    let (public, secret) = (written("public", &[]), written("secret", &[]));
    let one_side: Labels = (vec![], vec!["m.Contact".to_owned()]);
    let named = [one_side.clone(), one_side];
    // The field was renamed, and lost its label.
    assert_eq!(
        labels(
            &record(&[("phone", text_type(&secret))]),
            &record(&[("mobile", text_type(&public))])
        ),
        named
    );
    // A field with no label came: nothing of information flow changed.
    let one = record(&[("phone", text_type(&secret))]);
    let two = record(&[("name", text_type(&public)), ("phone", text_type(&secret))]);
    assert_eq!(labels(&one, &two), [Labels::default(), Labels::default()]);
    // A form that this release does not know.
    let unknown = definition("m.Contact", json!({ "kind": "data", "fields": [] }));
    assert_eq!(labels(&one, &unknown), named);
    // The whole kind.
    let mut before = package(&[]);
    before.body.context = vec![one];
    let after = package(&[]);
    assert_eq!(part(&before, &after, "information").differs, ["m.Contact"]);
    assert!(compared(&before, &after).changes.is_empty());
}

/// What the snapshots record and no change states is named, never passed over.
#[test]
fn what_differs_and_is_not_compared_is_named() {
    let mut before = package(&[("m.f", 1)]);
    before.body.signatures[0].contract = json!({ "ensures": ["paid"] });
    before.body.project.contracts = vec![Contract {
        function: "m.f".to_owned(),
        uses: vec!["@ledger: Ledger[credit]".to_owned()],
    }];
    before.body.facts.assumptions = vec![Assumption {
        capability: "m.Ledger".to_owned(),
        operations: vec!["credit".to_owned()],
        ensures: Vec::new(),
    }];
    before.body.project.files = vec![ProjectFile {
        name: "ita.una".to_owned(),
        digest: "1".repeat(64),
    }];
    before.body.facts.out_of_model = vec!["timing".to_owned()];
    let mut after = before.clone();
    after.body.signatures[0].contract = json!({ "ensures": [] });
    after.body.project.contracts.clear();
    after.body.facts.assumptions[0].ensures = vec!["result > 0".to_owned()];
    after.body.project.files[0].digest = "2".repeat(64);
    after.body.facts.out_of_model.clear();
    after.body.facts.coverage.with_ensures = 1;
    after.body.obligations = vec![obligation("m.f", "proven")];
    let comparison = compared(&before, &after);
    assert!(comparison.changes.is_empty(), "{:?}", comparison.changes);
    for (name, differs) in [
        ("contracts", "m.f"),
        ("contract_locks", "m.f"),
        ("assumptions", "m.Ledger"),
        ("project_files", "ita.una"),
        ("out_of_model", "timing"),
        ("specification_quality", "coverage.with_ensures"),
        ("obligations", "m.f"),
    ] {
        let part = comparison.parts.iter().find(|p| p.part == name).unwrap();
        assert!(!part.is_complete(), "{name}");
        assert_eq!(part.differs, [differs], "{name}");
    }
}

#[test]
fn sides_that_were_not_made_alike_are_not_comparable() {
    let before = package(&[]);
    let mut other = before.clone();
    other.body.core.encoding = "una-smt-2".to_owned();
    for name in ["authority", "escapes", "information"] {
        assert_eq!(part(&before, &other, name).status, "inconclusive", "{name}");
    }
    let mut shared = before.clone();
    shared.body.context = ["a.Store", "b.Store"]
        .into_iter()
        .map(|name| Definition {
            name: name.to_owned(),
            fingerprint: "0".repeat(64),
            definition: json!({ "kind": "cap", "name": "Store" }),
        })
        .collect();
    assert_eq!(part(&shared, &shared, "authority").differs, ["Store"]);
    // One on each side, in different modules.
    let (mut one, mut two) = (shared.clone(), shared.clone());
    one.body.context.truncate(1);
    two.body.context.remove(0);
    assert_eq!(part(&one, &two, "authority").differs, ["Store"]);
    assert!(part(&one, &one, "authority").is_complete());
    let package = PackageId {
        name: "q".to_owned(),
        ..before.header.package().clone()
    };
    let mut another = before.clone();
    another.header = Header::new(
        before.header.tool().clone(),
        package,
        "0".repeat(64),
        "2026-12-24".to_owned(),
        Vec::new(),
    )
    .unwrap();
    assert!(!part(&before, &another, "package").is_complete());
    assert!(part(&before, &before, "package").is_complete());
}

#[test]
fn grants_and_host_capabilities_are_compared_per_capability() {
    let mut package = package(&[]);
    package.body.project.grants = Some(vec!["files:./in:read".to_owned()]);
    package.body.facts.tcb.host_capabilities = vec!["Files".to_owned()];
    both_ways(
        &package,
        |p| {
            p.body.project.grants = Some(vec![
                "console".to_owned(),
                "files:./in:read,write".to_owned(),
            ]);
            p.body.facts.tcb.host_capabilities = vec!["Console".to_owned(), "Files".to_owned()];
        },
        &[
            ("authority.grant.widened", Regression, "@grant.Console"),
            ("authority.grant.widened", Regression, "@grant.Files"),
        ],
        // The grant of `Files` is another one each way: neither text says that it is narrower.
        &[
            ("authority.grant.widened", Regression, "@grant.Files"),
            ("authority.grant.narrowed", Reported, "@grant.Console"),
        ],
    );
    let mut empty = package.clone();
    empty.body.project.grants = Some(Vec::new());
    both_ways(
        &empty,
        |p| p.body.project.grants = None,
        &[("authority.grant.widened", Regression, "@grant.*")],
        &[("authority.grant.narrowed", Reported, "@grant.*")],
    );
}

/// The boundary `module`, which may use `operations` of `Ledger`.
fn boundary(module: &str, operations: &[&str]) -> Boundary {
    Boundary {
        module: module.to_owned(),
        ceiling: vec![Ceiling {
            capability: "Ledger".to_owned(),
            operations: operations.iter().map(|o| (*o).to_owned()).collect(),
        }],
    }
}

#[test]
fn a_ceiling_widened_or_removed_is_a_regression() {
    let boundary = |operations: &[&str]| boundary("m", operations);
    let mut package = package(&[]);
    package.body.project.boundaries = vec![boundary(&["credit"])];
    both_ways(
        &package,
        |p| p.body.project.boundaries = vec![boundary(&["credit", "debit"])],
        &[("authority.ceiling.widened", Regression, "@boundary.m")],
        &[("authority.ceiling.narrowed", Reported, "@boundary.m")],
    );
    both_ways(
        &package,
        |p| p.body.project.boundaries.clear(),
        &[("authority.ceiling.widened", Regression, "@boundary.m")],
        &[("authority.ceiling.added", Reported, "@boundary.m")],
    );
    // A key below the one that covered its module, with more.
    let mut below = package.clone();
    below.body.project.boundaries = vec![Boundary {
        module: "m.n".to_owned(),
        ..boundary(&["credit", "debit"])
    }];
    assert_eq!(
        found(&package, &below)
            .iter()
            .map(|row| (row.0, row.2.clone().unwrap()))
            .collect::<Vec<_>>(),
        [
            ("authority.ceiling.widened", "@boundary.m".to_owned()),
            ("authority.ceiling.widened", "@boundary.m.n".to_owned())
        ]
    );
}

/// What the report says when the function `from` becomes `to` and the boundaries change.
fn moved(
    (from, before): (&str, Vec<Boundary>),
    (to, after): (&str, Vec<Boundary>),
) -> Vec<(&'static str, Verdict, String)> {
    let mut old = package(&[(from, 1)]);
    let mut new = package(&[(to, 1)]);
    old.body.project.boundaries = before;
    new.body.project.boundaries = after;
    let rows = found(&old, &new).into_iter();
    rows.map(|(category, verdict, subject)| (category, verdict, subject.unwrap()))
        .collect()
}

/// ADR 0093 rule 9: a key binds the modules below it, so code that leaves them loses its ceiling
/// though the key did not change.
#[test]
fn code_that_leaves_its_boundary_is_compared_by_what_binds_it() {
    const WIDENED: &str = "authority.ceiling.widened";
    let row = |category, verdict, subject: &str| (category, verdict, subject.to_owned());
    let renamed = |to: &str| row("symbol.renamed", Reported, to);
    let vendor = || boundary("vendor", &["credit"]);

    // Moved out, with the key left in place.
    assert_eq!(
        moved(
            ("vendor.parse.f", vec![vendor()]),
            ("app.parse.f", vec![vendor()])
        ),
        [
            row(WIDENED, Regression, "app.parse.f"),
            renamed("app.parse.f")
        ]
    );
    // A path that only starts with the same letters is not below the key.
    assert_eq!(
        moved(("vendor.f", vec![vendor()]), ("vendorx.f", vec![vendor()])),
        [row(WIDENED, Regression, "vendorx.f"), renamed("vendorx.f")]
    );
    // Moved below a key that allows more, and below one that allows no more.
    for (operations, wider) in [
        (&["credit", "debit"][..], true),
        (&["debit"][..], true),
        (&["credit"][..], false),
        (&[][..], false),
    ] {
        let keys = || vec![boundary("lib", operations), vendor()];
        let mut expected = vec![renamed("lib.f")];
        if wider {
            expected.insert(0, row(WIDENED, Regression, "lib.f"));
        }
        assert_eq!(
            moved(("vendor.f", keys()), ("lib.f", keys())),
            expected,
            "{operations:?}"
        );
    }
    // Moved within the extent, and into one from outside: no widening.
    for (from, to) in [("vendor.a.f", "vendor.b.f"), ("app.f", "vendor.f")] {
        assert_eq!(
            moved((from, vec![vendor()]), (to, vec![vendor()])),
            [renamed(to)]
        );
    }
    // The module and its key renamed, with more: the new key is not called narrower.
    assert_eq!(
        moved(
            ("vendor.f", vec![vendor()]),
            ("lib.f", vec![boundary("lib", &["credit", "debit"])])
        ),
        [
            row(WIDENED, Regression, "@boundary.vendor"),
            row(WIDENED, Regression, "lib.f"),
            row("authority.ceiling.added", Reported, "@boundary.lib"),
            renamed("lib.f")
        ]
    );
}

/// A module below the key is split: one part stays, and the other goes out of the extent.
#[test]
fn a_split_module_shows_the_part_that_lost_its_ceiling() {
    let handler = |name: &str| Symbol {
        kind: SymbolKind::HandlerOperation,
        ..symbol(name, [3; 32])
    };
    let mut before = with_symbols(vec![
        symbol("vendor.parse.f", [1; 32]),
        symbol("vendor.parse.g", [2; 32]),
        handler("vendor.parse.h.credit"),
    ]);
    before.body.project.boundaries = vec![boundary("vendor", &["credit"])];
    let mut after = with_symbols(vec![
        symbol("vendor.parse.f", [1; 32]),
        symbol("app.text.g", [2; 32]),
        handler("app.text.h.credit"),
    ]);
    after.body.project.boundaries = before.body.project.boundaries.clone();
    let changes = compared(&before, &after).changes;
    let widened: Vec<&Change> = changes
        .iter()
        .filter(|change| change.category == Category::CeilingWidened)
        .collect();
    let subjects: BTreeSet<&str> = widened
        .iter()
        .map(|change| change.current.as_deref().unwrap())
        .collect();
    assert_eq!(
        subjects,
        BTreeSet::from(["app.text.g", "app.text.h.credit"])
    );
    for change in widened {
        assert_eq!(change.verdict, Regression);
        assert_eq!(
            change.before,
            Some(json!({ "boundary": "vendor", "ceiling": ["Ledger.credit"] }))
        );
        assert_eq!(change.after, None);
    }
}

/// Code that was moved and edited at once matches nothing, so whether it lost its ceiling is not
/// known: the part is open, and names it.
#[test]
fn bound_code_that_is_gone_beside_new_code_with_more_leaves_authority_open() {
    let side = |name: &str, fingerprint: u8, boundaries: Vec<Boundary>| {
        let mut side = package(&[(name, fingerprint)]);
        side.body.project.boundaries = boundaries;
        side
    };
    let keys = |operations: &[&str]| vec![boundary("lib", operations), boundary("v", &["credit"])];
    let before = side("v.f", 1, keys(&["credit"]));
    // The new code has no ceiling, a wider one, an equal one, or the one of its old module.
    for (name, operations, open) in [
        ("app.f", &["credit"][..], true),
        ("lib.f", &["credit", "debit"][..], true),
        ("lib.f", &["credit"][..], false),
        ("v.g", &["credit"][..], false),
    ] {
        let part = part(&before, &side(name, 2, keys(operations)), "authority");
        assert_eq!(part.is_complete(), !open, "{name}, {operations:?}");
        assert_eq!(
            part.differs.iter().any(|gone| gone == "v.f"),
            open,
            "{name}"
        );
    }
    // Two functions of one body match nothing, even when they are not edited.
    let shared = |names: [&str; 2]| {
        let mut side = package(&[(names[0], 1), (names[1], 1)]);
        side.body.project.boundaries = keys(&["credit"]);
        side
    };
    let part = part(
        &shared(["v.f", "v.g"]),
        &shared(["app.f", "app.g"]),
        "authority",
    );
    assert_eq!(part.status, "partial");
    assert_eq!(part.differs, ["v.f", "v.g"]);
}

/// What the calls grant `boundary`: each operation of `Ledger`, its provider and its handler.
fn granted(boundary: &str, grants: &[(&str, &str, Option<&str>)]) -> BoundaryGrants {
    let mut grants: Vec<BoundaryGrant> = grants
        .iter()
        .map(|(operations, provider, handler)| BoundaryGrant {
            capability: "Ledger".to_owned(),
            provider: (*provider).to_owned(),
            handler: handler.map(str::to_owned),
            operations: operations.split(' ').map(str::to_owned).collect(),
        })
        .collect();
    grants.sort_by(|a, b| (&a.provider, &a.handler).cmp(&(&b.provider, &b.handler)));
    BoundaryGrants {
        boundary: boundary.to_owned(),
        grants,
    }
}

const GRANTED_MORE: &str = "authority.boundary_grant.widened";
const GRANTED_LESS: &str = "authority.boundary_grant.narrowed";

/// ADR 0093 rule 16: a grant within the ceiling is still more than the boundary had.
#[test]
fn a_boundary_that_is_granted_more_or_by_another_is_a_regression() {
    const SUBJECT: &str = "@boundary.vendor";
    let mut base = package(&[("vendor.f", 1)]);
    base.body.project.boundaries = vec![boundary("vendor", &["credit", "debit"])];
    let with = |grants: &[(&str, &str, Option<&str>)]| {
        let mut side = base.clone();
        side.body.facts.boundary_grants = vec![granted("vendor", grants)];
        side
    };
    let more = [(GRANTED_MORE, Regression, SUBJECT)];
    let less = [(GRANTED_LESS, Reported, SUBJECT)];
    let other = [more[0], less[0]];
    let (binding, narrowed) = ("binding", "narrowed binding");
    let grants = |side: &Snapshot| side.body.facts.boundary_grants.clone();
    let one = with(&[("credit", binding, None)]);
    let cases: [(Snapshot, &[Row], &[Row]); 7] = [
        // Another operation, and the first grant of all.
        (
            with(&[("credit debit", binding, None)]),
            &more[..],
            &less[..],
        ),
        (base.clone(), &less, &more),
        // A binding that became a narrowed one, and one beside it, which is another provider.
        (with(&[("credit", narrowed, None)]), &less, &other),
        (
            with(&[("credit", binding, None), ("credit", narrowed, None)]),
            &more,
            &less,
        ),
        // One operation narrowed, and one more.
        (with(&[("credit debit", narrowed, None)]), &other, &other),
        (with(&[("credit", "handler", Some("m.h"))]), &other, &other),
        (one.clone(), &[], &[]),
    ];
    for (after, there, back) in cases {
        both_ways(
            &one,
            |p| p.body.facts.boundary_grants = grants(&after),
            there,
            back,
        );
    }
    let handled = |name: &str| with(&[("credit", "handler", Some(name))]);
    both_ways(&handled("m.h"), |p| *p = handled("m.k"), &other, &other);
    assert!(part(&one, &with(&[]), "boundary_grants").is_complete());
}

#[test]
fn a_renamed_handler_is_the_same_provider() {
    let side = |handler: &str| {
        let mut side = with_symbols(vec![Symbol {
            kind: SymbolKind::HandlerOperation,
            ..symbol(&format!("{handler}.credit"), [3; 32])
        }]);
        side.body.facts.boundary_grants =
            vec![granted("vendor", &[("credit", "handler", Some(handler))])];
        side
    };
    let found = found(&side("m.h"), &side("m.k"));
    assert_eq!(
        found,
        [("symbol.renamed", Reported, Some("m.k.credit".to_owned()))]
    );
}

/// A grant that goes with what bound the code says nothing of what the code is granted now, so
/// it is named and is no `narrowed`.
#[test]
fn a_grant_that_goes_with_its_boundary_is_not_called_narrower() {
    let side = |function: &str, keys: &[&str], grants: bool| {
        let mut side = package(&[(function, 1)]);
        side.body.project.boundaries = keys.iter().map(|k| boundary(k, &["credit"])).collect();
        if grants {
            side.body.facts.boundary_grants = vec![granted("v.a", &[("credit", "binding", None)])];
        }
        side
    };
    let before = side("v.a.f", &["v", "v.a"], true);
    for (after, narrowed) in [
        // The call went, and what bounds the code did not.
        (side("v.a.f", &["v", "v.a"], false), true),
        // Only the wider entry, no entry, and code that left the module.
        (side("v.a.f", &["v"], false), false),
        (side("v.a.f", &[], false), false),
        (side("app.f", &["v", "v.a"], false), false),
    ] {
        let changes = found(&before, &after);
        assert_eq!(
            changes.iter().any(|row| row.0 == GRANTED_LESS),
            narrowed,
            "{changes:?}"
        );
        let part = part(&before, &after, "boundary_grants");
        assert_eq!(part.is_complete(), narrowed);
        let named: &[&str] = if narrowed {
            &[]
        } else {
            &["@boundary.v.a: Ledger.credit by a binding"]
        };
        assert_eq!(part.differs, named);
    }
    // A split: each module is below its old entry's key.
    let deep = side("v.a.b.f", &["v.a"], true);
    let split = side("v.a.b.f", &["v.a.b"], false);
    assert!(part(&deep, &split, "boundary_grants").is_complete());
}

/// The host premises, `H1` over `reads` of `Files` and `H5` over `labeled`.
fn premises(reads: &[&str], labeled: &[(&str, &str, u8)]) -> Vec<Premise> {
    let mut labeled: Vec<PremiseUse> = labeled
        .iter()
        .map(|(symbol, operation, level)| PremiseUse {
            symbol: Some((*symbol).to_owned()),
            capability: "Ledger".to_owned(),
            host: false,
            operation: (*operation).to_owned(),
            label: label(*level, &format!("level {level}"), &[]),
        })
        .collect();
    labeled.sort();
    let reads = reads
        .iter()
        .map(|operation| PremiseUse {
            symbol: None,
            capability: "Files".to_owned(),
            host: true,
            operation: (*operation).to_owned(),
            label: None,
        })
        .collect();
    [("H1", reads), ("H5", labeled)]
        .into_iter()
        .map(|(id, uses)| Premise {
            id: id.to_owned(),
            uses,
        })
        .collect()
}

#[test]
fn a_premise_that_rests_on_a_new_use_is_a_regression() {
    const ADDED: &str = "trusted.premise.added";
    const REMOVED: &str = "trusted.premise.removed";
    let mut base = package(&[("m.f", 1), ("m.g", 2)]);
    base.body.facts.premises = premises(&[], &[("m.f", "credit", 1)]);
    let (h1, h5) = ("@premise.H1", "@premise.H5");
    let one = [(ADDED, Regression, h5), (REMOVED, Reported, h5)];
    let cases: [(Vec<Premise>, &[Row], &[Row]); 7] = [
        (
            premises(&["read"], &[("m.f", "credit", 1)]),
            &[(ADDED, Regression, h1)][..],
            &[(REMOVED, Reported, h1)][..],
        ),
        // The same use by a second binding, and by another function.
        (
            premises(&[], &[("m.f", "credit", 1), ("m.f", "credit", 1)]),
            &one[..1],
            &one[1..],
        ),
        (
            premises(&[], &[("m.f", "credit", 1), ("m.g", "credit", 1)]),
            &one[..1],
            &one[1..],
        ),
        // Another label, another operation, another function.
        (premises(&[], &[("m.f", "credit", 2)]), &one, &one),
        (premises(&[], &[("m.f", "debit", 1)]), &one, &one),
        (premises(&[], &[("m.g", "credit", 1)]), &one, &one),
        (base.body.facts.premises.clone(), &[], &[]),
    ];
    for (after, there, back) in cases {
        both_ways(&base, |p| p.body.facts.premises = after, there, back);
    }
    assert!(part(&base, &base, "premises").is_complete());
    // A premise that only one side's model has.
    let mut fewer = base.clone();
    fewer.body.facts.premises.remove(0);
    assert_eq!(part(&base, &fewer, "premises").differs, ["H1"]);
}

#[test]
fn a_renamed_function_makes_no_new_use_of_a_premise_and_a_new_one_does() {
    let side = |name: &str, fingerprint: u8| {
        let mut side = package(&[(name, fingerprint)]);
        side.body.facts.premises = premises(&[], &[(name, "credit", 1)]);
        side
    };
    let before = side("m.f", 1);
    let premise = |after: &Snapshot| -> Vec<&'static str> {
        let rows = found(&before, after).into_iter().map(|row| row.0);
        rows.filter(|c| c.starts_with("trusted.premise")).collect()
    };
    assert!(premise(&side("n.g", 1)).is_empty());
    assert_eq!(
        premise(&side("n.g", 2)),
        ["trusted.premise.added", "trusted.premise.removed"]
    );
}

/// The build report names a capability without its module when it is the only one of its name.
#[test]
fn a_grant_or_a_use_of_a_name_that_two_modules_declare_is_not_compared_as_one() {
    let side = |module: &str| {
        let mut side = package(&[]);
        let ledger = json!({ "kind": "cap", "name": "Ledger", "ops": [] });
        side.body.context = vec![definition(&format!("{module}.Ledger"), ledger)];
        side.body.facts.boundary_grants = vec![granted("vendor", &[("credit", "binding", None)])];
        side.body.facts.premises = premises(&[], &[("m.f", "credit", 1)]);
        side
    };
    for name in ["boundary_grants", "premises"] {
        let part = part(&side("a"), &side("b"), name);
        assert_eq!(
            (part.status, part.reason),
            ("partial", Some("unknown_construct"))
        );
        assert_eq!(part.differs, ["Ledger"]);
        assert!(self::part(&side("a"), &side("a"), name).is_complete());
    }
}

/// Many functions that leave one boundary, and as many boundaries: linear work.
#[test]
fn the_work_of_moved_code_grows_with_the_code() {
    let work = |size: usize| {
        let side = |root: &str| {
            let symbols = (0..size).map(|index| {
                let mut fingerprint = [0; 32];
                fingerprint[..8].copy_from_slice(&u64::try_from(index).unwrap().to_be_bytes());
                symbol(&format!("{root}.n{index:06}.f"), fingerprint)
            });
            let mut side = with_symbols(symbols.collect());
            side.body.project.boundaries = (0..size)
                .map(|index| boundary(&format!("vendor.n{index:06}"), &["credit"]))
                .collect();
            side
        };
        let (before, after) = (side("vendor"), side("app"));
        STEPS.with(|steps| steps.set(0));
        let comparison = compare(&before, &after).unwrap();
        assert_eq!(comparison.changes.len(), 2 * size);
        STEPS.with(std::cell::Cell::get)
    };
    let (small, large) = (work(100), work(800));
    assert!(small >= 100, "{small}");
    assert!(large <= 8 * small, "{small} then {large}");
}

/// A package's `Clock` replaced by the host's of the same name is another operation.
#[test]
fn the_footprint_tells_the_host_s_capability_from_the_package_s() {
    let mut before = package(&[("m.f", 1)]);
    before.body.facts.authority = vec![authority("m.f", vec![operation("credit")])];
    let mut after = before.clone();
    after.body.facts.authority[0].uses[0].host = !before.body.facts.authority[0].uses[0].host;
    let found = found(&before, &after);
    for row in [
        ("authority.footprint.widened", Regression),
        ("authority.footprint.narrowed", Reported),
    ] {
        let subject = Some("@footprint.Ledger.credit".to_owned());
        assert!(found.contains(&(row.0, row.1, subject)), "{found:?}");
    }
}

#[test]
fn trust_added_or_changed_is_a_regression() {
    let trusted = |digest: &str| TrustedModule {
        module: "m".to_owned(),
        lines: 3,
        digest: digest.to_owned(),
    };
    let mut package = package(&[]);
    both_ways(
        &package,
        |p| p.body.facts.tcb.trusted_modules = vec![trusted("a")],
        &[("trusted.module.added", Regression, "@module.m")],
        &[("trusted.module.removed", Reported, "@module.m")],
    );
    package.body.facts.tcb.trusted_modules = vec![trusted("a")];
    both_ways(
        &package,
        |p| p.body.facts.tcb.trusted_modules = vec![trusted("b")],
        &[("trusted.module.changed", Regression, "@module.m")],
        &[("trusted.module.changed", Regression, "@module.m")],
    );
}

#[test]
fn escapes_are_a_multiset_per_symbol() {
    let mut package = package(&[("m.f", 1), ("m.g", 2)]);
    package.body.facts.escapes = vec![checked("m.f", "it > 0", 3)];
    // A second one with the same predicate counts, and so does the first in another function.
    both_ways(
        &package,
        |p| {
            p.body.facts.escapes = vec![
                checked("m.f", "it > 0", 3),
                checked("m.f", "it > 0", 4),
                checked("m.g", "it > 0", 9),
            ];
        },
        &[
            ("escape.checked.added", Regression, "m.f"),
            ("escape.checked.added", Regression, "m.g"),
        ],
        &[
            ("escape.checked.removed", Reported, "m.f"),
            ("escape.checked.removed", Reported, "m.g"),
        ],
    );
    // One that moved in the file, and a test's, whose name no symbol has.
    both_ways(
        &package,
        |p| {
            p.body.facts.escapes = vec![
                checked("m.f", "it > 0", 30),
                checked("@test.m.a refund", "it > 0", 40),
            ];
        },
        &[("escape.checked.added", Regression, "@test.m.a refund")],
        &[("escape.checked.removed", Reported, "@test.m.a refund")],
    );
    both_ways(
        &package,
        |p| p.body.project.checked_per_module = 2,
        &[("escape.budget.raised", Regression, "@package")],
        &[("escape.budget.lowered", Reported, "@package")],
    );
}

#[test]
fn information_flow_that_opens_is_a_regression() {
    let mut package = package(&[("m.f", 1)]);
    let policy = |owner: &str| Policy {
        name: "m.reveal".to_owned(),
        from: json!("secret"),
        to: json!("public"),
        via: "m.hash".to_owned(),
        purpose: "audit".to_owned(),
        owner: owner.to_owned(),
    };
    package.body.facts.information.policies = vec![policy("privacy")];
    both_ways(
        &package,
        |p| {
            p.body.facts.information.policy_calls = vec![PolicyCall {
                declaration: "m.f".to_owned(),
                policy: "m.reveal".to_owned(),
                text: "reveal(masked)".to_owned(),
                site: site(4),
            }];
        },
        &[("information.declassification.added", Regression, "m.f")],
        &[("information.declassification.removed", Reported, "m.f")],
    );
    // The same policy, of another value: a call that the baseline did not have.
    let call = |text: &str| {
        vec![PolicyCall {
            declaration: "m.f".to_owned(),
            policy: "m.reveal".to_owned(),
            text: text.to_owned(),
            site: site(4),
        }]
    };
    let mut masked = package.clone();
    masked.body.facts.information.policy_calls = call("reveal(masked)");
    let other = [
        ("information.declassification.added", Regression, "m.f"),
        ("information.declassification.removed", Reported, "m.f"),
    ];
    both_ways(
        &masked,
        |p| p.body.facts.information.policy_calls = call("reveal(key)"),
        &other,
        &other,
    );
    both_ways(
        &package,
        |p| p.body.facts.information.policies = vec![policy("sales")],
        &[("information.policy.changed", Regression, "m.reveal")],
        &[("information.policy.changed", Regression, "m.reveal")],
    );
    both_ways(
        &package,
        |p| p.body.facts.information.policies.clear(),
        &[("information.policy.removed", Reported, "m.reveal")],
        &[("information.policy.added", Reported, "m.reveal")],
    );
    both_ways(
        &package,
        |p| p.body.project.categories = vec!["PII".to_owned()],
        &[("information.category.added", Reported, "@label.PII")],
        &[("information.category.removed", Regression, "@label.PII")],
    );
    both_ways(
        &package,
        |p| {
            p.body.facts.information.timing = ["", "m.f"]
                .into_iter()
                .map(|function| Timing {
                    function: function.to_owned(),
                    construct: "for ever within".to_owned(),
                    label: "internal".to_owned(),
                    site: site(5),
                })
                .collect();
        },
        &[
            ("information.timing.added", Regression, "@package"),
            ("information.timing.added", Regression, "m.f"),
        ],
        &[
            ("information.timing.removed", Reported, "@package"),
            ("information.timing.removed", Reported, "m.f"),
        ],
    );
}

#[test]
fn each_lock_field_and_the_edition_are_regressions() {
    let package = package(&[]);
    both_ways(
        &package,
        |p| {
            p.body.project.lock.step_budget = 1;
            p.body.project.lock.solver_version = "5.2.0".to_owned();
        },
        &[
            ("toolchain.lock.changed", Regression, "@lock.solver_version"),
            ("toolchain.lock.changed", Regression, "@lock.step_budget"),
        ],
        &[
            ("toolchain.lock.changed", Regression, "@lock.solver_version"),
            ("toolchain.lock.changed", Regression, "@lock.step_budget"),
        ],
    );
}

#[test]
fn a_changed_profile_or_memory_limit_is_a_regression_each() {
    let package = package(&[]);
    const CHANGED: (&str, Verdict, &str) = ("toolchain.profile.changed", Regression, "@package");
    both_ways(
        &package,
        |p| p.body.project.profile = "systems".to_owned(),
        &[CHANGED],
        &[CHANGED],
    );
    both_ways(&package, |_| (), &[], &[]);
    let mut both = package.clone();
    both.body.project.profile = "systems".to_owned();
    both.body.project.max_memory = Some(256);
    let changes = compared(&package, &both).changes;
    let values: Vec<(&Value, &Value)> = changes
        .iter()
        .map(|c| (c.before.as_ref().unwrap(), c.after.as_ref().unwrap()))
        .collect();
    assert_eq!(values.len(), 2);
    for (before, after) in [
        (json!({ "profile": "app" }), json!({ "profile": "systems" })),
        (json!({ "max_memory": null }), json!({ "max_memory": 256 })),
    ] {
        assert!(values.contains(&(&before, &after)), "{values:?}");
    }
    assert_ne!(changes[0].id, changes[1].id);
    assert!(part(&package, &both, "profile").is_complete());
}

#[test]
fn another_verifier_is_reported_and_does_not_block_by_itself() {
    let package = package(&[]);
    let mut other = package.clone();
    let mut tool = other.header.tool().clone();
    let mut id = other.header.package().clone();
    tool.version = "0.7.0".to_owned();
    id.edition = "0.6".to_owned();
    other.header = Header::new(
        tool,
        id,
        "0".repeat(64),
        "2026-12-24".to_owned(),
        Vec::new(),
    )
    .unwrap();
    let comparison = compared(&package, &other);
    assert!(comparison.verifier_changed);
    let rows: Vec<(&str, Verdict)> = comparison
        .changes
        .iter()
        .map(|c| (c.category.as_str(), c.verdict))
        .collect();
    assert_eq!(
        rows,
        [
            ("toolchain.edition.changed", Regression),
            ("toolchain.verifier.changed", Reported)
        ]
    );
}

#[test]
fn a_requirement_is_compared_part_by_part() {
    let mut package = package(&[("m.f", 1), ("m.g", 2)]);
    both_ways(
        &package,
        |p| p.body.facts.requirements = vec![requirement(&[])],
        &[("requirement.added", Reported, "@requirement.R_1")],
        &[("requirement.removed", Regression, "@requirement.R_1")],
    );
    package.body.facts.requirements = vec![requirement(&["m.f"])];
    both_ways(
        &package,
        |p| {
            let requirement = &mut p.body.facts.requirements[0];
            requirement.status = "active".to_owned();
            requirement.text = "refunds are not bounded".to_owned();
            requirement.source = "policy \"P\"".to_owned();
            requirement.owner = "sales".to_owned();
            requirement.derived = vec!["m.g".to_owned()];
        },
        &[
            ("requirement.activated", Regression, "@requirement.R_1"),
            (
                "requirement.derivation.lost",
                Regression,
                "@requirement.R_1",
            ),
            ("requirement.source.changed", Regression, "@requirement.R_1"),
            ("requirement.text.changed", Regression, "@requirement.R_1"),
            ("requirement.derivation.added", Reported, "@requirement.R_1"),
            ("requirement.owner.changed", Reported, "@requirement.R_1"),
        ],
        &[
            ("requirement.deactivated", Regression, "@requirement.R_1"),
            (
                "requirement.derivation.lost",
                Regression,
                "@requirement.R_1",
            ),
            ("requirement.source.changed", Regression, "@requirement.R_1"),
            ("requirement.text.changed", Regression, "@requirement.R_1"),
            ("requirement.derivation.added", Reported, "@requirement.R_1"),
            ("requirement.owner.changed", Reported, "@requirement.R_1"),
        ],
    );
}

#[test]
fn a_policy_file_is_compared_by_digest() {
    let package = package(&[]);
    let file = |name: &str| {
        vec![ProjectFile {
            name: name.to_owned(),
            digest: "1".repeat(64),
        }]
    };
    both_ways(
        &package,
        |p| p.body.project.files = file("quality.toml"),
        &[("policy.quality.changed", ReviewRequired, "@package")],
        &[("policy.quality.changed", ReviewRequired, "@package")],
    );
    let mut approved = package.clone();
    approved.body.project.files = file("guarantees.toml");
    approved.body.approvals = None;
    let comparison = compared(&package, &approved);
    assert_eq!(
        comparison.changes[0].category,
        Category::ApprovalsChanged,
        "{:?}",
        comparison.changes
    );
    // UQ9201 always blocks, and this change never does (`spec/32 §15` rule 5).
    assert_eq!(comparison.changes[0].category.code(), "UQ9202");
    assert_eq!(comparison.changes[0].verdict, Reported);
    assert_eq!(Category::QualityChanged.code(), "UQ9201");
    let approvals = comparison.parts.iter().find(|p| p.part == "approvals");
    assert!(!approvals.unwrap().is_complete());
}

#[test]
fn an_unproven_obligation_leaves_the_analysis_open() {
    let package = package(&[]);
    let mut other = package.clone();
    other.body.obligations = vec![obligation("m.f", "unknown")];
    let part = part(&package, &other, "check");
    assert_eq!(part.status, "partial");
    assert!(part.reason.is_some() && part.detail.is_some());
}

#[test]
fn every_change_has_its_own_id() {
    let mut before = package(&[("m.f", 1)]);
    before.body.facts.authority = vec![authority(
        "m.f",
        vec![operation("credit"), operation("debit")],
    )];
    for operation in &mut before.body.facts.authority[0].uses[0].operations {
        operation.condition = condition("allowed");
    }
    let mut after = before.clone();
    for operation in &mut after.body.facts.authority[0].uses[0].operations {
        operation.condition = None;
    }
    after.body.facts.escapes = vec![checked("m.f", "it > 0", 3), checked("m.f", "it > 0", 4)];
    let changes: Vec<Change> = compared(&before, &after).changes;
    assert_eq!(changes.len(), 4);
    for (index, change) in changes.iter().enumerate() {
        assert!(changes.iter().skip(index + 1).all(|o| o.id != change.id));
    }
}

#[test]
fn a_snapshot_is_read_only_as_it_is_written() {
    let mut package = package(&[("m.f", 1)]);
    package.body.facts.escapes = vec![checked("m.f", "it > 0 \u{202e}", 3)];
    let sealed = package.seal().unwrap();
    assert_eq!(sealed.text.lines().count(), 1);
    assert!(!sealed.text.contains('\u{202e}'), "written as an escape");
    let refused = |text: String| read(text.into_bytes()).unwrap_err().to_string();
    let text = &sealed.text;
    let edits = [
        // A key left out, which would read as `null`.
        text.replace("\"max_memory\":null,", ""),
        text.replace("\"max_memory\":null", "\"max_memory\":null,\"extra\":1"),
        text.replace("\"max_memory\":null", "\"max_memory\": null"),
        text.replace("una.guarantee-snapshot/1", "una.guarantee-snapshot/2"),
        text.replace("\"date\":\"2026-12-24\"", "\"date\":\"2026-02-30\""),
        text.trim_end().to_owned(),
        format!("{text}\n"),
        "[".repeat(100_000),
    ];
    for edited in edits {
        assert_ne!(&edited, text, "the edit applies");
        assert!(!refused(edited).is_empty());
    }
    // Approvals that would read as compared, and an operation written twice.
    let mut hidden = sealed.snapshot.clone();
    hidden.body.project.files = vec![ProjectFile {
        name: "guarantees.toml".to_owned(),
        digest: "1".repeat(64),
    }];
    assert!(hidden.seal().unwrap_err().to_string().contains("approvals"));
    let mut repeated = sealed.snapshot.clone();
    repeated.body.facts.authority = vec![authority(
        "m.f",
        vec![operation("credit"), operation("credit")],
    )];
    assert!(repeated.seal().unwrap_err().to_string().contains("uses"));
    let mut provided = sealed.snapshot.clone();
    provided.body.facts.boundary_grants = vec![granted("v", &[("debit credit", "binding", None)])];
    let error = provided.seal().unwrap_err().to_string();
    assert!(error.contains("boundary_grants"), "{error}");
    let mut twice = sealed.snapshot;
    twice.body.project.grants = Some(vec!["console".to_owned(), "console".to_owned()]);
    assert!(twice.seal().unwrap_err().to_string().contains("grants"));
}

/// Two packages whose every fact differs or repeats with `size`, read, compared and written:
/// the work is linear in the size (ADR 0128, "Complexity"), counted, not timed. Set members
/// and bytes count, so a scan inside one lookup would show.
#[test]
fn the_work_grows_with_the_facts_and_not_with_their_square() {
    let side = |size: usize, prefix: &str, operations: &[&str]| {
        let name = |index: usize| format!("m.{prefix}{index:06}");
        let each =
            |text: &str| -> Vec<String> { (0..size).map(|i| format!("{text}{i:06}")).collect() };
        let mut symbols: Vec<Symbol> = (0..size)
            .map(|index| {
                let mut fingerprint = [0; 32];
                fingerprint[..8].copy_from_slice(&u64::try_from(index).unwrap().to_be_bytes());
                symbol(&name(index), fingerprint)
            })
            .collect();
        symbols.push(symbol("m.zz", [255; 32]));
        let mut snapshot = with_symbols(symbols);
        let facts = &mut snapshot.body.facts;
        facts.authority = (0..size)
            .map(|index| {
                let operations = operations.iter().map(|o| operation(o)).collect();
                authority(&name(index), operations)
            })
            .collect();
        // One function that uses as many operations.
        let many = each("op").iter().map(|o| operation(o)).collect();
        facts.authority.push(authority("m.zz", many));
        facts.escapes = (0..size)
            .map(|index| checked(&name(index), "it > 0", 1))
            .collect();
        facts.boundary_grants = each("v")
            .iter()
            .map(|boundary| granted(boundary, &[("credit", "binding", None)]))
            .collect();
        let names: Vec<String> = (0..size).map(name).collect();
        let uses: Vec<(&str, &str, u8)> = names.iter().map(|n| (n.as_str(), "credit", 1)).collect();
        facts.premises = premises(&[], &uses);
        facts.requirements = each("R_")
            .into_iter()
            .enumerate()
            .map(|(index, id)| Requirement {
                id,
                ..requirement(&[name(index).as_str()])
            })
            .collect();
        facts.information.policies = each("m.p")
            .into_iter()
            .map(|name| Policy {
                name,
                from: json!("secret"),
                to: json!("public"),
                via: "m.hash".to_owned(),
                purpose: "audit".to_owned(),
                owner: "privacy".to_owned(),
            })
            .collect();
        snapshot.body.project.grants = Some(each("files:./"));
        snapshot.body.project.categories = each("C");
        snapshot.body.obligations = (0..size)
            .map(|index| obligation(&name(index), "proven"))
            .collect();
        snapshot.body.context = each("m.K")
            .into_iter()
            .map(|name| Definition {
                name,
                fingerprint: "0".repeat(64),
                definition: json!({ "kind": "data" }),
            })
            .collect();
        snapshot
    };
    let work = |size: usize| {
        let before = side(size, "a", &["credit"]);
        let after = side(size, "b", &["credit", "debit"]);
        STEPS.with(|steps| steps.set(0));
        let before = before.seal().unwrap();
        let after = after.seal().unwrap();
        let sealed = STEPS.with(std::cell::Cell::get);
        let comparison = compare(&before.snapshot, &after.snapshot).unwrap();
        // One renamed and one widened per function, and one operation in the footprint.
        assert_eq!(comparison.changes.len(), 2 * size + 1);
        (sealed, STEPS.with(std::cell::Cell::get) - sealed)
    };
    let (small, large) = (work(100), work(800));
    for (small, large) in [(small.0, large.0), (small.1, large.1)] {
        assert!(small >= 100, "{small}");
        // Eight times the facts; what does not grow only lowers the ratio.
        assert!(large <= 8 * small, "{small} then {large}");
    }
}

/// `spec/33 §10.2` rule 1: every string of a package or of a snapshot is escaped. Each field
/// takes the same text once plain and once with a line feed, an escape sequence and a
/// direction mark: the report has the same lines, and holds no hidden character.
#[test]
fn no_name_or_text_writes_a_line_or_a_control_character_in_the_report() {
    let full = |mark: &str| -> (Snapshot, Snapshot) {
        let m = |text: &str| format!("{text}{mark}outcome: pass");
        let build = |digest: &str, on: bool| {
            let function = m("m.f");
            let mut s = with_symbols(vec![
                symbol(&function, [1; 32]),
                symbol(&m(if on { "m.g" } else { "m.h" }), [2; 32]),
            ]);
            s.header = Header::new(
                Tool {
                    version: m(digest),
                    solver: Some(m("solver")),
                },
                PackageId {
                    name: m(digest),
                    version: m("1"),
                    edition: m(digest),
                },
                "0".repeat(64),
                "2026-12-24".to_owned(),
                s.header.symbols().to_vec(),
            )
            .unwrap();
            for signature in &mut s.body.signatures {
                signature.site.file = m("src");
                signature.contract = json!(m(digest));
            }
            let project = &mut s.body.project;
            project.files = vec![ProjectFile {
                name: m("ita.una"),
                digest: m(digest),
            }];
            project.profile = m(digest);
            project.grants = Some(vec![m(digest)]);
            project.boundaries = vec![Boundary {
                module: m("m"),
                ceiling: vec![Ceiling {
                    capability: m(digest),
                    operations: vec![m("op")],
                }],
            }];
            project.contracts = vec![Contract {
                function: m(digest),
                uses: vec![m("uses")],
            }];
            project.categories = vec![m(digest)];
            project.lock.solver = m(digest);
            s.body.context = vec![Definition {
                name: m(digest),
                fingerprint: m("0"),
                definition: json!({ "kind": m("data") }),
            }];
            s.body.obligations = vec![ObligationFact {
                goal: m(digest),
                ..obligation(&function, "unknown")
            }];
            let facts = &mut s.body.facts;
            let mut uses = authority(
                &function,
                vec![Operation {
                    name: m("op"),
                    label: label(u8::from(on), &m(digest), &[&m("PII")]),
                    condition: condition(&m(digest)),
                }],
            );
            uses.uses[0].binding = m(digest);
            uses.uses[0].capability = m("Cap");
            uses.uses_of = vec![m(digest)];
            facts.authority = vec![uses];
            facts.escapes = vec![CheckedSite {
                text: m(digest),
                ..checked(&function, &m(digest), 1)
            }];
            facts.information.policies = vec![Policy {
                name: m("m.p"),
                from: json!(m("secret")),
                to: json!(m("public")),
                via: m("via"),
                purpose: m(digest),
                owner: m(digest),
            }];
            facts.information.policy_calls = vec![PolicyCall {
                declaration: function.clone(),
                policy: m("m.p"),
                text: m(digest),
                site: site(2),
            }];
            facts.information.timing = vec![Timing {
                function,
                construct: m(digest),
                label: m("internal"),
                site: site(3),
            }];
            facts.assumptions = vec![Assumption {
                capability: m(digest),
                operations: Vec::new(),
                ensures: vec![m("e")],
            }];
            facts.boundary_grants = vec![BoundaryGrants {
                boundary: m(digest),
                grants: vec![BoundaryGrant {
                    capability: m("Cap"),
                    provider: m("handler"),
                    handler: Some(m(digest)),
                    operations: vec![m("op")],
                }],
            }];
            facts.premises = vec![Premise {
                id: m("H5"),
                uses: vec![PremiseUse {
                    symbol: Some(m(digest)),
                    capability: m("Cap"),
                    host: on,
                    operation: m("op"),
                    label: label(1, &m(digest), &[]),
                }],
            }];
            facts.tcb.trusted_modules = vec![TrustedModule {
                module: m(digest),
                lines: 1,
                digest: m("0"),
            }];
            facts.tcb.host_capabilities = vec![m(digest)];
            facts.requirements = vec![Requirement {
                id: m("R"),
                status: m(digest),
                text: m(digest),
                source: m(digest),
                owner: m(digest),
                derived: vec![m(digest)],
                site: site(4),
            }];
            facts.out_of_model = vec![m(digest)];
            s
        };
        (build("a", false), build("b", true))
    };
    let shown = |mark: &str| {
        let (before, after) = full(mark);
        let (before, after): (Sealed, Sealed) = (before.seal().unwrap(), after.seal().unwrap());
        let comparison = compare(&before.snapshot, &after.snapshot).unwrap();
        let origin = |path: &str| Origin {
            path: format!("{path}{mark}outcome: pass"),
            kind: "snapshot",
        };
        let (from, to) = (origin("a.json"), origin("b.json"));
        let document = report(
            &comparison,
            (&before, &from),
            (&after, &to),
            crate::snapshot::this_tool(),
            "2026-12-24",
        );
        human(&document, &comparison)
    };
    let plain = shown(" ");
    let marked = shown("\n\u{1b}[31m\r\u{202e}");
    assert_eq!(
        plain.lines().count(),
        marked.lines().count(),
        "{plain}\n{marked}"
    );
    assert!(
        marked
            .chars()
            .all(|c| c == '\n' || !una_diag::text::hidden(c)),
        "{marked}"
    );
    let outcomes = marked.lines().filter(|line| line.starts_with("outcome: "));
    assert_eq!(outcomes.count(), 1, "{marked}");
    // The first line never reads as no difference while a part is open.
    let first = plain.lines().next().unwrap();
    assert!(first.starts_with("guarantee diff: block, "), "{first}");
    assert!(first.contains("; not compared: "), "{first}");
}
