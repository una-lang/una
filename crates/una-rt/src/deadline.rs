//! Deadlines in native code: the one of a `for ever within d` loop (`spec/26 §7`, ADR 0116 rule
//! 11), and those of `e within d` (`spec/27 §5`, ADR 0117 rule 5).
//!
//! **`for ever within d`.** Each iteration has the deadline `d` after its start, and every
//! interruptible operation it waits on, or starts later, fails at once with its time-out failure
//! once the deadline has passed. The iteration's one `timeout` event is appended, with the path
//! of the task that runs the loop, where the iteration's own control flow first observes such a
//! failure: its own operation's, or the join of a block one of whose tasks met the deadline. So
//! the trace does not depend on which task met it first. A loop arms the deadline at each
//! iteration, O(1), and the tasks of its body start from the one of the iteration that starts
//! them, so the deadline cuts their waits too.
//!
//! **`e within d`.** [`within_enter`] pushes a frame with the deadline `d` after now and a
//! cancellation entry of the task (`runtime::Cancel`), which the timer thread sets once the
//! deadline passes (`timer`). The task's check points, and those of the tasks started inside
//! `e`, which inherit the entry, then stop, and the stop reaches the `within`, whose
//! [`within_end`] decides what it means: its own time-out, an outer `within`'s, or a stop of the
//! task that goes on. Interruptible operations inside `e` wait no longer than the earliest
//! deadline that covers them. Arming and ending are O(1) (`timer`).
//!
//! **Under virtual time** no timer runs: the clock moves only by the run's own waits, a wait for a
//! refill at a limit among them (`spec/27 §10`), and a wait of any task moves it for every task. So
//! every check point of a thread under virtual time, a worker's or `una-main`'s
//! (`runtime::Hot::attention`), the check point that resumes after a yield (`sched::yield_due`) and
//! the start of each task of a block (`tasks`), compares the clock with the earliest deadline that
//! covers its task and whose entry is not set yet, own or inherited (`virtual_check`), and sets
//! the entry of each one the clock has reached, as the timer would: `e` is cut at that check point,
//! as the interpreter cuts it at its own (`spec/27 §5` rule 5, §8 rule 3, #1823). O(1) per check
//! point while no deadline has passed; O(frames) once at the check point that finds one passed.
//!
//! **Nanoseconds** (ADR 0116 amendment of 2026-10-25, P13, #1151). Every deadline here is a
//! moment in nanoseconds of the run's clock (`Clock::now_nanos`), armed on a reading in
//! nanoseconds and compared with one: a `within d` or an iteration of `for ever within d` lasts
//! exactly `d` from the moment it was armed. A reading in whole milliseconds, as before, gave
//! it between `d - 1` and `d` milliseconds, by the phase within a millisecond that earlier
//! code, `secret` code included, left. A `u128` holds every such moment, so no deadline is
//! beyond the clock. Under virtual time the readings are whole milliseconds, as before, and
//! the outcomes are unchanged. `d` itself stays in milliseconds, as `Clock.now` does.
//!
//! The state is a task's own: a worker swaps it with the task's `Slots` (`sched`).

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use una_interp::{Event, EventOutcome};

use crate::runtime::with_state;
use crate::timer::Timers;
use crate::values;
use crate::wheel::TimerId;

/// The nanoseconds of a millisecond.
const NANOS_PER_MILLI: u128 = 1_000_000;

/// The deadline `ms` milliseconds after the moment `now`, both in nanoseconds of the run's
/// clock: exactly `now + ms × 1,000,000`, with no rounding (P13, #1151). `None` only past what
/// a `u128` holds, which no reading reaches. O(1).
pub(crate) fn deadline_after(now: u128, ms: u64) -> Option<u128> {
    now.checked_add(u128::from(ms) * NANOS_PER_MILLI)
}

/// The duration of `nanos` nanoseconds, `Duration::MAX` past what it holds.
pub(crate) fn duration(nanos: u128) -> Duration {
    let seconds = u64::try_from(nanos / 1_000_000_000).unwrap_or(u64::MAX);
    // Below 1,000,000,000, so `Duration::new` never carries into the seconds.
    let rest = u32::try_from(nanos % 1_000_000_000).unwrap_or(0);
    if seconds == u64::MAX {
        Duration::MAX
    } else {
        Duration::new(seconds, rest)
    }
}

