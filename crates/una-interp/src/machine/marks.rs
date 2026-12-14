//! The call sites that stand under a program counter above `public` (ADR 0117 amendment of
//! 2026-12-11, D), as the machine looks them up at each call.
//!
//! The checker marks them in Core IR by their spans (`Program::raised_calls`). When the program
//! is loaded, [`Marks::new`] copies them into a flat table of open addressing: each span sits
//! at most `window - 1` slots after its home slot, which a hash of the span gives, and the
//! table has `window - 1` slots past the last home, so a lookup never wraps. [`Marks::contains`]
//! compares the `window` slots from the home of the span it is asked about. A program with no
//! marked call skips the lookup.
//!
//! Cost: O(window) per call, with `window` fixed at load for the whole run and at most n, the
//! number of marked calls. The table first has (2n).next_power_of_two() home slots, from 2n to
//! 4n; when its window is above [`WINDOW`], it is built once more with twice as many, fewer
//! than 8n, and that one is kept. Building it is O(n) per size, at most two sizes.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use una_syntax::Span;

/// The window above which a table is built once more with twice as many home slots.
const WINDOW: usize = 8;

/// The marked call sites of a program, by their spans, in a table of bounded lookups.
pub(crate) struct Marks {
    /// Each marked span, at its home slot or within `window - 1` slots after it, in `mask + 1`
    /// home slots and `window - 1` more. A slot that holds no span of its own holds a copy of
    /// one marked span, so a lookup finds no span there that is not marked.
    slots: Vec<Span>,
    /// The home slots' count less 1, a power of 2 less 1.
    mask: usize,
    /// How many slots each lookup compares: 1 more than the largest distance of a span from
    /// its home slot, or 0 when no call is marked.
    window: usize,
}

impl Marks {
    /// The table of `spans`. O(n) per size, at most two sizes.
    pub(crate) fn new(spans: &BTreeSet<Span>) -> Marks {
        let Some(&filler) = spans.first() else {
            return Marks {
                slots: Vec::new(),
                mask: 0,
                window: 0,
            };
        };
        let homes = spans.len().saturating_mul(2).next_power_of_two();
        let marks = Marks::with_homes(spans, homes, filler);
        if marks.window <= WINDOW {
            return marks;
        }
        Marks::with_homes(spans, homes.saturating_mul(2), filler)
    }

    /// The table of `spans` over `homes` home slots, a power of 2, by linear probing that
    /// never wraps: a slot past the last home is added when a span needs it. Every slot that
    /// holds no span of its own holds `filler`, one of `spans`.
    fn with_homes(spans: &BTreeSet<Span>, homes: usize, filler: Span) -> Marks {
        let mask = homes.saturating_sub(1);
        let mut slots: Vec<Option<Span>> = vec![None; homes];
        let mut window = 1;
        for &span in spans {
            let home = home(span, mask);
            let mut at = home;
            while let Some(Some(_)) = slots.get(at) {
                at += 1;
            }
            if at == slots.len() {
                slots.push(None);
            }
            if let Some(slot) = slots.get_mut(at) {
                *slot = Some(span);
            }
            window = window.max(at - home + 1);
        }
        // Every home's window lies in the table.
        slots.resize(mask + window, None);
        Marks {
            slots: slots
                .into_iter()
                .map(|slot| slot.unwrap_or(filler))
                .collect(),
            mask,
            window,
        }
    }

    /// Whether the call at `span` is marked: the `window` slots from its home are compared,
    /// and none when no call is marked. O(window).
    pub(crate) fn contains(&self, span: Span) -> bool {
        if self.window == 0 {
            return false;
        }
        let home = home(span, self.mask);
        self.slots
            .get(home..home + self.window)
            .unwrap_or(&[])
            .iter()
            .fold(false, |found, slot| {
                found
                    | ((slot.file == span.file)
                        & (slot.start == span.start)
                        & (slot.end == span.end))
            })
    }

    /// How many slots each lookup compares.
    #[cfg(test)]
    fn window(&self) -> usize {
        self.window
    }

    /// How many home slots the table has.
    #[cfg(test)]
    fn homes(&self) -> usize {
        self.mask + 1
    }
}

