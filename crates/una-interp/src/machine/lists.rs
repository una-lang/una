//! The prelude's list functions that build or grow a list (`spec/20 §6`, `spec/23 §4` rule 2,
//! `spec/14 §1`): `sort`, a sorted copy; `map`, one result per element; `filter`, the elements
//! its predicate keeps; and `append` and `set`, which update a list in place when they hold it
//! alone and copy it otherwise (#201). Each one reserves the list it allocates, or the growth
//! of its buffer, against the memory budget before it allocates it (`spec/11 §7`, #3084,
//! #3199), as the text builders of `texts.rs` do (#3025): a list that does not fit aborts the
//! run with U6003, `this call exceeds the memory limit of N MiB`, at the call, never the
//! process at the allocator's hard ceiling. The sizes are computed in checked arithmetic, so a
//! size whose computation overflows fails the check. The costs are unchanged: `sort`
//! O(n log n) comparisons in O(n) space, `map` and `filter` O(n) applications, `append` O(1)
//! amortized in place and `append` and `set` O(n) when they copy; the checks add O(n) for
//! `sort` and for a copy, and O(1) per element for `filter` and per `append` in place.

use std::rc::Rc;

use una_syntax::Span;

use super::dense::clone_heap;
use super::{Flow, Machine, Stop};
use crate::copies;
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
            self.room_for_one(&mut out, items.len(), clone_heap(item), span)?;
            out.push(item.clone());
        }
        Ok(Value::List(Rc::new(out)))
    }

    /// Makes room in `out` for one element more, within the memory budget: a full buffer grows
    /// to twice its capacity, at least [`FIRST_CAPACITY`] and at most `most` elements, which
    /// must exceed its length. The growth, and `extra` bytes more that the caller allocates
    /// with the element, are reserved before the buffer grows, exactly. Twice the capacity
    /// keeps the growths O(log n) for n elements, so the check costs O(1) amortized per element.
    /// The run then holds at most the budget once the buffer has grown, and at most one and a
    /// half times it while the old buffer and the new one are both held, well within the
    /// allocator's hard ceiling of twice the budget (ADR 0061 rule 3, #3199).
    fn room_for_one(
        &self,
        out: &mut Vec<Value<'p>>,
        most: usize,
        extra: usize,
        span: Span,
    ) -> Result<(), Stop<'p>> {
        let room = if out.len() < out.capacity() {
            0
        } else {
            out.capacity()
                .saturating_mul(2)
                .max(FIRST_CAPACITY)
                .min(most)
                .saturating_sub(out.len())
        };
        let cost = room
            .checked_mul(ELEMENT)
            .and_then(|bytes| bytes.checked_add(extra));
        match cost {
            Some(0) => {}
            Some(cost) if self.fits(cost) => {}
            _ => return Err(self.over_budget(span)),
        }
        out.try_reserve_exact(room)
            .map_err(|_| self.over_budget(span))
    }

    /// `append(xs, item)` (`spec/14 §1`): in place when the call holds the list alone, its
    /// buffer grown as [`Machine::room_for_one`] reserves it, so a list of n elements built by
    /// n appends grows O(log n) times (#201, #3199). Otherwise a copy of its `n + 1` elements,
    /// reserved before it is allocated with the heap the clones of its elements allocate of
    /// their own ([`Machine::clones_heap`]), as `sort` reserves its copy.
    pub(super) fn append(
        &self,
        mut items: Rc<Vec<Value<'p>>>,
        item: Value<'p>,
        span: Span,
    ) -> Flow<'p> {
        if let Some(out) = Rc::get_mut(&mut items) {
            self.room_for_one(out, usize::MAX, 0, span)?;
            out.push(item);
            return Ok(Value::List(items));
        }
        let n = items
            .len()
            .checked_add(1)
            .ok_or_else(|| self.over_budget(span))?;
        let mut out = self.copy_reserved(n, Self::clones_heap(items.iter()), span)?;
        copies::copied();
        out.extend(items.iter().cloned());
        out.push(item);
        Ok(Value::List(Rc::new(out)))
    }

    /// `set(edit xs, index, item)` (`spec/14 §1`, `spec/17 §4`) at `slot`, which the caller
    /// checked is inside the list: in place when the call holds the list alone, with no
    /// allocation. Otherwise a copy of its n elements, reserved before it is allocated with the
    /// heap the clones of the elements it keeps allocate of their own, as `append` reserves its
    /// copy (#3199).
    pub(super) fn set_at(
        &self,
        mut items: Rc<Vec<Value<'p>>>,
        slot: usize,
        item: Value<'p>,
        span: Span,
    ) -> Flow<'p> {
        if let Some(cells) = Rc::get_mut(&mut items) {
            if let Some(cell) = cells.get_mut(slot) {
                *cell = item;
            }
            return Ok(Value::List(items));
        }
        let kept = items
            .iter()
            .enumerate()
            .filter(|&(at, _)| at != slot)
            .map(|(_, value)| value);
        let mut out = self.copy_reserved(items.len(), Self::clones_heap(kept), span)?;
        copies::copied();
        let mut item = Some(item);
        for (at, value) in items.iter().enumerate() {
            out.push(match item.take_if(|_| at == slot) {
                Some(item) => item,
                None => value.clone(),
            });
        }
        Ok(Value::List(Rc::new(out)))
    }

    /// An empty buffer with room for `n` elements, reserved with `extra` bytes more against the
    /// memory budget before it is allocated, and allocated fallibly.
    fn copy_reserved(
        &self,
        n: usize,
        extra: usize,
        span: Span,
    ) -> Result<Vec<Value<'p>>, Stop<'p>> {
        self.reserve_with(n, ELEMENT, extra, span)?;
        let mut out = Vec::new();
        out.try_reserve_exact(n)
            .map_err(|_| self.over_budget(span))?;
        Ok(out)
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