/// The deadline of the iteration in progress.
#[derive(Clone, Debug)]
pub(crate) struct Deadline {
    /// The deadline of each iteration, in milliseconds.
    period: u64,
    /// When the iteration's deadline passes, in nanoseconds of the run's clock, real or
    /// virtual (ADR 0116 rule 19); `None` before the first iteration.
    at: Option<u128>,
    /// The iteration, from 1.
    iteration: u64,
    /// The path of the task that runs the loop.
    owner: String,
    /// The last iteration whose `timeout` event is in the trace.
    reported: Arc<AtomicU64>,
    /// The last iteration one of whose tasks met the deadline, shared with those tasks.
    hit: Arc<AtomicU64>,
}

/// What a task starts from: the deadline of the `for ever within` iteration that starts it, and
/// the earliest deadline of the `within`s it runs inside.
#[derive(Clone, Debug, Default)]
pub(crate) struct Inherited {
    ever: Option<Deadline>,
    /// In nanoseconds of the run's clock.
    within: Option<u128>,
    /// The cancellation entries of those `within`s, to tell a cut from another cancellation.
    flags: Vec<Arc<AtomicUsize>>,
    /// Under virtual time, the deadline of each entry of `flags`, at the same position, which
    /// [`virtual_check`] compares with the clock; empty on the real clock, whose timer thread
    /// sets the entries.
    ats: Vec<Option<u128>>,
}

/// A `within` in progress on the task (ADR 0117 rule 5).
struct Frame {
    /// The frame's id in its task, which the generated code passes back to [`within_end`].
    id: i64,
    /// When the deadline passes, in nanoseconds of the run's clock; `None` beyond it.
    at: Option<u128>,
    /// The cancellation entry: cancelled once its count is below 1, which the timer does.
    flag: Arc<AtomicUsize>,
    /// The timer, under the real clock, and the run's timers that hold it.
    timer: Option<(Arc<Timers>, TimerId)>,
    /// What a cut restores: whether the task ran a `for ever` body, and that loop's deadline.
    in_ever: bool,
    ever: Option<Deadline>,
    /// The position of its cancellation entry in the task's: an operation in progress shields
    /// the entries before the ones it started with (`spec/19 §6` rule 4).
    entry: usize,
}

/// A task's deadlines.
#[derive(Default)]
struct Local {
    ever: Option<Deadline>,
    withins: Vec<Frame>,
    /// The earliest deadline of the `within`s of the task's ancestors that cover it, in
    /// nanoseconds.
    inherited: Option<u128>,
    /// Their cancellation entries.
    inherited_flags: Vec<Arc<AtomicUsize>>,
    /// Under virtual time, their deadlines, as `Inherited::ats`; empty on the real clock.
    inherited_ats: Vec<Option<u128>>,
    /// Under virtual time, the earliest deadline of the frames and of the inherited entries not
    /// set yet ([`pending`]); `None` on the real clock and when none passes.
    due: Option<u128>,
    /// The id of the next frame.
    next: i64,
}

/// A task's deadlines while it is parked (`sched`).
#[derive(Default)]
pub(crate) struct Slots {
    local: Local,
    used: bool,
}

thread_local! {
    static LOCAL: RefCell<Local> = RefCell::new(Local::default());
    /// Whether [`LOCAL`] was ever set on this thread, so that a thread that never ran a
    /// deadline never touches it.
    static USED: Cell<bool> = const { Cell::new(false) };
}

/// Exchanges the thread's deadlines with `slots`: twice is the identity. O(1).
pub(crate) fn swap_slots(slots: &mut Slots) {
    slots.used = USED.with(|used| used.replace(slots.used));
    LOCAL.with(|cell| match cell.try_borrow_mut() {
        Ok(mut local) => std::mem::swap(&mut *local, &mut slots.local),
        Err(_) => std::process::abort(),
    });
}

/// `f` of the thread's deadlines, marking them used.
fn local<R>(f: impl FnOnce(&mut Local) -> R) -> R {
    USED.with(|used| used.set(true));
    LOCAL.with(|cell| f(&mut cell.borrow_mut()))
}

