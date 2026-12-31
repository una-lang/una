//! Started tasks in the interpreter (`spec/27 §7`, ADR 0117 rules 7, 10 and 11): the state of a
//! run that its tasks share, the scope of a `tasks` statement, and the deterministic scheduler
//! that runs started tasks on `una-sys` coroutines, one at a time, first in, first out.
//!
//! - **The run's state** ([`Run`]) is shared through `Rc` by the machine of each task. Every
//!   field that changes is a `Cell` or a `RefCell`, and each borrow ends before the code that
//!   holds it can reach a check point or a park, so no borrow is held across a switch.
//! - **The schedule** is the reference one of `docs/plan/0117-s4-design.md` §5: the root task
//!   and the started tasks wait in one first-in, first-out queue; the task that runs keeps
//!   running until it parks, ends, or has passed [`TURN`] check points while another task is
//!   ready, and then goes to the back. A started task joins the back when it is started, and a
//!   parked task when it becomes ready.
//! - **Coroutines.** In a run whose program has a `tasks` statement, the root runs as a
//!   coroutine too, so it takes turns with its tasks; [`drive`] resumes the task at the front of
//!   the queue until the root has ended. A run without one runs as before, on its thread's own
//!   stack, with no switch.
//! - **Held quiet tasks** (#1545, `spec/27 §7` rule 4). A task started in quiet code joins no
//!   queue: its statement holds it, and the task that runs the statement runs it on its own
//!   turn, at the front of the queue, with a turn count of its own ([`Sched::hold_turn`]), so
//!   that whether quiet code started tasks never moves the turns of public ones.
//! - **A policy call is one step** (`spec/27 §8` rule 2). The task that runs says at each check
//!   point whether it is inside the call of a policy: such a check point neither counts toward
//!   the turn nor ends it, and no held task runs at a park there. In a run that serves live
//!   peers alone, the calls of one turn give way after a time ([`PolicyTime`]).
//! - **`Http` off the thread.** In a run that serves live peers and has a `tasks` statement, a
//!   task's `Http` request runs on a helper thread while the task parks ([`Offload`], #1730);
//!   the driver puts the task back in the queue once its request has landed. Every other run
//!   makes its requests on the run's thread, as before.

