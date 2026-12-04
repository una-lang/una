//! The edits of `una fix` against the original text of each module (`spec/13 §5`, #2625).
//!
//! The rounds of `una fix` apply their edits in turn, each round to the text the previous ones
//! left, and then the format step rewrites every module that parses. [`Composed`] follows those
//! steps and keeps, for each region of the original text that changed, the region of the current
//! text it became. At the end, [`Composed::edits`] gives the edits that turn the original text
//! into the final one in a single pass: disjoint, in text order, and each separated from the next
//! by at least one unchanged byte, so applying them from the last to the first is unambiguous.
//!
//! Cost: a step of `s` edits on a composition of `c` regions costs O((c + s) log(c + s)); the
//! format step's line diff costs O((n + m) · d) for texts of `n` and `m` lines that differ in `d`
//! lines, with `d` capped at [`MAX_DIFF`], past which the differing middle is one edit.

use std::ops::Range;

use una_diag::Position;

/// The most differing lines the format step's diff looks for before it reports the differing
/// middle of a text as one edit: it bounds the diff at O((n + m) · `MAX_DIFF`) time and
/// O(`MAX_DIFF`²) space.
const MAX_DIFF: usize = 512;

/// One edit of a step: the byte range of the text before the step, and the length in bytes of
/// the text that replaces it.
pub(crate) type StepEdit = (Range<usize>, usize);

/// One region of a composed change: the bytes `old` of the original text became the bytes `new`
/// of the current text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    old: Range<usize>,
    new: Range<usize>,
}

/// The change from a module's original text to its current text, as regions of both.
#[derive(Clone, Debug, Default)]
pub(crate) struct Composed {
    /// In text order and disjoint, in both texts.
    spans: Vec<Span>,
}

/// One edit against the original text: its byte range there, and its replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OriginalEdit {
    pub(crate) range: Range<usize>,
    pub(crate) replacement: String,
}

/// A region of the current text that a step reads: a composed span (`delta` = current length
/// minus original length) or a step's edit (`delta` = replacement length minus range length).
struct Region {
    start: usize,
    end: usize,
    composed: bool,
    delta: isize,
}

fn signed(n: usize) -> isize {
    isize::try_from(n).unwrap_or(isize::MAX)
}

fn shifted(at: usize, by: isize) -> usize {
    usize::try_from(signed(at).saturating_add(by)).unwrap_or(0)
}

impl Composed {
    /// Composes a step whose `edits` (disjoint byte ranges of the current text, with the length
    /// of each replacement) turn the current text into the next one.
    pub(crate) fn then(&mut self, edits: &[StepEdit]) {
        let mut regions: Vec<Region> = self
            .spans
            .iter()
            .map(|span| Region {
                start: span.new.start,
                end: span.new.end,
                composed: true,
                delta: signed(span.new.len()) - signed(span.old.len()),
            })
            .chain(edits.iter().map(|(range, len)| Region {
                start: range.start,
                end: range.end,
                composed: false,
                delta: signed(*len) - signed(range.len()),
            }))
            .collect();
        regions.sort_by_key(|region| (region.start, region.end, !region.composed));
        let mut spans = Vec::new();
        // What the composed spans and the step's edits before the current group add.
        let (mut before_old, mut before_new) = (0isize, 0isize);
        let mut regions = regions.into_iter().peekable();
        while let Some(first) = regions.next() {
            let (start, mut end) = (first.start, first.end);
            let (mut group_old, mut group_new) = (0isize, 0isize);
            let mut add = |region: &Region| {
                if region.composed {
                    group_old += region.delta;
                } else {
                    group_new += region.delta;
                }
            };
            add(&first);
            // A region that overlaps the group joins it, so no span and no edit holds a group's
            // end strictly inside it. Regions that only touch stay apart; `edits` joins them.
            while let Some(next) = regions.next_if(|next| next.start < end) {
                end = end.max(next.end);
                add(&next);
            }
            spans.push(Span {
                old: shifted(start, -before_old)..shifted(end, -before_old - group_old),
                new: shifted(start, before_new)..shifted(end, before_new + group_new),
            });
            before_old += group_old;
            before_new += group_new;
        }
        self.spans = spans;
    }