/// The milliseconds of the borrowed integer `word`: a value below 1, which verification
/// refutes, is 0, so it has passed at once; one beyond `u64` never passes.
fn millis(word: i64) -> u64 {
    let value = values::int_value(word);
    if value.sign() == una_core::bigint::Sign::Minus {
        0
    } else {
        u64::try_from(&value).unwrap_or(u64::MAX)
    }
}

/// Enters a `for ever within` loop whose deadline is the integer of the borrowed word `word`,
/// in milliseconds.
pub fn enter(word: i64) {
    let period = millis(word);
    let owner = with_state(|state| state.path.clone()).unwrap_or_default();
    local(|local| {
        local.ever = Some(Deadline {
            period,
            at: None,
            iteration: 0,
            owner,
            reported: Arc::new(AtomicU64::new(0)),
            hit: Arc::new(AtomicU64::new(0)),
        });
    });
}

/// Starts an iteration of the loop: its deadline is the period after now, in nanoseconds.
pub fn iteration() {
    local(|local| {
        if let Some(deadline) = local.ever.as_mut() {
            deadline.iteration += 1;
            deadline.at = deadline_after(crate::runtime::clock().now_nanos(), deadline.period);
        }
    });
}

/// Leaves the loop: no deadline applies after it.
pub fn leave() {
    if USED.with(Cell::get) {
        LOCAL.with(|cell| cell.borrow_mut().ever = None);
    }
}

/// The deadline of the iteration in progress.
fn ever() -> Option<Deadline> {
    if !USED.with(Cell::get) {
        return None;
    }
    LOCAL.with(|cell| cell.borrow().ever.clone())
}

/// The deadlines a task started now inherits.
pub(crate) fn current() -> Inherited {
    if !USED.with(Cell::get) {
        return Inherited::default();
    }
    LOCAL.with(|cell| {
        let local = cell.borrow();
        let ats = if crate::runtime::clock().is_virtual() {
            local
                .withins
                .iter()
                .map(|frame| frame.at)
                .chain(local.inherited_ats.iter().copied())
                .collect()
        } else {
            Vec::new()
        };
        Inherited {
            ever: local.ever.clone(),
            within: earliest(&local),
            flags: local
                .withins
                .iter()
                .map(|frame| Arc::clone(&frame.flag))
                .chain(local.inherited_flags.iter().cloned())
                .collect(),
            ats,
        }
    })
}

/// The earliest deadline of the `within`s that cover the task's code now, in nanoseconds.
fn earliest(local: &Local) -> Option<u128> {
    local
        .withins
        .iter()
        .filter_map(|frame| frame.at)
        .chain(local.inherited)
        .min()
}

/// Makes `inherited` the deadlines of a task's thread.
pub(crate) fn adopt(inherited: Inherited) {
    if inherited.ever.is_none() && inherited.within.is_none() && !USED.with(Cell::get) {
        return;
    }
    local(|local| {
        *local = Local {
            ever: inherited.ever,
            withins: Vec::new(),
            inherited: inherited.within,
            inherited_flags: inherited.flags,
            inherited_ats: inherited.ats,
            due: None,
            next: 0,
        };
        // `ats` is filled only under virtual time, so the real clock reads no clock here.
        if !local.inherited_ats.is_empty() {
            local.due = pending(local);
        }
    });
}

/// Under virtual time, the earliest deadline of the task's frames and inherited entries whose
/// entry is not set yet: the next one [`virtual_check`] waits for. Called only under virtual
/// time (the callers branch on the clock, a non-empty `inherited_ats` or a `due` already set,
/// which only virtual time gives): on the real clock the timer sets the entries. O(frames).
fn pending(local: &Local) -> Option<u128> {
    let unset = |flag: &Arc<AtomicUsize>| flag.load(Ordering::SeqCst) != 0;
    local
        .withins
        .iter()
        .filter(|frame| unset(&frame.flag))
        .filter_map(|frame| frame.at)
        .chain(
            local
                .inherited_ats
                .iter()
                .zip(&local.inherited_flags)
                .filter(|(_, flag)| unset(flag))
                .filter_map(|(at, _)| *at),
        )
        .min()
}

