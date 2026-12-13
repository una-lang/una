//! A document below a package's directory that is its own root, as a module outside `src/`
//! is (#2617): its check publishes its diagnostics, and the package's check publishes nothing
//! for it, so the package never clears what the document's own check found.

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

/// A package at `/pkg` whose modules are under `/pkg/src/`, and whose other `.una` files are
/// each checked alone, as `una check` of them checks them. Each check reports one U1001 in
/// the file it checks: `src/app.una` for the package, the file's name for a file alone.
struct Package;

impl Workspace for Package {
    fn check_stack_bytes(&self) -> usize {
        2 * 1024 * 1024
    }

    fn root(&self, file: &Path) -> PathBuf {
        if file.starts_with("/pkg/src") {
            PathBuf::from("/pkg")
        } else {
            file.to_path_buf()
        }
    }

    fn check(
        &self,
        root: &Path,
        _overlay: &BTreeMap<PathBuf, String>,
        _solve: bool,
        _cancel: &Arc<AtomicBool>,
    ) -> Checked {
        let name = if root == Path::new("/pkg") {
            "src/app.una".to_owned()
        } else {
            root.file_name().unwrap().to_string_lossy().into_owned()
        };
        let at = Location {
            file: name.clone(),
            start: Position { line: 1, col: 1 },
            end: Position { line: 1, col: 2 },
        };
        Checked {
            diagnostics: vec![Diagnostic::error(Code::U1001, "cannot find name `y`", at)],
            texts: BTreeMap::from([(name, "y\n".to_owned())]),
            ..Checked::default()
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

fn notify(server: &mut Server<Package>, method: &str, params: Value) {
    let replies = server.handle(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    assert_eq!(replies, Vec::<Value>::new());
}

fn open(server: &mut Server<Package>, uri: &str) {
    notify(
        server,
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "una", "version": 1, "text": "y\n" } }),
    );
}

/// Each `(uri, number of diagnostics)` that the messages publish, in order.
fn published(messages: &[Value]) -> Vec<(String, usize)> {
    messages
        .iter()
        .map(|message| {
            assert_eq!(message["method"], "textDocument/publishDiagnostics");
            (
                message["params"]["uri"].as_str().unwrap().to_owned(),
                message["params"]["diagnostics"].as_array().unwrap().len(),
            )
        })
        .collect()
}

const MODULE: &str = "file:///pkg/src/app.una";
const OUTSIDE: &str = "file:///pkg/tools/gen.una";
const QUIET: &str = "file:///pkg/src/quiet.una";

/// The check of the package after a change of its module publishes for its own documents
/// only. Before #2617 it published an empty list for every open document below `/pkg`, and
/// so cleared the diagnostics of `tools/gen.una`, which its own check had published.
#[test]
fn a_package_check_never_clears_a_document_that_is_its_own_root() {
    let mut server = Server::new(Package);
    open(&mut server, MODULE);
    open(&mut server, OUTSIDE);
    assert_eq!(
        published(&server.flush()),
        [(MODULE.to_owned(), 1), (OUTSIDE.to_owned(), 1)]
    );
    notify(
        &mut server,
        "textDocument/didChange",
        json!({ "textDocument": { "uri": MODULE, "version": 2 }, "contentChanges": [{ "text": "y\n" }] }),
    );
    // Must fail before #2617: `(OUTSIDE, 0)` was published here too.
    assert_eq!(published(&server.flush()), [(MODULE.to_owned(), 1)]);
}

/// The accepted twin: an open document that the package holds and in which its check finds
/// nothing still gets an empty list, so the editor knows its check is done.
#[test]
fn a_package_check_still_publishes_for_each_of_its_open_documents() {
    let mut server = Server::new(Package);
    open(&mut server, MODULE);
    open(&mut server, QUIET);
    assert_eq!(
        published(&server.flush()),
        [(MODULE.to_owned(), 1), (QUIET.to_owned(), 0)]
    );
}