    /// The edits that turn `original` into `current`, the text this composition reached: in
    /// text order, disjoint, each separated from the next by at least one byte of `original`,
    /// with the common prefix and suffix of each region trimmed, and the lines of a region
    /// that keeps its number of lines paired one to one. When they would not reproduce
    /// `current` exactly, which the composition rules out, the one edit of the whole text is
    /// returned instead, so the result is always exact.
    pub(crate) fn edits(&self, original: &str, current: &str) -> Vec<OriginalEdit> {
        let mut edits: Vec<OriginalEdit> = Vec::new();
        for span in &self.spans {
            let (Some(old), Some(new)) = (
                original.get(span.old.clone()),
                current.get(span.new.clone()),
            ) else {
                return whole(original, current);
            };
            let (old_lines, new_lines): (Vec<&str>, Vec<&str>) = (
                old.split_inclusive('\n').collect(),
                new.split_inclusive('\n').collect(),
            );
            let pieces: Vec<(usize, &str, &str)> = if old_lines.len() == new_lines.len() {
                let mut at = span.old.start;
                old_lines
                    .iter()
                    .zip(&new_lines)
                    .map(|(old, new)| {
                        let piece = (at, *old, *new);
                        at += old.len();
                        piece
                    })
                    .collect()
            } else {
                vec![(span.old.start, old, new)]
            };
            for (at, old, new) in pieces {
                if let Some(edit) = trimmed(at, old, new) {
                    match edits.last_mut() {
                        // Touching edits join, so no two share an end and the order of
                        // applying them never matters.
                        Some(last) if last.range.end >= edit.range.start => {
                            last.range.end = edit.range.end;
                            last.replacement.push_str(&edit.replacement);
                        }
                        _ => edits.push(edit),
                    }
                }
            }
        }
        if apply(original, &edits).as_deref() == Some(current) {
            edits
        } else {
            whole(original, current)
        }
    }
}

/// The edit of a region at byte `at` of the original text from `old` to `new`, without their
/// common prefix and suffix; `None` when they are equal. A trimmed end never splits a word, so
/// `let` to `const` stays that edit rather than `le` to `cons`.
fn trimmed(at: usize, old: &str, new: &str) -> Option<OriginalEdit> {
    if old == new {
        return None;
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    // Back off to the start of a word the cut would split, in either text.
    loop {
        let before = old.get(..prefix).and_then(|text| text.chars().next_back());
        let after = |text: &str| text.get(prefix..).and_then(|rest| rest.chars().next());
        if !(word(before) && (word(after(old)) || word(after(new)))) {
            break;
        }
        prefix -= before.map_or(1, char::len_utf8);
    }
    let (old_rest, new_rest) = (old.get(prefix..)?, new.get(prefix..)?);
    let mut suffix: usize = old_rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    loop {
        let after = old_rest
            .get(old_rest.len() - suffix..)
            .and_then(|rest| rest.chars().next());
        let before = |text: &str| {
            text.get(..text.len() - suffix)
                .and_then(|head| head.chars().next_back())
        };
        if !(word(after) && (word(before(old_rest)) || word(before(new_rest)))) {
            break;
        }
        suffix -= after.map_or(1, char::len_utf8);
    }
    let replacement = new_rest.get(..new_rest.len() - suffix)?;
    Some(OriginalEdit {
        range: at + prefix..at + old.len() - suffix,
        replacement: replacement.to_owned(),
    })
}

/// The one edit that replaces all of `original` with `current`, or none when they are equal.
fn whole(original: &str, current: &str) -> Vec<OriginalEdit> {
    trimmed(0, original, current).into_iter().collect()
}

/// `text` with `edits` (disjoint, in text order) applied; `None` when a range is not in it.
pub(crate) fn apply(text: &str, edits: &[OriginalEdit]) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for edit in edits {
        out.push_str(text.get(at..edit.range.start)?);
        out.push_str(&edit.replacement);
        at = edit.range.end;
    }
    out.push_str(text.get(at..)?);
    Some(out)
}

/// The edits of a step that turns `before` into `after`, such as the format step: the line
/// ranges that differ, as byte ranges of `before` with the length of their text in `after`.
pub(crate) fn line_diff(before: &str, after: &str) -> Vec<StepEdit> {
    if before == after {
        return Vec::new();
    }
    let a: Vec<&str> = before.split_inclusive('\n').collect();
    let b: Vec<&str> = after.split_inclusive('\n').collect();
    let byte_starts = |lines: &[&str]| -> Vec<usize> {
        let mut starts = Vec::with_capacity(lines.len() + 1);
        let mut at = 0;
        starts.push(0);
        for line in lines {
            at += line.len();
            starts.push(at);
        }
        starts
    };
    let (a_at, b_at) = (byte_starts(&a), byte_starts(&b));
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(a.len().min(b.len()) - prefix)
        .take_while(|(x, y)| x == y)
        .count();
    let (a_mid, b_mid) = (
        a.get(prefix..a.len() - suffix).unwrap_or(&[]),
        b.get(prefix..b.len() - suffix).unwrap_or(&[]),
    );
    let hunks =
        myers(a_mid, b_mid, MAX_DIFF).unwrap_or_else(|| vec![(0..a_mid.len(), 0..b_mid.len())]);
    hunks
        .into_iter()
        .map(|(x, y)| {
            let at =
                |starts: &[usize], line: usize| starts.get(prefix + line).copied().unwrap_or(0);
            let range = at(&a_at, x.start)..at(&a_at, x.end);
            (range, at(&b_at, y.end) - at(&b_at, y.start))
        })
        .collect()
}

