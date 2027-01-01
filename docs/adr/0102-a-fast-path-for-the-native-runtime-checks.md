# 0102. A fast path for the native runtime's per-call checks

- Status: Accepted
- Date: 2026-10-14
- Deciders: Una project (accepted on 2026-10-14)
- Resolves: issue #598
- Target: every edition with a native backend. No check is removed, weakened or sampled. Each check fires at the same point, with the same diagnostic and exit status, with the one bound of rule 7: the exact byte at which the stack budget binds follows the runtime's frame layout, as it does across any rebuild today. The Gate 1 pin does not move.
- Amends: nothing. `spec/16 §4`, ADR 0032 (call depth and stack), ADR 0061 (memory budget) and `spec/19 §6` (cancellation) are unchanged.

## Context

Native code calls the runtime at every call and at every loop iteration that builds a value (`spec/16 §4`, ADR 0061 rule 2):

- `una_rt_enter(site)` at each call: the call depth against `--max-depth`, the stack the thread used against its budget (ADR 0032), the heap the run holds against `--max-memory` (ADR 0061), and the cancellation of the task (`spec/19 §6`). Over a limit, the run aborts with U6003 at the call, or the task stops and its block reports it.
- `una_rt_leave()` after each call: the depth goes down by one.
- `una_rt_budget(site)` at each iteration: the memory budget and the cancellation.
- `una_rt_poll()` before an operation and at each iteration: the cancellation.

Each of these reaches the run's state through a thread-local `RefCell<Option<State>>` and borrows it mutably. `enter` then loads every cancellation flag past the shielded ones, reads the stack position and the allocator's count, and computes `held - baseline > max_memory × 2^20` with saturating arithmetic. In the control loop of #595, 10^7 calls of `cons(n: Int, i: Int)` in edition 0.2, a call costs about 120 ns, most of it in these runtime calls.

The checks are part of the language's guarantees: a run never exceeds its limits silently, and a cancelled task stops at its next call, operation or iteration. They must stay exact. Only their cost is at stake.

## Decision

1. **A thread-local `Hot` record.** Each thread that runs compiled code has a `Hot` record of `Cell`s of `Copy` values only, in a `const` thread-local, reached with one thread-local access and no `RefCell`. It has no destructor, so its first access registers none and allocates nothing:
   - `active`: whether the thread has a run's state;
   - `depth`: the current call depth. It moves out of `State`, and `TaskTemplate.depth` reaches it through `install`, so the depth has one copy and the compiler enforces it;
   - `max_depth`;
   - `stack_base` and `stack_budget`;
   - `mem_ceiling`: `baseline` saturating-plus `max_memory × 2^20`, the product saturating as well;
   - `shielded` and `flags`: the index of the first unshielded cancellation flag and the number of flags, so that `shielded < flags` exactly when `cancel[shielded..]` is not empty. `Hot` holds neither the flags nor their values: the flags stay in `State.cancel`, as today.

   `uninstall` resets `Hot` to the inactive record: `active` false, `depth` 0, `flags` 0 and `mem_ceiling` `usize::MAX`.

2. **The fast path is the conjunction of the negated abort conditions.** `enter` reads the stack position and `held()` once, at its top, in its own frame, as today's code reads them before the borrow, and both paths use those two values. Each entry point first evaluates, on `Hot`:
   - `enter(site)`: `active`, no unshielded flag set, `depth < max_depth`, `stack_base.abs_diff(position) <= stack_budget`, and `held <= mem_ceiling`. When all hold, `depth` goes up by one and the call proceeds.
   - `leave()`: when `active`, `depth` goes down by one, saturating.
   - `budget(site)`: `active`, no unshielded flag set, and `held() <= mem_ceiling`.
   - `poll()`: `active` and no unshielded flag set.

   "No unshielded flag set" is true at once when `shielded >= flags`, which is always the case on `main`'s thread. Otherwise each flag of `State.cancel[shielded..]` is loaded with `SeqCst`, as today, through a shared borrow of the state, which allocates nothing.

   When `Hot` is inactive, `enter`, `budget` and `poll` proceed, and `poll` and `budget` return 0, as they do today when the thread has no state. When any condition fails on an active `Hot`, the existing slow path runs, unchanged: it borrows the state, evaluates every check again with the same position and `held`, and builds the same message at the same location through the same `stop_or_abort` and `abort_run`. The fast path never decides an abort. It only skips the slow path when that path would let the call proceed.

   No borrow of the state runs compiled code: `invoke` and the tasks' closures run outside every borrow. So the fast path is never reached while the state is borrowed, where today's `enter` would panic. A debug build asserts it on the fast path, so the tests, which link the debug runtime, would catch a change that broke it.

