//! `tasks` and `start` in native code (`spec/27 §7`, ADR 0117 rules 7 and 10), and what a run's
//! tasks share: the trace written as it happens, and the installations of handlers counted
//! run-wide.
//!
//! - **A statement** ([`tasks_begin`], [`tasks_end`]) runs its block in the current task. Its
//!   [`StartScope`] counts the tasks it started that still run, bounds them, and cancels them
//!   through one cancellation entry when the block fails or stops.
//! - **A started task** ([`start`]) is a coroutine on the run's workers, with its own heap: its
//!   closure is copied out of the starting task's heap and into its own (ADR 0113), its state
//!   comes from the statement's template, and its events are written as they happen. It ends
//!   alone when it runs too deep, with its `aborted` event and one line on stderr; any other
//!   abort ends the run.
//! - **The trace** ([`RunShared`]) is one sink per run: the file of `--trace`, written as a JSON
//!   array whose `[` comes with the first event and whose `]` comes at the end of the run.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use una_diag::{Code, Location};
use una_interp::{Event, EventOutcome};

use crate::runtime::{self, TaskTemplate, with_state};
use crate::sched;
use crate::tasks::Invoke;
use crate::values::{self, Portable};

/// Locks `mutex`, recovering its data when a thread panicked while holding it: each critical
/// section leaves its data consistent at each step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the tasks of one run share (ADR 0117 rules 2 and 10).
pub(crate) struct RunShared {
    /// How many instances of each handler the streaming tasks installed, run-wide: their ids
    /// `with:<handler>#<n>` count in the order the installations happen.
    pub(crate) installs: Mutex<BTreeMap<String, usize>>,
    /// The buckets of the installations of `limiter` of `std.limit` (ADR 0117 rule 9), by the
    /// index each instance holds: every task that uses a binding, through a copy of the
    /// instance on another worker too, shares the one bucket.
    pub(crate) limiters: Mutex<Vec<Arc<una_http::limit::Limiter>>>,
    /// The trace's sink.
    sink: Mutex<Sink>,
    /// The started tasks of the run that have not ended, and the most this system allows at
    /// once (`una_interp::concurrency::task_cap`).
    pub(crate) live: AtomicUsize,
    pub(crate) cap: Option<usize>,
}

/// The trace file, the events written so far, which number `seq`, and its first failed write.
struct Sink {
    file: Option<io::BufWriter<std::fs::File>>,
    written: usize,
    failed: Option<io::Error>,
}

impl RunShared {
    /// What a run's tasks share, with no trace.
    pub(crate) fn new() -> Arc<RunShared> {
        let shared = Arc::new(RunShared {
            installs: Mutex::new(BTreeMap::new()),
            limiters: Mutex::new(Vec::new()),
            sink: Mutex::new(Sink {
                file: None,
                written: 0,
                failed: None,
            }),
            live: AtomicUsize::new(0),
            cap: una_interp::concurrency::task_cap(),
        });
        // A mutex may allocate its lock at its first use (macOS): used once here, so the
        // checked steps of a join, which take the installations' lock, allocate nothing for it
        // (ADR 0113 rule 3).
        drop(lock(&shared.installs));
        drop(lock(&shared.sink));
        shared
    }

    /// What a run's tasks share, with the trace file `path`, made now: a file that cannot be
    /// made is the error, before the run starts.
    pub(crate) fn tracing(path: &Path) -> io::Result<Arc<RunShared>> {
        let file = std::fs::File::create(path)?;
        let shared = RunShared::new();
        lock(&shared.sink).file = Some(io::BufWriter::new(file));
        Ok(shared)
    }

    /// Writes `events`, in order, numbering their `seq` (ADR 0117 rule 10). O(events).
    pub(crate) fn write(&self, events: impl IntoIterator<Item = Event>) {
        let mut sink = lock(&self.sink);
        for mut event in events {
            sink.written += 1;
            event.seq = sink.written;
            let separator = if sink.written == 1 { "[" } else { "," };
            let text = una_interp::event_json(&event);
            if sink.failed.is_none()
                && let Some(file) = sink.file.as_mut()
                && let Err(error) = write!(file, "{separator}{text}")
            {
                sink.failed = Some(error);
            }
        }
    }

    /// Ends the trace: closes its array and flushes the file. The error of the first write
    /// that failed, if any. Later events are not written.
    pub(crate) fn finish(&self) -> io::Result<()> {
        let mut sink = lock(&self.sink);
        let opening = if sink.written == 0 { "[" } else { "" };
        let Some(mut file) = sink.file.take() else {
            return Ok(());
        };
        if let Some(error) = sink.failed.take() {
            return Err(error);
        }
        write!(file, "{opening}]")?;
        file.flush()
    }
}