/// The hunks, as line ranges of `a` and of `b`, of a shortest edit script from `a` to `b`
/// (Myers, 1986), or `None` when it needs more than `max` insertions and deletions.
#[allow(clippy::type_complexity)]
fn myers(a: &[&str], b: &[&str], max: usize) -> Option<Vec<(Range<usize>, Range<usize>)>> {
    let (n, m) = (signed(a.len()), signed(b.len()));
    let limit = (a.len() + b.len()).min(max);
    let offset = signed(limit) + 1;
    let index = |k: isize| usize::try_from(k + offset).unwrap_or(0);
    let mut v = vec![0isize; 2 * limit + 3];
    // `trace[d]` holds the furthest x of each diagonal -d..=d after step d.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut found = None;
    'search: for d in 0..=signed(limit) {
        let mut k = -d;
        while k <= d {
            let down =
                k == -d || (k != d && v.get(index(k - 1)).copied() < v.get(index(k + 1)).copied());
            let mut x = if down {
                v.get(index(k + 1)).copied().unwrap_or(0)
            } else {
                v.get(index(k - 1)).copied().unwrap_or(0) + 1
            };
            let mut y = x - k;
            while x < n
                && y < m
                && a.get(usize::try_from(x).unwrap_or(0)) == b.get(usize::try_from(y).unwrap_or(0))
            {
                x += 1;
                y += 1;
            }
            if let Some(slot) = v.get_mut(index(k)) {
                *slot = x;
            }
            if x >= n && y >= m {
                found = Some(d);
            }
            k += 2;
        }
        trace.push(
            (-d..=d)
                .map(|k| v.get(index(k)).copied().unwrap_or(0))
                .collect(),
        );
        if found.is_some() {
            break 'search;
        }
    }
    let found = found?;
    // Walk back from the end, collecting the matched lines.
    let mut matches: Vec<(usize, usize)> = Vec::new();
    let (mut x, mut y) = (n, m);
    let at = |row: &[isize], d: isize, k: isize| {
        usize::try_from(k + d)
            .ok()
            .and_then(|i| row.get(i))
            .copied()
    };
    for d in (1..=found).rev() {
        let row = trace.get(usize::try_from(d - 1).ok()?)?;
        let k = x - y;
        let down = k == -d || (k != d && at(row, d - 1, k - 1) < at(row, d - 1, k + 1));
        let previous_k = if down { k + 1 } else { k - 1 };
        let previous_x = at(row, d - 1, previous_k)?;
        let start_x = if down { previous_x } else { previous_x + 1 };
        while x > start_x {
            x -= 1;
            y -= 1;
            matches.push((usize::try_from(x).ok()?, usize::try_from(y).ok()?));
        }
        x = previous_x;
        y = previous_x - previous_k;
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        matches.push((usize::try_from(x).ok()?, usize::try_from(y).ok()?));
    }
    matches.reverse();
    let mut hunks = Vec::new();
    let (mut pa, mut pb) = (0, 0);
    for (i, j) in matches {
        if i > pa || j > pb {
            hunks.push((pa..i, pb..j));
        }
        (pa, pb) = (i + 1, j + 1);
    }
    if pa < a.len() || pb < b.len() {
        hunks.push((pa..a.len(), pb..b.len()));
    }
    Some(hunks)
}