use std::cell::{Cell, Ref, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use una_core::Expr;
use una_syntax::Span;
use una_sys::coroutine::{Coroutine, Resumed, Scope, Stack};

use crate::clock::Clock;
use crate::host::World;
use crate::machine::{Abort, Event};
use crate::policy_time::PolicyTime;

/// The check points a task runs in one turn before the next ready task runs (ADR 0117 rules 11
/// and 12).
pub(crate) const TURN: u32 = 1024;

/// The most free stacks the driver keeps for reuse.
const POOL: usize = 64;

/// The state of a run that its tasks share (ADR 0117 rule 11).
pub(crate) struct Run<'p, 'w> {
    /// The host world.
    pub(crate) world: RefCell<&'w mut dyn World>,
    /// The run's clock, real or virtual (ADR 0116 rule 19, `spec/26 §8`).
    pub(crate) clock: Clock,
    /// Whether `clock` is a cost clock, which each check point moves by one tick (`spec/27 §8`
    /// rule 6), read once so the check point's fast path reads a field.
    cost: bool,
    /// `--stop-after-iterations`, or a test's `stop after N`: the budget of each loop instance,
    /// whose own iterations each loop counts (ADR 0116 rule 19, #1472).
    pub(crate) stop_after: Cell<Option<u64>>,
    /// How many instances of each handler streaming tasks installed so far, run-wide: their ids
    /// `with:<handler>#<n>` count in the order the installations happen (`spec/27 §7`).
    pub(crate) installs: RefCell<BTreeMap<String, usize>>,
    /// The id of the next `within`, unique in the run.
    pub(crate) next_within: Cell<u64>,
    /// Where each body that has run reads and binds each name (#3507): every task asks it
    /// whether a binding is dead.
    pub(crate) last_use: RefCell<una_core::LastUse<'p>>,
    /// The names that the body of each lambda and each started task reads, computed once
    /// (`una_core::vars`): making one captures their bindings.
    pub(crate) captures: RefCell<HashMap<*const Expr, Rc<BTreeSet<String>>>>,
    /// The process key of keyed hashing, read before the run when its code can make a hash
    /// table (`spec/28 §1` rule 3), else `None`. Each new table, in any task, takes a key from
    /// it.
    pub(crate) hashing: RefCell<Option<una_hash::ProcessKey>>,
    /// The events written so far that the world did not take (ADR 0117 rule 10), and how many
    /// were written, which numbers `seq`.
    trace: RefCell<Vec<Event>>,
    written: Cell<usize>,
    /// Whether operations performed in quiet code append their events: only in an example,
    /// whose data come from its source (ADR 0078) and whose `expect performed` lines read
    /// them (`spec/08`); a run leaves them out (S-42, `spec/26 §6` rule 4).
    pub(crate) quiet_events: Cell<bool>,
    /// Whether operations' outcomes are written in clear whatever their labels: only in an
    /// example, whose data come from its source (ADR 0078); a run writes an outcome labeled
    /// above `public` as `redacted` (S-45, #1552, `spec/11 §5`).
    pub(crate) clear_outcomes: Cell<bool>,
    /// The scheduler.
    pub(crate) sched: RefCell<Sched<'w>>,
    /// Whether the run's tasks run as coroutines: its program has a `tasks` statement.
    pub(crate) coroutines: bool,
    /// The abort of a started task that ends the whole run: the run's memory budget, a hard
    /// stop, a fault (`spec/27 §7`). The first one counts.
    pub(crate) abort: RefCell<Option<Abort>>,
    /// The started tasks that have not ended, and the most this system allows at once.
    pub(crate) live: Cell<usize>,
    pub(crate) cap: Option<usize>,
    /// Whether [`drive`] serves the run's queue now: only then may a task suspend, so the
    /// interpreter never suspends a coroutine it does not own.
    serving: Cell<bool>,
    /// The payload of the first panic of the interpreter in a task, caught on the task's own
    /// stack and raised again on the thread's once the driver has ended, where the command
    /// reports it as U8001 (`spec/13 §5`).
    panic: RefCell<Option<Box<dyn std::any::Any + Send>>>,
    /// The run's `Http` grants and the state of their limits, which every task shares (ADR
    /// 0117 rule 8, `spec/27 §9`).
    pub(crate) http_limits: Arc<una_http::limit::Governor>,
    /// The `Http` requests in flight off the run's thread, in a run that serves live peers and
    /// has a `tasks` statement; `None` in every other run (#1730).
    pub(crate) offload: Option<Offload>,
    /// How long the policy calls of a turn may take, in a run that serves live peers and has a
    /// `tasks` statement; `None` in every other run, where each call finishes first.
    pub(crate) policy_time: Option<PolicyTime>,
    /// The serve engine of a run that serves, and its reply rights (ADR 0123 rules 1 to 4).
    pub(crate) serve: Option<crate::machine::serve::Serving<'w>>,
    /// The tasks waiting in `next` of `HttpServer` for the engine, by id: a task waiting there
    /// yields only to a task that can make progress, so a pool of them blocks on the engine
    /// instead of handing the turn back and forth, and a waiter that its cancellation or its
    /// deadline ended still runs to see it (ADR 0123 rule 4.7). Each task enters at most once,
    /// and leaves on every way out of `next`.
    pub(crate) next_waiters: RefCell<BTreeMap<usize, NextWaiter>>,
    /// The reply rights `std.testing.test_exchange` gave so far (ADR 0123 rule 21), which
    /// numbers the next one.
    pub(crate) test_rights: Cell<u32>,
    /// The statements that hold tasks, by the task that runs each (#1545, `spec/27 §7` rule 4),
    /// and how many tasks they hold in all, read at each turn's end.
    holders: RefCell<BTreeMap<usize, Vec<Rc<TasksScope>>>>,
    holding: Cell<usize>,
    /// The held tasks that a task runs at one of its switches, by id: the task that runs each
    /// and the statement that held it. Such a task goes on with that task's turn until it ends
    /// or would switch itself, when it is let go: it joins the queue as any started task, and
    /// the task that ran it goes on with a turn of its own.
    attached: RefCell<BTreeMap<usize, usize>>,
    /// The held tasks that a task runs to their end, at the end of their statement or at a
    /// full quiet `start`, by id: the task that runs each, which waits for it. A switch of
    /// such a task is one of the task that waits for it, for [`Run::let_go`].
    inline: RefCell<BTreeMap<usize, usize>>,
}

impl<'p, 'w> Run<'p, 'w> {
    /// The state of a run in `world`, on `clock`; `coroutines` when its program has a `tasks`
    /// statement.
    pub(crate) fn new(world: &'w mut dyn World, clock: Clock, coroutines: bool) -> Run<'p, 'w> {
        Run {
            world: RefCell::new(world),
            cost: clock.is_cost(),
            clock,
            stop_after: Cell::new(None),
            installs: RefCell::new(BTreeMap::new()),
            next_within: Cell::new(0),
            last_use: RefCell::default(),
            captures: RefCell::new(HashMap::new()),
            hashing: RefCell::new(None),
            trace: RefCell::new(Vec::new()),
            written: Cell::new(0),
            quiet_events: Cell::new(false),
            clear_outcomes: Cell::new(false),
            sched: RefCell::new(Sched::default()),
            coroutines,
            abort: RefCell::new(None),
            live: Cell::new(0),
            cap: crate::concurrency::task_cap(),
            serving: Cell::new(false),
            panic: RefCell::new(None),
            http_limits: Arc::new(una_http::limit::Governor::new(Vec::new())),
            offload: None,
            policy_time: None,
            serve: None,
            next_waiters: RefCell::new(BTreeMap::new()),
            test_rights: Cell::new(0),
            holders: RefCell::new(BTreeMap::new()),
            holding: Cell::new(0),
            attached: RefCell::new(BTreeMap::new()),
            inline: RefCell::new(BTreeMap::new()),
        }
    }

    /// Runs `body`, a task's, catching a panic of the interpreter on the task's own stack, so
    /// that nothing unwinds across a switch: the first payload is kept for [`Run::take_panic`],
    /// and every other task of the run stops at its next check point, as after an abort.
    pub(crate) fn guarded(&self, body: impl FnOnce()) {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
            self.abort_run(Abort::Fault {
                message: "the interpreter panicked in a task".to_owned(),
                span: None,
            });
            let mut slot = self.panic.borrow_mut();
            if slot.is_none() {
                *slot = Some(payload);
            }
        }
    }

    /// The payload of the panic a task caught, taken out of the run.
    pub(crate) fn take_panic(&self) -> Option<Box<dyn std::any::Any + Send>> {
        self.panic.borrow_mut().take()
    }

    /// Writes `event`, numbering its `seq` (ADR 0117 rule 10): the world takes it, as the trace
    /// file of `--trace` does, or the run keeps it. O(1) amortized.
    pub(crate) fn write(&self, mut event: Event) {
        let seq = self.written.get() + 1;
        self.written.set(seq);
        event.seq = seq;
        let taken = self.world.borrow_mut().trace_event(&event);
        if !taken {
            self.trace.borrow_mut().push(event);
        }
    }

    /// The events kept so far.
    pub(crate) fn trace(&self) -> Ref<'_, Vec<Event>> {
        self.trace.borrow()
    }

    /// The events kept so far, taken out of the run.
    pub(crate) fn take_trace(&self) -> Vec<Event> {
        std::mem::take(&mut *self.trace.borrow_mut())
    }

    /// Records the abort that ends the run, when none is recorded yet.
    pub(crate) fn abort_run(&self, abort: Abort) {
        let mut slot = self.abort.borrow_mut();
        if slot.is_none() {
            *slot = Some(abort);
        }
    }

    /// The abort that ends the run, once a task recorded one.
    pub(crate) fn aborted(&self) -> Option<Abort> {
        self.abort.borrow().clone()
    }

    /// A check point of the task that runs (ADR 0117 rule 12): counts it in the turn, and
    /// after [`TURN`] of them, while another task is ready, the task goes to the back of the
    /// queue and the next one runs. Nothing of the run is borrowed at the switch.
    ///
    /// `in_policy` is how many policy calls the task is in. Inside one, the check point does not
    /// count and the turn goes on, so what a `via` does moves no other task (`spec/27 §8` rule
    /// 2); the caller still reads cancellations, deadlines, the hard stop and the budget. O(1).
    pub(crate) fn tick(&self, in_policy: u32) {
        // The cost clock (`spec/27 §8` rule 6): one tick, a millisecond of virtual time, per
        // check point, before the check point reads any deadline. O(1).
        if self.cost {
            let _ = self.clock.elapse(1);
        }
        if !self.coroutines || !self.serving.get() {
            return;
        }
        if in_policy > 0 {
            self.policy_look();
            return;
        }
        self.land();
        let due = {
            let mut sched = self.sched.borrow_mut();
            sched.turn = sched.turn.saturating_add(1);
            sched.turn >= TURN
        };
        if !due {
            return;
        }
        // The end of the turn is one of the task's switches: the tasks it holds run first, on
        // this turn, with turn counts of their own (#1545).
        if self.holding.get() > 0 {
            self.run_held_at_switch();
        }
        // A held task attached to the task that ran it counts that task as ready: its turn
        // ends whether or not another task is (#1545).
        let (over, others) = {
            let sched = self.sched.borrow();
            (sched.turn >= TURN, !sched.queue.is_empty())
        };
        if over && (others || self.lets_go()) {
            self.give_way();
        }
    }

    /// Ends the turn of the task that runs: it goes to the back of the queue and the next one
    /// runs. Nothing of the run is borrowed at the switch.
    fn give_way(&self) {
        self.let_go();
        {
            let mut sched = self.sched.borrow_mut();
            let current = sched.current;
            sched.queue.push_back(current);
        }
        una_sys::coroutine::suspend();
    }

    /// The outermost policy call of the task that runs begins, once its own check point is
    /// counted: its time counts from here. O(1).
    pub(crate) fn policy_begins(&self) {
        if let Some(time) = &self.policy_time {
            time.mark(self.others_ready());
        }
    }

    /// A look at the time that the policy calls of the turn took, at a check point inside one
    /// and where the outermost returns: once it is spent while another task is ready, the turn
    /// ends, and `true` once the task runs again. No held task runs at that switch: those that
    /// the call started run in its place, and the others wait for a switch outside it. Always
    /// `false` in a run with no [`Run::policy_time`], and in one that is ending. O(1).
    pub(crate) fn policy_look(&self) -> bool {
        let Some(time) = &self.policy_time else {
            return false;
        };
        if !self.coroutines || !self.serving.get() || self.abort.borrow().is_some() {
            return false;
        }
        self.land();
        if !time.look(self.others_ready()) {
            return false;
        }
        self.give_way();
        true
    }

    /// Whether another task is ready: one in the queue, or the one that ran this held task at
    /// one of its switches (#1545).
    fn others_ready(&self) -> bool {
        !self.sched.borrow().queue.is_empty() || self.lets_go()
    }

    /// The task that runs.
    pub(crate) fn current(&self) -> usize {
        self.sched.borrow().current
    }

    /// Lets the other ready tasks run before the task that runs goes on: when one is ready, the
    /// task goes to the back of the queue and its coroutine suspends, and `true` once it runs
    /// again; `false`, with no switch, when no other task is ready or the driver does not serve
    /// the run. A wait of the host's that no task can end, `next` of `HttpServer` with no request,
    /// yields first, so a task that would answer one runs before the thread blocks.
    /// A ready task that waits in `next` itself does not count, unless its cancellation or its
    /// deadline ended the wait: it would only hand the turn back, so when every ready task waits
    /// there, the task that runs blocks on the engine.
    /// O(ready tasks) at most, O(1) when the front of the queue does not wait in `next`.
    pub(crate) fn yield_turn(&self) -> bool {
        if !self.coroutines || !self.serving.get() {
            return false;
        }
        // Before it hands the turn on, or blocks on the engine, the task runs the tasks it
        // holds (#1545).
        if self.holding.get() > 0 {
            self.run_held_at_switch();
        }
        self.land();
        let now = self.clock.now();
        // Once the run aborted, every waiter can end its `next`. In this one-thread interpreter
        // the abort is recorded only by a task that runs, so a waiter already resumed sees it at
        // its loop's head first; the term guards the rule, it changes no schedule today.
        let aborted = self.abort.borrow().is_some();
        let switch = {
            let waiters = self.next_waiters.borrow();
            let sched = self.sched.borrow();
            let progress =
                |id: &usize| aborted || waiters.get(id).is_none_or(|waiter| waiter.ended(now));
            sched.queue.iter().any(progress)
        } || self.lets_go();
        if switch {
            self.let_go();
            let mut sched = self.sched.borrow_mut();
            let current = sched.current;
            sched.queue.push_back(current);
        }
        if switch {
            una_sys::coroutine::suspend();
        }
        switch
    }

    /// Parks the task that runs until a task it waits for wakes it: its coroutine suspends.
    /// `false`, with no switch, unless [`drive`] serves the run, which only a defect reaches.
    /// A held task that a switch of another task runs is let go first ([`Run::let_go`]).
    pub(crate) fn park(&self) -> bool {
        if !self.serving.get() {
            return false;
        }
        self.let_go();
        una_sys::coroutine::suspend()
    }

    /// Parks the task that runs while a task it holds runs on its turn, at the front of the
    /// queue: the held task is part of this task's turn, so nothing is let go (#1545).
    pub(crate) fn park_inline(&self) -> bool {
        self.serving.get() && una_sys::coroutine::suspend()
    }

    /// Records that the task that runs holds a task in `scope` (#1545). O(s) for the s
    /// statements it runs that hold tasks.
    pub(crate) fn holds(&self, scope: &Rc<TasksScope>) {
        let current = self.current();
        let mut holders = self.holders.borrow_mut();
        let scopes = holders.entry(current).or_default();
        if !scopes.iter().any(|held| Rc::ptr_eq(held, scope)) {
            scopes.push(Rc::clone(scope));
        }
        drop(holders);
        self.holding.set(self.holding.get() + 1);
    }

    /// Records that `scope` holds one task less, which its task runs or drops. O(1).
    pub(crate) fn unholds(&self) {
        self.holding.set(self.holding.get().saturating_sub(1));
    }

    /// Forgets `scope`, which holds no task any more, at the end of its statement. O(s).
    pub(crate) fn ends_holding(&self, scope: &Rc<TasksScope>) {
        let current = self.current();
        let mut holders = self.holders.borrow_mut();
        if let Some(scopes) = holders.get_mut(&current) {
            scopes.retain(|held| !Rc::ptr_eq(held, scope));
            if scopes.is_empty() {
                holders.remove(&current);
            }
        }
    }

    /// A switch of the task that runs that is not the end of its turn: before it parks or
    /// waits in `next`, it runs the tasks it holds ([`Run::run_held_at_switch`]). O(1) when
    /// the run holds none. Inside a policy call, `in_policy` above 0, it runs none: those held
    /// before the call wait for a switch outside it (`spec/27 §8` rule 2).
    pub(crate) fn at_switch(&self, in_policy: u32) {
        if in_policy == 0 && self.holding.get() > 0 {
            self.run_held_at_switch();
        }
    }

    /// At a switch of the task that runs, the end of its turn, a park or a wait of `next`
    /// (#1545, `spec/27 §7` rule 4): runs the tasks it holds, earliest first, in each
    /// statement that has a place free under its bound, each at the front of the queue with a
    /// turn count of its own, so that the task goes on with its own count once it has ended.
    /// A held task that would switch itself is let go instead: it joins the queue in its place
    /// under the bound, and this task, its turn over, goes on with a turn of its own, after
    /// which it runs no more of them at this switch. O(s) per held task run, besides its work.
    fn run_held_at_switch(&self) {
        if !self.coroutines || !self.serving.get() {
            return;
        }
        let runner = self.current();
        loop {
            let next = {
                let holders = self.holders.borrow();
                holders.get(&runner).and_then(|scopes| {
                    scopes
                        .iter()
                        .find(|scope| {
                            !scope.held.borrow().is_empty() && scope.bounded() < scope.bound
                        })
                        .cloned()
                })
            };
            let Some(scope) = next else {
                return;
            };
            let Some(id) = scope.held.borrow_mut().pop_front() else {
                return;
            };
            self.unholds();
            let mark = {
                let mut sched = self.sched.borrow_mut();
                sched.push_front(id);
                sched.hold_turn()
            };
            self.attached.borrow_mut().insert(id, runner);
            una_sys::coroutine::suspend();
            let went_on = {
                let mut sched = self.sched.borrow_mut();
                let went_on = sched.turns == mark.1;
                sched.resume_turn(mark);
                went_on
            };
            if !went_on || self.abort.borrow().is_some() {
                return;
            }
        }
    }

    /// Lets the task that runs go, when it is a held task that a switch of another task runs
    /// and it is about to switch itself (#1545): that task joins the back of the queue, its
    /// turn over, before this one does or parks. O(log a) for the a such tasks.
    /// A held task that this task runs to its end switches with it, so the walk goes up the
    /// tasks that wait so, to the first attached one. O(d log a) for a chain of d.
    fn let_go(&self) {
        let mut task = self.current();
        loop {
            let runner = self.attached.borrow_mut().remove(&task);
            if let Some(runner) = runner {
                self.sched.borrow_mut().wake(runner);
                return;
            }
            let waiting = self.inline.borrow().get(&task).copied();
            match waiting {
                Some(waiting) => task = waiting,
                None => return,
            }
        }
    }

    /// Whether [`Run::let_go`] would let a task go: the task that runs is attached, or a held
    /// task run to its end by one that is, up the chain. O(d log a).
    fn lets_go(&self) -> bool {
        if self.attached.borrow().is_empty() {
            return false;
        }
        let mut task = self.current();
        loop {
            if self.attached.borrow().contains_key(&task) {
                return true;
            }
            let waiting = self.inline.borrow().get(&task).copied();
            match waiting {
                Some(waiting) => task = waiting,
                None => return false,
            }
        }
    }

    /// Records that the task that runs waits for its held task `id`, which it runs to its end.
    pub(crate) fn runs_inline(&self, id: usize) {
        let current = self.current();
        self.inline.borrow_mut().insert(id, current);
    }

    /// Ends the held task `id` for the task that runs it at one of its switches, if any: that
    /// task goes on at the front of the queue, on the same turn. Whether it was such a task.
    fn ended_attached(&self, id: usize) -> bool {
        let runner = self.attached.borrow_mut().remove(&id);
        match runner {
            Some(runner) => {
                self.sched.borrow_mut().push_front(runner);
                true
            }
            None => false,
        }
    }

    /// The run's [`Offload`] when a task's `Http` request may run off the thread now: the run
    /// serves live peers, and [`drive`] serves its queue, so the task can park.
    pub(crate) fn offloads(&self) -> Option<&Offload> {
        self.offload
            .as_ref()
            .filter(|_| self.coroutines && self.serving.get())
    }

    /// Puts each task whose request has landed at the back of the queue, in the order they
    /// landed. O(1) when none has; O(landed · log f) otherwise, for the f requests in flight.
    pub(crate) fn land(&self) {
        if let Some(offload) = &self.offload
            && offload.landed.rung()
        {
            self.wake_landed(offload, offload.landed.take(false));
        }
    }

    /// Whether a request has landed that no task has been woken for yet: a wait for the engine
    /// ends for it, so that the task runs.
    pub(crate) fn landed(&self) -> bool {
        self.offload
            .as_ref()
            .is_some_and(|offload| offload.landed.rung())
    }

    /// Takes a place for a request's socket (`spec/27 §2` rule 3) when one is free: `false`,
    /// with nothing taken, when every place is held, and the request then runs on the run's
    /// thread. O(1).
    pub(crate) fn take_place(&self, offload: &Offload) -> bool {
        let free = offload.free.get();
        if free == 0 {
            return false;
        }
        offload.free.set(free - 1);
        true
    }

    /// Gives back a place. O(1).
    pub(crate) fn give_place(&self, offload: &Offload) {
        offload.free.set(offload.free.get() + 1);
    }

    /// The request of task `id` returned without the driver having woken the task for it: the
    /// task did not park after its helper rang, as when the helper returned at once. Its ring is
    /// taken back and its place given back, so no later wake reaches the task.
    pub(crate) fn settle(&self, offload: &Offload, id: usize) {
        let flight = offload.flights.borrow_mut().remove(&id);
        if flight {
            offload.landed.forget(id);
            self.give_place(offload);
        }
    }

    /// Wakes each task whose request has landed in `ids`, once, and gives its place back.
    fn wake_landed(&self, offload: &Offload, ids: Vec<usize>) {
        for id in ids {
            let flight = offload.flights.borrow_mut().remove(&id);
            if flight {
                self.sched.borrow_mut().wake(id);
                self.give_place(offload);
            }
        }
    }
}