3. **One place installs and removes the state.** A single pair of functions, `install(state)` and `uninstall()`, sets or clears both `STATE` and `Hot`, together. Every point that sets or takes the state goes through them: the start of `main`, its end, a task's start (`enter_task`) and end (`leave_task`), and the take before an abort (`stop_or_abort`). `uninstall` clears `active` before it takes the state, so no check reads a `Hot` whose state is gone: a stale `Hot` could matter only while active, and when the thread has no state the slow path lets the call proceed anyway. In a task, an abort sets `stopped` and does not take the state, so `Hot` stays active, as the state does today. `operation_begin` and `operation_end`, which move `shielded`, write `Hot.shielded` in the same call. No other code writes a field that `Hot` mirrors.

   `install`, `uninstall`, `operation_begin` and `operation_end` allocate nothing that today's code does not. This matters because `held()` counts every byte the process holds: a byte the mechanism allocated would move the point where the memory limit fires. A test checks that `held()` is the same before and after an `operation_begin`/`operation_end` pair and an `install`/`uninstall` pair.

4. **Why no cached value can be stale.** `Hot` caches only values that change at the points of rule 3, and reads live everything else:
   - **Allocation and release** change `held()`. It is the allocator's count, read on every check and never cached, so allocations by any thread count as they do today.
   - **A task starting or ending** installs or removes a state, and so rewrites `Hot` (rule 3). A task's limits come from its template, as today.
   - **Cancellation.** `Hot` holds where the unshielded flags start and how many flags there are, never whether one is set. A flag set by another thread at any time is seen by the next check, since every check with unshielded flags loads each of them. `cancel` is written only when a state is created (empty for `main`; the template's flags and the task's own for a task), and flags are never removed. `shielded` is written only at creation and in `operation_begin` and `operation_end`, which write `Hot.shielded` in the same call, with no compiled code in between. A flag shielded by an operation in progress is outside `cancel[shielded..]` until `operation_end`, as today. So a cancellation that comes during an operation takes effect at the next call, operation or iteration after it, unchanged.
   - **A change of the limits.** `max_depth`, `stack_base`, `stack_budget`, `baseline` and `max_memory` are written only when a state is created, at the start of `main` and of a task, and never after. They reach `Hot` through `install`.
   - **The depth** is not cached: `Hot.depth` is the only copy. `State::for_tasks`, which gives a block's tasks their starting depth, reads it from `Hot`.

5. **The memory comparison is the same predicate.** With `budget = max_memory ×_sat 2^20` and `ceiling = baseline +_sat budget`, `held -_sat baseline > budget` holds exactly when `held > ceiling`:
   - when `held <= baseline`: the left side is `0 > budget`, false; and `held <= baseline <= ceiling`, so the right side is false;
   - when `held > baseline` and `baseline + budget` does not overflow: both sides are `held - baseline > budget`;
   - when `baseline + budget` overflows, `ceiling` is `usize::MAX`, so the right side is false; and `held - baseline <= usize::MAX - baseline < budget`, so the left side is false;
   - when the product saturates, `budget` is `usize::MAX` and both sides are false.

   A unit test checks the two forms agree on these edge values and on a grid around them.

6. **Complexity.** The fast path of `enter`, `budget` and `poll` is O(1) on `main`'s thread, which has no flag, and O(k) in a task k blocks deep, one flag load per enclosing task behind one shared borrow. The slow path is as today. `leave` is O(1). Nothing allocates. The gain is mostly on `main`'s thread; in a task, the borrow stays and only the budget arithmetic is saved. The PR states the measured per-call cost against `main`.

7. **The stack check's exact byte.** The stack position is the address of a local in `enter`'s frame, today and after this change. Splitting `enter` into a fast and a slow path changes the size of that frame, so the position can move by some bytes. Where the stack budget, not `--max-depth`, binds, as with large native frames, the depth at which U6003 fires can move by at most the shift divided by the size of one frame, rounded up: a few calls at most. That is the case today across any rebuild of the runtime that changes `enter`'s frame: the stack limit is a safety margin, exact only to the runtime's frame layout, while `--max-depth` is exact. This decision keeps both paths on one position read once, so they agree with each other, and does not claim more.

