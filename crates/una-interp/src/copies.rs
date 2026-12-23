//! The debug copy counter of ADR 0132 rule 17: how many times a run copied a whole list, map,
//! text, collection of `std.collections` or dense value that it already held, because it shares
//! the storage and could not work on it in place.
//!
//! **What one count is.** One O(n) copy of the storage of one value, whatever its size:
//! - an update (`append`, `set`, `with`, `push`, an interpolation `"{t}..."`, ...) of a value
//!   that another binding, value or closure still holds (`spec/16 §4` rule 7), an empty value
//!   included. An update in place counts nothing, however often its buffer grows, and neither
//!   does an update that changes nothing and gives the value back;
//! - `union` or `difference` of a set that would have updated its receiver in place, had it
//!   held it alone, and builds the result anew instead;
//! - the list that a `together for` visits, copied whether or not another value holds it.
//!
//! A cheap clone of a handle counts nothing. Neither does an operation whose result is a new
//! value whoever holds its argument (`sort`, `filter`, `keys`, `slice`, `compact`, ...): its cost
//! row already states it. A record or a tuple made anew costs its number of fields, which the
//! program's text fixes, so it is not counted, as the native runtime counts its own apart.
//!
//! **Against the native count** (`una-rt`'s `values::copies`). The two counts are each engine's
//! own, and a test asserts each by itself. An update of a shared list, map, collection or dense
//! value counts one in both engines, but for these differences.
//!
//! This count is higher where:
//! - an interpolation starts with a text that a binding of the function still holds, as
//!   `v = "{v}x"` while `kept` holds `v`, or that a later part repeats, as `v = "{v}{v}"`: one
//!   here, none there. Native code copies the text too, but makes the result by a plain
//!   concatenation, which does not count; it counts the copy of a text that only a record, a
//!   list or another value holds besides;
//! - a list is the `initial` of `fold`, or of the `update` of a `Map` or a `HashMap` at a key the
//!   map lacks, and the function given appends to it: the call still holds the list here, so its
//!   first append counts one, at each `fold` and at each new key, O(1) for an empty list; native
//!   code gives the list up, and counts none;
//! - `union` or `difference` of a `Set`, or `difference` of a `HashSet`, is rebuilt as above: one
//!   here, none there;
//! - a `together for` visits a list: one here, none there.
//!
//! The native count is higher where:
//! - an interpolation appends to a text literal, as the first append to `var v = ""` or at each
//!   new key of an `update` whose `initial` is `""`: its heap holds the literal for the whole run
//!   and copies it, where the interpreter makes the literal anew;
//! - `without` is given a key that a shared `Map` lacks: it copies the map first, where the
//!   interpreter gives the map back;
//! - the copy of a list does not fit the memory budget: it counts before the reservation, this
//!   counter after it. The run stops there, with U6003.
//!
//! **Where it lives.** On the thread: a run evaluates every task on one thread (`tasks.rs`), so
//! the count holds all of its tasks and none of another run's. It exists only under
//! `debug_assertions`; a release build has neither the counter nor its cost, and says so with
//! `None`. Nothing prints it, and no run's output, failure or memory budget reads it.
//!
//! Every update of shared storage goes through this module: `tests/copy_sites.rs` fails on a
//! copy-on-write call anywhere else in the crate.

#[cfg(debug_assertions)]
use std::cell::Cell;
use std::rc::Rc;

#[cfg(debug_assertions)]
thread_local! {
    /// The copies made on this thread since it started.
    static COPIES: Cell<usize> = const { Cell::new(0) };
}

/// How many lists, maps, texts, collections and dense values the interpreter has copied on this
/// thread since it started, rather than updated in place, because another value held them; also
/// the lists that `together for` visited. A test reads it before and after a run, on the thread
/// that runs it. `None` in a release build, which does not count: never read it as zero.
#[must_use]
pub fn copies() -> Option<usize> {
    #[cfg(debug_assertions)]
    {
        Some(COPIES.with(Cell::get))
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// Counts one copy, which the caller makes. O(1), and nothing in a release build.
#[inline]
pub(crate) fn copied() {
    #[cfg(debug_assertions)]
    COPIES.with(|copies| copies.set(copies.get().saturating_add(1)));
}

/// `Rc::make_mut`, counted: the value to update, in place when `shared` holds it alone, else on
/// a copy of it, O(n).
#[inline]
pub(crate) fn make_mut<T: Clone>(shared: &mut Rc<T>) -> &mut T {
    if Rc::strong_count(shared) > 1 {
        copied();
    }
    Rc::make_mut(shared)
}

/// `Rc::get_mut`, counted: the value to update in place when `shared` holds it alone. `None`
/// counts a copy, which the caller then makes by building its result anew.
#[inline]
pub(crate) fn held_alone<T>(shared: &mut Rc<T>) -> Option<&mut T> {
    let alone = Rc::get_mut(shared);
    if alone.is_none() {
        copied();
    }
    alone
}

/// A copy of what `shared` holds, counted, whoever else holds it: O(n).
#[inline]
pub(crate) fn duplicate<T: Clone>(shared: &Rc<T>) -> T {
    copied();
    shared.as_ref().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(debug_assertions))]
    #[test]
    fn a_release_build_has_no_count() {
        copied();
        let mut shared = Rc::new(vec![1]);
        let held = Rc::clone(&shared);
        make_mut(&mut shared).push(2);
        assert_eq!((held.len(), shared.len()), (1, 2));
        assert_eq!(copies(), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_shared_value_counts_and_one_held_alone_does_not() {
        let start = copies().unwrap();
        let since = || copies().unwrap() - start;
        let mut value = Rc::new(vec![1]);
        make_mut(&mut value).push(2);
        assert!(held_alone(&mut value).is_some());
        assert_eq!(since(), 0);
        let held = Rc::clone(&value);
        assert!(held_alone(&mut value).is_none());
        assert_eq!(since(), 1);
        make_mut(&mut value).push(3);
        assert_eq!(since(), 2);
        // The copy is held alone, so the next update is in place.
        make_mut(&mut value).push(4);
        assert_eq!(since(), 2);
        assert_eq!(duplicate(&held), [1, 2]);
        assert_eq!(since(), 3);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn the_count_of_a_thread_is_its_own() {
        let start = copies();
        let other = std::thread::spawn(|| {
            copied();
            copies()
        });
        assert_eq!(other.join().unwrap(), Some(1));
        assert_eq!(copies(), start);
    }
}
