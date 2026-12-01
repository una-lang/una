# 0132. Complexity of the standard library

- Status: Accepted by the Owner on 2026-12-01, with the four revisions listed in the last section
- Date: 2026-12-01 (proposed 2026-10-31)
- Deciders: the Owner (accepted on 2026-12-01, #1352). The record was never accepted before, so the revisions are made in its text, not as an amendment.
- Resolves: issue #852 (the bounds, the method and the completeness test; the scaling tests are slices of their own)
- Related:
  - ADR 0069 (maps), ADR 0070 (text operations), ADR 0072 (arguments that move into the callee), ADR 0073 (JSON), ADR 0107 (data layout): the bounds they state, copied into the specification by this change, with a pointer to each;
  - ADR 0119 (collections) and ADR 0120 (the numeric foundation), whose bounds `spec/28` and `spec/29` already state;
  - the performance rule of the project: the best average-case complexity is chosen, stated in the ADR, and tested with scaling tests that would fail on a worse behavior;
  - #341 (timing assertions that load cannot fail, `crates/una-cli/tests/common/timing.rs`), #853 (the standard library reference, `docs/std/reference.json`);
  - #1341, #1342 and #1343, the misses that reading the implementations found (rule 15), fixed and closed on 2026-11-01.
- Target: every edition. A bound states what the engines already do or what they MUST do; it changes no output, failure, trace or contract.
- Amends, on acceptance and in this change: `spec/14` (a new §5: the model, and the cost table, one row for each operation of the standard library), `spec/17 §8`, `spec/18 §4` and `§5`, `spec/20 §6`, `spec/21 §2`, `spec/22 §2`, `spec/23 §6` and `spec/29` (§14, §16 and §17). No ADR text is edited.

> **In plain words.**
> - Every public item of the standard library gets a stated cost: how its time and its extra memory grow with the sizes of its inputs, as an upper bound, in both engines.
> - The costs that lived only in ADRs move into the specification, which is where a reader, the reference pages and the tests look.
> - The costs are written in a fixed form, one row per operation, so that a tool can read them, and a test fails when an operation of the standard library has no row or a row names an operation that does not exist.
> - Each bound comes with a scaling test that runs the item at growing sizes in the interpreter and in native code and fails when it grows like a worse bound. Every pull request checks a deterministic counter; a check that measures time runs only in the nightly. The tests are separate slices; this record fixes how they measure.
> - Reading the implementations found three places where an engine missed the natural bound. Each was a card of its own and is fixed; none changed the bounds stated here.

## Context

The standard library reference (#853) publishes an item's cost only where the specification or an accepted ADR states it. Today:

- `spec/22 §2` states the cost of each text function (from ADR 0070), `spec/23 §6` the cost of parsing and writing JSON (from ADR 0073), `spec/21 §5` rule 2 the O(log n) of a map's lookups and updates (from ADR 0069), `spec/28` the cost of every collection of edition `0.4` (from ADR 0119), and `spec/29` §14, §16 rule 13, §17 and §18 rule 13 the cost of the numeric types (from ADR 0120).
- ADR 0072 states that appending through any number of call levels is amortized O(1), and ADR 0107 that a list's index and `set` are O(1), its append amortized O(1), and a copy O(n) when the list is shared. Neither is in the specification.
- Nothing states the cost of the other prelude functions (`abs`, `min`, `max`, `is_digits`, `starts_with`, `trim`, `to_int`, `is_empty`, `contains`, `map`, `filter`, `first_where`, `fold`, `sum`, `sort`, `is_some`, `is_ok`, `or_else`, `empty_map`, `quote_json`, `is_json_number`), of `std.testing` (`fake_hash`, `elapse`), of the built-in methods `keys`, `values`, `entries` and `.len` on a list and a map, of the fixed-width operations and conversions, or of the operations of the host capabilities.

A bound is only useful when its model is stated: what one step is, what a size is, when a bound is amortized or expected, and what the host's own time is. This record states the model once, the bound of each item in it, and the method of the tests that hold the engines to it.

### What the implementations do

Each bound below was checked against both engines, by reading `crates/una-interp/src/machine.rs` (the prelude, the maps, the fixed-width methods, `std.testing`), `crates/una-interp/src/host.rs` (path confinement, HMAC), `crates/una-rt/src/values.rs`, `crates/una-rt/src/generic.rs` and `crates/una-rt/src/host.rs` (the native runtime), `crates/una-codegen/src/lower.rs` (the loops of `map`, `filter`, `first_where` and `fold`) and `crates/una-core` (text, JSON). The interpreter shares a text, a list and a map by reference counting, and copies an arbitrary-precision `Int` when it reads one. The native runtime keeps every value behind a handle, and when this record was proposed it copied a text out of its heap to read it.

Where an engine misses the natural bound, the bound stays the natural one and the miss is a finding (rule 15).

On acceptance (2026-12-01) the findings were read again on `main`. The native runtime now reads a text in place for `starts_with`, `ends_with`, `contains_text`, `==` and the order on texts (`values::with_texts`, #1341). `fake_hash` hashes a domain prefix and the seed's hash encoding of `spec/28 §1` rule 2, in O(d) (`host::fake_hash_preimage`, #1342). `Files` confinement resolves each directory from the one before it (`World::step`), once per component, and confirms the result with one canonicalization of the prefix it reached; only when the two disagree does it fall back to resolving prefix by prefix (`confine_by_prefixes`, #1343). Rule 15 states what remains.

## Decision

### The model

1. **Bounds.** Each bound is an upper bound, in O notation, on the time of one call and on the extra space it allocates, the result included, as functions of the sizes of its arguments. It holds in the interpreter and in native code alike (`spec/16 §5`); constant factors differ between them and are not part of it.
2. **Steps.** One step is a constant amount of work of the engine: an instruction, a reference-count update, an allocation of a bounded size, a check of the memory budget. Checking the budget as a value grows (`spec/11 §7`) adds O(1) per allocation and changes no bound.
3. **Sizes.**
   - n is the length of a list `xs`, or the number of entries of a map `m`;
   - b is the length of a text `t` in UTF-8 bytes, and m the length in bytes of the other text argument, as in `spec/22 §2`;
   - d is the number of 64-bit limbs of an `Int`, 1 for an `Int` that fits a machine word;
   - s(x) is the size of a value x: 1 for a value of a fixed size (`Bool`, `Unit`, a fixed-width integer, `F64`, `F32`, a variant without fields), d for an `Int`, b for a `Text`, and one plus the sizes of its parts for a value with parts; size(xs) is n plus the sizes of the elements of `xs`.
4. **Passing values.** An argument and a result are passed by reference, in O(1), except an `Int`, which an engine MAY copy to read or return, in O(d). Every bound includes that cost; the tables do not repeat it.
5. **Comparisons.** `==` and the order of `spec/03 §1` on two values x and y take O(min(s(x), s(y))) steps: they stop at the first difference, and two texts of different lengths differ at once for `==`. A bound counted in comparisons multiplies by that cost.
6. **Function parameters.** For `map`, `filter`, `first_where`, `fold` and a map's `update`, the bound counts the calls of the function parameter and the steps around them; each call costs what its body costs.
7. **Held once and given up.** An update of a value that no other binding holds, or that the caller gives up at the call, its last use (ADR 0072, `spec/16 §4` rule 7, `spec/17 §7` rule 3), happens in place. Otherwise the engine copies the value first, in O(its length). The tables give both bounds.
8. **Amortized, expected and worst case.** A bound is for the worst case of one call unless it says otherwise:
   - **amortized** bounds hold for the total of any sequence of k calls on one value, divided by k (a growing buffer doubles);
   - **expected** bounds hold on average over the hashing key of the table (`spec/28 §1`), for every input; they apply to `HashMap` and `HashSet` only. The ordered map and set of this record have worst-case bounds.
9. **Host calls.** The operations of the host capabilities are counted in host calls (a request to the operating system or the network) and in the size of what they send and return. The time the host takes for a call (a disk, a server, the scheduler) is outside the model; the bound states how many calls an operation makes and the time and space it spends on its side of them. An operation also records one trace event (`spec/11 §5`), in O(the size of its arguments and outcome). An operation served by a user handler costs what the handler's body costs.

### The bounds

10. **The cost table.** The bound of each operation is its row in the cost table of `spec/14 §5`, which this record adopts: a cost and a space for each function and predicate of the prelude and of `std.testing`, each operation of a host capability, and each built-in method on each of its receiver types. The table holds, among others:
    - the prelude's lists: `is_empty`, `first` and `at` in O(1); `append` in amortized O(1) when the list is held once or given up at the call, through any number of call levels (ADR 0072, ADR 0107), and O(n) otherwise; `set` in O(1) when held once (ADR 0107); `contains` in O(size(xs)), stopping at the first equal element; `map`, `filter` and `fold` in O(n) and n calls of their function; `first_where` stopping at the first element it accepts; `sum` in O(size(xs)); `sort` in O(n log n) comparisons, and O(n) on a list already in order;
    - `abs` in O(d), `min` and `max` in one comparison, `is_some`, `is_ok`, `or_else` and `empty_map` in O(1);
    - the text functions: `is_digits` in O(b) and O(1) space, `starts_with` in O(m), `trim` and `to_int` in O(b), and those of `spec/22 §2` with the times of ADR 0070;
    - JSON: `quote_json` in O(b), its result at most 6b + 2 bytes, `is_json_number` in O(b) and O(1) space, and `parse_json` and `to_json` as `spec/23 §6` states (ADR 0073); the numeric functions as `spec/29` states;
    - `std.testing`: `fake_hash(seed)` in O(d), its result 32 bytes; `elapse(d)` in O(1), a deadline it passes being found by what waits on it, not by the call; `test_request` and `test_exchange` as `spec/31 §8` states;
    - the built-in methods: `.len` in O(1); the lookups of a `Map` and a `Set` in O(log n) comparisons (ADR 0069), their updates in O(log n) comparisons when held once and O(n) for a copy first otherwise; `keys`, `values`, `entries` and `items` in O(n); the methods of the collections as `spec/28` states (ADR 0119); the conversions and the wrapping, saturating and bit operations of `spec/18` in O(1), a conversion of an `Int` whose `overflow` obligation holds reading at most 64 bits;
    - the host capabilities, in host calls and in the time and space on the program's side: `Console.print` one write; `Clock.now` one read of the clock, none under virtual time; `Env.get` one lookup; `Files.read` and `Files.write` O(g · c) lookups of directory entries for g grants and c components; `Keys.hmac` no host call, O(q log K + b); each request of `Http` linear in what it sends and reads, at most 6 requests with its redirects, and O(G) to find its grants; the operations of `HttpServer` as `spec/31 §6` rule 12 states.
11. **Gaps it closes.** Before this record nothing stated the cost of the prelude's list, option and map functions beyond ADR 0107, of `is_digits`, `starts_with`, `trim`, `to_int`, `quote_json` and `is_json_number`, of `std.testing`, of `keys`, `values`, `entries` and `.len` on a list and a map, of the fixed-width operations and conversions, or of the host capabilities' operations. Each now has its row.
12. **Chapters that already state a cost.** `spec/21 §2`, `spec/22 §2`, `spec/23 §6`, `spec/28` and `spec/29` keep their own cost text; their rows in `spec/14 §5` state the same bounds in the fixed form of rule 23.
13. **Outside the table.** A kind, its constructors and a constant are values, not operations, and have no row. The operators, methods and conversions of the numeric types of `spec/29`, and the functions of the standard modules `std.time`, `std.drive`, `std.limit` and `std.collections`, which the generated listings of `docs/std` do not list, cost what their chapters state; a later change that adds them to the listings adds their rows, which the completeness test of rule 24 then requires.

### Placement

14. **The specification carries each bound** as normative text, with a pointer to the ADR it comes from: `spec/14 §5` states the model of rules 1 to 9 and the cost table of rule 10; `spec/17 §8`, `spec/18 §4` and `§5`, `spec/20 §6`, `spec/21 §2`, `spec/22 §2`, `spec/23 §6` and `spec/29` point to it or carry their item's bound. The cost tables of the specification are headed `Cost`, as in `spec/28`, not `Time`, which the reference's test reads (rule 25).
15. **Findings.** Where an engine misses a bound of this record, the bound stands and the miss is a card of its own (`kind:fix`). Reading the implementations for this record found three, each fixed and closed on 2026-11-01:
    - #1341: the native runtime copied a text out of its heap to read it, so `starts_with` and `ends_with` were O(b + m), and `==` and the order on texts O(s(x) + s(y)), which made `contains` over a `List[Text]` O(n · s(item) + size(xs)). They now borrow both texts in place (`values::with_texts`), as do `contains_text` and the order of the generic prelude, and two native scaling tests hold the bounds.
    - #1342: `fake_hash` wrote its seed in decimal before hashing it, O(d²). It now hashes the seed's hash encoding, in O(d), with a deterministic check of the preimage's length.
    - #1343: `Files` confinement canonicalized every intermediate prefix of the path, O(c²) lookups per grant. It now takes one step per component, O(c), with a scaling test over a counting `World`. Where the located resolution and the canonicalization of its prefix disagree, a spelling in another letter case on a file system that ignores case or a limit of the host, it still resolves prefix by prefix, in O(c²); `spec/14 §5` states that case, which the host's limit on the length of a path bounds.

    Reading `main` again on acceptance found one more miss of a space bound, owed a card of its own: in native code, `is_digits` and `is_json_number` still copy the text to read it (`values::is_digits`, `json::is_json_number`), O(b) extra space where O(1) is stated. Their time meets its bound.

### Measurement

16. **Scaling tests.** Each bound of the cost table gets a scaling test, in both engines: `una run` for the interpreter, and `una build` then the executable for native code, the build untimed. A test cites the row it holds.
17. **Counters in every pull request.** The check that runs with the build gate of every pull request (`ops/pr-check.sh`, `cargo test --workspace`) is deterministic: a counter of the work, read at two sizes, a small one and one ten times as large (for example 1,000 and 10,000), whose ratio MUST lie within the factor the stated bound allows (rule 19), with no tolerance for noise. The counters are the debug runtime's copies (`values::copies`), its object steps, the steps of a structural equality (`EQUALITY_STEPS`, #815), the calls of a function parameter (printed by the program), the host calls through a counting `World` (`crates/una-interp/src/host.rs`, as the test of #1343 does), and the length of what an operation builds (as the test of #1342 checks the preimage). A bound that no counter can observe gets a counter first, in the engine, before its timed test.
18. **Times only in the nightly.** A check that measures time, wall-clock or processor time, never runs in a pull request's check: load makes it fail where the code is right. Such a test is marked `#[ignore = "std timing scaling: run by the nightly release gates"]` and runs in the gate set of `scripts/release-gates.sh`, which the nightly runs every night on the head of `main`, with `--ignored`, as the `timing-channels` gate runs the timing oracles of #1145; the slice that adds the first such test adds its line to that gate. It uses `timing::assert_growth` (#341) or the processor time of `una` (`cpu::cpu_output`, #2448): each size is measured once, and on a miss twice more, keeping each size's best of three; the fixed cost of a run, measured at a tiny size, is subtracted, and each time counts as at least `timing::FLOOR`. The timed checks that #1341 and #1342 added before this rule (`native_text_reads_stop_at_the_first_difference_whatever_the_text_size`, `native_contains_over_short_texts_does_not_depend_on_the_length_of_the_item`, `fake_hash_is_linear_in_its_seeds_limbs`) move to the nightly with the slices of their families (#1345, #1349), each once a counter check of rule 17 takes its place in the pull request's check; until then they stay where they are, since removing them first would weaken the check.
19. **Sizes and thresholds.** Two or three sizes, each the previous times a ratio r. For a timed check, the smallest run's work past the fixed cost is at least 0.1 s in a debug build and the largest at most 3 s. The bound on a growth sits between the stated bound and the next worse one, with room for noise on both sides for a time; a counter has no noise, and its threshold MAY be tighter:

    | Stated bound, per test | Ratio r | Growth expected | Growth of the worse bound | Threshold |
    | --- | --- | --- | --- | --- |
    | O(1) per call, k calls at sizes n and r·n | 16 | 1 | 16 (linear per call) | 4 |
    | O(log n) per call, n calls | 10 | about 12 | 100 (linear per call) | 40 |
    | linear in the input | 10 | 10 | 100 (quadratic) | 30 |
    | O(n log n) | 10 | about 12 | 100 (quadratic) | 40 |
    | amortized O(1), n calls | 10 | 10 | 100 (a copy per call) | 30 |

20. **Space.** A space bound is checked by the memory budget, deterministically: the program runs at a size where the stated bound needs at most half of `--max-memory`, and the next worse bound more than twice it; the run MUST finish within the budget, never with U6003. This check runs in every pull request.
21. **Inputs.** Inputs are built by the program from a fixed seed (a linear congruential sequence), so a run is reproducible. Inputs that favor an implementation (sorted input for `sort`, short texts for comparisons) are measured besides the general input, never instead of it. Each test checks the program's output, so a fast wrong answer fails.
22. **Where they live.** One test file per family under `crates/una-cli/tests/`, named `std_<family>_scaling.rs`, beside the existing scaling tests. Their counter checks run in `cargo test --workspace`, with sizes that keep each family under 20 s in a debug build; their timed checks are ignored there and run in the nightly (rule 18). The collections of `spec/28` keep their scaling tests in `crates/una-cli/tests/runtime.rs` and `native.rs`. The families are slices of their own: the lists of the prelude (#1344), text (#1345), maps (#1346), JSON (#1347), the fixed-width integers and the numeric functions (#1348), and the host capabilities with `std.testing` (#1349).

### The fixed form and the completeness test

23. **A machine-readable cost.** The cost table of `spec/14 §5` is the cost field of each operation, in a fixed form that a tool reads without understanding the prose: every table of that section headed `| Operation | Cost | Space |`; a first cell that is one code span naming the operation (`name` for a function of the prelude, `module.name` for one of another module, `Capability.op` for an operation of a host capability, `Receiver.name` for a built-in method on a receiver type, `F` for the fixed-width integers); and a cost and a space that are each one or more clauses separated by `; `, each starting with a bound (`O(...)`, `amortized O(...)`, `expected O(...)` or `expected amortized O(...)`) followed by when it holds or what it counts. The specification and the test read the same rows, so there is one copy of each cost, and `una` can give it to a tool later from that table, its terms defined by the model.
24. **Completeness.** `every_std_operation_has_exactly_one_stated_cost` in `crates/una-cli/tests/std_listing.rs` fails when an operation of the standard library has no row, when it has two, when a row names an operation that does not exist, and when a row is not in the fixed form. It takes the operations from the standard modules and the checker, never from a written list: the functions, predicates and capability operations of every edition that `std_items` reads from the standard sources the checker loads, and the built-in methods of `builtins`, which the same file's tests keep equal to the methods the checker resolves (`una_check::builtin_methods`). A test of the reader, `the_cost_table_is_read_in_its_fixed_form_and_refuses_each_case`, holds the fixed form. It runs in every pull request: it is deterministic and reads files only.

### The reference

25. **Costs in the reference.** `docs/std/reference.json` gives an item's cost where a specification section states it in a table headed `Time`, or in a sentence its test lists. Giving every item the cost of its row of `spec/14 §5`, and tying a method with several receivers to the receiver a row names, is a change to `crates/una-cli/tests/std_listing.rs` and a slice of its own (#1350).

## Consequences

- Every operation of `docs/std/listing.json` and `docs/std/builtins.json` has a stated cost, in the specification, in a form a tool reads, and a test keeps it so: a new operation cannot merge without its row.
- A later change that makes an item slower than its bound fails its counter check in the pull request, or its timed check in the nightly, in either engine.
- The model makes the bounds comparable: the cost of a comparison, of an `Int` argument and of a host call is stated once.
- The counter checks add up to about two minutes to `cargo test --workspace` in a debug build, across the families; the timed checks cost the nightly, not the pull requests.
- The three fixes of rule 15 have landed. One space miss remains (rule 15), owed a card; until it lands, a scaling test that would fail on it is written and marked `#[ignore]` with the card's number, so the bound is still stated and tested the day the fix lands.
- Deferred: bounds for the operations of the edition `0.4` capabilities of `spec/26` and `spec/27` beyond what those chapters state, rows for the numeric types' methods and the standard modules that the listings do not list (rule 13), and a bound on the time of checking and verifying a call (the checker's and verifier's costs are their own ADRs').

## Alternatives considered

- **A. Bounds in the ADRs only, the reference citing them.** The reference already may cite an accepted ADR. But a reader of the specification would find no cost, and the specification is the source of truth (`CLAUDE.md`). Not chosen.
- **B. State only what the implementations do today.** Then the native text functions would be O(b + m) and `contains` over texts O(n · s(item)), and the specification would bless a quadratic behavior where a linear one is natural. Not chosen: the bound is the natural one, and the misses are findings.
- **C. Bounds in exact step counts, as `spec/29 §17` does for `lu` (O(2n³/3)).** Exact counts would tie the specification to the engines' constant factors, which differ between the interpreter and native code. Kept only where `spec/29` already states them for its numeric kernels.
- **D. Timing thresholds at the expected growth (10x for linear).** They would fail under load. The thresholds of rule 19 sit between the stated bound and the next worse one, and the best of three on a miss absorbs a busy machine (#341).
- **E. A separate data file of costs**, read by the docs and the test. It would be a second copy of each cost beside the specification's, which the specification would have to restate or point to. Not chosen: the fixed form of rule 23 makes the specification's own table the data.
- **F. Timed checks in every pull request.** They fail under load on a shared machine where the code is right, and a check that fails without a defect teaches to retry it. Not chosen: a pull request checks counters (rule 17), and the nightly, on a quiet machine, checks times (rule 18).

## Revisions on acceptance (Owner, 2026-12-01)

The Owner accepted this record on 2026-12-01 with four revisions, made in its text above since it had never been accepted (#1352):

1. **Rebased on `main` and the facts updated.** The record was rebased on the `main` of 2026-12-01. #1341, #1342 and #1343 are fixed and closed; the context and rule 15 describe the current code, and the one space miss that remains.
2. **A completeness test** (rule 24): every public operation of the standard library has a stated cost in `spec/14 §5`, and every row names an operation that exists, the operations generated from the standard sources and the checker.
3. **Timed scaling checks only in the nightly** (rules 17, 18 and 22): a pull request's check uses deterministic counters at two sizes within the factor of the stated bound; a check that measures time is ignored there and runs in the nightly release gates.
4. **A machine-readable cost field** (rule 23): the fixed form of the cost table of `spec/14 §5`, which the completeness test reads and which `una` can give to tools later.