/// The scope of a `tasks` statement in progress (`spec/27 §7`): the prefix of its tasks' paths,
/// its bound, how many tasks it started, how many still run, and the cancellation entry its
/// tasks carry, which it lowers to 0 to cancel them, or to `interrupt::CUT` on a deadline's cut.
pub(crate) struct StartScope {
    /// `s<c>` in the root task, `p.s<c>` in the task `p`.
    pub(crate) path: String,
    bound: usize,
    /// How many tasks public code started: a `start` in quiet code is not counted, so it never
    /// moves the index, and so the placement, of a later public one (S-40, #1512, `spec/27 §7`
    /// rule 5).
    started: AtomicUsize,
    /// Its own `Arc`, so that a held task's end, which the statement keeps, holds the count and
    /// not the statement.
    running: Arc<sched::Counter>,
    /// The tasks that quiet code, or code inside a policy call, started under virtual time, which
    /// the statement holds, in the order of their `start`s (#1545).
    held: Mutex<std::collections::VecDeque<Held>>,
    pub(crate) cancel: Arc<AtomicUsize>,
}

/// Opens the `tasks` statement in the task the thread runs, at its `site`, which a later abort
/// of the statement does not need, since each `start` names its own; at most `bound` tasks at
/// once when `bounded` is 1, the integer of the borrowed word `bound`, else the default bound
/// (ADR 0117 rule 7). 0, or 2 when the task stops instead.
pub fn tasks_begin(bound: i64, bounded: i64, _site: usize) -> i64 {
    let bound = (bounded != 0).then(|| {
        let value = values::int_value(bound);
        // A bound below 1 is refuted by verification; one beyond `usize` bounds nothing.
        usize::try_from(&value)
            .unwrap_or(if value.sign() == una_core::bigint::Sign::Minus {
                1
            } else {
                usize::MAX
            })
            .max(1)
    });
    let opened = with_state(|state| {
        if state.stopped.is_some() {
            return false;
        }
        state.open_tasks(bound);
        true
    });
    if opened == Some(true) { 0 } else { 2 }
}

/// [`tasks_begin`] with the bound `bound`, at least 1, as the engine's own code opens a statement
/// (the driver of a `serve` section). 0, or 2 when the task stops instead.
pub(crate) fn tasks_begin_at_most(bound: usize) -> i64 {
    let opened = with_state(|state| {
        if state.stopped.is_some() {
            return false;
        }
        state.open_tasks(Some(bound.max(1)));
        true
    });
    if opened == Some(true) { 0 } else { 2 }
}

/// Ends the innermost `tasks` statement of the task the thread runs, once its block has ended:
/// when `cancel` is 1, the block failed or stops, and its tasks are cancelled first
/// ([`cancel_tasks`]). Parks until every task it started has ended.
pub fn tasks_end(cancel: i64) {
    let Some(Some(scope)) = with_state(|state| state.scopes.pop()) else {
        return;
    };
    if cancel != 0 {
        cancel_tasks(&scope, crate::deadline::cut());
        // The held tasks of a block that fails or stops never run (#1545): dropped, each ends
        // as a cancelled task that reached no check point, quiet, with no event.
        let held = std::mem::take(&mut *lock(&scope.held));
        drop(held);
    }
    // The tasks the statement does not hold first, as if quiet code had started none, then the
    // held ones, on this task's turn (#1545, `spec/27 §7` rule 4).
    // While it waits, the statement is still the task's innermost one with tasks it holds.
    scope.running.wait_zero(|| run_held_at_switch(Some(&scope)));
    while !lock(&scope.held).is_empty() {
        run_held(&scope);
    }
    scope.running.wait_zero(at_switch);
}