/// The `Http` requests of a run that run off its thread (#1730): each one's task is parked, and
/// the helper thread that makes the request rings [`Landed`] when it returns. Each request holds
/// a place for its socket from before its helper starts until it has landed, out of the places
/// of `spec/27 §2` rule 3, which native code counts with the same rule
/// ([`una_http::serve::request_places`]); a request that finds no place free runs on the run's
/// thread instead.
pub(crate) struct Offload {
    /// The tasks whose request has landed, rung from the helpers.
    pub(crate) landed: Arc<Landed>,
    /// The requests in flight, by the id of the task parked on each.
    pub(crate) flights: RefCell<BTreeSet<usize>>,
    /// The places free.
    free: Cell<usize>,
}

impl Offload {
    /// The state of a run whose requests have `places` places for their sockets, at least 1.
    pub(crate) fn new(places: usize) -> Offload {
        Offload {
            landed: Arc::default(),
            flights: RefCell::new(BTreeSet::new()),
            free: Cell::new(places.max(1)),
        }
    }
}

/// The tasks whose request has landed, in the order they landed, which the helpers ring and the
/// driver takes.
#[derive(Default)]
pub(crate) struct Landed {
    ids: Mutex<Vec<usize>>,
    ready: Condvar,
    /// Whether `ids` is not empty, read without the lock at each check point.
    rung: AtomicBool,
}