/// A check point under virtual time (`runtime::Hot::attention`, on its counting path): once the
/// clock has reached the earliest deadline not set yet that covers the task, own or inherited,
/// sets the cancellation entry of every one the clock has reached, as the timer does on the real
/// clock, so this check point stops the task and its `within` reports (`spec/27 §5` rule 5, §8
/// rule 3, #1823). One clock reading and one comparison while none has passed, O(1); O(frames)
/// at the check point that finds one passed, which then waits for the next.
pub(crate) fn virtual_check() {
    if !USED.with(Cell::get) {
        return;
    }
    LOCAL.with(|cell| {
        // No check point runs while the deadlines are borrowed: they are borrowed only inside
        // this module, which runs no compiled code meanwhile. Were one to, it fails closed, as
        // `swap_slots` does, rather than miss a cut.
        let Ok(mut local) = cell.try_borrow_mut() else {
            std::process::abort();
        };
        let Some(due) = local.due else {
            return;
        };
        let now = crate::runtime::clock().now_nanos();
        if now < due {
            return;
        }
        let reached = |at: &Option<u128>| at.is_some_and(|at| at <= now);
        for frame in local.withins.iter().filter(|frame| reached(&frame.at)) {
            frame.flag.store(0, Ordering::SeqCst);
        }
        for (_, flag) in local
            .inherited_ats
            .iter()
            .zip(&local.inherited_flags)
            .filter(|(at, _)| reached(at))
        {
            flag.store(0, Ordering::SeqCst);
        }
        local.due = pending(&local);
    });
}

/// Whether a `within` that covers the task's code has passed its deadline, its own or one of
/// the tasks above it: a cancellation of the task, or of the tasks it started, is then a cut
/// (`spec/27 §5`), whose stopped tasks all end with their `cancelled` events.
pub(crate) fn cut() -> bool {
    if !USED.with(Cell::get) {
        return false;
    }
    LOCAL.with(|cell| {
        let local = cell.borrow();
        // Only the `within`s that the operation in progress does not shield, those whose
        // cancellation entries come at or after the ones it began with, as the interpreter
        // reads its own (`Machine::within_shield`, `spec/19 §6` rule 4).
        crate::runtime::unshielded_entries(|entries| {
            entries.iter().any(|(count, _)| {
                count.load(Ordering::SeqCst) == 0
                    && local
                        .withins
                        .iter()
                        .map(|frame| &frame.flag)
                        .chain(&local.inherited_flags)
                        .any(|flag| Arc::ptr_eq(flag, count))
            })
        })
        .unwrap_or(false)
    })
}

impl Inherited {
    /// The bytes it owns beyond itself, for the reservation of a task's start (ADR 0113 rule
    /// 2): the entries of the `within`s that cover the task, with their deadlines under virtual
    /// time, and the path of the task that runs
    /// a `for ever within`.
    pub(crate) fn owned_bytes(&self) -> usize {
        self.flags
            .len()
            .saturating_mul(size_of::<Arc<AtomicUsize>>())
            .saturating_add(self.ats.len().saturating_mul(size_of::<Option<u128>>()))
            .saturating_add(self.ever.as_ref().map_or(0, |ever| ever.owner.len()))
    }
}

/// Which deadline bounds an interruptible operation that starts now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    /// The `for ever within` iteration's.
    Ever,
    /// A `within`'s.
    Within,
}

/// The earliest deadline that covers the task's code: the time left before it on the run's
/// clock, which deadline it is, and its moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Covering {
    /// The time left, zero once it has passed.
    pub(crate) left: Duration,
    /// Which deadline it is.
    pub(crate) bound: Bound,
    /// Its moment, in nanoseconds of the run's clock.
    pub(crate) at: u128,
}

impl Covering {
    /// The moment in whole milliseconds of the run's clock, as a wait at a limit reads it: the
    /// first millisecond at or after the deadline, never one before it (#1355). A reading of
    /// [`crate::runtime::clock`]'s `now` that reaches it is at or past the deadline in
    /// nanoseconds, so a wait that ends there has met it, and the `within` it covers sees its
    /// deadline passed. Under virtual time the moment is a whole millisecond already. O(1).
    pub(crate) fn at_millis(&self) -> u64 {
        u64::try_from(self.at.div_ceil(NANOS_PER_MILLI)).unwrap_or(u64::MAX)
    }

