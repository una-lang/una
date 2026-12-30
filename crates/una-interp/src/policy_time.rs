//! How long the policy calls of one turn may keep the thread, in a run that serves live peers
//! (`spec/27 §8` rule 2).
//!
//! The call of a policy is one step for the other tasks: its check points do not count toward
//! the turn, and the turn does not end at them. In a run that serves live peers, where every
//! task shares one thread and requests keep coming, one long call would keep them all waiting.
//! There the policy calls of a turn give way after [`LIMIT`] of the real clock, spent inside
//! them while another task was ready. Every other run lets each call finish.
//!
//! This module holds the whole of that choice: with [`LIMIT`] at `None`, a policy call finishes
//! first in every run.

use std::cell::Cell;
use std::time::{Duration, Instant};

/// The time that the policy calls of one turn may take while another task is ready, in a run
/// that serves live peers: 10 ms, a turn of native code under the real clock (ADR 0117 rule 2).
/// `None` lets each call finish.
pub(crate) const LIMIT: Option<Duration> = Some(Duration::from_millis(10));

/// The time that the turn in progress spent inside policy calls while another task was ready.
///
/// A mark of the clock is set where such a call begins, where a turn begins, and at each look.
/// A look adds the time since the mark, if another task was ready at the mark. So neither the
/// time that ordinary code took before a call, nor that of other tasks between two turns of
/// one call, is counted.
pub(crate) struct PolicyTime {
    /// The limit, in nanoseconds.
    limit: u64,
    /// The clock, in nanoseconds from any fixed point.
    now: Box<dyn Fn() -> u64>,
    /// What the turn spent, in nanoseconds.
    spent: Cell<u64>,
    /// When the mark was set, if another task was ready then.
    mark: Cell<Option<u64>>,
}

/// `time` in nanoseconds: a `u64` holds 584 years of them.
fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

impl PolicyTime {
    /// The time of a run that serves live peers, on the real clock: `None` without a [`LIMIT`].
    pub(crate) fn live() -> Option<PolicyTime> {
        let origin = Instant::now();
        LIMIT.map(|limit| PolicyTime::new(limit, move || nanos(origin.elapsed())))
    }

    /// The time against `limit`, on the clock `now`.
    pub(crate) fn new(limit: Duration, now: impl Fn() -> u64 + 'static) -> PolicyTime {
        PolicyTime {
            limit: nanos(limit),
            now: Box::new(now),
            spent: Cell::new(0),
            mark: Cell::new(None),
        }
    }

    /// Sets the mark, adding nothing; `others` says whether another task is ready. O(1).
    pub(crate) fn mark(&self, others: bool) {
        self.mark.set(others.then(|| (self.now)()));
    }

    /// A turn begins, with nothing spent, in a policy call or not. O(1).
    pub(crate) fn turn_begins(&self, others: bool) {
        self.spent.set(0);
        self.mark(others);
    }

    /// A look, inside a policy call or where it returns: adds the time since the mark, sets the
    /// mark again, and says whether the turn is over: its limit is spent and another task is
    /// ready. O(1), with at most one read of the clock.
    pub(crate) fn look(&self, others: bool) -> bool {
        let mark = self.mark.get();
        if mark.is_none() && !others {
            return false;
        }
        let now = (self.now)();
        if let Some(mark) = mark {
            let passed = now.saturating_sub(mark);
            self.spent.set(self.spent.get().saturating_add(passed));
        }
        self.mark.set(others.then_some(now));
        others && self.spent.get() >= self.limit
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_look_reads_the_clock_unless_nobody_is_ready_now_and_nobody_was_at_the_mark() {
        // The clock's value, and how many times it was read.
        let clock = Rc::new((Cell::new(0_u64), Cell::new(0_u32)));
        let own = Rc::clone(&clock);
        let time = PolicyTime::new(Duration::from_nanos(10), move || {
            own.1.set(own.1.get() + 1);
            own.0.get()
        });
        time.mark(false);
        // Each look: the clock, whether another task is ready, whether the turn is over, and
        // the reads of the clock so far.
        for (now, others, over, reads) in [
            // Nobody at the mark, nobody now: no read.
            (50, false, false, 0),
            // Somebody now: the mark is set, and nothing is added.
            (100, true, false, 1),
            // Somebody at the mark, nobody now: 9 are added, and the mark goes.
            (109, false, false, 2),
            (300, false, false, 2),
            // The time with nobody ready is not added: 9, then the tenth.
            (500, true, false, 3),
            (501, true, true, 4),
        ] {
            clock.0.set(now);
            assert_eq!(time.look(others), over, "at {now}");
            assert_eq!(clock.1.get(), reads, "reads of the clock at {now}");
        }
    }
}
