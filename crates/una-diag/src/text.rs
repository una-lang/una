//! Text from outside the toolchain, quoted in a message so that it can neither disguise nor
//! flood a diagnostic (#2156): a registry's documents, an editor's bytes, a manifest's keys
//! and values (#2603).
//!
//! The rule of #2603: text is escaped where it is written for people, at the sink, never in a
//! `--json` document, which carries it exactly. Every human sink ([`crate::render_human`], the
//! CLI's usage errors and its text output) passes what it prints through [`escaped`] or
//! [`escaped_lines`], which change only [`hidden`] characters, so the toolchain's own text,
//! which holds none, is printed as written, `\u{…}` in an advice or a repair included. Where a
//! message must also bound how much of a text it quotes, the text is cut with [`quoted`] where
//! it is inserted (a registry's document, `una migrate`'s refusal); [`quoted`] leaves no hidden
//! character, so the sink's [`escaped`] returns it unchanged, and each piece of text is escaped
//! exactly once. The escaping is not reversible: `\u{1b}` in a message is an escaped ESC or the
//! six characters a file wrote; the `--json` document tells them apart.

use std::borrow::Cow;
use std::fmt::Write as _;

/// Whether `c` is invisible or changes how text around it reads: a control character, a format
/// character (Unicode category Cf: the direction marks and isolates, zero-width characters,
/// U+FEFF, the tag characters and the rest), or a line or paragraph separator.
pub fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00ad}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061c}'
                | '\u{06dd}'
                | '\u{070f}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08e2}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{110bd}'
                | '\u{110cd}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
        )
}