    /// Returns once the run's clock has reached the deadline, at once under virtual time and
    /// when it has passed already: an interruptible operation that the deadline cut ends at the
    /// deadline or after it, never before, whatever the waits inside it rounded (`spec/27 §5`
    /// rule 6, #1355). Each sleep is the exact time left, so it takes one in the usual case.
    pub(crate) fn reach(&self) {
        let clock = crate::runtime::clock();
        if clock.is_virtual() {
            return;
        }
        loop {
            let now = clock.now_nanos();
            if now >= self.at {
                return;
            }
            std::thread::sleep(duration(self.at - now));
        }
    }
}

/// The earliest deadline that covers the task's code on the run's clock; `None` without a
/// deadline, or with ones that never pass.
pub(crate) fn left() -> Option<Covering> {
    if !USED.with(Cell::get) {
        return None;
    }
    LOCAL.with(|cell| {
        let local = cell.borrow();
        let ever = local
            .ever
            .as_ref()
            .and_then(|deadline| deadline.at)
            .map(|at| (at, Bound::Ever));
        let within = earliest(&local).map(|at| (at, Bound::Within));
        let (at, bound) = match (ever, within) {
            (Some(ever), Some(within)) => {
                if ever.0 <= within.0 {
                    ever
                } else {
                    within
                }
            }
            (one, other) => one.or(other)?,
        };
        // The exact time left, in nanoseconds (P13).
        let now = crate::runtime::clock().now_nanos();
        Some(Covering {
            left: duration(at.saturating_sub(now)),
            bound,
            at,
        })
    })
}

/// An operation failed because the deadline of the iteration in progress passed. In the task
/// that runs the loop, the iteration observes it here; in a task it started, at the join of
/// that task's block ([`joined`]).
pub(crate) fn timed_out() {
    // Quiet code neither observes the deadline nor tells the join it did, so whether the
    // iteration's `timeout` event appears never depends on whether quiet code ran (S-39 L1,
    // S-42, `spec/26 §6` rule 4).
    if quiet() {
        return;
    }
    let Some(deadline) = ever() else {
        return;
    };
    let path = with_state(|state| state.path.clone()).unwrap_or_default();
    if path == deadline.owner {
        observed(&deadline);
    } else {
        deadline.hit.fetch_max(deadline.iteration, Ordering::SeqCst);
    }
}

/// The join of a `together` or `together for` block that ended normally or failed: when the
/// task that runs the loop joins a block one of whose tasks met the deadline, the iteration
/// observes it here, after the block's events.
pub(crate) fn joined() {
    let Some(deadline) = ever() else {
        return;
    };
    if deadline.hit.load(Ordering::SeqCst) < deadline.iteration {
        return;
    }
    let path = with_state(|state| state.path.clone()).unwrap_or_default();
    if path == deadline.owner {
        observed(&deadline);
    }
}

/// Appends the iteration's one `timeout` event, with the path of the task that runs the loop.
/// Quiet code does not consume it: a later observation in public code still appends it.
fn observed(deadline: &Deadline) {
    if quiet() {
        return;
    }
    if deadline
        .reported
        .fetch_max(deadline.iteration, Ordering::SeqCst)
        >= deadline.iteration
    {
        return;
    }
    timeout_event(deadline.owner.clone());
}

/// Whether the thread's task runs in a `quiet` expression (S-39, `spec/26 §6` rule 4) or writes
/// no events (ADR 0117 amendment of 2026-12-24, D).
fn quiet() -> bool {
    with_state(|state| state.quiet > 0 || state.silent).unwrap_or(false)
}

/// Appends a `timeout` event with the path `task`; none inside a `quiet` expression of the
/// thread's task (S-39, `spec/26 §6` rule 4).
fn timeout_event(task: String) {
    with_state(|state| {
        if state.quiet > 0 {
            return;
        }
        if let Some(trace) = state.trace.as_mut() {
            trace.push(Event {
                seq: trace.len() + 1,
                task,
                instance: String::new(),
                capability: String::new(),
                op: String::new(),
                args: Vec::new(),
                outcome: EventOutcome::Timeout,
            });
        }
        state.flush();
    });
}

