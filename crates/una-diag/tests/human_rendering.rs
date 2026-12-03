//! Human rendering of diagnostics (`spec/13 §1`).

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeMap;

use pretty_assertions::assert_eq;
use serde_json::json;
use una_diag::{
    Binding, Code, Counterexample, Diagnostic, Location, ObligationKind, ObligationRef,
    ObligationStatus, Position, Related, Repair, render_human,
};

const FILE: &str = "src/postcondition_refuted.una";

const SOURCE: &str = "module postcondition_refuted

pub sold_out(remaining: Int) -> Bool
  requires remaining >= 0
  ensures remaining < 1 implies result == true
=
  remaining < 0
";

fn location(start: (u32, u32), end: (u32, u32)) -> Location {
    Location {
        file: FILE.to_owned(),
        start: Position {
            line: start.0,
            col: start.1,
        },
        end: Position {
            line: end.0,
            col: end.1,
        },
    }
}

fn sources() -> BTreeMap<String, String> {
    BTreeMap::from([(FILE.to_owned(), SOURCE.to_owned())])
}

/// A refuted postcondition over `SOURCE`, with every optional part present.
fn refuted() -> Diagnostic {
    let mut diagnostic = Diagnostic::error(
        Code::U5001,
        "postcondition of sold_out is refuted",
        location((7, 3), (7, 16)),
    );
    diagnostic.related.push(Related {
        location: location((5, 11), (5, 47)),
        message: "ensures clause".to_owned(),
    });
    diagnostic.obligation = Some(ObligationRef {
        id: "ob-0123456789ab".to_owned(),
        kind: ObligationKind::Postcondition,
        goal: "remaining < 1 implies result == true".to_owned(),
        status: ObligationStatus::Refuted,
    });
    diagnostic.counterexample = Some(Counterexample {
        bindings: vec![
            Binding {
                name: "remaining".to_owned(),
                value: json!(0),
                label: None,
            },
            Binding {
                name: "result".to_owned(),
                value: json!(false),
                label: None,
            },
        ],
        unavailable: None,
    });
    diagnostic.repairs.push(Repair {
        widens: None,
        rank: 1,
        escape: None,
        description: "compare with 1 or adjust the ensures clause".to_owned(),
        edit: None,
    });
    diagnostic
}

#[test]
fn renders_source_excerpts_without_color() {
    insta::assert_snapshot!(
        "refuted_with_source",
        render_human(&[refuted()], &sources(), false)
    );
}

#[test]
fn falls_back_to_plain_text_without_the_source() {
    insta::assert_snapshot!(
        "refuted_without_source",
        render_human(&[refuted()], &BTreeMap::new(), false)
    );
}

#[test]
fn falls_back_to_plain_text_when_a_position_is_outside_the_source() {
    let mut diagnostic = refuted();
    diagnostic.related[0].location.start.line = 99;
    let rendered = render_human(&[diagnostic], &sources(), false);
    assert!(rendered.starts_with("[U5001] Error: postcondition of sold_out is refuted\n"));
    assert!(rendered.contains("src/postcondition_refuted.una:99:11"));
}

#[test]
fn a_counterexample_without_values_says_so_in_text_and_json() {
    // #668: a refutation whose solver gave no values says so, never an empty model. #855: the
    // human note is fixed, since the solver's message names internal symbols; the message stays
    // in the `--json` document.
    let mut diagnostic = refuted();
    diagnostic.counterexample = Some(Counterexample {
        bindings: Vec::new(),
        unavailable: Some("line 12 column 14: unknown constant".to_owned()),
    });
    let rendered = render_human(std::slice::from_ref(&diagnostic), &BTreeMap::new(), false);
    assert!(
        rendered
            .contains("counterexample: not available (the solver gave no values for the model)"),
        "{rendered}"
    );
    assert!(!rendered.contains("unknown constant"), "{rendered}");
    assert_eq!(
        serde_json::to_value(&diagnostic).unwrap()["counterexample"],
        json!({ "bindings": [], "unavailable": "line 12 column 14: unknown constant" })
    );
}

#[test]
fn renders_nothing_for_no_diagnostics() {
    assert_eq!(render_human(&[], &sources(), false), "");
}

#[test]
fn accepts_a_position_just_past_the_end_of_the_file() {
    let diagnostic = Diagnostic::error(
        Code::U0101,
        "unexpected end of file",
        location((8, 1), (8, 1)),
    );
    let rendered = render_human(&[diagnostic], &sources(), false);
    assert!(rendered.starts_with("[U0101] Error: unexpected end of file\n"));
}

#[test]
fn color_is_opt_in() {
    let plain = render_human(&[refuted()], &sources(), false);
    let colored = render_human(&[refuted()], &sources(), true);
    assert!(!plain.contains('\u{1b}'));
    assert!(colored.contains('\u{1b}'));
}