impl Landed {
    /// Rings for task `id`, whose request has returned, and sets `done` under the same lock.
    pub(crate) fn ring(&self, id: usize, done: &AtomicBool) {
        let mut ids = self.lock();
        ids.push(id);
        done.store(true, Ordering::SeqCst);
        self.rung.store(true, Ordering::SeqCst);
        self.ready.notify_all();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<usize>> {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn rung(&self) -> bool {
        self.rung.load(Ordering::SeqCst)
    }

    /// Takes back the ring of task `id`, which its task saw itself. O(rung).
    fn forget(&self, id: usize) {
        let mut ids = self.lock();
        ids.retain(|rung| *rung != id);
        self.rung.store(!ids.is_empty(), Ordering::SeqCst);
    }

    /// Takes the tasks rung so far; with `wait`, first waits until one is.
    fn take(&self, wait: bool) -> Vec<usize> {
        let mut ids = self.lock();
        while wait && ids.is_empty() {
            ids = self.ready.wait(ids).unwrap_or_else(PoisonError::into_inner);
        }
        self.rung.store(false, Ordering::SeqCst);
        std::mem::take(&mut *ids)
    }
}

/// A task waiting in `next` of `HttpServer` (ADR 0123 rule 4.7): the `tasks` statements whose
/// cancellation cancels it, and the deadline on the run's clock that ends its wait, if any.
pub(crate) struct NextWaiter {
    /// The scopes that cancel the task, those its operation does not shield.
    pub(crate) cancels: Vec<Rc<TasksScope>>,
    /// When the deadline in force passes, on the run's clock: the waiter's own, set at each
    /// pass of its loop.
    pub(crate) until: Cell<Option<u64>>,
}

impl NextWaiter {
    /// Whether the wait has ended at `now` by a cancellation or a deadline, so the task must run
    /// to end its `next`.
    pub(crate) fn ended(&self, now: u64) -> bool {
        self.cancels.iter().any(|scope| scope.cancelled.get())
            || self.until.get().is_some_and(|until| until <= now)
    }
}

/// A started task the driver has not made a coroutine for yet: its body, the bytes of its stack,
/// and its `start`.
type Pending<'w> = (Box<dyn FnOnce() + 'w>, usize, Span);

/// The scheduler of a run: the queue of ready tasks, the task that runs and its turn, and the
/// tasks started but not yet given a coroutine.
#[derive(Default)]
pub(crate) struct Sched<'w> {
    queue: VecDeque<usize>,
    current: usize,
    turn: u32,
    /// Whether the front of the queue goes on with the turn in progress instead of beginning a
    /// new one: a held task that its statement's task runs, and that task again once the held
    /// task has ended (#1545). Set by [`Sched::push_front`], cleared by the next pop.
    keep: bool,
    /// How many turns have begun, which tells a task that ran held tasks whether its turn went
    /// on all along.
    turns: u64,
    /// The started tasks whose coroutine the driver has not made yet: their body, the bytes
    /// of their stack, and their `start`.
    pending: BTreeMap<usize, Pending<'w>>,
    /// The id of the next task; the root's is 0.
    next: usize,
}