/// Enters `e within d`, whose deadline is the integer of the borrowed word `word`, in
/// milliseconds: the deadline is exactly `d` after now on the run's clock, in nanoseconds
/// (`spec/27 §5`; P13, #1151). Returns the frame's id, which [`within_end`] takes. O(1).
pub fn within_enter(word: i64) -> i64 {
    let clock = crate::runtime::clock();
    let now = clock.now_nanos();
    let at = deadline_after(now, millis(word));
    let flag = Arc::new(AtomicUsize::new(1));
    // A deadline that has passed already is cut at the first check point, and one beyond the
    // clock never is. Under virtual time only the run's own waits move the clock, a wait at a
    // limit inside `e` among them, and no timer is armed: each check point reads the clock
    // instead ([`virtual_check`]), and `within_end` once more when `e` returns. On the real clock
    // the run's timer thread already runs (P8): arming starts no thread. With no timers to arm
    // on, the deadline counts as passed at once.
    let timer = match at {
        Some(at) if at <= now => {
            flag.store(0, Ordering::SeqCst);
            None
        }
        Some(at) if !clock.is_virtual() => match crate::runtime::timers() {
            Some(timers) => {
                // A deadline past 584 years of the run waits at the end of the wheel's time.
                let at = u64::try_from(at).unwrap_or(u64::MAX);
                timers.arm(at, &flag).map(|id| (timers, id))
            }
            None => {
                flag.store(0, Ordering::SeqCst);
                None
            }
        },
        _ => None,
    };
    let in_ever = with_state(|state| state.in_ever).unwrap_or(false);
    let entry = crate::runtime::push_cancel(Arc::clone(&flag));
    local(|local| {
        let id = local.next;
        local.next += 1;
        let ever = local.ever.clone();
        local.withins.push(Frame {
            id,
            at,
            flag,
            timer,
            in_ever,
            ever,
            entry,
        });
        if clock.is_virtual() {
            local.due = pending(local);
        }
        id
    })
}

/// Whether the frame's deadline has passed: its timer fired, or the clock, in nanoseconds, has
/// reached it.
fn passed(frame: &Frame, now: u128) -> bool {
    frame.flag.load(Ordering::SeqCst) == 0 || frame.at.is_some_and(|at| at <= now)
}

/// What [`within_end`] decided.
const SUCCEEDED: i64 = 0;
const TIMED_OUT: i64 = 1;
const STOPPED: i64 = 2;

/// Ends the `within` whose frame is `id`, when `e` returned or failed (`stopped` 0), or when the
/// task stopped inside it (`stopped` 1). Returns 0 when `e`'s outcome stands, 1 when the
/// `within` timed out, its `timeout` event appended, and 2 when the task stops on: an outer
/// `within` passed its deadline too, which reports it instead (rule 5, Nesting), or the stop was
/// not a deadline's. O(1).
pub fn within_end(id: i64, stopped: i64) -> i64 {
    let frame = local(|local| {
        let at = local.withins.iter().rposition(|frame| frame.id == id)?;
        // Frames end innermost first; any left above this one are ended with it.
        let mut ended = local.withins.split_off(at);
        let frame = ended.drain(..1).next();
        for inner in ended {
            end_frame(&inner);
        }
        // Ending frames only removes deadlines: with none due, none is due after. `due` is set
        // only under virtual time, so the real clock reads no clock here.
        if local.due.is_some() {
            local.due = pending(local);
        }
        frame
    });
    let Some(frame) = frame else {
        return if stopped == 0 { SUCCEEDED } else { STOPPED };
    };
    end_frame(&frame);
    let now = crate::runtime::clock().now_nanos();
    // An abort, or a cancellation of the task that is not this deadline's (a failed sibling, a
    // `within` of a task above it), stops the task on, and so does an outer deadline that
    // passed, which its own `within` reports (rule 5, Nesting).
    // An operation in progress completes: the `within`s it shields, those whose entries come
    // before the ones it started with, cannot cut its handler's code (`spec/19 §6` rule 4).
    let shielded = crate::runtime::shielded();
    // An outer deadline that the clock has passed before its timer fired is set here, so the
    // task is cancelled from now on, as the timer would have made it.
    let outer = local(|local| {
        let mut outer = false;
        for frame in local.withins.iter().filter(|frame| frame.entry >= shielded) {
            if passed(frame, now) {
                frame.flag.store(0, Ordering::SeqCst);
                outer = true;
            }
        }
        outer
    });
    if outer || crate::runtime::task_stopping() {
        return STOPPED;
    }
    if passed(&frame, now) {
        if stopped != 0 {
            restore(&frame);
        }
        timed_out_here();
        return TIMED_OUT;
    }
    if stopped != 0 { STOPPED } else { SUCCEEDED }
}