#[test]
fn a_limit_is_a_note_of_the_plain_text() {
    // #2156: the bound a refused input passed, in the human output as in the JSON form.
    let mut diagnostic = una_diag::Diagnostic::error(
        una_diag::Code::U7016,
        "una lsp dropped a message of the editor: a message nested deeper than 127 arrays and objects (MAX_DEPTH)",
        location((1, 1), (1, 1)),
    );
    diagnostic.primary.file = String::new();
    diagnostic.limit = Some(una_diag::Limit {
        name: "MAX_DEPTH".to_owned(),
        bound: 127,
        seen: Some(128),
    });
    let rendered = render_human(std::slice::from_ref(&diagnostic), &BTreeMap::new(), false);
    assert!(
        rendered.contains("  note: limit MAX_DEPTH is 127, and 128 was seen\n"),
        "{rendered}"
    );
    diagnostic.limit = Some(una_diag::Limit {
        name: "MAX_CONTENT_LENGTH".to_owned(),
        bound: 67_108_864,
        seen: None,
    });
    let rendered = render_human(&[diagnostic], &BTreeMap::new(), false);
    assert!(
        rendered.contains(
            "  note: limit MAX_CONTENT_LENGTH is 67108864, and a value that does not fit in 64 bits was seen\n"
        ),
        "{rendered}"
    );
}

/// The hidden characters of #2603: an OSC title, BEL, a CSI, NUL, the C1 CSI, a right-to-left
/// override, the C1 next line, a carriage return and a line feed.
const HIDDEN: &str = "\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\r\n";
const HIDDEN_ESCAPED: &str = r"\u{1b}]0;T\u{7}\u{1b}[2J\u{0}\u{9b}\u{202e}\u{85}\u{d}\u{a}";

/// The characters of `rendered` that a terminal acts on, but the line feed.
fn raw(rendered: &str) -> Vec<char> {
    rendered
        .chars()
        .filter(|&c| c != '\n' && una_diag::text::hidden(c))
        .collect()
}

/// A refutation whose every text holds [`HIDDEN`]: message, related message, repair, goal,
/// binding, file name and source.
fn hostile() -> (Diagnostic, BTreeMap<String, String>) {
    let file = format!("src/a{HIDDEN}.una");
    let mut diagnostic = refuted();
    diagnostic.message = format!("unknown key `{HIDDEN}` in [package]");
    diagnostic.primary.file.clone_from(&file);
    diagnostic.related[0].location.file.clone_from(&file);
    diagnostic.related[0].message = format!("ensures {HIDDEN}");
    diagnostic.repairs[0].description = format!("write {HIDDEN}");
    if let Some(obligation) = &mut diagnostic.obligation {
        obligation.goal = format!("goal {HIDDEN}");
    }
    if let Some(counterexample) = &mut diagnostic.counterexample {
        counterexample.bindings[0].name = format!("name{HIDDEN}");
        counterexample.bindings[0].value = json!(format!("value{HIDDEN}"));
    }
    let source = SOURCE.replace("remaining < 0", "remaining < \u{1b}\u{202e}\u{7}0");
    (diagnostic, BTreeMap::from([(file, source)]))
}

/// #2603: no text of a diagnostic reaches the terminal raw, with excerpts or without; each is
/// escaped, the excerpt shows U+FFFD and keeps its offsets, and the JSON form stays exact.
#[test]
fn text_from_outside_the_toolchain_is_never_rendered_raw() {
    let (diagnostic, sources) = hostile();
    for (sources, color) in [(&sources, false), (&BTreeMap::new(), false)] {
        let rendered = render_human(std::slice::from_ref(&diagnostic), sources, color);
        assert_eq!(raw(&rendered), [], "{rendered}");
        for part in [
            format!("unknown key `{HIDDEN_ESCAPED}` in [package]"),
            format!("ensures {HIDDEN_ESCAPED}"),
            format!("write {HIDDEN_ESCAPED}"),
            format!("goal {HIDDEN_ESCAPED}"),
            format!("name{HIDDEN_ESCAPED} = value{HIDDEN_ESCAPED}"),
            format!("src/a{HIDDEN_ESCAPED}.una"),
        ] {
            assert!(rendered.contains(&part), "{part} not in {rendered}");
        }
    }
    let excerpt = render_human(std::slice::from_ref(&diagnostic), &sources, false);
    assert!(
        excerpt.contains("remaining < \u{fffd}\u{fffd}\u{fffd}0"),
        "{excerpt}"
    );
    // With colors, the only escapes are ariadne's own color sequences.
    let colored = render_human(std::slice::from_ref(&diagnostic), &sources, true);
    assert!(!colored.contains("\u{1b}]") && !colored.contains("\u{1b}[2J"));
    assert!(!colored.contains(['\u{7}', '\u{0}', '\u{9b}', '\u{202e}', '\u{85}', '\r']));
    let document = serde_json::to_value(&diagnostic).unwrap();
    assert_eq!(
        document["message"],
        json!(format!("unknown key `{HIDDEN}` in [package]"))
    );
}

/// A file name with ESC and one with the six characters `\u{1b}` never escape alike (#2603):
/// each keeps its own excerpt, and neither is printed raw.
#[test]
fn file_names_never_escape_alike() {
    let mut diagnostic = refuted();
    diagnostic.primary.file = "src/a\u{1b}.una".to_owned();
    diagnostic.related[0].location.file = r"src/a\u{1b}.una".to_owned();
    let sources = BTreeMap::from([
        ("src/a\u{1b}.una".to_owned(), SOURCE.to_owned()),
        (r"src/a\u{1b}.una".to_owned(), SOURCE.to_owned()),
    ]);
    let rendered = render_human(&[diagnostic], &sources, false);
    assert!(
        rendered.contains(r"src/a\u{1b}.una:7:3")
            && rendered.contains(r"src/a\u{5c}u{1b}.una:5:11"),
        "{rendered}"
    );
    assert_eq!(raw(&rendered), [], "{rendered}");
}