/// The positions of the byte `offsets` of `text`, which never decrease: each a 1-based line and
/// a 1-based column, counted in Unicode scalar values (`spec/13 §1`). One pass over `text`,
/// O(n + e) for a text of n bytes and e offsets.
pub(crate) fn positions(text: &str, offsets: &[usize]) -> Vec<Position> {
    let mut found = Vec::with_capacity(offsets.len());
    let (mut line, mut col) = (1usize, 1usize);
    let mut chars = text.char_indices().peekable();
    for &offset in offsets {
        while let Some((_, c)) = chars.next_if(|&(at, _)| at < offset) {
            if c == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        found.push(Position {
            line: u32::try_from(line).unwrap_or(u32::MAX),
            col: u32::try_from(col).unwrap_or(u32::MAX),
        });
    }
    found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::{Composed, OriginalEdit, apply, line_diff, myers, positions};

    /// Applies `edits` (byte ranges of `text`, with replacements) to `text`, from the end.
    fn step(text: &str, edits: &[(std::ops::Range<usize>, &str)]) -> String {
        let mut out = text.to_owned();
        for (range, replacement) in edits.iter().rev() {
            out.replace_range(range.clone(), replacement);
        }
        out
    }

    /// Runs `steps` on `original` with a composition, and checks that its edits reproduce
    /// the last text from the original in one pass; returns them.
    fn composed(original: &str, steps: &[&[(std::ops::Range<usize>, &str)]]) -> Vec<OriginalEdit> {
        let mut composition = Composed::default();
        let mut text = original.to_owned();
        for edits in steps {
            let lengths: Vec<_> = edits
                .iter()
                .map(|(range, replacement)| (range.clone(), replacement.len()))
                .collect();
            composition.then(&lengths);
            text = step(&text, edits);
        }
        let edits = composition.edits(original, &text);
        assert_eq!(apply(original, &edits).unwrap(), text);
        edits
    }

    fn edit(range: std::ops::Range<usize>, replacement: &str) -> OriginalEdit {
        OriginalEdit {
            range,
            replacement: replacement.to_owned(),
        }
    }

    #[test]
    fn a_later_round_s_edit_moves_back_to_the_original_text() {
        // Round 1 renames `_t` (bytes 4..6) to `total`; round 2 rewrites `let` (0..3).
        let edits = composed("let _t = 1\n", &[&[(4..6, "total")], &[(0..3, "const")]]);
        assert_eq!(edits, [edit(0..3, "const"), edit(4..6, "total")]);
    }

    #[test]
    fn an_edit_inside_an_earlier_replacement_joins_it() {
        // Round 1 writes `abc` for `x`; round 2 rewrites its `b`; round 3 inserts before it.
        let edits = composed(
            "y = x\n",
            &[&[(4..5, "abc")], &[(5..6, "B")], &[(4..4, "(")]],
        );
        assert_eq!(edits, [edit(4..5, "(aBc")]);
    }

    #[test]
    fn lines_added_by_a_round_shift_the_later_ones() {
        let original = "if a then b\nlet x = 1\n";
        // Round 1 splits the first line in three; round 2 rewrites `let`, now on line 4.
        let round_one = "if a\n  b\nelse\n";
        let after_one = format!("{round_one}let x = 1\n");
        let at = after_one.find("let").unwrap();
        let edits = composed(original, &[&[(0..12, round_one)], &[(at..at + 3, "const")]]);
        assert_eq!(edits.last().unwrap(), &edit(12..15, "const"));
        assert_eq!(positions(original, &[12])[0].line, 2);
    }

    #[test]
    fn touching_edits_join_and_identical_text_drops() {
        let edits = composed("abcdef\n", &[&[(1..2, "X"), (2..3, "Y")], &[(4..5, "e")]]);
        assert_eq!(edits, [edit(1..3, "XY")]);
    }

    #[test]
    fn the_format_step_s_diff_keeps_unchanged_lines_out() {
        let before = "a\nb  \nc\nd\ne\nf  \n";
        let after = "a\nb\nc\nd\ne\nf\ng\n";
        let diff = line_diff(before, after);
        assert_eq!(diff, [(2..6, 2), (12..16, 4)]);
        let edits = composed(before, &[]);
        assert!(edits.is_empty());
        let mut composition = Composed::default();
        composition.then(&diff);
        let edits = composition.edits(before, after);
        assert_eq!(apply(before, &edits).unwrap(), after);
        assert_eq!(edits, [edit(3..5, ""), edit(13..15, "\ng")]);
    }

    #[test]
    fn a_diff_past_its_bound_is_one_hunk() {
        let a = ["x\n"; 4];
        let b = ["y\n"; 4];
        assert_eq!(myers(&a, &b, 3), None);
        assert_eq!(myers(&a, &b, 8).unwrap(), [(0..4, 0..4)]);
    }

    #[test]
    fn positions_count_unicode_scalar_values() {
        let text = "é\nab€c\n";
        let at: Vec<(u32, u32)> = positions(text, &[0, text.find('c').unwrap(), text.len()])
            .into_iter()
            .map(|p| (p.line, p.col))
            .collect();
        assert_eq!(at, [(1, 1), (2, 4), (3, 1)]);
    }
}
