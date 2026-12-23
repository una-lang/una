//! The prelude's text functions that make a new text or a list of texts (`spec/22 §2`,
//! `spec/23 §4` rule 2): `split`, `chars` and `bytes`, which make a list; `join`, `replace` and
//! `quote_json`, whose result can be larger than their arguments; the copies of `trim`,
//! `trim_start`, `trim_end`, `slice`, `to_upper` and `to_lower`; and interpolation, a
//! concatenation made new or appended in place (`spec/22 §6` rule 2). Each one computes the
//! bytes of its result first, in one pass over its arguments, and reserves them against the
//! memory budget before it allocates (`spec/11 §7`, #3025): a result that does not fit aborts
//! the run with U6003, `this call exceeds the memory limit of N MiB`, at the call or the
//! interpolation, never the process at the allocator's hard ceiling. The sizes are computed in
//! checked arithmetic, so a size whose computation overflows fails the check, as a dense
//! buffer's does (`dense.rs`). Each function stays O(b + m) in time, b the bytes of the text
//! and m those of the other arguments: the pass that sizes the result is one more pass of the
//! same order, and an append in place stays O(appended part).

use std::rc::Rc;

use una_core::Text;
use una_syntax::Span;

use super::{Flow, Machine, fault};
use crate::copies;
use crate::value::Value;

/// The heap bytes of one text value besides its UTF-8 buffer: the reference-counted block of
/// its [`Text`], two counts and the text. Its buffer is allocated with exactly its bytes, and
/// its index of positions is built only by a later positional operation.
const TEXT_BLOCK: usize = std::mem::size_of::<Text>() + 2 * std::mem::size_of::<usize>();

/// The bytes of one element of a list.
const ELEMENT: usize = std::mem::size_of::<Value<'static>>();

/// The fault of a concatenation of a value that is not a text, which checking excludes.
const NOT_TEXT: &str = "`concat` of a value that is not a `Text`";