8. **Tests.** Each check still fires at its exact limit, in both directions, natively and, where it applies, in a task:
   - depth: under `--max-depth N`, a recursion to depth N - 1 runs and one to depth N aborts with U6003, with the same message and location as before;
   - memory: the equivalence of rule 5 as a unit test; and a native run just under and just over a budget, at a call (`enter`) and at a loop iteration (`budget`);
   - stack: both paths use the one position `enter` reads, so they agree; a native recursion whose frames make the stack budget bind aborts with U6003 at a call, as today (rule 7);
   - allocation: `held()` is unchanged by `install`/`uninstall` and by `operation_begin`/`operation_end` (rule 3);
   - cancellation: a task looping on the fast path stops within one iteration once another thread sets its flag; a task cancelled during an operation stops at its first call or iteration after `operation_end`;
   - scaling: the per-call cost at 10^5, 10^6 and 10^7 calls, and at nesting depths 10 and 1,000, stays within a fixed ratio.

## Consequences

- On `main`'s thread, the common call costs one thread-local access, a few comparisons and the allocator's count, instead of a `RefCell` borrow, the flag loop and the arithmetic of the budget. In a task, the flags are still loaded behind a shared borrow.
- `Hot` mirrors part of `State`. Rule 3 keeps them in step by construction: no code outside `install`, `uninstall`, `operation_begin` and `operation_end` writes the mirrored fields, and the depth has one copy.
- The slow path is unchanged, so every diagnostic, location, exit status and trace is the same, and the mechanism allocates nothing, so the memory limit fires at the same byte. The stack limit's exact byte is bounded by rule 7.
- The interpreter is not changed: it holds its state in its own frames, without a thread-local per call, so this design does not apply to it as it stands.
- If the measured gain is small, under about 5% on the benchmark of #598, the code is not merged and this record stays, with the measurement.

## Alternatives considered

- **Removing, sampling or batching checks**, such as checking the budget every n-th call: rejected. It changes where a limit fires, and soundness is never traded for speed.
- **Caching whether a cancellation flag is set**: rejected. Another thread sets a flag at any time, so a cached value goes stale between computing it and using it. Only where the unshielded flags start and their count are cached; the flags are loaded on every check.
- **Inlining the checks into generated code**, the limits passed as globals: deferred. It would save the call into the runtime as well, but it moves the checks' logic into the code generator, where each change would need a second implementation. The runtime fast path is measured first.
- **A shared slice of the unshielded flags in `Hot`**, rebuilt when `shielded` moves: rejected. Building it allocates at every operation, and a `Hot` that holds an `Arc` has a destructor whose registration can allocate. Either moves the point where the memory limit fires, since the limit counts every byte the process holds.
- **A grep-based test that no other code writes the mirrored fields**: not chosen. A single `install`/`uninstall` pair keeps the writes in one place by construction, which a reader and the compiler can check.

## Amendment (2026-10-18, ADR 0116)

Each check point (`enter`, `budget`, `poll`, and a loop iteration) also performs one relaxed atomic load of its thread's attention word (ADR 0116 rule 18), and compares it with a copy kept in `Hot`. When they differ, the slow path runs, and finds the stop request, the expired deadline, the time slice or the cancellation that changed it. Its cost is measured on the performance gate programs, and under a server load, before the implementation merges. The other conditions of rule 2 are unchanged.

## Amendment (2026-10-19): how the attention word's cost is measured

The amendment of 2026-10-18 measures the attention word's cost "on the performance gate programs, and under a server load". For the merge of ADR 0116's slice S6, the measurement uses three microbenchmarks in the style of #598 (10^7 calls in a loop; 3·10^7 loop iterations; a `together for` of 1,000 tasks of 10^4 calls each, as the server load), built in release mode from `main` and from the slice, with a byte-identical copy of `main`'s executables as a control for the noise, timed in 15 interleaved rounds in a quiet window. A program passes when its median slowdown is at most 2% or the noise the control measures, whichever is larger. The results, with the raw times, are recorded in the slice's pull request. The Gate 2 performance set cannot stand in: its preregistration (una-bench `docs/gate2-perf-plan.md` §3.3) forbids timing any Una version of it before its freeze, and that rule outranks this record's wording. These microbenchmarks stand in until the frozen set measures the same cost at its first gate run (#1074).

## Amendment (2026-12-25): the fast path in generated code (#3520)

- Status: Accepted (2027-01-01) by the Owner, decision 249. The accepted text above does not change; where they differ, this amendment governs. ADRs 0058, 0061, 0106 and 0107 have dated notes of the same day.
- No check is removed, weakened, sampled, batched or moved. The interpreter does not change.