impl<'w> Sched<'w> {
    /// Starts a task that runs `body` on a stack of `bytes`, at the back of the queue: its id,
    /// [`Sched::upcoming`] before the call. O(log n).
    pub(crate) fn start(
        &mut self,
        body: Box<dyn FnOnce() + 'w>,
        bytes: usize,
        span: Span,
    ) -> usize {
        self.next += 1;
        let id = self.next;
        self.pending.insert(id, (body, bytes, span));
        self.queue.push_back(id);
        id
    }

    /// The id the next [`Sched::start`] gives.
    pub(crate) fn upcoming(&self) -> usize {
        self.next + 1
    }

    /// Puts the parked task `id` at the back of the queue.
    pub(crate) fn wake(&mut self, id: usize) {
        self.queue.push_back(id);
    }

    /// Puts task `id` at the front of the queue, on the turn in progress (#1545): the next task
    /// to run, with no new turn. O(1).
    pub(crate) fn push_front(&mut self, id: usize) {
        self.queue.push_front(id);
        self.keep = true;
    }

    /// Starts a turn count of its own for held tasks that the task that runs is about to run
    /// (#1545): the count of its turn and how many turns had begun, which [`Sched::resume_turn`]
    /// takes back. O(1).
    pub(crate) fn hold_turn(&mut self) -> (u32, u64) {
        let mark = (self.turn, self.turns);
        self.turn = 0;
        mark
    }

    /// Gives the task that ran held tasks back the count its turn had before them, when its
    /// turn went on all along, so that their check points move none of its switches; after a
    /// switch, its turn is the one in progress. O(1).
    pub(crate) fn resume_turn(&mut self, (turn, turns): (u32, u64)) {
        if self.turns == turns {
            self.turn = turn;
        }
    }

    /// Takes the body of the held task `id` out of the scheduler, which never ran it: dropping
    /// it ends the task for its statement. O(log n).
    pub(crate) fn unhold(&mut self, id: usize) -> Option<Pending<'w>> {
        self.pending.remove(&id)
    }

    /// Starts a task that runs `body` on a stack of `bytes` and that joins no queue: its
    /// statement holds it until the task that runs the statement runs it (#1545). Its id, as
    /// [`Sched::start`]'s. O(log n).
    pub(crate) fn hold(&mut self, body: Box<dyn FnOnce() + 'w>, bytes: usize, span: Span) -> usize {
        self.next += 1;
        let id = self.next;
        self.pending.insert(id, (body, bytes, span));
        id
    }
}

/// The scope of a `tasks` statement in progress (`spec/27 §7`): the prefix of its tasks' paths,
/// its bound, how many tasks it started and how many still run, whether it cancelled them, and
/// the task that waits for one to end.
pub(crate) struct TasksScope {
    /// The path parts of the statement's tasks before their index: those of the task that runs
    /// it, then `s<c>`.
    pub(crate) path: Vec<String>,
    /// How many tasks may run at once, those of quiet code included (ADR 0117 rule 7).
    pub(crate) bound: usize,
    /// How many tasks public code started: a `start` in quiet code is not counted (S-40,
    /// #1512, `spec/27 §7` rule 5).
    pub(crate) started: Cell<crate::concurrency::BlockCounts>,
    /// How many of its tasks have not ended, the held ones included.
    pub(crate) running: Cell<usize>,
    /// The tasks that the statement holds, started in quiet code or inside a policy call, in the
    /// order of their `start`s: they join no queue and count against no bound until the task
    /// that runs the statement runs them (#1545, `spec/27 §7` rule 4).
    pub(crate) held: RefCell<VecDeque<usize>>,
    /// The held task that the statement's task runs now, which wakes it at the front of the
    /// queue when it ends.
    pub(crate) draining: Cell<Option<usize>>,
    pub(crate) cancelled: Cell<bool>,
    pub(crate) waiter: Cell<Option<usize>>,
}

impl TasksScope {
    /// Whether every task of the statement that it does not hold has ended. O(1).
    pub(crate) fn unheld_ended(&self) -> bool {
        self.bounded() == 0
    }

    /// How many tasks of the statement run that count against its bound: those it does not
    /// hold. O(1).
    pub(crate) fn bounded(&self) -> usize {
        self.running.get().saturating_sub(self.held.borrow().len())
    }

    /// The scope of a statement whose tasks' paths start with `path`, with `bound`.
    pub(crate) fn new(path: Vec<String>, bound: usize) -> TasksScope {
        TasksScope {
            path,
            bound: bound.max(1),
            started: Cell::new(crate::concurrency::BlockCounts::default()),
            running: Cell::new(0),
            held: RefCell::new(VecDeque::new()),
            draining: Cell::new(None),
            cancelled: Cell::new(false),
            waiter: Cell::new(None),
        }
    }
}

/// Ends a started task, whether its body ran or was dropped before it started: its statement
/// counts one task less, and the task waiting on the statement, if any, is ready again.
pub(crate) struct Ending<'p, 'w> {
    pub(crate) scope: Rc<TasksScope>,
    pub(crate) run: Rc<Run<'p, 'w>>,
    /// The task's id. A task whose body never ran, or ended by a panic, still holds the reply
    /// rights its `start` moved to it: they are answered here, `503`, as for a stopped task
    /// (ADR 0123 rule 4.5). A task that ended answered its own already.
    pub(crate) task: usize,
}

impl Drop for Ending<'_, '_> {
    fn drop(&mut self) {
        if let Some(serving) = &self.run.serve {
            serving.answer_left(self.task as u64);
        }
        self.scope
            .running
            .set(self.scope.running.get().saturating_sub(1));
        self.run.live.set(self.run.live.get().saturating_sub(1));
        self.run.inline.borrow_mut().remove(&self.task);
        if self.run.ended_attached(self.task) {
            return;
        }
        match self.scope.draining.get() {
            // The held task that the statement's task runs: that task goes on, on this turn.
            Some(task) if task == self.task => {
                self.scope.draining.set(None);
                if let Some(waiter) = self.scope.waiter.take() {
                    self.run.sched.borrow_mut().push_front(waiter);
                }
            }
            // The statement's task waits for its held task alone.
            Some(_) => {}
            None => {
                if let Some(waiter) = self.scope.waiter.take() {
                    self.run.sched.borrow_mut().wake(waiter);
                }
            }
        }
    }
}

