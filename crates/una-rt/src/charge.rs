//! The word for the memory in use (ADR 0102, amendment of 2026-12-25, item 4): one atomic count
//! of the bytes the process holds from its allocator, plus the stack its tasks are charged for,
//! which compiled code compares with the run's ceiling at a check point. The runtime's own checks
//! read the exact figure instead, and [`Count::check`] holds the word to it.
//!
//! Nothing here allocates, waits or panics, since the allocator's wrapper calls it, and the
//! arithmetic wraps. `Relaxed` is enough for every access: a thread always sees its own writes,
//! and a task's end already orders its writes before its join.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// What the cross-check adds to a word it found too low: past every ceiling, so that no memory
/// test of compiled code passes again and the runtime decides every check.
const PAST_EVERY_CEILING: usize = 1 << 63;

/// The most bytes that the word may be short of the exact figure: [`Count::start`].
const MOST_STEP: usize = 1024 * 1024;

/// The process's count. Its [`Count::word`] is `CHARGED` of the amendment.
pub(crate) static COUNT: Count = Count::new();

thread_local! {
    /// The bytes this thread allocated and released since its last comparison in the wrapper. A
    /// constant initializer and no destructor, so the allocator may use it at any point of the
    /// thread's life, and it allocates nothing.
    static MOVED: Cell<usize> = const { Cell::new(0) };
}

/// The word, and what its cross-check needs.
pub(crate) struct Count {
    /// `CHARGED`: written by the allocator's wrapper, by the two functions that raise and release
    /// the stack charge, and by the cross-check; read by compiled code.
    word: AtomicUsize,
    /// STEP: a sixteenth of the run's budget, at most 1 MiB. Before a run starts, no comparison
    /// can find the word too low.
    step: AtomicUsize,
    /// SHARE: STEP divided by the number of threads the run may use, so that all of them together
    /// leave at most one STEP uncompared.
    share: AtomicUsize,
    /// Whether the cross-check has closed the word, which it does once in a run.
    closed: AtomicBool,
}

impl Count {
    /// A count of nothing, for a process with no run yet.
    pub(crate) const fn new() -> Count {
        Count {
            word: AtomicUsize::new(0),
            step: AtomicUsize::new(usize::MAX),
            share: AtomicUsize::new(usize::MAX),
            closed: AtomicBool::new(false),
        }
    }

    /// The word itself, whose address compiled code reads in the thread's record.
    #[cfg(test)]
    pub(crate) const fn word(&self) -> &AtomicUsize {
        &self.word
    }

    /// Fixes STEP and SHARE for a run of `budget` bytes that may use `threads` threads.
    pub(crate) fn start(&self, budget: usize, threads: usize) {
        let step = (budget / 16).min(MOST_STEP);
        self.step.store(step, Ordering::Relaxed);
        self.share.store(step / threads.max(1), Ordering::Relaxed);
    }