/// Cancels the tasks of `scope`, whose block failed or stops (ADR 0117 rule 7). `by_deadline`
/// says that a deadline around the statement passed, a `within`'s that covers the block, so
/// that the stop is its cut (`deadline::cut`).
///
/// - **A failure, or another cancellation:** the tasks parked on an interruptible operation are
///   woken at once, and each request's exchange is abandoned, ending at its next I/O step. What
///   such a request leaves on its helper is the residue that `L_res` labels (ADR 0116 P9).
/// - **A deadline's cut** (ADR 0116 P9, #1148): the parked tasks are not woken. They share that
///   deadline (ADR 0117 amendment on S2, point 5), so each request already has the covering
///   deadline as its own, an instant its helper's exchange never passes, and ends at it, at its
///   next I/O step, with its own `TimedOut`. Each task waits for its helper, so nothing of the
///   statement's work outlives it, and the argument that a deadline's cut leaves no residue
///   holds. The count falls to [`crate::interrupt::CUT`], below the tasks' entry, so each task
///   stops at its next check point after. Only a job that has begun on its helper is waited
///   for: a task whose job is still queued is woken at once, and its abandon keeps the job from
///   running at all; its request fails with `TimedOut`, never sent.
/// - **On the reactor** (#1266): a request parked there runs on its task, as a begun job does,
///   so the cut wakes none of its waits, and its own time-out, that same deadline, ends it with
///   `TimedOut`. So a cut request's outcome is `TimedOut` on every path, never `interrupted`,
///   and never depends on which path ran it, nor on whether its task or the statement saw the
///   deadline first.
/// - **Which deadlines.** `deadline::cut` reads the `within`s that cover the block, never the
///   deadline of a `for ever within` iteration, which cancels no task: a `tasks` statement in
///   such a body is counted by `L_res` whatever ends it.
///
/// O(1), and O(k log w) to wake the `k` waits of the scope's count among the `w` of the process
/// ([`crate::interrupt::lowered`]).
pub(crate) fn cancel_tasks(scope: &StartScope, by_deadline: bool) {
    if by_deadline {
        // The cut's own value, so a wait that reads the count ends with its `TimedOut`, on the
        // reactor as on a helper (#1266); one that a cancellation reached first stays at 0.
        scope
            .cancel
            .fetch_min(crate::interrupt::CUT, Ordering::SeqCst);
        crate::interrupt::lowered_unstarted(&scope.cancel);
    } else {
        scope.cancel.store(0, Ordering::SeqCst);
        crate::interrupt::lowered(&scope.cancel);
    }
}

impl StartScope {
    /// The scope of a statement whose tasks' paths start with `path`, at most `bound` at once.
    pub(crate) fn new(path: String, bound: usize) -> StartScope {
        StartScope {
            path,
            bound: bound.max(1),
            started: AtomicUsize::new(0),
            running: Arc::default(),
            held: Mutex::new(std::collections::VecDeque::new()),
            cancel: Arc::new(AtomicUsize::new(ENTRY)),
        }
    }
}

/// The cancellation entry of a statement's tasks, and its count until the statement cancels
/// them, which lowers the count to 0, or to [`crate::interrupt::CUT`] on a deadline's cut
/// (#1266). It carries the mark of the entries whose cancellation
/// interrupts a waiting operation (`tasks::RACE_ENTRY`, ADR 0117 rule 4): started tasks exist
/// in edition `0.4` only, whose interruptions rule 4 gives them.
const ENTRY: usize = crate::tasks::RACE_ENTRY | 1;

/// Whether `message`, of U6003, says a call ran too deep, past the depth limit or short of its
/// stack: the abort that ends a started task alone (ADR 0117 rule 7), whichever task of it,
/// a `together` task inside it included, ran too deep. The memory budget's ends the run.
fn too_deep(message: &str) -> bool {
    message.starts_with("this call exceeds the maximum call depth")
}

