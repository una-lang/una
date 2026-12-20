# 0148. A per-function cost report for programs

- Status: Accepted (2026-12-20) by the Owner, decision 141. The dated amendments of ADR 0124 and ADR 0107 that it needs were signed by the Owner on 2026-12-20, decision 146.
- Date: 2026-12-20
- Deciders: the Owner.
- Resolves: una#3107.
- Target: no edition. This is toolchain only; no program, output, failure or trace of a run without the report changes.
- Release: R0.6.0 (Owner decision 90 item 6, which moves performance cards into R0.6.x).
- Choices made at acceptance (decision 141):
  - **Labeled data** (§7.4): `--cost-report` is refused for a package with any label above `public`, unless the operator gives `--allow-labeled-costs`; the report then says `"labeled_data": true`.
  - **The native runtime** (§8.1): design N1, one run-wide allocation counter in every build, by the dated amendment of ADR 0107 §9. Design N2 is the fallback: N2 replaces N1 if N1's off cost shows above noise on the una-bench frozen set (§8.3).
- Related:
  - ADR 0076 (versioning of the Agent ABI).
  - ADR 0109 (the word `profile`).
  - ADR 0107 §9 (the runtime's counters).
  - ADR 0117, implementation plan step 7, which is the cost clock (0117:574-576).
  - ADR 0124: Question 7 (`--debuggable`, 0124:115-125), rule 28 (what is recorded, 0124:318) and rule 29 (determinism, 0124:319).
  - una#1982 (operation counters of a debug build) and una#3144 (`--timings`).
- Amends:
  - Dated amendments of ADR 0124 rule 29 and, under design N1, of ADR 0107 §9, signed by Owner decision 146 and landed with this ADR.
  - `spec/13 §5`: `una run --cost-report <file>` and `--allow-labeled-costs`, and a new command, `una costs <file>`.
  - `spec/13`: a new section for the schema `una.costs/1`.
  - `spec/13 §6` `out_of_model` (spec/13:430): one new entry, worded as in `spec/07 §1`.
  - `spec/07 §1` (spec/07:13): the new out-of-model entry, "per-function counts and times in an operator-requested cost report".
  - `spec/16 §2`: the build flag `--instrument-costs`, and in rule 5 (spec/16:19-25) the `instrument_costs` key of `una.build/1`.
  - `spec/16 §3`: the executable's `--cost-report <file>` and `--allow-labeled-costs`, next to `--trace` (rule 4, spec/16:53).
  - `spec/16 §6` rule 5 (spec/16:96), determinism: `--instrument-costs` becomes a build input.
  - The spec changes land with the implementation (Consequences).
- Line cites: `spec/NN:N` is line N of that chapter of `docs/spec/`; `0124:N` is line N of ADR 0124, and so for other ADRs by number. `machine.rs`, `value.rs` and `clock.rs` are in `crates/una-interp/src/`; `values.rs` and `runtime.rs` in `crates/una-rt/src/`; `args.rs`, `build.rs` and `main.rs` in `crates/una-cli/src/`. Every cite is a line of `main` at commit 25d603b42, where this record was drafted, unless it names another commit.

## Context

#3107 asks for this:
- A CLI option prints time, call counts and allocations per function, in JSON (Agent ABI) and as text.
- Its name does not collide with `profile` (ADR 0109).
- Measurement only: it changes no semantics.
- A documented schema, versioned like the other outputs (ADR 0076).
- Overhead is stated, and the report is off by default.

What exists today:

1. **The native runtime counters are run totals, and only a debug build prints them.**
   - ADR 0107 §9 governs four counters: `faults`, `live`, `copies` and `fallbacks` (0107:26, :155-157).
   - Later work added others:
     - `snapshot_words` (#3087, ADR 0132 rule 17). It is "counted in every build as `copies` is", and "nothing prints it" (`values.rs:385-388`).
     - `peak_live` and `release_need` (#1506). These are debug-build values (`values.rs:399-407`).
   - At the end of a run, only a debug build reads `faults`, `live`, `copies`, `fallbacks` and `block_checks` (`runtime.rs:2808-2820`).
   - Only a debug build prints the copies note. The comment is at `runtime.rs:2864-2867` and says it "changes neither output nor exit status". The note itself is at :2868-2873.
   - `una-rt` has no per-function counter, no call count per function and no timer.
2. **una#1982 gives run totals in debug builds.** It landed on `main` in commit fc75de742.
   - A debug build counts the objects `alloc` makes, the references retained and released, and the runtime calls of each entry point, in process-wide atomics (`values.rs:750-762` and :502 at commit 4c1b78e0c).
   - A debug build run with `UNA_DEBUG_COUNTERS` set prints them at the end of the run (`runtime.rs:2883-2897` at 4c1b78e0c). A release build compiles none of it.
   - Its purpose is deterministic performance tests per kernel (ADR 0132 rule 17). It does not say which function the work belongs to, which is the purpose of #3107.
3. **The interpreter.**
   - `fn call` (`machine.rs:3688`) returns early for the prelude and collections shortcuts (:3695-3732).
   - It then looks up a declared function by its qualified key (:3737), or a predicate (:3740-3742).
   - Closures run through `fn apply` (:3827). `struct Closure` has no name and no site, only `params`, `body`, `env`, `caps` and `exact` (`value.rs:436-447`). A lambda is built at `machine.rs:3647`.
   - `fn enter(&mut self, span)` (:1502) and `fn leave` (:1921) bracket each call.
     - They also wrap handler operation bodies (:4040, :4057).
     - `enter` counts a check point first (:1503-1505).
     - Next, it can abort on depth or memory (:1518-1525). Only then does it raise the depth (:1526).
   - There is no single allocation point. Heap values are `Rc` variants of `Value` (`value.rs:28-62`).
   - The real clock is `std::time::Instant` (`clock.rs:32`, :184).
   - The process allocator counts held bytes, with a ceiling of `usize::MAX` (`main.rs:11-14`). The run's budget is a probe of those bytes, and "The machine never touches the allocator" (`machine.rs:945-947`).
4. **Native executables.**
   - Every executable links the one runtime built into `una` (spec/16:30, §2 rule 8; spec/16:92, §6 rule 1). That runtime is in the Trusted zone (spec/16:80).
   - Under the hardened runtime, "no debugger or profiler may attach" unless the build uses `--debuggable` (spec/16:32).
   - Determinism is `spec/16 §6` rule 5 (spec/16:96), which is the same as ADR 0124 rule 29 (0124:319). The executable is a function of the inputs' bytes, the version of `una`, the output name and `--debuggable`.
   - An executable has "no `--json` output" (spec/16:42), and its parser rejects `--json` (`runtime.rs:3915`).
   - The backend is Cranelift (spec/16:7). It never elides a check (`build.rs:258-259`).
   - `una build` takes `--out`, `--debuggable`, `--solver-wallclock` and `--solver-memory` (`args.rs:278-298`), and `--timings` since commit 9b86dc44a (#3144). It has no `--release` flag.
5. **Precedents for output.**
   - `--trace <file>` writes a JSON array to a file, on `una run` and on executables. "A file that cannot be made is a usage error, exit code 2, before `main` starts" (spec/27:215; spec/16:53).
   - With `--json`, every command prints one document, `schema` first (spec/13:349).
   - `una.build/1` is documented in `spec/16 §2` rule 5 (spec/16:19-25). In code it is `build.rs:22-23` and :45.
   - Text the toolchain did not write is escaped (#2603, spec/13:306).
6. **Names already taken.**
   - `profile` is the package key, `"app"` or `"systems"` (0109:35). It stays reserved (0109:39).
   - `--cost-clock` names the cost clock (spec/27:237; `args.rs:247-251`).
   - `--timings` names the compiler's phase timings of `una check` and `una build` (#3144, `spec/13 §5`, commit 9b86dc44a).
7. **Information flow.**
   - Theorem T6 is noninterference within the model (spec/07:9, `spec/10 §6`).
   - Timing, and resource consumption and allocation, are outside the model (spec/07:13; spec/13:430). Call counts are neither of these.
   - The project already treats counts of check points as a channel. Labeled data above `internal` that decide a call's check point is U4002 in packages with started tasks (spec/27:227-228).
   - The checker computes timing labels and reports them in `information.timing` (spec/13:413; spec/26:247-252).

## Decision

F is the number of functions, C the calls run, A the allocations, D the stack depth, W the worker threads and T the tasks.

The report is made by instrumentation at entry, exit and allocation (Alternatives considered, option A).

### 1. Names

- **`--cost-report <file>`** is a run flag on `una run` and on executables. It is two words, so it stays apart from `--cost-clock`. It does not use `profile` (ADR 0109) or `--timings` (#3144).
- **`una build --instrument-costs`** builds an instrumented executable. It takes no file. One flag name does not carry two meanings.
- **`--allow-labeled-costs`** is the opt-in of §7.
- **`una costs <file>`** prints the text form of a report.
- **Schema:** `una.costs/1`.

### 2. Where it applies

1. **`una run --cost-report <file>`** (interpreter).
2. **`una build --instrument-costs`** writes an instrumented executable. Running it with `--cost-report <file>` writes the report.
3. **`--cost-report` on an executable that is not instrumented** is a usage error, exit code 2, before `main` starts.
4. **An instrumented executable without `--cost-report`** is a usage error, exit code 2, before `main` starts. So an instrumented build cannot run as a production executable by mistake.
5. **`--release`.** `una build` has no `--release` today (`args.rs:278-298`). When it lands, it refuses `--instrument-costs`, as ADR 0124 Question 7 has it refuse `--debuggable` (0124:116, :124).
6. **Determinism** (`spec/16 §6` rule 5, ADR 0124 rule 29): the executable is a function of the inputs' bytes, the version of `una`, the output name, `--debuggable` and `--instrument-costs`.
7. **`una test`** does not take the flag in version 1. It can be added later without a schema bump.

### 3. Off by default; measurement only

1. **Off by default.** Without the flag, `una run` runs as today. A plain `una build` compiles no per-function instrumentation (§8 states what the runtime pays).
2. **The program cannot see the report.**
   - No capability, API or value exposes the counters or the report.
   - The virtual clock and the cost clock do not move because of the measurement.
   - Under `--virtual-time`, the schedule of tasks does not change. Switches follow counts of check points (spec/27:218, :224), and the measurement adds none.
   - Under the real clock, a native task's turn ends after 10 ms of monotonic time (spec/27:226). Clock reads change how many check points fit in a turn. So the schedule, and the order of effects across tasks, may differ. That order is already outside the model (spec/07:13).
3. **Same output.** Under `--virtual-time`, when the report is written and the run does not run short of stack before `--max-depth` (item 6), the report changes none of these:
   - stdout and stderr;
   - files the program writes;
   - the `una.run/1` document;
   - the trace file;
   - the exit status.

   Under the real clock, the same holds for each task's own output, as `spec/16 §5` compares runs with tasks (spec/16:86).
4. **The report file.**
   - It is checked before `main` starts. Each of these is a usage error, exit code 2:
     - the path cannot be made;
     - it is the `--trace` path;
     - it lies inside a prefix of a `files:` grant of the run, read or write. Otherwise the program could change the report, or read it back, and an out-of-model count would become a data flow.
   - At the end, the report is written to a new temporary file in the same directory. The file is created with mode 0600, without following symlinks, and is then renamed to the path. The named path never holds a partial report.
   - A failure to write the report at the end exits with code 2, with one line on stderr. This matches "A failure to write output exits with code 2" (spec/13:306; spec/16:40). Item 3 does not cover that run.
   - When the checks reject the package, nothing runs and no report is written. `una.run/1` says `rejected`.
5. **Which stops write the report.** A report is written for:
   - `main` returning: `status` is `ok`;
   - U6001, a failure of `main`: `failed`;
   - U6003 at the depth or memory limit, and U6007 at a host stop (`spec/26 §6`): `aborted`, with counts up to the stop.

   No report is written in these cases, as no trace file is written for the first one (spec/16:52):
   - the end of a process by a retain past its limit;
   - U8001;
   - uncatchable termination, such as a signal whose default action ends the process (spec/16:50; spec/07:13).

   Writing never allocates from the run's budget, because its buffers are reserved before `main`. It never runs in a signal handler.
6. **Memory and stack.**
   - The measurement holds O(W·F) words before `main`, and O(D) per task as stacks grow (§9).
   - In both engines, those bytes are left out of `--max-memory`, so the program's budget does not change.
     - In the interpreter, the probe of `machine.rs:945-947` subtracts them.
     - In native code, the budget is raised by exactly those bytes when they change.
   - **Known residual.** Instrumented frames are larger. A run can therefore run short of stack before `--max-depth` at a smaller depth than without the report. It is U6003 either way (spec/16:52), and stack exhaustion is outside the model (spec/07:13). The implementation PR states the bytes added per frame.

### 4. What is counted

1. **Entries.** Both engines MUST give the same set of entries. These get one:
   - each declared function, by qualified name `module.function`, with `kind: "function"`;
   - each lambda, by its enclosing function's name and its `site`, with `kind: "lambda"`;
   - each handler operation, as `module.handler.op`, with `kind: "operation"` (`machine.rs:4040`, :4057);
   - each predicate run through `fn call`, with `kind: "predicate"` (`machine.rs:3740-3742`);
   - each standard function written in Una, by its `std.*` name.

   Generic functions get one entry per declaration, not per instantiation.
2. **Built-ins are not entries.** These are operations the engine implements itself, such as the prelude and collections shortcuts of `fn call` (`machine.rs:3695-3732`) and the runtime calls of native code. Their calls, allocations and time count toward the caller.
3. **`calls`** counts entries. A call counts once its depth and memory checks pass (`machine.rs:1518-1526`). A call refused there is not counted. A call that returns a failure is counted.
4. **`allocations`** counts heap objects made while the function is innermost on the stack.
   - **Native:** each object the runtime allocates at `values::alloc`, the event #1982 counts.
   - **Interpreter:** each new `Rc` of these `Value` variants: `Text`, `Data`, `List`, `Closure`, `Hashed`, `Tuple`, `Map`, `Seq`, `Set`, `HashMap`, `HashSet` and `Priority` (`value.rs:28-62`). Cloning an `Rc` and the digits of a `BigInt` are not counted. The PR adds one constructor per counted variant, where the count is taken.
   - The two definitions differ. Allocations compare only within one engine and one `una` version.
5. **Time.**
   - `self_ns` is time in the function minus time in its callees.
   - `total_ns` is inclusive time. It counts only the outermost activation of the function on a task's stack, so recursion does not count twice.
   - Both use the host's monotonic clock, never the virtual clock.
   - A task's open frames stop their time when the task gives up its turn, and start it again when the task resumes. Switches happen after 1024 check points in the interpreter (`machine.rs:1503-1505`) and on the scheduler in native code (`runtime.rs:2824-2838`).
6. **Tasks.** The counts of all tasks add up into one entry per function. Time is summed over tasks too. With tasks running in parallel, total time can therefore exceed the run's wall time. `una costs` says so.

### 5. Deterministic and non-deterministic fields kept apart

- **`counts` holds `calls` and `allocations`.** They are deterministic when the run is: the same program bytes, inputs, grants, `una` version and engine, under `--virtual-time` when the program uses the clock or tasks. Tests pin them exactly.
- **`timing` holds every time value.** It is never pinned. Tests may check its shape, and that each value is a non-negative integer.

### 6. Schema `una.costs/1`

The report file is always this JSON document, in both engines, with or without `--json`. Executables have no `--json` (spec/16:42).

The version lives in the `schema` string, as for every Agent ABI shape (0076:11). Keys print in this order (0076:39):

```json
{
  "schema": "una.costs/1",
  "engine": "interpreter",
  "una_version": "...",
  "status": "ok",
  "labeled_data": false,
  "counts": {
    "functions": [
      { "function": "m.f", "kind": "function", "site": { "file": "src/m.una", "start": { "line": 3, "col": 1 } },
        "calls": 0, "allocations": 0 }
    ],
    "totals": { "calls": 0, "allocations": 0 }
  },
  "timing": {
    "clock": "monotonic",
    "unit": "ns",
    "run_ns": 0,
    "functions": [ { "function": "m.f", "site": { "file": "src/m.una", "start": { "line": 3, "col": 1 } }, "self_ns": 0, "total_ns": 0 } ]
  }
}
```

1. **Closed sets** (0076:45). No field is open.
   - `engine` is `interpreter` or `native`.
   - `status` is `ok`, `failed` or `aborted`, with the meanings of `una.run/1` (spec/13:316).
   - `kind` is `function`, `lambda`, `operation` or `predicate`.
   - `clock` is `monotonic`.
2. **Order.** `functions` is sorted by qualified name, then by site, in both sections. The order does not depend on the time values.
3. **`site`** has the shape used in `spec/13 §6`, for example at spec/13:387. `file` is relative to the package root, so no user path leaks and golden files stay stable.
4. **Numbers.** Counters are 64-bit unsigned and saturate. A reader that stores numbers as doubles loses precision past 2^53. The docs say so.
5. **`labeled_data`** is defined in §7.
6. **Text form.** `una costs <file>` prints:
   - a header line with the engine, version, status and `labeled_data`;
   - a table of calls and allocations, sorted by qualified name;
   - a table of self and total time, sorted by self time descending, with the line "time varies between runs; counts do not".

   Names and file names follow the escaping of `spec/13 §5` (#2603, spec/13:306). With `--json`, `una costs` prints the document after checking its schema.
7. **Later keys.** A key added later, such as `allocated_bytes` or the retains and releases of #1982, does not bump the version (0076:39).

### 7. Security and information flow

1. **The report holds no data values.** It holds only:
   - function names and sites from the source;
   - counts and durations;
   - the engine, version, status and `labeled_data`.

   It never holds an argument, a result, a field, a failure payload, program output or a key. `una.run/1` keeps only `public` failure fields (spec/13:316). The report holds none at all.
2. **Counts and times can reveal labeled data.** A call count inside a loop over a `secret` list reveals the list's length.
   - Timing and allocation are already outside the model (spec/07:13). Call counts are not on that list.
   - This ADR adds the entry "per-function counts and times in an operator-requested cost report" to `spec/07 §1` and to `spec/13 §6` `out_of_model`, in the same place in both lists.
   - The program cannot read the report (§3.2, §3.4). So T6 (spec/07:9) is unchanged within the model. The model itself gains one documented channel.
3. **The risk is precision.** The counts are exact and repeatable. A report copied off the machine, into CI logs, an issue or an agent's context, is a precise channel.
4. **Default: refuse, unless the operator opts in** (the project's rule: prefer refusing to accepting when the analysis cannot decide). Owner decision 141 chose this option.
   - A package has labeled data when any label above `public` is written in its code or its dependencies, including a `gives` label in a `uses` clause (spec/07:24).
   - For such a package, `--cost-report` is a usage error, exit code 2, unless `--allow-labeled-costs` is also given. On `una run`, the opt-in is given per run. On executables, `una build --instrument-costs` needs it at build time, and each run needs it again.
   - With the opt-in, the report says `"labeled_data": true`. `una costs` prints the warning "Counts and times can reveal labeled data. Treat this report as you would the data."
   - The threshold is above `public`, because the report is meant to leave the machine. It is stricter than the `internal` threshold of spec/27:227, which has a known residual.
   - The marker is per report, not per function. A per-function marker built from header labels would miss calls under a raised program counter, deep labels, labeled answers of operations, and lambdas. `false` would then look safe when it is not.
   - The checker fact this needs is not confirmed. `Header` (`crates/una-check/src/types/mod.rs:456`) holds `result_labels`, the ADR 0067 result summary (:476-478), and does not hold parameter labels. The implementation PR names the fact it uses.
5. **The build record.**
   - `una build --json` records `"instrument_costs": true` in `una.build/1` (`spec/16 §2` rule 5), and `false` otherwise; the key is always present. This is an added key (0076:39). ADR 0124 rule 29 says "`una.build/1` keeps its keys" (0124:319), so the amendment of rule 29 says the key is added.
   - `una report` is not changed. Its `native.debuggable` describes what an executable built *without* `--debuggable` allows (spec/13:428). It is a property of `una`, not a record of one build's flags.
6. **No new authority.** The operator names the file on the command line. The program gets no capability to write it. ADR 0124's hardened runtime is unchanged, and no profiler attaches.

### 8. Overhead

1. **Off, native.** No per-function code is compiled in. What the shipped runtime pays depends on the design of the native runtime:
   - **N1 (chosen, decision 141):** the shipped runtime keeps a run-wide allocation counter in every build, as it keeps `copies`. Every executable pays one increment of it per allocation. `copies` and `snapshot_words` are already counted in every build (`values.rs:385-386`). This needs the dated amendment of ADR 0107 §9.
   - **N2 (the fallback):** a second, instrumented runtime archive built into `una`. Plain executables then pay nothing. This changes `spec/16 §2` rule 8 and §6 rule 1, `native.runtime_sha256` (spec/13:428), the release check and the trusted base.
2. **Off, interpreter.** One predictable branch at `enter`, `leave` and each counted constructor.
3. **Measurement of the off cost.** The PR measures items 1 and 2 on the una-bench frozen set and states the median ratio, with its noise band, against the commit before.
   - If the native cost shows above noise, design N2 replaces N1.
   - If the interpreter cost shows above noise, the machine takes the measurement as a compile-time choice: one build of the loop with it, and one without.
4. **On.** The cost is measured per engine on the same set, as the ratio of wall time with the report on to off. It is stated in `spec/13` and in the PR.
   - Time costs two monotonic clock reads per call, which dominates for small functions, plus one read per task switch.
   - Counts alone cost one array increment per call and a few counter reads around calls.
5. **Instrumented native code.**
   - The counters are emitted per source function when Core IR is lowered. A later backend that inlines, such as the release backend of Owner decision 90 item 5 (#1980), still counts source-level calls.
   - They are side effects, so they can block some optimizations. **An instrumented executable's time is not the release executable's time.** The docs say so, and the bench never times an instrumented build.
   - Instrumentation keeps refinement (`spec/16 §1` rule 4, spec/16:10).
   - An instrumented build never elides checks, so `--virtual-time` works (spec/27:225). Today's backend elides none (`build.rs:258-259`).

### 9. Mechanism and complexity

- **Function ids** are dense, 0 to F-1, assigned in qualified-name order when the code is lowered. Emission then needs no sort for `counts`.
- **Lambdas.** The PR adds the function id to `Closure` (`value.rs:436-447`), set where the lambda is built (`machine.rs:3647`). `enter` takes that id with the span.
- **Native allocations (N1).** Instrumented code reads the run-wide counter at entry, before and after each call, and at exit. It credits each difference to the innermost function. The counter lives in the heap state beside `copies` (`values.rs:384`). Task heaps are added in at the end, as `copies` are (`runtime.rs:2814`).
- **Per call:** O(1) expected:
  - one array increment for `calls`;
  - one shadow-stack push and pop;
  - two clock reads for time;
  - one update of the task's map from function id to active depth, for `total_ns`.
- **Per allocation:** O(1). One increment.
- **Per task switch:** O(1). One clock read.
- **Space:**
  - O(W·F) counters, one array per worker thread. Each worker writes only its own array, with relaxed atomic stores, so there is no contention;
  - O(D) per task, for the shadow stack and the active-depth map;
  - O(F) for names.
- **End of run:** the arrays are merged after every worker has stopped, in O(W·F). On an abort, a worker may still be running. Its array is then read with relaxed atomic loads, so there is no data race in `una-rt`, and the counts may miss events still in flight. Writing JSON is O(F).
- **`una costs`:** sorting the time table is O(F log F).
- No step is worse than linear in the events, apart from that sort.

### 10. Relation to #1982 and #3144

- **#1982.**
  - Its scope is debug builds, run totals on stderr under `UNA_DEBUG_COUNTERS`, and deterministic performance tests per kernel (Context, item 2).
  - #3107 is per function, written to a file under a versioned schema, from instrumented builds.
  - Both count allocations at `values::alloc`. Under N1, #1982 may read the counter of §9.
  - `totals.allocations` is the run-wide counter at the end of the run. On a debug build of `una-rt`, which the tests link (`runtime.rs:2805`), it MUST equal the #1982 allocation total on the same run, and a test checks it. A release `una` has no #1982 total to compare. The sum of the per-function counts can be smaller: it leaves out allocations made while no function is innermost (§4.4).
- **#3144.**
  - Its scope is the compiler's phases under `una check` and `una build`. It does not measure the program.
  - It has a separate flag and schema, `una.timings/1` (`spec/13 §5`).
  - Neither flag implies the other.

### 11. Tests (acceptance)

1. **On and off give the same output.** Under `--virtual-time`, in both engines, with tasks, failures and aborts at `--max-depth` and at `--max-memory`, the tests compare stdout, stderr, files, the trace, `una.run/1` and the exit status.
2. **Counts repeat exactly.** `counts` is the same across two runs, and golden files pin it for a set of programs.
3. **The engines agree on entries and calls.** Under `--virtual-time`, the set of entries and every `calls` value are equal across the interpreter and native code. Allocations are not compared across engines.
4. **Totals match #1982**, on a debug `una-rt` only (§10).
5. **No data leaks.** A program with `secret` arguments and failure payloads runs with `--allow-labeled-costs`. The report holds none of their values, and it says `"labeled_data": true`.
6. **Usage errors**, exit code 2, before `main`:
   - an uninstrumented executable given `--cost-report`;
   - an instrumented executable without `--cost-report`;
   - a path that cannot be made, that equals the `--trace` path, or that lies inside a granted `files:` prefix;
   - a package with labeled data, without `--allow-labeled-costs`.
7. **Stops.** For each case of §3.5, the report is written or not as stated. The named path never holds a partial file.
8. **Schema.** Keys come in order, the closed sets hold, and every time is a non-negative integer. `una costs` escapes control and format characters.
9. **Overhead** is measured and stated as in §8.

## Consequences

- Agents and people can see which function costs time and memory, in both engines, without a debugger.
- Agent ABI: one new schema, `una.costs/1`. `una.run/1` and `una.report/3` do not change. `una.build/1` gains one added key.
- There is one new command, `una costs`, and three new flags.
- Native executables gain one build input. `spec/16 §6` rule 5 and ADR 0124 rule 29 say so.
- Under N1, every executable pays one increment per allocation, which is measured and stated.
- The model gains one documented out-of-model channel. Packages with labeled data are refused unless the operator opts in.
- An instrumented build is slower, and its time is not the release time. It cannot run without `--cost-report`.
- **Amendments.** This record needs the dated amendments of ADR 0124 rule 29 and ADR 0107 §9 (signed by Owner decision 146). If the measurement of §8.3 makes N2 replace N1, N2's changes to the runtime built into `una` and to the trusted base go through their own dated amendment, which the Owner signs.
- **The spec changes land with the implementation, not with this record.** The changes this record lists under "Amends" in `spec/13 §5`, `§6` and the new section for `una.costs/1`, in `spec/07 §1`, and in `spec/16 §2`, `§3` and `§6` rule 5 are made in the same change as the implementation (CLAUDE.md, "Changing the spec"). Until then the spec describes `una` without the report.

## Alternatives considered

F is the number of functions, C the calls run, A the allocations and D the stack depth.

| Option | What it gives | Determinism | Cost per event | Fit |
|---|---|---|---|---|
| **A. Instrumentation at entry, exit and allocation** (chosen) | Exact calls and allocations per function, plus self and total time | Counts are exact and can be pinned. Time is not. | O(1) per call and per allocation. Two clock reads per call for time. | Works in both engines. Native needs a build flag, plus a choice of runtime (§8.1). |
| B. Sampling on a timer signal | Estimated time only | Neither counts nor samples are deterministic | O(1) per sample, O(D) per stack walk | No exact counts, so tests cannot pin it. It needs signal handlers in una-rt. |
| C. External profiler (Instruments, perf) | Native time | No | None in Una | Needs `--debuggable` on macOS (spec/16:32). It sees no interpreter names and is not uniform for agents. |
| D. Extend the #1982 run totals | Totals per run | Yes | O(1) | It does not say *which* function costs, which is the purpose of #3107. |

**Labeled data (§7.4).** Not chosen:
- refuse labeled packages with no opt-in;
- allow them and drop `timing` only;
- allow them without an opt-in. That goes against the rule to prefer refusing when the analysis cannot decide.

**The native runtime (§8.1).** N2, a second instrumented runtime archive, is not the first choice, because it changes the runtime built into `una`, `native.runtime_sha256`, the release check and the trusted base. It stays the fallback of §8.3.

**`native.cost_report` in `una.report/3`, as rule 28 does for `debuggable`.** Not chosen. `debuggable` says whether a build *without* `--debuggable` lets a debugger attach (spec/13:428). It describes `una`, not one build's flags. The build's own record is `una.build/1` (§7.5).

**A per-function `labeled` marker built from timing facts.** Not chosen. One report-level `labeled_data` flag, with refusal by default, covers what a per-function marker would miss (§7.4).