/// Takes the frame's timer and cancellation entry away.
fn end_frame(frame: &Frame) {
    if let Some((timers, id)) = &frame.timer {
        timers.cancel(*id);
    }
    crate::runtime::pop_cancel(&frame.flag);
}

/// Restores what the code that a cut left was in: the `for ever` body and its deadline.
fn restore(frame: &Frame) {
    let in_ever = frame.in_ever;
    with_state(|state| state.in_ever = in_ever);
    let ever = frame.ever.clone();
    local(|local| local.ever = ever);
}

/// Appends the `timeout` event of a `within` of the thread's task (rule 5, Trace).
fn timed_out_here() {
    let path = with_state(|state| state.path.clone()).unwrap_or_default();
    timeout_event(path);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn deadline(period: u64) -> Deadline {
        Deadline {
            period,
            at: Some(u128::from(period)),
            iteration: 1,
            owner: String::new(),
            reported: Arc::new(AtomicU64::new(0)),
            hit: Arc::new(AtomicU64::new(0)),
        }
    }

    fn period() -> Option<u64> {
        LOCAL.with(|cell| cell.borrow().ever.as_ref().map(|deadline| deadline.period))
    }

    #[test]
    fn a_parked_task_keeps_its_deadline_apart_from_the_worker_that_runs_another() {
        std::thread::spawn(|| {
            // Task A runs with a deadline on the worker.
            adopt(Inherited {
                ever: Some(deadline(50)),
                within: Some(70),
                flags: Vec::new(),
                ats: Vec::new(),
            });
            let mut a = Slots::default();
            // A parks: the worker's own (empty) state comes back, and A's is kept.
            swap_slots(&mut a);
            assert_eq!(period(), None);
            // Task B, without a deadline, runs on the same worker and parks.
            adopt(Inherited::default());
            let mut b = Slots::default();
            swap_slots(&mut b);
            // A resumes with its own deadlines, whatever B did.
            swap_slots(&mut a);
            assert_eq!(period(), Some(50));
            assert_eq!(LOCAL.with(|cell| cell.borrow().inherited), Some(70));
            swap_slots(&mut a);
            // B resumes without one.
            swap_slots(&mut b);
            assert_eq!(period(), None);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_deadline_is_exactly_d_after_its_arming_at_any_offset_in_the_millisecond() {
        // P13, #1151: the deadline of `within d` and of a `for ever within d` iteration is the
        // nanosecond reading at arming plus `d` milliseconds, whatever the offset of that
        // reading within its millisecond. The old arming on whole milliseconds put it up to
        // 1 ms early, by that offset.
        for millis_now in [0u128, 1, 17, 86_400_000] {
            for offset in (0..1_000_000u128).step_by(7_717).chain([1, 999_999]) {
                let now = millis_now * 1_000_000 + offset;
                for d in [1u64, 10, 1_000, u64::MAX] {
                    let at = deadline_after(now, d).unwrap();
                    assert_eq!(at - now, u128::from(d) * 1_000_000);
                }
            }
        }
        // Through `iteration` itself, on the run's clock: the deadline, less `d`, is a reading
        // taken between the two readings around the call, so not one rounded down to its
        // millisecond, which would fall before the first reading at almost every offset.
        std::thread::spawn(|| {
            let clock = crate::runtime::clock();
            let d = 250u64;
            enter(values::int_word(&una_core::bigint::BigInt::from(d)));
            for _ in 0..20 {
                let before = clock.now_nanos();
                iteration();
                let after = clock.now_nanos();
                let at = LOCAL.with(|cell| cell.borrow().ever.as_ref().and_then(|ever| ever.at));
                let armed = at.unwrap() - u128::from(d) * 1_000_000;
                assert!(
                    before <= armed && armed <= after,
                    "{before} {armed} {after}"
                );
            }
            leave();
        })
        .join()
        .unwrap();
        // The time left is exact, in nanoseconds, and saturates.
        assert_eq!(duration(1), Duration::from_nanos(1));
        assert_eq!(duration(2_500_000_001), Duration::new(2, 500_000_001));
        assert_eq!(duration(u128::MAX), Duration::MAX);
    }

    #[test]
    fn a_covering_deadline_in_milliseconds_is_never_before_the_deadline_itself() {
        // #1355: a wait at a limit reads a covering deadline in whole milliseconds of the run's
        // clock. It was the reading in whole milliseconds plus the time left in whole
        // milliseconds, each rounded down, so up to 2 ms before the deadline in nanoseconds: the
        // wait ended `TimedOut`, and the `within` it covered then saw its own deadline not yet
        // passed, so the native trace lacked the `timeout` event the interpreter's had. It is
        // now the first whole millisecond at or after the deadline.
        let covering = |at| Covering {
            left: Duration::ZERO,
            bound: Bound::Within,
            at,
        };
        assert_eq!(covering(105_700_000).at_millis(), 106);
        assert_eq!(covering(105_000_000).at_millis(), 105);
        assert_eq!(covering(0).at_millis(), 0);
        assert_eq!(covering(u128::MAX).at_millis(), u64::MAX);
        for millis in [0u128, 1, 17, 86_400_000] {
            for offset in (0..1_000_000u128).step_by(7_717).chain([1, 999_999]) {
                let at = millis * 1_000_000 + offset;
                let read = u128::from(covering(at).at_millis()) * 1_000_000;
                assert!(read >= at && read < at + 1_000_000, "{at}: {read}");
            }
        }
    }

    #[test]
    #[cfg_attr(miri, ignore = "waits for a clock phase Miri's clock never reads")]
    fn a_covering_deadline_on_the_run_s_clock_is_never_before_it_late_in_the_millisecond() {
        // #1355, the test above through `within_enter` and `left`, on the run's clock, at phases
        // late in the millisecond, where rounding down put the old reading a whole millisecond
        // early. Under Miri the monotonic clock is simulated and moves in steps of 5,000 ns, so
        // it never reads a phase of 999,000 ns and the wait below would never end (#2007); the
        // arithmetic of the test above runs there.
        std::thread::spawn(|| {
            let clock = crate::runtime::clock();
            for phase in [0u128, 250_000, 500_000, 900_000, 999_000] {
                while clock.now_nanos() % 1_000_000 < phase {
                    std::hint::spin_loop();
                }
                let id = within_enter(values::int_word(&una_core::bigint::BigInt::from(100)));
                let at = LOCAL.with(|cell| cell.borrow().withins.last().and_then(|f| f.at));
                let covering = left().unwrap();
                assert_eq!(Some(covering.at), at);
                assert_eq!(covering.bound, Bound::Within);
                let read = u128::from(covering.at_millis()) * 1_000_000;
                assert!(read >= covering.at, "phase {phase}: {read} {}", covering.at);
                within_end(id, 0);
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn reaching_a_deadline_returns_only_once_the_clock_has_passed_it() {
        // #1355, `spec/27 §5` rule 6: an operation that a covering deadline cut returns once the
        // run's clock has reached that deadline, so the `within` sees it passed.
        let clock = crate::runtime::clock();
        for ahead in [0u128, 1, 300_000, 2_500_000] {
            let at = clock.now_nanos() + ahead;
            Covering {
                left: duration(ahead),
                bound: Bound::Within,
                at,
            }
            .reach();
            assert!(clock.now_nanos() >= at, "{ahead}");
        }
        // A deadline already passed returns at once.
        Covering {
            left: Duration::ZERO,
            bound: Bound::Ever,
            at: 0,
        }
        .reach();
    }
}
