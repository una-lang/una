//! Text from outside the toolchain, quoted in a message so that it can neither disguise nor
//! flood a diagnostic (#2156): a registry's documents, an editor's bytes, a manifest's keys
//! and values (#2603).

use std::borrow::Cow;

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
/// most `max` characters of `text`, followed by `...` when more were cut. A backslash that
/// starts `u{` in `text` is written `\u{5c}` (#2603), so that every `\u{…}` of the result is an
/// escape and the six characters `\u{1b}` of a file never pass for an escaped ESC: the result
/// reads back to exactly one text. O(n) in the characters kept.
pub fn quoted(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    let mut count = 0;
    while let Some(c) = chars.next() {
        if count == max {
            out.push_str("...");
            break;
        }
        count += 1;
        if c == '\\' && starts_escape(chars.clone()) {
            out.push_str("\\u{5c}");
        } else if hidden(c) {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether `rest`, the text just after a backslash, starts with `u{`, so that the backslash
/// would read as the start of an escape.
fn starts_escape(mut rest: impl Iterator<Item = char>) -> bool {
    rest.next() == Some('u') && rest.next() == Some('{')
}

/// Whether [`quoted`] writes `text` otherwise than as it is, the line feed aside when
/// `keep_line_feed`.
fn changed(text: &str, keep_line_feed: bool) -> bool {
    text.contains("\\u{")
        || text
            .chars()
            .any(|c| !(keep_line_feed && c == '\n') && hidden(c))
}

/// `text` with every [`hidden`] character written as `\u{…}`, and nothing cut: what a
/// rendering for people prints of text that the toolchain did not write, such as a diagnostic
/// message that names a manifest's key (#2603), so that the text can neither move the cursor,
/// set a title or a color, nor reorder what a terminal shows. A backslash that starts `u{` is
/// written `\u{5c}`, as [`quoted`] writes it. Borrowed when nothing changes. O(n).
pub fn escaped(text: &str) -> Cow<'_, str> {
    if changed(text, false) {
        Cow::Owned(quoted(text, usize::MAX))
    } else {
        Cow::Borrowed(text)
    }
}

/// `text` with every [`hidden`] character but the line feed written as `\u{…}`, and nothing
/// cut: a text of several lines that a command prints for people, such as `una report` or the
/// lines of `una ita tree`, whose values come from the package's files (#2603), as [`escaped`]
/// writes each line. Borrowed when nothing changes. O(n).
pub fn escaped_lines(text: &str) -> Cow<'_, str> {
    if changed(text, true) {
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
    fn a_backslash_that_starts_an_escape_is_escaped_so_that_reading_back_is_unambiguous() {
        // The six characters `\u{1b}` of a file and ESC never render alike.
        assert_eq!(escaped("\\u{1b}"), "\\u{5c}u{1b}");
        assert_eq!(escaped("\u{1b}"), "\\u{1b}");
        // Two backslashes: the first stays, the second starts `u{`.
        assert_eq!(escaped("\\\\u{1b}"), "\\\\u{5c}u{1b}");
        // A backslash that starts no escape is kept, and a text without one is borrowed.
        assert!(matches!(escaped("write `\\\\` or `\\r`"), Cow::Borrowed(_)));
        assert!(matches!(escaped("ends with \\u"), Cow::Borrowed(_)));
        assert_eq!(quoted("a\\u{1b}", 3), "a\\u{5c}u...");
        assert_eq!(escaped_lines("x\\u{a}\ny"), "x\\u{5c}u{a}\ny");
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
}