/// `start` of the closure `closure` at `site`, which the caller keeps (`spec/27 §7`): parks
/// while the innermost statement runs as many tasks as its bound, then starts the next one on
/// the run's workers, and goes on. The reply rights that the first `captures` values of the
/// closure reach move to the started task before it is queued (ADR 0123 rule 4.2): `captures` is
/// 0 when no capture can hold one. With `silent`, the task writes no events (ADR 0117 amendment
/// of 2026-12-24, D). 0, or 2 when the task stops instead.
pub fn start(closure: i64, site: usize, captures: usize, silent: bool, invoke: Invoke) -> i64 {
    // Whether the `start` stands in quiet code (S-40, #1512): its task is then not numbered,
    // and its static site places it.
    let (scope, quiet) = with_state(|state| {
        if state.stopped.is_some() {
            return (None, false);
        }
        (state.scopes.last().cloned(), state.quiet > 0)
    })
    .unwrap_or((None, false));
    let Some(scope) = scope else {
        let location = with_state(|state| state.location(site)).unwrap_or_else(nowhere);
        runtime::abort_from_task(
            Code::U8001,
            location,
            "internal error: a `start` outside its `tasks` statement".to_owned(),
        );
        return 2;
    };
    // Under virtual time, a `start` in quiet code never waits at the bound: its statement holds
    // its task, which counts against no bound, and the task that runs the statement runs it on
    // its own turn, as the interpreter does (#1545, `spec/27 §7` rule 4, §8 rule 3). A statement
    // holds at most as many tasks as its bound: one more first runs the first one held. Under
    // the real clock, quiet and public tasks share the one bound (ADR 0117 rule 7), and the
    // order across tasks is real time, out of model (`spec/27 §8` rule 1).
    // Inside a policy call every `start` is held: its task runs in the call's place, so the call
    // stays one step for the other tasks (rule 2). The code of a `via` is quiet already
    // (`spec/26 §6` rule 4); the count alone is what this rule needs.
    let hold = (quiet || runtime::in_policy()) && runtime::clock().is_virtual();
    if hold {
        while lock(&scope.held).len() >= scope.bound {
            run_held(&scope);
        }
    } else {
        scope.running.acquire(scope.bound, at_switch);
    }
    let shared = with_state(|state| Arc::clone(&state.shared));
    let Some(shared) = shared else {
        unacquire(&scope, hold);
        return 2;
    };
    // On Linux, a run holds at most a quarter of `vm.max_map_count` started tasks at once
    // (ADR 0117 rule 2): past it the run aborts here, before a mapping fails.
    if let Some(cap) = shared.cap
        && shared.live.load(Ordering::SeqCst) >= cap
    {
        unacquire(&scope, hold);
        let location = with_state(|state| state.location(site)).unwrap_or_else(nowhere);
        runtime::abort_from_task(
            Code::U6003,
            location,
            format!(
                "this `start` exceeds the {cap} started tasks this system allows at once, a quarter of `vm.max_map_count`"
            ),
        );
        return 2;
    }
    // The closure is copied out of this task's heap, each step checked against the budget
    // (ADR 0113 rules 2 and 4).
    let form = match runtime::guarded(runtime::COPY, || values::export(closure)) {
        Ok(Ok(form)) => form,
        Ok(Err(values::Refused(message))) => {
            unacquire(&scope, hold);
            runtime::refuse(site, message);
            return 2;
        }
        Err(message) => {
            unacquire(&scope, hold);
            let location = with_state(|state| state.location(site)).unwrap_or_else(nowhere);
            runtime::abort_from_task(Code::U8001, location, message);
            return 2;
        }
    };
    let Some(mut template) = with_state(|state| state.for_start(site, silent)) else {
        unacquire(&scope, hold);
        return 2;
    };
    // The started task's own holder of reply rights, and the rights its captures reach, moved
    // to it now, in their order, so that it holds them from its first step (ADR 0123 rule 4.2,
    // `crate::serve`).
    if crate::serve::serving().is_some() {
        template.serve_task = crate::serve::fresh_holder();
        crate::serve::move_at_start(closure, captures, template.serve_task);
    }
    let holder = template.serve_task;
    // A `start` in quiet code is not counted, and its task is `q`, with no number, so that
    // whether it ran, which may depend on data above `public`, moves neither the index, the
    // path and the worker of a later public one, nor the path of a later quiet one (S-40,
    // #1512, `spec/27 §7` rule 5).
    let k = if quiet {
        0
    } else {
        scope.started.fetch_add(1, Ordering::SeqCst) + 1
    };
    let path = format!(
        "{}.{}",
        scope.path,
        una_interp::concurrency::start_name(quiet, k)
    );
    let entry = (Arc::clone(&scope.cancel), ENTRY);
    shared.live.fetch_add(1, Ordering::SeqCst);
    let sched = Arc::clone(&template.sched);
    let stack = template.stack;
    let ended = Arc::clone(&scope.running);
    let alive = Arc::clone(&shared);
    // The task's place in its statement places it: the `k`-th `start` of the statement, counted
    // from 1, is part `k`, which runs on worker `(w + k) mod N`, `w` being the starting task's
    // worker, 0 for the root (`spec/27 §1` rule 2, #1145). It also names the task's path. A
    // quiet `start` has no `k`: its static site places it, so its worker depends on the
    // program only (S-40).
    let part = if quiet { site.saturating_add(1) } else { k };
    let ran = Arc::new(sched::Ended::default());
    let marked = Arc::clone(&ran);
    let entered = Arc::clone(&ran);
    let body = move || {
        // A held task that a switch of its statement's task runs goes on with that task's turn
        // until it ends or would switch itself (#1545).
        entered.enter();
        // A panic of the runtime is caught on the task's own stack, so nothing unwinds
        // across a switch; it ends the run with U8001.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if runtime::FLOATS.load(Ordering::SeqCst) {
                crate::ffi::write_float_environment();
            }
            let _stack = runtime::StackCount::new(template.stack);
            started(&template, path, entry, form, (site, invoke));
        }));
        if outcome.is_err() {
            runtime::end_run_from_task(
                Code::U8001,
                template.location.clone(),
                "internal error: the runtime panicked in a started task".to_owned(),
            );
        }
        sched::Ended::leave();
    };
    // Once the task's state and heap are gone, its statement counts it ended, and the task that
    // runs it when it is held goes on.
    let finish = move || {
        alive.live.fetch_sub(1, Ordering::SeqCst);
        ended.release();
        marked.mark();
    };
    if hold {
        let location = with_state(|state| state.location(site)).unwrap_or_else(nowhere);
        let counter = Arc::clone(&scope.running);
        let left = Arc::clone(&shared);
        HOLDING.fetch_add(1, Ordering::SeqCst);
        lock(&scope.held).push_back(Held {
            launch: Some(Box::new(move || {
                counter.count_one();
                if sched.spawn_held(stack, body, finish).is_ok() {
                    return true;
                }
                crate::serve::answer_left(holder);
                left.live.fetch_sub(1, Ordering::SeqCst);
                counter.release();
                runtime::abort_from_task(
                    Code::U6003,
                    location,
                    "this `start` could not run its task: no stack could be mapped for it"
                        .to_owned(),
                );
                false
            })),
            ran,
            holder,
            shared: Arc::clone(&shared),
        });
        return 0;
    }
    let spawned = sched.spawn_started(part, stack, body, finish);
    if spawned.is_err() {
        // The task never starts: its statement counts it ended, and the host answers the rights
        // it was given, with no event (ADR 0123 rule 4.5).
        crate::serve::answer_left(holder);
        shared.live.fetch_sub(1, Ordering::SeqCst);
        unacquire(&scope, hold);
        let location = with_state(|state| state.location(site)).unwrap_or_else(nowhere);
        runtime::abort_from_task(
            Code::U6003,
            location,
            "this `start` could not run its task: no stack could be mapped for it".to_owned(),
        );
        return 2;
    }
    0
}