**1. What generated code may do.** At a call, after it, and at a loop iteration, generated code MAY test the fast path itself. When every test passes, it goes on without calling the runtime. When any test fails, it calls `una_rt_enter`, `una_rt_leave` or `una_rt_budget`, with the same site as today. It has changed nothing before that call, so the runtime evaluates every condition from the start and is the only one to decide an abort, a stop or a turn's end. `una_rt_poll`, the `_raised` entry points and the checks inside runtime functions stay calls.

**2. The tests.** All values come from the thread's `Hot` record, except the two shared words and the stack position. Every comparison is unsigned, on 64-bit words.
   - **Open:** `open` is set. It is set exactly when the record is active, the thread has an attention word, and the clock is not virtual. So under virtual time every check point goes to the runtime, which counts it.
   - **Attention:** the thread's attention word equals `seen`.
   - **Depth** (`enter`): `depth < max_depth`.
   - **Stack** (`enter`): `sp <= stack_base`, and then `stack_base - sp <= stack_charged`, where `sp` is the stack position of item 3. The first comparison keeps the subtraction from wrapping: a task's base is read in a frame that has ended when its code runs, so `sp` can lie above it. A backend keeps this order or an equivalent that cannot wrap.
   - **Memory:** `CHARGED <= mem_ceiling` (item 4).
   - **Cancellation:** `shielded >= flags`. Code with an unshielded flag goes to the runtime, which loads each flag as today. No flag's value is cached.

   When all pass, `enter` writes `depth + 1`. `leave` tests `open` and `depth > 0`, and writes `depth - 1`.

**3. One stack position.**
   - Generated code reads its stack pointer once at the check point, tests that value, and passes the same value to `una_rt_enter` and `una_rt_enter_raised`, which gain it as an argument. The runtime uses it on both of its paths, in place of a reading in its own frame. A runtime function that enters a call itself passes its own stack pointer. So the inline test and the runtime judge one number, whatever the size of the runtime's frames in any build, and no margin between them is needed.
   - The measured position moves up by the runtime's frames, which it no longer includes, so the stack budget can bind a few calls later. A compiled frame may grow by the record's address, so it can also bind earlier. Rule 7 accepts a shift of a few calls for the runtime's frame. A larger compiled frame lowers the depth in proportion to its size, as ADR 0108 states for its own case; this amendment accepts both. The runtime's frames fall in the reserve that the stack budget leaves free. `--max-depth` stays exact.
   - In a debug build the runtime counts a fault, as for a wrong handle, when the position it receives is below its own stack pointer.
   - Rule 2 says that both paths use one reading of `held()`. That holds inside the runtime. After a failed inline test the runtime reads the memory again, so memory that another thread released in between counts as released, as if the check had come a moment later. The point is not exact today either (ADR 0061 rule 5).

**4. The word for the memory in use.** `CHARGED` is one process-wide atomic word: the bytes held from the allocator, plus the stack that tasks are charged for (ADR 0061, amendment of 2026-10-18).
   - **Owner.** The runtime owns it. Only its allocator wrapper, the two functions that raise and release the stack charge, and the cross-check write it. Generated code never does.
   - **Order.** The wrapper forwards all four methods (`alloc`, `alloc_zeroed`, `dealloc`, `realloc`) to the same method of `cap`. It counts the layout's size, as `cap` does. It adds before the inner call and takes the same amount back when that returns null; it subtracts after a release. A `realloc` that grows adds the difference before, and one that shrinks subtracts it after, only when it succeeded. The wrapper allocates nothing, cannot panic, and its arithmetic wraps. The stack charge is added to `CHARGED` before the runtime's own stack count, and subtracted after it. `Relaxed` is enough for every access: a thread always sees its own writes, and a task's end already orders its writes before its join.
   - **Within a task** it can't be stale: the task's own allocations write it before they return, on the thread that reads it at the next check.
   - **Across tasks** there is one word and no copy. Each check loads it anew, atomically, so allocations of other threads count as they do today: at the first check that sees them. A task's switch has nothing to save or restore, because only `mem_ceiling` belongs to the task, and it moves with `Hot`.
   - **The runtime's own checks** keep reading `held()` and the stack charge, on both of their paths. `cap` keeps the hard ceiling of ADR 0061 rule 3. In a debug build, which credits its quarantine, the word can be higher than what the runtime charges; the runtime is then called and decides.
   - **Cross-check.** The runtime compares `CHARGED` with the exact figure, `held()` plus its own stack count. It does so whenever it evaluates the memory condition itself, at each step of the stack charge, and in the wrapper, at the end of the call with which a thread has allocated and released SHARE bytes in all since its last comparison, that call included. STEP is a sixteenth of the budget, at most 1 MiB. SHARE is STEP divided by the number of threads that the run may use, fixed when it starts, so that all threads together leave at most one STEP uncompared. The wrapper never waits: during a change of the limit it leaves the comparison to the next call. When `CHARGED` is more than STEP below the exact figure, the runtime adds 2^63 to it, once in a run, claimed by one atomic exchange. From then on no inline memory test passes, and the runtime decides every check exactly, as today. Before it does so, it reads both figures again, and acts only when both comparisons say the same. Threads that allocate during a comparison can cause this without an error; it then costs time and changes no result.

