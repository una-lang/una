//! What the editor shows when the search for a manifest refuses a document (#2616): before,
//! the server published an empty list, so a module below a broken manifest, and the open
//! manifest itself, showed no problem. A refused root now shows its refusal on each of its open
//! documents, as one diagnostic with no code, the text of `una check`'s usage error; an open
//! manifest shows its own diagnostics, named relative to its directory, `una.toml` too.

// Tests may unwrap freely (compiler/conventions.md §1).
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use una_diag::{Code, Diagnostic, Location, Position};
use una_lsp::{Checked, Server, Workspace};

/// The usage error of `una check` for a module below the broken `/pkg/ita.una`.
const REFUSAL: &str = "cannot read `/pkg/ita.una`: it is a manifest with errors, so it cannot \
                       choose the edition of the loose file below it, and the default edition \
                       is not assumed either: 1:1: the head has no `edition` line (U7008)";

/// A workspace in which `/pkg/ita.una` and `/pkg/una.toml` have errors, so the search for a
/// manifest refuses every file of `/pkg`, each its own root, as `una lsp` makes it; and in
/// which `/ok/src/app.una` belongs to the valid package `/ok`.
struct Refusing;

impl Workspace for Refusing {
    fn check_stack_bytes(&self) -> usize {
        2 * 1024 * 1024
    }

    fn root(&self, file: &Path) -> PathBuf {
        if file.starts_with("/ok") {
            PathBuf::from("/ok")
        } else {
            file.to_owned()
        }
    }

    fn check(
        &self,
        root: &Path,
        overlay: &BTreeMap<PathBuf, String>,
        _solve: bool,
        _cancel: &Arc<AtomicBool>,
    ) -> Checked {
        let own = |name: &str, code: Code, message: &str| {
            let text = overlay.get(root).cloned().unwrap_or_default();
            let at = Location {
                file: name.to_owned(),
                start: Position { line: 1, col: 1 },
                end: Position { line: 1, col: 4 },
            };
            Checked {
                diagnostics: vec![Diagnostic::error(code, message, at)],
                texts: BTreeMap::from([(name.to_owned(), text)]),
                ..Checked::default()
            }
        };
        match root.to_str().unwrap() {
            "/ok" => Checked::default(),
            "/pkg/ita.una" => own("ita.una", Code::U7008, "the head has no `edition` line"),
            "/pkg/una.toml" => own("una.toml", Code::U7002, "the table is not closed"),
            _ => Checked {
                refused: Some(REFUSAL.to_owned()),
                ..Checked::default()
            },
        }
    }

    fn format(
        &self,
        _root: &Path,
        _file: &Path,
        _overlay: &BTreeMap<PathBuf, String>,
    ) -> Option<String> {
        None
    }
}

fn open(server: &mut Server<Refusing>, uri: &str, text: &str) {
    let replies = server.handle(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": { "textDocument": { "uri": uri, "languageId": "una", "version": 1, "text": text } },
    }));
    assert_eq!(replies, Vec::<Value>::new());
}

fn published(uri: &str, diagnostics: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": { "uri": uri, "diagnostics": diagnostics },
    })
}

fn initialized() -> Server<Refusing> {
    let mut server = Server::new(Refusing);
    let replies = server.handle(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "capabilities": {} },
    }));
    assert_eq!(replies.len(), 1, "{replies:?}");
    server
}

/// The open module below the broken manifest shows the refusal, once, with no code; before
/// #2616 its list was empty.
#[test]
fn a_refused_module_shows_the_refusal() {
    let mut server = initialized();
    let uri = "file:///pkg/src/app.una";
    open(&mut server, uri, "module app\n");
    let refusal = json!({
        "range": {
            "start": { "line": 0, "character": 0 },
            "end": { "line": 0, "character": 0 },
        },
        "severity": 1,
        "source": "una",
        "message": REFUSAL,
    });
    assert_eq!(server.flush(), vec![published(uri, json!([refusal]))]);
    // No quick fix is offered for it.
    let replies = server.handle(&json!({
        "jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction",
        "params": {
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
            "context": { "diagnostics": [] },
        },
    }));
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0]["result"], json!([]));
}

/// The open manifests show their own diagnostics, at their own URIs: `una.toml` as its own
/// root is named relative to its directory, as `ita.una` is.
#[test]
fn an_open_broken_manifest_shows_its_own_diagnostics() {
    let mut server = initialized();
    for (uri, code, message) in [
        (
            "file:///pkg/ita.una",
            "U7008",
            "the head has no `edition` line",
        ),
        ("file:///pkg/una.toml", "U7002", "the table is not closed"),
    ] {
        open(&mut server, uri, "ita pkg\n");
        let sent = server.flush();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0]["params"]["uri"], uri);
        let diagnostics = sent[0]["params"]["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0]["code"], code);
        assert_eq!(diagnostics[0]["message"], message);
    }
}

/// The accepted twin: a module of a valid package refuses nothing, and its list is empty.
#[test]
fn a_module_of_a_valid_package_shows_no_refusal() {
    let mut server = initialized();
    let uri = "file:///ok/src/app.una";
    open(&mut server, uri, "module app\n");
    assert_eq!(server.flush(), vec![published(uri, json!([]))]);
}
