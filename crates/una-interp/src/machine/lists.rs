//! The prelude's list functions that build a new list (`spec/20 §6`, `spec/23 §4` rule 2):
//! `sort`, a sorted copy; `map`, one result per element; and `filter`, the elements its
//! predicate keeps. Each one reserves the list it allocates against the memory budget before
//! it allocates it (`spec/11 §7`, #3084), as the text builders of `texts.rs` do (#3025): a list
//! that does not fit aborts the run with U6003, `this call exceeds the memory limit of N MiB`,
//! at the call, never the process at the allocator's hard ceiling. The sizes are computed in
//! checked arithmetic, so a size whose computation overflows fails the check. The costs are
//! unchanged: `sort` O(n log n) comparisons in O(n) space, `map` and `filter` O(n)
//! applications, and the checks add O(n) for `sort` and O(1) per element for `filter`.

use std::rc::Rc;

use una_syntax::Span;

use super::dense::clone_heap;
use super::{Flow, Machine};
use crate::value::{Value, compare};

/// The bytes of one element of a list.
const ELEMENT: usize = std::mem::size_of::<Value<'static>>();

/// The capacity of the first buffer `filter` allocates, so a filter that keeps a few elements
/// grows its buffer once.
const FIRST_CAPACITY: usize = 4;

impl<'p> Machine<'p, '_> {
    /// `sort(items)`, ascending and stable (`spec/20 §6` rule 2): a copy of the list, sorted in
    /// place. Reserved before the copy, an upper bound of the peak: the copy's `n` elements;
    /// the heap their clones allocate of their own, the limbs of a wide integer or of a wide
    /// decimal coefficient ([`Machine::clones_heap`]); and the scratch buffer of the standard
    /// library's stable sort, at most `n` elements more (the documented allocation of
    /// `slice::sort_by`: none for a short slice, `n` for a medium one, `n / 2` beyond).
    pub(super) fn sort(&self, items: &[Value<'p>], span: Span) -> Flow<'p> {
        let n = items.len();
        let peak = n.checked_mul(2).ok_or_else(|| self.over_budget(span))?;
        self.reserve_with(peak, ELEMENT, Self::clones_heap(items.iter()), span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(n)
            .map_err(|_| self.over_budget(span))?;
        out.extend(items.iter().cloned());
        out.sort_by(compare);
        Ok(Value::List(Rc::new(out)))
    }

    /// `map(items, each)`: the list of its `n` results is reserved, exactly, before the first
    /// application. Each result is made by `each`, whose calls check the budget as any call
    /// does.
    pub(super) fn map(&mut self, items: &[Value<'p>], each: &Value<'p>, span: Span) -> Flow<'p> {
        self.reserve(items.len(), ELEMENT, span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(items.len())
            .map_err(|_| self.over_budget(span))?;
        for item in items {
            out.push(self.apply(each, vec![item.clone()], span)?);
        }
        Ok(Value::List(Rc::new(out)))
    }

    /// `filter(items, keep)`: how many elements it keeps is known only at the end, so its
    /// buffer grows as they come, and each growth is reserved before it is allocated, exactly:
    /// to twice the capacity, at least [`FIRST_CAPACITY`] and at most `n`, so the buffer never
    /// holds room for more than the list's elements, and grows O(log n) times. Each kept
    /// element's clone is reserved with its heap ([`clone_heap`]).
    pub(super) fn filter(&mut self, items: &[Value<'p>], keep: &Value<'p>, span: Span) -> Flow<'p> {
        let mut out: Vec<Value<'p>> = Vec::new();
        for item in items {
            if !matches!(
                self.apply(keep, vec![item.clone()], span)?,
                Value::Bool(true)
            ) {
                continue;
            }
            // `out.len() < items.len()` here, so a full buffer grows by at least one.
            let room = if out.len() < out.capacity() {
                0
            } else {
                out.capacity()
                    .saturating_mul(2)
                    .max(FIRST_CAPACITY)
                    .min(items.len())
                    .saturating_sub(out.len())
            };
            let cost = room
                .checked_mul(ELEMENT)
                .and_then(|bytes| bytes.checked_add(clone_heap(item)));
            match cost {
                Some(0) => {}
                Some(cost) if self.fits(cost) => {}
                _ => return Err(self.over_budget(span)),
            }
            out.try_reserve_exact(room)
                .map_err(|_| self.over_budget(span))?;
            out.push(item.clone());
        }
        Ok(Value::List(Rc::new(out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_the_size_the_conformance_cases_are_sized_for() {
        // The over-budget cases of #3084 (`filter_memory_budget` above all) derive their
        // sizes from 40 bytes a list element: a `BigInt` of 32 bytes, and a `Decimal`'s scale
        // and the tag beside it. If this changes, re-derive those sizes before changing it.
        assert_eq!(ELEMENT, 40);
    }
}