/// Gives back the slot that a `start` took of its statement's bound, unless its task is held,
/// which took none.
fn unacquire(scope: &StartScope, hold: bool) {
    if !hold {
        scope.running.release();
    }
}

/// A task that quiet code, or code inside a policy call, started under virtual time and its
/// statement holds (#1545, `spec/27 §7` rule 4): how to start it at the front of the queue, its
/// end, which the task that runs it waits for, and, should it never start, the reply rights it
/// was given and the run's count of live tasks, which its drop settles.
pub(crate) struct Held {
    launch: Option<Box<dyn FnOnce() -> bool + Send>>,
    ran: Arc<sched::Ended>,
    holder: u64,
    shared: Arc<RunShared>,
}

impl Drop for Held {
    fn drop(&mut self) {
        // A held task that never started: the host answers the rights it was given, with no
        // event (ADR 0123 rule 4.5), and the run counts it ended. Quiet, it has no `cancelled`
        // event either.
        if self.launch.take().is_some() {
            HOLDING.fetch_sub(1, Ordering::SeqCst);
            crate::serve::answer_left(self.holder);
            self.shared.live.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// Runs the first task that `scope` holds to its end, on the turn of the task that runs the
/// statement (#1545, `spec/27 §7` rule 4): at the front of the worker's queue, with a turn count
/// of its own, after which that task goes on with the count its turn had before, unless the
/// held task's turn ended meanwhile. O(1) besides the held task's own work.
fn run_held(scope: &StartScope) {
    let Some(mut held) = lock(&scope.held).pop_front() else {
        return;
    };
    let Some(launch) = held.launch.take() else {
        return;
    };
    HOLDING.fetch_sub(1, Ordering::SeqCst);
    held.ran.inline();
    let mark = sched::hold_turn();
    if launch() {
        held.ran.wait();
    }
    sched::resume_turn(mark);
}

/// How many tasks the statements of the run hold, under virtual time (#1545).
static HOLDING: AtomicUsize = AtomicUsize::new(0);

/// Whether a statement of the run holds a task. O(1).
pub(crate) fn holding() -> bool {
    HOLDING.load(Ordering::SeqCst) > 0
}

/// A switch of the task that runs that is not the end of its turn: before it parks or waits in
/// `next`, it runs the tasks it holds ([`run_held_at_switch`]). O(1) when the run holds none.
pub(crate) fn at_switch() {
    run_held_at_switch(None);
}

/// At a switch of the task that runs, under virtual time, the end of its turn, a park or a wait
/// of `next` (#1545, `spec/27 §7` rule 4): runs the tasks it holds, earliest first, in the first
/// of its statements, outermost first, that has one and a place free under its bound, each at
/// the front of the queue with a turn count of its own, so that the task goes on with its own
/// count once it has ended. A held task that would switch itself is let go: it goes on in its
/// place under the bound as any started task, and this task, its turn over, goes on with a turn
/// of its own, after which it runs no more of them at this switch. As the interpreter's
/// `Run::run_held_at_switch`. `ending` is a statement whose end waits, which the task's
/// statements in progress no longer list. O(s) per held task run, for the s statements in
/// progress.
pub(crate) fn run_held_at_switch(ending: Option<&Arc<StartScope>>) {
    if !holding() || !runtime::clock().is_virtual() || !una_sys::coroutine::inside() {
        return;
    }
    // Inside a policy call none runs at a switch: those held before it wait for one outside it
    // (`spec/27 §8` rule 2).
    if runtime::in_policy() {
        return;
    }
    loop {
        let scopes = with_state(|state| state.scopes.clone()).unwrap_or_default();
        let next = scopes
            .iter()
            .chain(ending)
            .find(|scope| !lock(&scope.held).is_empty() && scope.running.count() < scope.bound)
            .cloned();
        let Some(scope) = next else {
            return;
        };
        let Some(mut held) = lock(&scope.held).pop_front() else {
            return;
        };
        let Some(launch) = held.launch.take() else {
            return;
        };
        HOLDING.fetch_sub(1, Ordering::SeqCst);
        held.ran.attach();
        let mark = sched::hold_turn();
        let ended = launch() && held.ran.wait();
        let went_on = sched::resume_turn(mark);
        if !ended || !went_on || with_state(|state| state.stopped.is_some()).unwrap_or(true) {
            return;
        }
    }
}

/// A location for an abort with no state to place it.
fn nowhere() -> Location {
    Location {
        file: String::new(),
        start: una_diag::Position { line: 1, col: 1 },
        end: una_diag::Position { line: 1, col: 1 },
    }
}

/// One started task, on its coroutine: makes its state from `template`, with its path and the
/// cancellation entry of its statement, copies its closure into its heap, runs it, and ends:
/// alone after an abort of depth or stack, with its `cancelled` event when its statement or a
/// deadline cancelled it, and ending the run after any other abort.
fn started(
    template: &TaskTemplate,
    path: String,
    entry: runtime::Cancel,
    form: Portable,
    (site, invoke): (usize, Invoke),
) {
    runtime::enter_task(template, path, entry);
    let imported = runtime::guarded(runtime::COPY, || values::import(&form));
    drop(form);
    let closure = match imported {
        Ok(Ok(closure)) => Some(closure),
        // The budget refused a step of the copy: the run's memory, which ends the run.
        Ok(Err(values::Refused(message))) => {
            runtime::refuse(site, message);
            None
        }
        Err(message) => {
            runtime::end_run_from_task(Code::U8001, template.location.clone(), message);
            None
        }
    };
    // How the task ended, for the auto-answers of the reply rights it still holds: stopped, or
    // not (ADR 0123 rule 4.5).
    let mut stopped_task = closure.is_none();
    if let Some(closure) = closure {
        let (value, status) = invoke(closure, None, site);
        stopped_task = status == 2;
        if status != 2 {
            values::release(value);
            values::release(closure);
        }
        if status == 1 {
            // A started task cannot fail (U3029): reaching it is a defect, which ends the run.
            runtime::end_run_from_task(
                Code::U8001,
                template.location.clone(),
                "internal error: a started task failed, which its checks exclude".to_owned(),
            );
        }
    }
    let ended = with_state(|state| {
        let depth = matches!(&state.stopped, Some((Code::U6003, _, message)) if too_deep(message));
        let ended = match &state.stopped {
            None if state.cancelled() => Some(EventOutcome::Cancelled),
            None => None,
            // ADR 0117 amendment of 2026-12-11 (D): too deep under a raised program counter,
            // the task ends alone with no event, as a task cancelled in quiet code has none.
            Some(_) if depth && state.raised_stop => None,
            Some(_) if depth => Some(EventOutcome::TaskAborted),
            Some(_) => None,
        };
        (
            ended,
            state.stopped.clone(),
            depth,
            state.path.clone(),
            state.raised_stop,
        )
    });
    if let Some((ended, stopped, depth, path, raised)) = ended {
        // The rights the task still holds: `500` when it returned or ended alone past its
        // depth, `503` when it was cancelled, cut or stopped. They are answered
        // before the event that ends the task, and append none (ADR 0123 rule 4.5).
        let status = if stopped_task && !depth {
            crate::serve::STOPPED
        } else {
            crate::serve::UNANSWERED
        };
        match (&stopped, depth) {
            // The run's end by this abort comes first, so the other tasks stop now too.
            (Some((code, location, message)), false) => {
                if crate::serve::defer_abort(*code, location, message, false) {
                    crate::serve::answer_held(status);
                }
            }
            _ => crate::serve::answer_held(status),
        }
        // A task of a run that aborted ends as the run's tasks do, with no `cancelled` event.
        let ended = ended.filter(|_| !crate::serve::run_aborted());
        match (stopped, depth) {
            // Too deep under a raised program counter: alone, and with no line (D).
            (Some(_), true) if raised => {}
            // Too deep: the task ends alone, and the others run on (ADR 0117 rule 7).
            (Some((_, location, message)), true) => {
                let line = una_interp::concurrency::ended_alone(
                    &path,
                    &message,
                    Some((
                        location.file.as_str(),
                        location.start.line,
                        location.start.col,
                    )),
                );
                let _ = writeln!(io::stderr(), "{line}");
            }
            // Any other abort ends the run, with the trace so far.
            (Some((code, location, message)), false) => {
                runtime::end_run_from_task(code, location, message);
            }
            (None, _) => {}
        }
        if let Some(outcome) = ended {
            with_state(|state| state.ended_event(outcome));
        }
    }
    with_state(runtime::State::flush);
    crate::tasks::exit_task();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(task: &str) -> Event {
        Event {
            seq: 0,
            task: task.to_owned(),
            instance: String::new(),
            capability: String::new(),
            op: String::new(),
            args: Vec::new(),
            outcome: EventOutcome::Cancelled,
        }
    }

    #[test]
    #[cfg_attr(miri, ignore = "uses the file system, which Miri's isolation refuses")]
    fn the_trace_is_written_as_it_goes_and_ends_as_one_array() {
        // ADR 0117 rule 10: events are numbered in the order they are written, and the file is
        // one JSON array once the run ends, also with no event.
        let dir = std::env::temp_dir().join(format!("una-rt-sink-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("trace.json");
        let shared = RunShared::tracing(&path).unwrap();
        shared.write(vec![event("s1.1"), event("")]);
        shared.write(vec![event("s1.2")]);
        shared.finish().unwrap();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let seqs: Vec<(u64, &str)> = written
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["seq"].as_u64().unwrap(), e["task"].as_str().unwrap_or("")))
            .collect();
        assert_eq!(seqs, [(1, "s1.1"), (2, ""), (3, "s1.2")]);
        let empty = dir.join("empty.json");
        RunShared::tracing(&empty).unwrap().finish().unwrap();
        assert_eq!(std::fs::read_to_string(&empty).unwrap(), "[]");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg_attr(miri, ignore = "uses the file system, which Miri's isolation refuses")]
    fn a_trace_file_that_cannot_be_made_is_known_before_the_run() {
        let missing = std::env::temp_dir()
            .join(format!("una-rt-no-such-dir-{}", std::process::id()))
            .join("trace.json");
        assert!(RunShared::tracing(&missing).is_err());
    }

    /// Starts, on `sched`, a task parked on an interruptible operation whose helper waits for
    /// `gate`, then returns 7, as a request waits for its exchange, the task's cancellation entry
    /// being that of `scope`'s tasks; the mailbox gives what the wait gave.
    fn parked_on_a_helper(
        sched: &sched::Scheduler,
        scope: &StartScope,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> std::sync::mpsc::Receiver<Option<i32>> {
        let (outcome, seen) = std::sync::mpsc::channel();
        let entries = vec![(Arc::clone(&scope.cancel), ENTRY)];
        sched
            .spawn(
                1,
                256 * 1024,
                move || {
                    let waited =
                        sched::blocking_interruptible(sched::Pool::Io, &entries, None, move || {
                            let _ = gate.recv();
                            7
                        });
                    let _ = outcome.send(waited);
                },
                || {},
            )
            .unwrap();
        seen
    }

    #[test]
    #[cfg_attr(miri, ignore = "switches coroutines in assembly, which Miri cannot")]
    fn a_task_cancelled_by_a_deadline_waits_for_its_running_helper_and_no_other_does() {
        // #1148, ADR 0116 amendment P9: when a deadline around a `tasks` statement cancels its
        // tasks, a task parked on a request waits for its helper, whose exchange ends by the
        // same deadline at its next I/O step, so the cut leaves nothing on the helper. Before the
        // fix every cancellation of a statement woke such a task at once, and the helper went on
        // without it, as the second half still does for a block that failed. A task whose job
        // is still queued, not yet on a helper, is woken at once by the cut too (third half).
        let sched = sched::Scheduler::new(una_interp::Concurrency {
            workers: 1,
            task_depth: 10,
            io_threads: 1,
            file_threads: 1,
        });
        let wait = std::time::Duration::from_millis(100);
        // A deadline's cut: the task stays parked until its helper returns.
        let scope = StartScope::new("s1".to_owned(), 2);
        let (release, gate) = std::sync::mpsc::channel();
        let seen = parked_on_a_helper(&sched, &scope, gate);
        std::thread::sleep(wait);
        cancel_tasks(&scope, true);
        assert!(seen.recv_timeout(wait).is_err(), "woken before its helper");
        release.send(()).unwrap();
        assert_eq!(
            seen.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            Some(7)
        );
        // A failure of the block: the task is woken at once, its helper still waiting.
        let scope = StartScope::new("s2".to_owned(), 2);
        let (release, gate) = std::sync::mpsc::channel();
        let seen = parked_on_a_helper(&sched, &scope, gate);
        std::thread::sleep(wait);
        cancel_tasks(&scope, false);
        assert_eq!(
            seen.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            None
        );
        let _ = release.send(());
        std::thread::sleep(wait);
        // A deadline's cut while a job is still queued behind the only helper: the task whose
        // job runs waits for it, and the one whose job waits in the queue is woken at once.
        let scope = StartScope::new("s3".to_owned(), 2);
        let (release, gate) = std::sync::mpsc::channel();
        let running = parked_on_a_helper(&sched, &scope, gate);
        std::thread::sleep(wait);
        let (never, queued_gate) = std::sync::mpsc::channel::<()>();
        let queued = parked_on_a_helper(&sched, &scope, queued_gate);
        std::thread::sleep(wait);
        cancel_tasks(&scope, true);
        assert_eq!(
            queued
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            None
        );
        assert!(
            running.recv_timeout(wait).is_err(),
            "woken before its helper"
        );
        release.send(()).unwrap();
        assert_eq!(
            running
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap(),
            Some(7)
        );
        drop(never);
    }

    #[test]
    fn a_deadline_s_cut_is_told_from_every_other_cancellation() {
        // #1266, `spec/27 §2` rule 4: the cut of a `tasks` statement by a deadline lowers its
        // count to `CUT`, which cancels its tasks, and which a wait reads as a time-out, never as
        // an interruption, on every path; a failure of the block lowers it to 0, which
        // interrupts. A cut that comes after a failure leaves the failure's 0.
        let entries = |scope: &StartScope| vec![(Arc::clone(&scope.cancel), ENTRY)];
        let cut = StartScope::new("s1".to_owned(), 1);
        cancel_tasks(&cut, true);
        assert!(crate::interrupt::cancelled(&entries(&cut)));
        assert!(crate::interrupt::cut_only(&entries(&cut)));
        assert!(!crate::interrupt::interrupting(&entries(&cut)));
        let failed = StartScope::new("s2".to_owned(), 1);
        cancel_tasks(&failed, false);
        assert!(crate::interrupt::interrupting(&entries(&failed)));
        assert!(!crate::interrupt::cut_only(&entries(&failed)));
        cancel_tasks(&failed, true);
        assert!(crate::interrupt::interrupting(&entries(&failed)));
        // A task under both, a cut statement inside a race that decided: the race interrupts.
        let both: Vec<_> = entries(&cut).into_iter().chain(entries(&failed)).collect();
        assert!(crate::interrupt::interrupting(&both));
        // A statement still running cancels nothing.
        let running = StartScope::new("s3".to_owned(), 1);
        assert!(!crate::interrupt::cancelled(&entries(&running)));
        assert!(!crate::interrupt::cut_only(&entries(&running)));
    }

    #[test]
    fn a_statement_bounds_its_tasks_and_waits_for_them() {
        // ADR 0117 rules 3 and 7: `acquire` parks at the bound until a task ends, and
        // `wait_zero` until every one has; outside a coroutine the waiting thread parks.
        let scope = Arc::new(StartScope::new("s1".to_owned(), 2));
        scope.running.acquire(scope.bound, || {});
        scope.running.acquire(scope.bound, || {});
        let ending = Arc::clone(&scope);
        let ended = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            ending.running.release();
            std::thread::sleep(std::time::Duration::from_millis(20));
            ending.running.release();
            ending.running.release();
        });
        // The third waits for a release.
        scope.running.acquire(scope.bound, || {});
        scope.running.wait_zero(|| {});
        ended.join().unwrap();
        assert_eq!(scope.path, "s1");
    }
}