/// The bytes of `parts` together: `None` when one is not a text, `Some(None)` when the sum
/// overflows, which the caller reports as over the budget.
fn added_bytes(parts: &[Value<'_>]) -> Option<Option<usize>> {
    parts
        .iter()
        .try_fold(Some(0usize), |size, part| match part {
            Value::Text(part) => Some(size.and_then(|size| size.checked_add(part.len()))),
            _ => None,
        })
}

impl<'p> Machine<'p, '_> {
    /// `split(t, on)` (`spec/22 §2` rule 1): the pieces are counted and measured first, then
    /// reserved, the list's elements and each piece's block and buffer, before any is made.
    pub(super) fn split(&self, t: &str, on: &str, span: Span) -> Flow<'p> {
        let (count, bytes) = t.split(on).fold((0usize, 0usize), |(count, bytes), piece| {
            (count.saturating_add(1), bytes.saturating_add(piece.len()))
        });
        self.reserve_with(count, ELEMENT + TEXT_BLOCK, bytes, span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(count)
            .map_err(|_| self.over_budget(span))?;
        out.extend(t.split(on).map(Value::text));
        Ok(Value::List(Rc::new(out)))
    }

    /// `chars(t)`: one text per scalar value, its bytes those of `t`.
    pub(super) fn chars(&self, t: &Text, span: Span) -> Flow<'p> {
        let mut buffer = [0; 4];
        let count = t.scalars();
        self.reserve_with(count, ELEMENT + TEXT_BLOCK, t.len(), span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(count)
            .map_err(|_| self.over_budget(span))?;
        out.extend(t.chars().map(|c| Value::text(c.encode_utf8(&mut buffer))));
        Ok(Value::List(Rc::new(out)))
    }

    /// `bytes(t)`: one `U8` per byte, an integer below 2^64 that holds no heap of its own.
    pub(super) fn bytes(&self, t: &str, span: Span) -> Flow<'p> {
        self.reserve(t.len(), ELEMENT, span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(t.len())
            .map_err(|_| self.over_budget(span))?;
        out.extend(t.bytes().map(|b| Value::int(i64::from(b))));
        Ok(Value::List(Rc::new(out)))
    }

    /// `join(parts, separator)`: the parts' bytes and the separators', measured first.
    /// `None` when a part is not a text, which checking excludes.
    pub(super) fn join(
        &self,
        parts: &[Value<'p>],
        separator: &str,
        span: Span,
    ) -> Option<Flow<'p>> {
        let mut size = Some(0usize);
        for (i, part) in parts.iter().enumerate() {
            let Value::Text(part) = part else {
                return None;
            };
            let gap = if i > 0 { separator.len() } else { 0 };
            size = size
                .and_then(|size| size.checked_add(gap))
                .and_then(|size| size.checked_add(part.len()));
        }
        Some(self.text_within(size, span, |out| {
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    out.push_str(separator);
                }
                if let Value::Text(part) = part {
                    out.push_str(part);
                }
            }
        }))
    }

    /// `replace(t, pattern, by)`, `pattern` not empty: the occurrences are counted first, those
    /// that `str::replace` replaces, from the left without overlap.
    pub(super) fn replace(&self, t: &str, pattern: &str, by: &str, span: Span) -> Flow<'p> {
        let found = t.matches(pattern).count();
        let kept = found
            .checked_mul(pattern.len())
            .and_then(|removed| t.len().checked_sub(removed));
        let added = found.checked_mul(by.len());
        let size = kept
            .zip(added)
            .and_then(|(kept, added)| kept.checked_add(added));
        self.text_within(size, span, |out| {
            let mut last = 0;
            for (at, matched) in t.match_indices(pattern) {
                out.push_str(t.get(last..at).unwrap_or_default());
                out.push_str(by);
                last = at.saturating_add(matched.len());
            }
            out.push_str(t.get(last..).unwrap_or_default());
        })
    }

    /// `quote_json(t)`: up to 6 bytes for each byte of `t`, a control written `\uXXXX`, so its
    /// size is measured first ([`una_core::json::quoted_len`]).
    pub(super) fn quote_json(&self, t: &str, span: Span) -> Flow<'p> {
        let size = una_core::json::quoted_len(t);
        self.text_within(size, span, |out| una_core::json::push_quoted(out, t))
    }

    /// A copy of `part`, a text of its own: `trim`, `trim_start`, `trim_end` and `slice`.
    pub(super) fn copied(&self, part: &str, span: Span) -> Flow<'p> {
        self.text_within(Some(part.len()), span, |out| out.push_str(part))
    }

    /// `to_upper(t)` or `to_lower(t)` (`upper`): ASCII letters mapped in place in the copy, so
    /// the result, of the bytes of `t`, is allocated once.
    pub(super) fn ascii_case(&self, t: &str, upper: bool, span: Span) -> Flow<'p> {
        self.text_within(Some(t.len()), span, |out| {
            out.push_str(t);
            if upper {
                out.make_ascii_uppercase();
            } else {
                out.make_ascii_lowercase();
            }
        })
    }

    /// `concat(parts...)`, an interpolation made into a new text: the parts' bytes measured
    /// first. A part that is not a text is a fault, which checking excludes.
    pub(super) fn concat(&self, parts: &[Value<'p>], span: Span) -> Flow<'p> {
        let size = added_bytes(parts).ok_or_else(|| fault(NOT_TEXT))?;
        self.text_within(size, span, |out| {
            for part in parts {
                if let Value::Text(part) = part {
                    out.push_str(part);
                }
            }
        })
    }

    /// Appends `parts` to `text` in place, an interpolation `"{t}..."` whose `t` nothing reads
    /// later (`Machine::appends_in_place`): the growth is reserved first (#3025, #3258). When
    /// another reference holds the text, `copies::make_mut` copies it, so the copy's block, buffer
    /// and built index count whole; else only what its buffer and its built index grow by.
    /// Each grows once, to the larger of twice its capacity and what is needed, exactly as
    /// counted ([`Text::reserve`]), so an append stays O(appended part) amortized.
    pub(super) fn append_in_place(
        &self,
        mut text: Rc<Text>,
        parts: &[Value<'p>],
        span: Span,
    ) -> Flow<'p> {
        let added = added_bytes(parts)
            .ok_or_else(|| fault(NOT_TEXT))?
            .ok_or_else(|| self.over_budget(span))?;
        // At most `added`, so the sum does not overflow where the bytes' did not.
        let scalars = parts.iter().fold(0usize, |sum, part| match part {
            Value::Text(part) => sum.saturating_add(part.scalars()),
            _ => sum,
        });
        let shared = Rc::strong_count(&text) > 1 || Rc::weak_count(&text) > 0;
        let block = if shared { TEXT_BLOCK } else { 0 };
        let cost = text
            .growth(added, scalars, shared)
            .and_then(|growth| growth.checked_add(block))
            .ok_or_else(|| self.over_budget(span))?;
        if !self.fits(cost) {
            return Err(self.over_budget(span));
        }
        let out = copies::make_mut(&mut text);
        out.reserve(added, scalars);
        for part in parts {
            if let Value::Text(part) = part {
                out.push_str(part);
            }
        }
        Ok(Value::Text(text))
    }

    /// A text of `size` bytes (`None` when its computation overflowed) that `write` writes,
    /// reserved against the budget with its block before its buffer is allocated, and made a
    /// value without a copy.
    fn text_within(
        &self,
        size: Option<usize>,
        span: Span,
        write: impl FnOnce(&mut String),
    ) -> Flow<'p> {
        let size = size.ok_or_else(|| self.over_budget(span))?;
        self.reserve_with(1, TEXT_BLOCK, size, span)?;
        let mut out = String::new();
        out.try_reserve_exact(size)
            .map_err(|_| self.over_budget(span))?;
        write(&mut out);
        Ok(Value::Text(Rc::new(Text::new(out))))
    }
}