**5. The layout, and who writes it.** `Hot` becomes one `#[repr(C)]` record in which every field is a 64-bit word. Its offsets are constants of one module that both the runtime and the code generator use. The runtime asserts at build time its size and each offset against them.
   - It gains `open`, the address of the thread's attention word, and the address of `CHARGED`. The two addresses are never null: in an inactive record they name static words of the runtime.
   - Every field but `depth` is written by the runtime only, on the thread that owns the record, at the points of rule 3 and its amendments. `open` is computed by one function of the runtime, called after every write of `active`, `word` or `virtual_clock`, the exchange of a task's slots included.
   - Generated code writes `depth` and nothing else.
   - Generated code gets the record's address from the entry point `una_rt_hot`, at most once per activation of a function. The address stays valid across every call, because the record is a thread-local without a destructor, and a task never changes its thread (ADR 0117 rule 2). The symbol's name carries a version of the layout and of the arguments of the check entry points, and changes with either, so that a runtime of another version does not link.

**6. Loads.** `open` is tested first, and no load through an address held in `Hot` is made before that test has passed, not even speculatively. After it, a backend may order the tests as it likes, but for the order inside the stack test. The two shared words are read with an atomic load at each check point, never merged with another and never moved. Loads of `Hot` carry no flag that says they are invariant, and none is reused across any call, direct, indirect or into the runtime; `leave` loads `depth` again.

**7. One definition.** One function of the code generator emits the tests, for every place that uses them, from the record's address and the stack position. A test compiles the emitted tests themselves, with every backend and for every target it can run, into a function that takes a record and a stack position made by the test. It runs them over the edge values of each condition, 0, the limit less one, the limit, the limit plus one, 2^63 and 2^64 - 1 among them, and positions above the base. Whenever the emitted code says "go on", the runtime's fast path on the same record must say so too, and only `depth` may have changed in the record. For each condition, a build of the test with that condition removed must fail.

**8. Alternatives.** "**Inlining the checks into generated code**, the limits passed as globals: deferred" is no longer deferred. Its reason, "each change would need a second implementation", is answered by items 1 and 7: the second implementation can only answer "go on", and a test holds the code it emits to the first. The limits stay in `Hot`; none becomes a global. The rejections of "Removing, sampling or batching checks" and of "Caching whether a cancellation flag is set" stand.

**9. Complexity.** An inline check is O(1) time and space. With unshielded flags, the check costs the tests and then rule 6's O(k). Each allocation, growth or release adds one atomic addition, and also one addition and one comparison on a word of its thread, all O(1). The exact reading of the cross-check comes at most once per SHARE bytes allocated or released by a thread, and at most once per call of the wrapper, besides the points where the runtime reads the figure today. Space: one word per process, four words per thread, and O(1) code per check point.

**10. Tests and measurement.**
   - The tests of rule 8 run on the inline path and with it closed, on `main`'s thread and in a task, with the same output, failure, trace and exit status.
   - New ones: the stack budget at its edge; a cancellation, a stop request and a turn's end that arrive inside a loop with no runtime call; allocations by another thread that take the run over its budget; each method of the wrapper, refused and granted; and, once all threads are idle, `CHARGED` equal to `held()` plus the stack charge.
   - **The cross-check:** two test builds, one whose count leaves out a share of the allocated bytes and one that counts a share of the releases twice, still end with U6003 and its trace, before the hard ceiling. They run where nothing can be cancelled, since elsewhere the runtime decides every check and the test would pass without a cross-check.
   - A test on the emitted code finds both atomic loads inside the loop, and no load through an address of `Hot` that the test of `open` does not dominate.
   - The pull request measures the three microbenchmarks of the amendment of 2026-10-19 and two kernels that mostly allocate, one on `main`'s thread and one in tasks on at least four workers, under its rule: a median slowdown of at most 2% or the noise. It does not merge if either allocation kernel fails that, or if neither the calls nor the loop get faster. It also states the frame size of a small recursive function before and after.
