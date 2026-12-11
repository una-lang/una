//! The prelude's text functions whose result can be larger than their arguments: `split`,
//! `chars` and `bytes`, which make a list, and `join`, `replace` and `quote_json`, which make a
//! text (`spec/22 §2`, `spec/23 §4` rule 2). Each one computes the bytes of its result first,
//! in one pass over its arguments, and reserves them against the memory budget before it
//! allocates (`spec/11 §7`, #3025): a result that does not fit aborts the run with U6003, `this
//! call exceeds the memory limit of N MiB`, at the call, never the process at the allocator's
//! hard ceiling. The sizes are computed in checked arithmetic, so a size whose computation
//! overflows fails the check, as a dense buffer's does (`dense.rs`). Each function stays
//! O(b + m) in time, b the bytes of the text and m those of the other arguments: the pass that
//! sizes the result is one more pass of the same order.

use std::rc::Rc;

use una_core::Text;
use una_syntax::Span;

use super::{Flow, Machine};
use crate::value::Value;

/// The heap bytes of one text value besides its UTF-8 buffer: the reference-counted block of
/// its [`Text`], two counts and the text. Its buffer is allocated with exactly its bytes, and
/// its index of positions is built only by a later positional operation.
const TEXT_BLOCK: usize = std::mem::size_of::<Text>() + 2 * std::mem::size_of::<usize>();

/// The bytes of one element of a list.
const ELEMENT: usize = std::mem::size_of::<Value<'static>>();

impl<'p> Machine<'p, '_> {
    /// `split(t, on)` (`spec/22 §2` rule 1): the pieces are counted and measured first, then
    /// reserved, the list's elements and each piece's block and buffer, before any is made.
    pub(super) fn split(&self, t: &str, on: &str, span: Span) -> Flow<'p> {
        let (count, bytes) = t.split(on).fold((0usize, 0usize), |(count, bytes), piece| {
            (count.saturating_add(1), bytes.saturating_add(piece.len()))
        });
        self.reserve_with(count, ELEMENT + TEXT_BLOCK, bytes, span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| self.over_budget(span))?;
        out.extend(t.split(on).map(Value::text));
        Ok(Value::List(Rc::new(out)))
    }

    /// `chars(t)`: one text per scalar value, its bytes those of `t`.
    pub(super) fn chars(&self, t: &Text, span: Span) -> Flow<'p> {
        let mut buffer = [0; 4];
        let count = t.scalars();
        self.reserve_with(count, ELEMENT + TEXT_BLOCK, t.len(), span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| self.over_budget(span))?;
        out.extend(t.chars().map(|c| Value::text(c.encode_utf8(&mut buffer))));
        Ok(Value::List(Rc::new(out)))
    }

    /// `bytes(t)`: one `U8` per byte, an integer below 2^64 that holds no heap of its own.
    pub(super) fn bytes(&self, t: &str, span: Span) -> Flow<'p> {
        self.reserve(t.len(), ELEMENT, span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(t.len()).map_err(|_| self.over_budget(span))?;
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
        let size = kept.zip(added).and_then(|(kept, added)| kept.checked_add(added));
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
        out.try_reserve_exact(size).map_err(|_| self.over_budget(span))?;
        write(&mut out);
        Ok(Value::Text(Rc::new(Text::new(out))))
    }
}