/// The home slot of `span` in a table of `mask + 1` home slots: a hash of the span's file,
/// start and end, so the same for every run of the program.
fn home(span: Span, mask: usize) -> usize {
    let mut mix = Mix(0);
    span.hash(&mut mix);
    // The low bits of the hash pick the slot; the cast keeps them on a 32-bit target too.
    (mix.finish() as usize) & mask
}

/// A hash of a few words, fixed for every run: each word is folded in, and the result is
/// mixed with the finalizer of SplitMix64 so that its low bits depend on every word.
struct Mix(u64);

impl Mix {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for Mix {
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.add(u64::from(byte));
        }
    }

    fn write_usize(&mut self, word: usize) {
        self.add(word as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spans of two files: every span from `start` to `end` for `start < end <= n`.
    fn spans(n: usize) -> (Vec<Span>, Vec<Span>) {
        let mut sources = una_syntax::SourceDb::new();
        let a = sources.add("a.una", b"module a\n");
        let b = sources.add("b.una", b"module b\n");
        let mut first = Vec::new();
        let mut second = Vec::new();
        for start in 0..n {
            for end in start + 1..=n {
                first.push(Span::new(a, start, end));
                second.push(Span::new(b, start, end));
            }
        }
        (first, second)
    }

    /// The bounds of `marks`, a table of `n` spans: the window is at most `n`, it is above
    /// [`WINDOW`] only in a table built with twice the first count of home slots, and every
    /// window lies in the table.
    fn assert_bounds(marks: &Marks, n: usize) {
        let first = n.saturating_mul(2).next_power_of_two();
        assert!(
            marks.window() <= n,
            "window {} for {n} spans",
            marks.window()
        );
        assert!(
            marks.homes() == first || marks.homes() == first * 2,
            "{} home slots for {n} spans",
            marks.homes()
        );
        assert!(
            marks.window() <= WINDOW || marks.homes() == first * 2,
            "window {} in the first table",
            marks.window()
        );
        assert_eq!(marks.slots.len(), marks.homes() - 1 + marks.window());
    }

    #[test]
    fn no_marked_call_gives_an_empty_table() {
        let marks = Marks::new(&BTreeSet::new());
        assert_eq!(marks.window(), 0);
        let (first, _) = spans(4);
        assert!(first.iter().all(|&span| !marks.contains(span)));
    }

    #[test]
    fn a_lookup_finds_exactly_the_marked_spans() {
        // Spans that share a start, an end or a range in another file, as the calls of a
        // chain `a.b().c()` share their start: every other one is marked.
        let (first, second) = spans(40);
        let all: Vec<Span> = first.iter().chain(&second).copied().collect();
        let marked: BTreeSet<Span> = all.iter().step_by(2).copied().collect();
        let marks = Marks::new(&marked);
        assert_bounds(&marks, marked.len());
        for span in &all {
            assert_eq!(marks.contains(*span), marked.contains(span), "{span:?}");
        }
    }

    #[test]
    fn one_marked_call_is_found_and_no_other() {
        let (first, second) = spans(6);
        let Some(&only) = first.get(3) else {
            return;
        };
        let marks = Marks::new(&BTreeSet::from([only]));
        assert_eq!(marks.window(), 1);
        assert!(marks.contains(only));
        let others = first.iter().chain(&second).filter(|&&span| span != only);
        assert!(others.copied().all(|span| !marks.contains(span)));
    }

    #[test]
    fn a_table_keeps_its_bounds_at_growing_sizes() {
        // Every span of two files up to a length of 40, 1640 in all, and its prefixes.
        let (first, second) = spans(40);
        let all: Vec<Span> = first.iter().chain(&second).copied().collect();
        for n in [1, 2, 3, 10, 100, 820, 1640] {
            let marked: BTreeSet<Span> = all.iter().take(n).copied().collect();
            let marks = Marks::new(&marked);
            assert_bounds(&marks, n);
            assert!(marked.iter().all(|&span| marks.contains(span)));
        }
    }

    #[test]
    fn the_home_of_a_span_is_the_same_in_every_table_of_that_size() {
        let (first, _) = spans(8);
        for span in first {
            assert_eq!(home(span, 1023), home(span, 1023));
            assert!(home(span, 1023) <= 1023);
        }
    }
}