    /// Counts `bytes`, before they are taken. One atomic addition.
    pub(crate) fn add(&self, bytes: usize) {
        self.word.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Takes `bytes` back, after they were released or refused. One atomic addition.
    pub(crate) fn sub(&self, bytes: usize) {
        self.word.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// At the end of a call of the wrapper that allocated or released `bytes`: once the thread's
    /// total since its last comparison reaches SHARE, compares the word with the figure `exact`
    /// reads. It never waits: when `exact` has none, during a change of the allocator's limit, the
    /// total stays and the next call compares. One addition and one comparison, and the reading at
    /// most once per SHARE bytes.
    pub(crate) fn moved(&self, bytes: usize, exact: impl Fn() -> Option<usize>) {
        let total = MOVED.get().saturating_add(bytes);
        let compared = total >= self.share.load(Ordering::Relaxed)
            && exact().is_some_and(|figure| {
                self.check(figure, &exact);
                true
            });
        MOVED.set(if compared { 0 } else { total });
    }

    /// Compares the word with `figure`, the exact bytes in use. When the word is more than STEP
    /// below it, and still is when `again` has read the figure anew, adds 2^63 to the word, once
    /// in a run: from then on compiled code calls the runtime at every check point, which decides
    /// exactly. Threads that allocate meanwhile can cause this without an error; it costs time and
    /// changes no result. O(1).
    pub(crate) fn check(&self, figure: usize, again: impl FnOnce() -> Option<usize>) {
        if self.short(figure)
            && again().is_some_and(|figure| self.short(figure))
            && !self.closed.swap(true, Ordering::Relaxed)
        {
            self.word.fetch_add(PAST_EVERY_CEILING, Ordering::Relaxed);
        }
    }

    /// Whether the word is more than STEP below `figure`. The difference is read as signed, so a
    /// word above the figure, as a closed one, is never short, and one that wrapped below 0 is.
    fn short(&self, figure: usize) -> bool {
        let less = figure.wrapping_sub(self.word.load(Ordering::Relaxed));
        less < PAST_EVERY_CEILING && less > self.step.load(Ordering::Relaxed)
    }
}

/// The bytes that an allocation of `bytes` adds to the count: all of them, but in the test build
/// whose count leaves out half (ADR 0102, amendment of 2026-12-25, item 10).
pub(crate) const fn allocated(bytes: usize) -> usize {
    if cfg!(feature = "count-omits") {
        bytes - bytes / 2
    } else {
        bytes
    }
}

/// The bytes that a release of `bytes` takes off the count: all of them, once, but in the test
/// build that counts every release of 32 bytes or more twice (item 10).
pub(crate) const fn released(bytes: usize) -> usize {
    if cfg!(feature = "count-releases-twice") && bytes >= 32 {
        bytes.wrapping_mul(2)
    } else {
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A count whose word is `word`, of a run of 16 MiB on one thread: STEP is 1 MiB.
    fn count(word: usize) -> Count {
        let count = Count::new();
        count.start(16 << 20, 1);
        count.add(word);
        count
    }

    #[test]
    fn step_is_a_sixteenth_of_the_budget_and_share_a_thread_s_part_of_it() {
        for (budget, threads, step, share) in [
            (1 << 20, 1, 1 << 16, 1 << 16),
            (1 << 20, 1024, 1 << 16, 64),
            (256 << 20, 8, 1 << 20, 1 << 17),
            (usize::MAX, 0, 1 << 20, 1 << 20),
        ] {
            let count = Count::new();
            count.start(budget, threads);
            assert_eq!(count.step.load(Ordering::Relaxed), step);
            assert_eq!(count.share.load(Ordering::Relaxed), share);
        }
    }

    #[test]
    fn a_word_more_than_a_step_short_is_closed_once_and_never_below_a_ceiling_again() {
        let step = 1 << 20;
        let held = 5 << 20;
        // At the step, and above the figure, the word stays.
        for word in [held - step, held, held + step, usize::MAX >> 1] {
            let count = count(word);
            count.check(held, || Some(held));
            assert_eq!(count.word().load(Ordering::Relaxed), word);
        }
        // One byte past it, and wrapped below 0, it is closed; a second finding adds nothing.
        for word in [held - step - 1, 0, 0usize.wrapping_sub(1)] {
            let count = count(word);
            count.check(held, || Some(held));
            let closed = word.wrapping_add(PAST_EVERY_CEILING);
            assert_eq!(count.word().load(Ordering::Relaxed), closed);
            count.check(usize::MAX >> 1, || Some(usize::MAX >> 1));
            assert_eq!(count.word().load(Ordering::Relaxed), closed);
        }
    }

    #[test]
    fn a_shortage_that_the_second_reading_does_not_confirm_changes_nothing() {
        let held = 5 << 20;
        for again in [None, Some(1 << 20)] {
            let count = count(1 << 20);
            count.check(held, || again);
            assert_eq!(count.word().load(Ordering::Relaxed), 1 << 20);
        }
    }

    #[test]
    fn before_a_run_starts_no_word_is_short() {
        let count = Count::new();
        count.check(usize::MAX >> 1, || Some(usize::MAX >> 1));
        assert_eq!(count.word().load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_thread_compares_at_the_call_that_reaches_its_share_and_waits_for_no_change_of_the_limit() {
        // On a thread of its own, whose total starts at 0; the process's own count, which the
        // wrapper moves on this thread, shares the total, so nothing here allocates before the
        // readings are taken.
        std::thread::spawn(|| {
            let count = count(0);
            let readings = Cell::new(0);
            let read = |figure: Option<usize>| {
                let readings = &readings;
                move || {
                    readings.set(readings.get() + 1);
                    figure
                }
            };
            MOVED.set(0);
            count.moved((1 << 20) - 1, read(Some(0)));
            let under = readings.get();
            // The limit is changing: no figure, so the next call reads it, however small.
            count.moved(1, read(None));
            let refused = readings.get();
            count.moved(0, read(Some(0)));
            let compared = readings.get();
            count.moved(0, read(Some(0)));
            assert_eq!((under, refused, compared, readings.get()), (0, 1, 2, 2));
        })
        .join()
        .unwrap();
    }
}