/// Resumes the task at the front of `run`'s queue, the root `root` first, until the queue is
/// empty, which it is once the root has ended: every statement waits for the tasks it started.
/// A started task whose stack cannot be mapped never starts, and the run aborts with U6003 at
/// its `start`. Finished stacks are discarded and reused, at most [`POOL`] of them.
pub(crate) fn drive<'s, 'env, 'w: 'env>(
    scope: &'s Scope<'env>,
    run: &Run<'_, 'w>,
    root: Coroutine<'s>,
) {
    let mut table: BTreeMap<usize, Coroutine<'s>> = BTreeMap::new();
    let mut pool: Vec<Stack> = Vec::new();
    // Nothing of an earlier drive of this run is served: its queue and its bodies are dropped.
    clear(run);
    table.insert(0, root);
    run.sched.borrow_mut().queue.push_back(0);
    run.serving.set(true);
    loop {
        run.land();
        let next = {
            let mut sched = run.sched.borrow_mut();
            let next = sched.queue.pop_front();
            if let Some(id) = next {
                sched.current = id;
                if !std::mem::take(&mut sched.keep) {
                    sched.turn = 0;
                    sched.turns = sched.turns.wrapping_add(1);
                    // The one place where a turn begins, inside a policy call too.
                    if let Some(time) = &run.policy_time {
                        time.turn_begins(!sched.queue.is_empty());
                    }
                }
            }
            next
        };
        let Some(id) = next else {
            // Every task is parked, and some on a request in flight: the thread waits for one to
            // land, which `--http-timeout` bounds.
            if let Some(offload) = &run.offload
                && !offload.flights.borrow().is_empty()
            {
                run.wake_landed(offload, offload.landed.take(true));
                continue;
            }
            break;
        };
        if let std::collections::btree_map::Entry::Vacant(slot) = table.entry(id) {
            let pending = run.sched.borrow_mut().pending.remove(&id);
            let Some((body, bytes, span)) = pending else {
                continue;
            };
            let reused = pool
                .iter()
                .position(|stack| stack.usable() >= bytes)
                .map(|at| pool.swap_remove(at));
            match reused.or_else(|| Stack::new(bytes).ok()) {
                Some(stack) => {
                    slot.insert(scope.spawn(stack, body));
                }
                None => {
                    run.abort_run(Abort::Unstarted {
                        span: Some(span),
                        cap: None,
                    });
                    // The body never runs: its drop ends the task for its statement.
                    drop(body);
                    continue;
                }
            }
        }
        let Some(coroutine) = table.get_mut(&id) else {
            continue;
        };
        if coroutine.resume() == Resumed::Finished
            && let Some(coroutine) = table.remove(&id)
            && let Ok(mut stack) = coroutine.into_stack()
            && pool.len() < POOL
            && stack.discard().is_ok()
        {
            pool.push(stack);
        }
    }
    run.serving.set(false);
    clear(run);
    // INVARIANT: every task waits only for tasks that end, so the queue empties only once every
    // coroutine has finished. One left suspended would make its scope abort the process; the
    // panic names the condition on stderr first, through the panic hook.
    if !table.is_empty() {
        #[allow(clippy::panic)]
        {
            panic!(
                "internal error: {} tasks of the interpreter were left parked with nothing to wake them",
                table.len()
            );
        }
    }
}