/// `text` as a message may quote it: every [`hidden`] character written as `\u{…}`, and at
/// most `max` characters of `text`, followed by `...` when more were cut. The result holds no
/// hidden character, so [`escaped`] returns it unchanged. O(n) in the characters kept.
pub fn quoted(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (count, c) in text.chars().enumerate() {
        if count == max {
            out.push_str("...");
            break;
        }
        if hidden(c) {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// `text` with every [`hidden`] character written as `\u{…}`, and nothing cut: what a
/// rendering for people prints of text that the toolchain did not write, such as a diagnostic
/// message that names a manifest's key (#2603), so that the text can neither move the cursor,
/// set a title or a color, nor reorder what a terminal shows. Every other character, a
/// backslash included, is kept, so text with no hidden character, as the toolchain's own and
/// what [`quoted`] returned, is borrowed unchanged: escaping twice is escaping once. O(n).
pub fn escaped(text: &str) -> Cow<'_, str> {
    if text.chars().any(hidden) {
        Cow::Owned(quoted(text, usize::MAX))
    } else {
        Cow::Borrowed(text)
    }
}

/// `text` with every [`hidden`] character but the line feed written as `\u{…}`, and nothing
/// cut: a text of several lines that a command prints for people, such as `una report` or the
/// lines of `una ita tree`, whose values come from the package's files (#2603). Borrowed when
/// nothing is hidden. O(n).
pub fn escaped_lines(text: &str) -> Cow<'_, str> {
    if text.chars().any(|c| c != '\n' && hidden(c)) {
        Cow::Owned(
            text.split('\n')
                .map(|line| quoted(line, usize::MAX))
                .collect::<Vec<_>>()
                .join("\n"),
        )
    } else {
        Cow::Borrowed(text)
    }
}

/// `text` for an excerpt of a file: every [`hidden`] character that is not whitespace replaced
/// by U+FFFD, one character for one, so that every line and character offset into the text is
/// kept (#2603). Whitespace stays: the excerpt splits lines at it and shows the rest as spaces.
/// Borrowed when nothing is replaced. O(n).
pub fn excerpt(text: &str) -> Cow<'_, str> {
    let replaced = |c: char| hidden(c) && !c.is_whitespace();
    if text.chars().any(replaced) {
        Cow::Owned(
            text.chars()
                .map(|c| if replaced(c) { '\u{fffd}' } else { c })
                .collect(),
        )
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether a JSON document writes `c` as a `\u` escape (#2633): a [`hidden`] character that
/// is not ASCII (a C1 control, a direction mark or isolate, a zero-width character, a line or
/// paragraph separator, U+FEFF, ...) or DEL. serde_json already escapes every character below
/// U+0020.
fn json_hidden(c: char) -> bool {
    (c == '\u{7f}' || !c.is_ascii()) && hidden(c)
}

/// `json`, a JSON text that serde_json wrote, with every character that `json_hidden` names written as
/// `\u` and four lowercase hex digits (a surrogate pair above U+FFFF), so that a document piped
/// to a terminal can neither move its cursor nor reorder a line, and still decodes to the exact
/// text (#2633). serde_json writes nothing but ASCII outside a string, and inside one it
/// escapes every character below U+0020, `"` and `\`, so each such character stands inside a
/// string, where its escape means the character itself. Borrowed when nothing is escaped. O(n).
pub fn json_escaped(json: &str) -> Cow<'_, str> {
    if !json.chars().any(json_hidden) {
        return Cow::Borrowed(json);
    }
    let mut out = String::with_capacity(json.len() + 16);
    for c in json.chars() {
        if json_hidden(c) {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_escaped_and_long_text_is_cut() {
        assert_eq!(
            quoted("a\u{1b}[2J\r\0\u{7}\u{202e}b", 64),
            "a\\u{1b}[2J\\u{d}\\u{0}\\u{7}\\u{202e}b"
        );
        assert_eq!(quoted("abcdef", 3), "abc...");
        assert_eq!(quoted("abc", 3), "abc");
        assert_eq!(quoted("\u{e9}t\u{e9}", 64), "\u{e9}t\u{e9}");
    }

    #[test]
    fn escaped_text_is_never_cut_and_plain_text_is_borrowed() {
        let long = "k".repeat(1000);
        assert!(matches!(escaped(&long), Cow::Borrowed(_)));
        assert_eq!(
            escaped("\u{1b}]0;T\u{7}\n\u{9b}\u{202e}"),
            "\\u{1b}]0;T\\u{7}\\u{a}\\u{9b}\\u{202e}"
        );
        assert_eq!(escaped(&format!("{long}\u{0}")), format!("{long}\\u{{0}}"));
    }

    #[test]
    fn escaping_leaves_backslashes_and_escaped_text_unchanged() {
        // The toolchain's own text, an advice that names an escape, is borrowed as written.
        let advice = "text literals can write it as `\\u{202E}`; write `\\\\` for a backslash";
        assert!(matches!(escaped(advice), Cow::Borrowed(_)));
        // Text already quoted where it was inserted passes the sink unchanged: once, not twice.
        let hostile = "\u{1b}]0;T\u{7}\u{9b}\u{202e}\u{2028}\\u{1b}";
        for max in [3, 64, usize::MAX] {
            let once = quoted(hostile, max);
            assert!(matches!(escaped(&once), Cow::Borrowed(_)), "{once}");
            assert!(matches!(escaped_lines(&once), Cow::Borrowed(_)), "{once}");
        }
        assert_eq!(
            escaped(hostile),
            "\\u{1b}]0;T\\u{7}\\u{9b}\\u{202e}\\u{2028}\\u{1b}"
        );
    }

    #[test]
    fn escaped_lines_keep_their_line_feeds_only() {
        assert_eq!(
            escaped_lines("a\u{1b}[2J\nb\u{202e}\r\n\n"),
            "a\\u{1b}[2J\nb\\u{202e}\\u{d}\n\n"
        );
        assert!(matches!(escaped_lines("a\nb\n"), Cow::Borrowed(_)));
    }

    #[test]
    fn an_excerpt_keeps_whitespace_and_every_offset() {
        let text = "a\u{1b}[2J\tb\r\n\u{0}\u{202e}c\u{7}\n";
        let out = excerpt(text);
        assert_eq!(out, "a\u{fffd}[2J\tb\r\n\u{fffd}\u{fffd}c\u{fffd}\n");
        assert_eq!(out.chars().count(), text.chars().count());
        assert!(matches!(excerpt("a\tb\n"), Cow::Borrowed(_)));
    }

    #[test]
    fn json_escapes_non_ascii_hidden_characters_only() {
        let plain = "{\"k\":\"caf\u{e9} \\u001b\"}\n  ";
        assert!(matches!(json_escaped(plain), Cow::Borrowed(_)));
        assert_eq!(
            json_escaped("[\"\u{7f}\u{9b}\u{2028}\u{feff}\u{e0041}\"]"),
            "[\"\\u007f\\u009b\\u2028\\ufeff\\udb40\\udc41\"]"
        );
    }
}
