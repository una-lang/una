//! The canonical formatter (ADR 0011, ADR 0020).
//!
//! [`format()`] prints a file that lexed and parsed without errors in its canonical form, and
//! [`differences`] reports U7001 wherever a file differs from it. A file with syntax errors has
//! no canonical form. [`format_with`] also knows the [`Constructors`] of the
//! file's package, whose imported constructors it orders like its own.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod diff;
mod layout;
mod lines;
mod rewrite;
mod spacing;

pub use diff::{differences, differences_with};
pub use layout::{format, format_reporting, format_with};
pub use rewrite::{Constructors, Reordered};

use una_syntax::{Interner, KeywordSet, SourceDb, lex_in, parse};

/// Whether `text`, a canonical form that [`format()`] or [`format_with`] printed, lexes and
/// parses without errors in the edition of `keywords`. The formatter is meant never to print a
/// text that does not, but a command that writes one checks it first and refuses with an
/// internal error (U8001) rather than replace a valid file with one that does not parse
/// (#2661). Linear in the length of `text`, as lexing and parsing are.
pub fn parses(text: &str, keywords: KeywordSet) -> bool {
    let mut db = SourceDb::new();
    let id = db.add("canonical.una", text.as_bytes());
    let mut interner = Interner::new();
    let lexed = lex_in(db.file(id), id, &mut interner, keywords);
    if !lexed.errors.is_empty() {
        return false;
    }
    parse(&lexed, id, &interner).errors.is_empty()
}