/// Drops the queue and the bodies not yet started of `run`'s scheduler: a body left over would
/// hold the run through an `Rc` cycle. The bodies are dropped once the scheduler's borrow ends,
/// since each one's end wakes through it.
fn clear(run: &Run<'_, '_>) {
    let left = {
        let mut sched = run.sched.borrow_mut();
        sched.queue.clear();
        sched.keep = false;
        drop(sched);
        run.holders.borrow_mut().clear();
        run.holding.set(0);
        run.attached.borrow_mut().clear();
        run.inline.borrow_mut().clear();
        let mut sched = run.sched.borrow_mut();
        std::mem::take(&mut sched.pending)
    };
    drop(left);
    run.sched.borrow_mut().queue.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A span for the `start`s of the tests.
    fn span() -> Span {
        let mut sources = una_syntax::SourceDb::new();
        Span::at(sources.add("t.una", b"t"), 0)
    }

    /// Runs `root` as the root task of a run whose queue `drive` serves, as `Machine::rooted`
    /// does.
    fn rooted<'r, 'w: 'r>(run: &'r Run<'_, 'w>, root: impl FnOnce() + 'r) {
        let Ok(stack) = Stack::new(1024 * 1024) else {
            return;
        };
        una_sys::coroutine::scope(|scope| {
            let root = scope.spawn(stack, root);
            drive(scope, run, root);
        });
    }

    #[test]
    fn tasks_run_first_in_first_out_and_a_turn_ends_after_its_check_points() {
        // ADR 0117 rules 11 and 12: a started task joins the back of the queue and the task
        // that started it goes on; after `TURN` check points, while another task waits, the
        // task goes to the back and the next one runs.
        let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let run = Run::new(&mut world, Clock::virtual_time(), true);
        rooted(&run, || {
            log.borrow_mut().push("root starts");
            for label in ["a", "b"] {
                let (log, span) = (&log, span());
                run.sched.borrow_mut().start(
                    Box::new(move || log.borrow_mut().push(label)),
                    64 * 1024,
                    span,
                );
            }
            log.borrow_mut().push("root goes on");
            for _ in 0..TURN {
                run.tick(0);
            }
            log.borrow_mut().push("root again");
        });
        assert_eq!(
            log.borrow().as_slice(),
            ["root starts", "root goes on", "a", "b", "root again"]
        );
    }

    #[test]
    fn a_panic_in_a_task_is_kept_and_the_other_tasks_end() {
        // Review of S4, S4U-1: a panic of the interpreter in a task is caught on the task's
        // stack, never across a switch; the run keeps its payload for the thread to raise once
        // the driver has ended, and the root still runs to its end.
        let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let run = Rc::new(Run::new(&mut world, Clock::virtual_time(), true));
        rooted(&run, || {
            run.guarded(|| {
                let (log, own) = (&log, Rc::clone(&run));
                run.sched.borrow_mut().start(
                    Box::new(move || {
                        own.guarded(|| {
                            log.borrow_mut().push("task");
                            #[allow(clippy::panic)]
                            {
                                panic!("a test makes a task panic");
                            }
                        });
                    }),
                    64 * 1024,
                    span(),
                );
                // The root's turn ends, the task runs and panics, and the root goes on.
                for _ in 0..TURN {
                    run.tick(0);
                }
                log.borrow_mut().push("root ends");
            });
        });
        assert_eq!(log.borrow().as_slice(), ["task", "root ends"]);
        assert!(run.take_panic().is_some());
        assert!(matches!(run.aborted(), Some(Abort::Fault { .. })));
        // Outside the driver no task suspends.
        assert!(!run.serving.get());
        assert!(!run.park());
    }

    #[test]
    fn a_waiter_in_next_counts_as_ready_once_cancelled_or_past_its_deadline() {
        // ADR 0123 rule 4.7 (review of #1595, M2): a waiter yields only to a task that can make
        // progress, and a waiter whose cancellation or deadline ended its wait is one.
        let scope = Rc::new(TasksScope::new(vec!["s1".to_owned()], 4));
        let waiter = NextWaiter {
            cancels: vec![Rc::clone(&scope)],
            until: Cell::new(None),
        };
        assert!(!waiter.ended(0));
        waiter.until.set(Some(10));
        assert!(!waiter.ended(9));
        assert!(waiter.ended(10));
        waiter.until.set(None);
        scope.cancelled.set(true);
        assert!(waiter.ended(0));
    }

    #[test]
    fn a_waiter_yields_to_a_cancelled_waiter_and_not_to_a_waiting_one() {
        // The set of waiters decides `yield_turn`: two waiters do not hand the turn back and
        // forth, and a cancelled one runs.
        let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let run = Rc::new(Run::new(&mut world, Clock::virtual_time(), true));
        let scope = Rc::new(TasksScope::new(vec!["s1".to_owned()], 4));
        rooted(&run, || {
            let other = run.sched.borrow().upcoming();
            run.next_waiters.borrow_mut().insert(
                other,
                NextWaiter {
                    cancels: vec![Rc::clone(&scope)],
                    until: Cell::new(None),
                },
            );
            let (log2, run2) = (&log, Rc::clone(&run));
            run.sched.borrow_mut().start(
                Box::new(move || {
                    log2.borrow_mut().push("the waiter ran".to_owned());
                    run2.next_waiters.borrow_mut().remove(&other);
                }),
                64 * 1024,
                span(),
            );
            run.next_waiters.borrow_mut().insert(
                0,
                NextWaiter {
                    cancels: Vec::new(),
                    until: Cell::new(None),
                },
            );
            // The only other ready task waits in `next`: no switch.
            let switched = run.yield_turn();
            log.borrow_mut().push(format!("yield {switched}"));
            scope.cancelled.set(true);
            // Cancelled, it can end its wait: it runs.
            let switched = run.yield_turn();
            log.borrow_mut().push(format!("yield {switched}"));
            run.next_waiters.borrow_mut().remove(&0);
        });
        assert_eq!(
            log.borrow().as_slice(),
            ["yield false", "the waiter ran", "yield true"]
        );
        assert!(run.next_waiters.borrow().is_empty());
    }

    #[test]
    fn a_task_that_ends_wakes_the_task_waiting_on_its_statement() {
        // ADR 0117 rule 3: the end of a started task, which `Ending` marks whether its body ran
        // or was dropped, counts it out of its statement and puts the waiting task at the back
        // of the queue.
        let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let run = Rc::new(Run::new(&mut world, Clock::virtual_time(), true));
        let scope = Rc::new(TasksScope::new(vec!["s1".to_owned()], 1));
        rooted(&run, || {
            for k in 1..=3 {
                while scope.running.get() >= scope.bound {
                    scope.waiter.set(Some(run.current()));
                    assert!(run.park());
                }
                scope.running.set(scope.running.get() + 1);
                run.live.set(run.live.get() + 1);
                let ending = Ending {
                    scope: Rc::clone(&scope),
                    run: Rc::clone(&run),
                    task: run.sched.borrow().upcoming(),
                };
                let log = &log;
                run.sched.borrow_mut().start(
                    Box::new(move || {
                        let _ending = ending;
                        log.borrow_mut().push(format!("task {k}"));
                    }),
                    64 * 1024,
                    span(),
                );
                log.borrow_mut().push(format!("started {k}"));
            }
            while scope.running.get() > 0 {
                scope.waiter.set(Some(run.current()));
                assert!(run.park());
            }
            log.borrow_mut().push("all ended".to_owned());
        });
        assert_eq!(
            log.borrow().as_slice(),
            [
                "started 1",
                "task 1",
                "started 2",
                "task 2",
                "started 3",
                "task 3",
                "all ended"
            ]
        );
        assert_eq!(run.live.get(), 0);
    }

    #[test]
    fn a_held_task_runs_on_its_statement_s_turn_and_moves_none_of_its_switches() {
        // #1545, `spec/27 §7` rule 4: a held task joins no queue; the task that runs its
        // statement runs it at the front, with a turn count of its own, and goes on on the same
        // turn with the count it had before, so the held task's check points do not bring its
        // switch forward: the root still passes 1024 check points of its own before `a` runs.
        let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let run = Rc::new(Run::new(&mut world, Clock::virtual_time(), true));
        let scope = Rc::new(TasksScope::new(vec!["s1".to_owned()], 1));
        rooted(&run, || {
            let log = &log;
            run.sched.borrow_mut().start(
                Box::new(move || log.borrow_mut().push("a")),
                64 * 1024,
                span(),
            );
            let held = run.sched.borrow().upcoming();
            let ending = Ending {
                scope: Rc::clone(&scope),
                run: Rc::clone(&run),
                task: held,
            };
            let own = Rc::clone(&run);
            scope.running.set(1);
            let id = run.sched.borrow_mut().hold(
                Box::new(move || {
                    let _ending = ending;
                    for _ in 0..500 {
                        own.tick(0);
                    }
                    log.borrow_mut().push("held");
                }),
                64 * 1024,
                span(),
            );
            assert_eq!(id, held);
            scope.held.borrow_mut().push_back(id);
            for _ in 0..1000 {
                run.tick(0);
            }
            // As `Machine::run_held` does.
            assert_eq!(scope.held.borrow_mut().pop_front(), Some(id));
            let mark = {
                let mut sched = run.sched.borrow_mut();
                sched.push_front(id);
                sched.hold_turn()
            };
            scope.draining.set(Some(id));
            scope.waiter.set(Some(run.current()));
            assert!(run.park());
            assert_eq!(scope.draining.get(), None);
            run.sched.borrow_mut().resume_turn(mark);
            for _ in 0..23 {
                run.tick(0);
            }
            log.borrow_mut().push("root at 1023");
            run.tick(0);
            log.borrow_mut().push("root again");
        });
        assert_eq!(
            log.borrow().as_slice(),
            ["held", "root at 1023", "a", "root again"]
        );
        assert_eq!(scope.running.get(), 0);
    }

    /// Starts, on `run`, a task that runs `body` at the back of the queue.
    fn started<'w>(run: &Run<'_, 'w>, body: impl FnOnce() + 'w) {
        run.sched
            .borrow_mut()
            .start(Box::new(body), 64 * 1024, span());
    }

    #[test]
    fn a_check_point_inside_a_policy_call_neither_counts_nor_ends_the_turn() {
        // `spec/27 §8` rule 2: whatever number of check points a policy call passes, the turn
        // ends at the same one outside it. A task that runs later counts its own as ever, since
        // whether a task is in a call is the task's, not the run's.
        for inside in [0, 1, TURN, 3 * TURN] {
            let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
            let mut world = crate::host::NoWorld;
            let run = Rc::new(Run::new(&mut world, Clock::virtual_time(), true));
            rooted(&run, || {
                let (log, own) = (&log, Rc::clone(&run));
                started(&run, move || {
                    for _ in 0..TURN {
                        own.tick(0);
                    }
                    log.borrow_mut().push("a goes on");
                });
                for _ in 0..TURN - 1 {
                    run.tick(0);
                }
                for _ in 0..inside {
                    run.tick(1);
                }
                started(&run, move || log.borrow_mut().push("b"));
                log.borrow_mut().push("root before its last check point");
                run.tick(0);
                log.borrow_mut().push("root again");
            });
            assert_eq!(
                log.borrow().as_slice(),
                [
                    "root before its last check point",
                    "b",
                    "root again",
                    "a goes on"
                ],
                "{inside}"
            );
        }
    }

    /// A run whose policy calls may take 10 units of the clock in the cell, per turn.
    fn timed<'p, 'w>(world: &'w mut dyn World) -> (Rc<Run<'p, 'w>>, Rc<Cell<u64>>) {
        let clock = Rc::new(Cell::new(0));
        let now = Rc::clone(&clock);
        let mut run = Run::new(world, Clock::real(), true);
        run.policy_time = Some(PolicyTime::new(
            std::time::Duration::from_nanos(10),
            move || now.get(),
        ));
        (Rc::new(run), clock)
    }

    /// Moves `clock` by `by`.
    fn pass(clock: &Cell<u64>, by: u64) {
        clock.set(clock.get() + by);
    }

    #[test]
    fn a_policy_call_gives_way_after_its_time_and_goes_on_in_a_turn_of_its_own() {
        // The form of `una run` with live peers. The time of ordinary code before the call does
        // not count, nor that of the task that runs between two turns of the call.
        let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let (run, clock) = timed(&mut world);
        rooted(&run, || {
            let log = &log;
            for name in ["a", "b"] {
                let (own, time) = (Rc::clone(&run), Rc::clone(&clock));
                started(&run, move || {
                    pass(&time, 1000);
                    log.borrow_mut().push(name);
                    // One more task is ready while the call goes on.
                    started(&own, move || log.borrow_mut().push("later"));
                });
            }
            pass(&clock, 1000);
            run.policy_begins();
            run.tick(1);
            pass(&clock, 9);
            run.tick(1);
            log.borrow_mut().push("9 inside");
            pass(&clock, 1);
            run.tick(1);
            log.borrow_mut().push("second turn");
            pass(&clock, 9);
            run.tick(1);
            log.borrow_mut().push("9 inside again");
            pass(&clock, 1);
            // The look where the call returns.
            assert!(run.policy_look());
            log.borrow_mut().push("returned");
        });
        assert_eq!(
            log.borrow().as_slice(),
            [
                "9 inside",
                "a",
                "b",
                "second turn",
                "9 inside again",
                "later",
                "later",
                "returned"
            ]
        );
    }

    #[test]
    fn the_time_of_the_policy_calls_of_one_turn_adds_up_without_what_lies_between() {
        let log: RefCell<Vec<u32>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let (run, clock) = timed(&mut world);
        rooted(&run, || {
            let log = &log;
            started(&run, move || log.borrow_mut().push(0));
            for call in 1..=6 {
                pass(&clock, 1000);
                run.policy_begins();
                pass(&clock, 2);
                let switched = run.policy_look();
                assert_eq!(switched, call == 5, "{call}");
                log.borrow_mut().push(call);
            }
        });
        assert_eq!(log.borrow().as_slice(), [1, 2, 3, 4, 0, 5, 6]);
    }

    #[test]
    fn the_time_of_a_policy_call_counts_only_while_another_task_is_ready() {
        let mut world = crate::host::NoWorld;
        let (run, clock) = timed(&mut world);
        rooted(&run, || {
            run.policy_begins();
            pass(&clock, 1000);
            // Nobody was ready at the mark: nothing is added, whoever is ready now.
            started(&run, || {});
            assert!(!run.policy_look());
            pass(&clock, 10);
            assert!(run.policy_look());
        });
    }

    #[test]
    fn a_task_held_before_a_policy_call_runs_at_no_switch_inside_it() {
        // Neither where the call gives way nor where it would park; at the first switch outside
        // it, the task runs.
        let log: RefCell<Vec<&str>> = RefCell::new(Vec::new());
        let mut world = crate::host::NoWorld;
        let (run, clock) = timed(&mut world);
        let scope = Rc::new(TasksScope::new(vec!["s1".to_owned()], 4));
        rooted(&run, || {
            let log = &log;
            started(&run, move || log.borrow_mut().push("a"));
            let ending = Ending {
                scope: Rc::clone(&scope),
                run: Rc::clone(&run),
                task: run.sched.borrow().upcoming(),
            };
            scope.running.set(1);
            let id = run.sched.borrow_mut().hold(
                Box::new(move || {
                    let _ending = ending;
                    log.borrow_mut().push("held");
                }),
                64 * 1024,
                span(),
            );
            scope.held.borrow_mut().push_back(id);
            run.holds(&scope);
            run.policy_begins();
            pass(&clock, 10);
            run.tick(1);
            run.at_switch(1);
            log.borrow_mut().push("the call returns");
            run.at_switch(0);
            run.ends_holding(&scope);
        });
        assert_eq!(log.borrow().as_slice(), ["a", "the call returns", "held"]);
    }

    /// A run that makes its `Http` requests off its thread, with `places` places (#1730).
    fn offloading<'p, 'w>(world: &'w mut dyn World, places: usize) -> Run<'p, 'w> {
        let mut run = Run::new(world, Clock::real(), true);
        run.offload = Some(Offload::new(places));
        run
    }

    #[test]
    fn a_request_takes_a_place_only_while_one_is_free() {
        // `spec/27 §2` rule 3: with two places, two requests take one each and a third finds
        // none, so it runs on the run's thread; a place given back is taken again.
        let mut world = crate::host::NoWorld;
        let run = offloading(&mut world, 2);
        let Some(offload) = &run.offload else { return };
        assert!(run.take_place(offload) && run.take_place(offload));
        assert!(!run.take_place(offload));
        run.give_place(offload);
        assert!(run.take_place(offload));
        assert!(!run.take_place(offload));
    }

    #[test]
    fn a_ring_its_task_saw_itself_reaches_no_later_wake() {
        // A helper that returned before its task parked rang with no park after it; `settle`
        // takes the ring back and gives the place back, so a later `land` wakes nothing.
        let mut world = crate::host::NoWorld;
        let run = offloading(&mut world, 1);
        let Some(offload) = &run.offload else { return };
        assert!(run.take_place(offload));
        offload.flights.borrow_mut().insert(0);
        let done = AtomicBool::new(false);
        offload.landed.ring(0, &done);
        run.settle(offload, 0);
        assert!(!offload.landed.rung() && offload.flights.borrow().is_empty());
        assert_eq!(offload.free.get(), 1);
        run.land();
        assert!(run.sched.borrow().queue.is_empty());
    }
}
