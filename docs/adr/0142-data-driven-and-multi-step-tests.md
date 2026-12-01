# 0142. Data-driven tests (`for case in cases`) and multi-step tests

- Status: Accepted by the Owner on 2026-12-01, every recommended default ("Questions for acceptance", answered)
- Date: 2026-12-01 (proposed 2026-11-30)
- Deciders: Owner (the shape decided on 2026-11-05, issue #1591; this record accepted on 2026-12-01)
- Resolves: issue #1591
- Related:
  - ADR 0105 (the test declaration), whose `test_decl` this record extends, and whose rule 6 introduced `una.test/2`;
  - ADR 0126 (module constants) and ADR 0137 (`const` and `var`), both accepted on 2026-11-06: a list of cases is a module constant, and ADR 0137 rule 8 already fixes the form of a step that binds a name, `do const name = e` or `do var name = e`;
  - ADR 0043 and `spec/14 §4` (`std.testing` is test code only), ADR 0044 (`expect fails` after a `do` that cannot fail), ADR 0116 rule 19 and `spec/26 §8` (`stop after N` and virtual time in tests);
  - ADR 0076 (versions of the Agent ABI schemas), ADR 0121 (the terms of a preview edition) and ADR 0139 (edition numbering), whose plan puts "data-driven and multi-step tests" in edition `0.6`, closed by R0.6;
  - issue #1590 (the `std.testing` plan, `docs/plan/` on its own branch), #1592 (test lifecycle), #1593 (contract testing): the other records of the testing family, which build on this one.
- Target: edition `0.6`, closed by release R0.6 (ADR 0139 rule 6). Editions `0.1` to `0.5` do not change: in them, a `for` line or a second `do` line in a test stays U0101.
- Amends, on acceptance and with the implementation: `spec/02 §5` (`test_decl`), `spec/08 §2` (the forms and their rules), `spec/10 §12` (a rule for cases and steps), `spec/12 §3` (the obligations of a case and of a step), `spec/09` (the Core node of a test), `spec/11 §5` (the trace of a test with steps), `spec/13 §4` (two codes, proposed below), `§5` (`una test` output, `una.test/3`) and `§7` (edition `0.6`), `spec/15` (the layout of the new lines), `docs/guide` (the testing page).

> **In plain words.**
> - **Many inputs, one test.** A test can run the same lines over a list of cases: `for case in routes`, indented under the `test` line, with the case's `do` and `expect` lines nested under it. Each case runs in its own fresh machine and is reported as its own result, named by the case.
> - **Several steps, one machine.** A test can have more than one `do` line, each with its own `expect` lines. The steps share one machine: the same handlers, the same virtual clock, one trace. A step can name its value with `do const x = e` for the steps after it. `expect fails` on a step accepts that failure, and the test goes on.
> - **What stays.** A test with one `do` line is written and runs exactly as today. No word is reserved: `for`, `in`, `const` and `var` are keywords already (`const` and `var` from edition `0.5`), and `case` is an ordinary name.

## Questions for acceptance, answered by the Owner on 2026-12-01

Each question states its recommendation; the Decision follows the recommendations. The shape decided on 2026-11-05 (issue #1591) is not reopened here; these are the points it left open. The Owner accepted every recommendation on 2026-12-01; each answer is recorded under its question.

1. **What may the list of cases be?**
   - **Recommended:** the name of a module constant (ADR 0126) or a list literal whose elements are constant expressions (ADR 0126 rule 3). The compiler then knows every case at check time: their number, their ids and their values. That gives a duplicate id as a compile error (rule 5), the ids in `una test` output before anything runs, and a proof of each case's obligations with the case as a literal (rule 8).
   - **Alternative:** any expression without effects, evaluated when the test runs. A computed list could not be checked for duplicate ids or verified case by case; the verifier would have to prove the body for an unknown element, which it does only as precisely as a `for` loop's body (`spec/17 §5`), so obligations that a literal would prove become `unknown`, an error (charter P8).
   - **Cost to the programmer:** a list built by a function is written out as a constant. ADR 0126's caps apply: 1,000,000 elements.
   - **Answer:** the name of a module constant or a list literal of constant expressions, as recommended.

2. **The id of a case.**
   - **Recommended:** when the element type is a record kind with a field `name: Text`, the id is that field's value; when it is `Text`, the value itself; otherwise the case has no name, and only its 0-based index identifies it, as `List.at(index: 0)` counts. Every case also has its index. The human line writes the name, or `#<index>` without one.
   - **Alternative:** always the index. Not recommended: the card asks for a name, and a name survives the insertion of a case where an index shifts.
   - **Answer:** as recommended: the `name: Text` field of a record kind, the value of a `Text`, otherwise the 0-based index; every case also has its index.

3. **An empty list of cases.**
   - **Recommended:** an error at check time (a new code, U1012, rule 14). A test that runs nothing passes with no evidence, which is the silent pass the project rules out.
   - **Alternative:** the test passes with zero cases and the output says so. Not recommended: a constant edited to `[]` would turn a test green.
   - **Answer:** as recommended: an error at check time (U1012, rule 14).

4. **What `expect performed` sees in a test with steps.**
   - **Recommended:** the events of its own step only, from the step's `do` to the next step's `do`. A step's expectations then read as a single-step test's do, and `expect not performed @audit.record` after step 2 says that step 2 did not audit, whatever step 1 did.
   - **Alternative:** every event since the start of the run. Not recommended: a step's `expect not performed` would fail because of an earlier step, and the meaning of a line would change when a step is added before it.
   - **Answer:** as recommended: the events of its own step only.

5. **Where `given` lines may stand in a test with steps.**
   - **Recommended:** before the first step only (and, in a data-driven test, before the `for` line or right after it). The handlers of the machine are fixed for the whole run, as they are today.
   - **Alternative:** a `given` before any step, rebinding a capability from then on. Deferred: it is the per-step lifecycle of issue #1592, which decides setups.
   - **Answer:** as recommended: before the first step only (in a data-driven test, before the `for` line or right after it); per-step `given` is left to issue #1592.

6. **`do var` in the first landing.**
   - **Recommended:** yes, as ADR 0137 rule 8 already writes it: a later step changes the value only through an `edit` argument (`spec/17 §3`), as `do advance(edit meter)`. A `do` line stays an expression; it never assigns.
   - **Alternative:** `do const` only, `do var` later. It saves a little implementation, and leaves the form ADR 0137 rule 8 reserved without a meaning.
   - **Answer:** as recommended: yes, `do var` lands with `do const`.

7. **The output schema.**
   - **Recommended:** a package of edition `0.6` prints `una.test/3`: the document of `una.test/2` where each object of `tests` is one result (one per case), with the added keys `case`, `case_index` and `steps`, and `passed` and `failed` counting results. The identity of a result changes from (module, name) to (module, name, case), which a consumer that indexes by name must know, so the version changes (ADR 0076 rule 2), per edition, as ADR 0105 rule 6 did. Packages of editions `0.3` to `0.5` keep `una.test/2` byte for byte.
   - **Alternative:** add the keys to `una.test/2`. Not recommended: no key changes, so ADR 0076 rule 1 would allow it, but a reader that keys results by test name would silently merge the cases of one test.
   - **Answer:** as recommended: `una.test/3` for edition `0.6` packages; editions `0.3` to `0.5` keep `una.test/2` byte for byte.

8. **How the cases are verified.**
   - **Recommended:** the body is type-checked and flow-checked once, with the case name at the element type, so each diagnostic is reported once; the obligations of the `do` and `expect` lines (`spec/12 §3`) are generated once per case, with that case's value substituted as a literal, as ADR 0126 rule 8 substitutes a constant.
   - **Alternative:** one obligation set for an unknown element, with the hypothesis that it is one of the list's values. It is a disjunction of k equalities in every query, slower than k small queries for the solver, and it fails where a function's precondition holds for each case for a different reason.
   - **Answer:** as recommended: checked once, obligations generated once per case with the case's value substituted as a literal.

## Context

### What a test is today

`spec/08 §2` defines a test as `given` lines, exactly one `do` line, and one or more `expect` lines, with an optional `stop after N` (`spec/26 §8`). Each test runs in a fresh abstract machine, every capability it needs comes from `given` (U3014, U3001), and `una test --json` reports one result per test with its full trace (rule 6).

### What the corpus repeats

The checked tests of the repository repeat one shape over several inputs. The six tests of `examples/orders/src/api.una` differ only in the request and the expected status:

```una
test "an unknown order is 404"
  given @orders = no_orders()
  do route(test_request(method: Get, target: "/orders/8", body: ""))
  expect result.status == 404

test "an id that is not a number is 400"
  given @orders = one_order()
  do route(test_request(method: Get, target: "/orders/seven", body: ""))
  expect result.status == 400

test "another method is 405"
  given @orders = one_order()
  do route(test_request(method: Delete, target: "/orders/7", body: ""))
  expect result.status == 405
```

`tests/conformance/runtime/test_request_exchange/src/shop.una` has seven tests that each refuse one target with `expect fails Refused`; `examples/health/src/health.una` has three tests of one handler. An agent that adds a case copies four lines and edits two of them; a reviewer reads all of them to see which two changed.

Other tests need more than one step. `examples/metronome/src/metronome.una` tests `advance` twice, from two hand-built states, because a test cannot feed one step's result to the next:

```una
test "the first beat opens bar 1"
  do advance(init())
  expect result.bar == 1 and result.beat == 1

test "the fourth beat is followed by the first of the next bar"
  do advance(Metronome(bar: 1, beat: 4))
  expect result.bar == 2 and result.beat == 1
```

The second test states a state that the program is supposed to reach, instead of reaching it. A session that stores and then reads, or that times out and then recovers (`tests/conformance/runtime/within_virtual`), cannot be written as one test today at all.

### The constraints

- **One canonical form** (charter P4) and no new reserved word (issue #1591, the Owner's direction of 2026-11-05 for the testing family).
- **The single `do` form stays valid,** with its meaning unchanged (the same direction).
- **Determinism.** A test's outcome and trace depend only on the program and its cases (`spec/08 §2` rule 1), and output order is stable (`CLAUDE.md`, deterministic output).
- **Verification-first.** Tests are verified like any code (`spec/08 §2` rule 4); an obligation that is `unknown` is an error (charter P8).
- **Agent-first output.** Each case is a result an agent can name, rerun and repair from the JSON alone.
- **Authority.** A case is data. It cannot carry a capability or a function (ADR 0126 Question 8), so a data-driven test reaches no authority its `given` lines do not grant.

## Decision

### Forms

1. **The grammar** (`spec/02 §5`). In edition `0.6`, `test_decl` becomes:

   ```ebnf
   test_decl   = "test" text_lit NEWLINE INDENT
                   { given_line }
                   ( case_loop | steps )
                 DEDENT ;
   case_loop   = "for" lower_ident "in" case_source NEWLINE INDENT
                   { given_line }
                   steps
                 DEDENT ;
   case_source = lower_ident | list_literal ;
   steps       = step { step }
                 [ "stop" "after" integer_literal NEWLINE ] ;      (* edition 0.4, spec/26 §8 *)
   step        = "do" [ ( "const" | "var" ) lower_ident [ ":" type ] "=" ] line_expr NEWLINE
                 expectation { expectation } ;
   given_line  = "given" cap_ref "=" handler_call NEWLINE ;
   ```

   A test with one step, no binding and no `for` is the `test_decl` of editions `0.3` to `0.5`, token for token. Editions `0.1` to `0.5` keep their grammar.

2. **A data-driven test.** `for c in s`, on the line below the `test` line and indented one level, runs the lines nested under it once per element of `s`:
   - `s` is a module constant of type `List[T]` or a list literal; either way its value is a constant expression (ADR 0126 rule 3). Another expression is U2041 at `s`, with the message "the cases of a test are a constant list: declare them as a module constant"; a value that is not a list is U2001.
   - `c` is a name of type `T` in the nested lines, `given` arguments included. It is not a capability and holds none (ADR 0126 Question 8). Any lower-case name serves; `case` is the conventional one and is not a keyword.
   - `given` lines above the `for` apply to every case; `given` lines below it apply to each case and may use `c`. A capability bound both above and below is U1002 at the second (`spec/05 §9` rule 8).
   - At most one `for` per test, at that position. A `for` anywhere else in a test, or a second one, is U0101.

3. **Steps.** A test has one or more steps, each a `do` line and its `expect` lines:
   - **The value of a step.** In a step's `expect` lines, `result` is that step's `do` value, as today. `do const x = e` (or `do var x = e`) also binds `x` for every later step's lines; `x` is not in scope in its own step's expectations, which say `result`, so one value has one name per line.
   - **Names.** A step's name is distinct from the case name, from every other step's name and from the test's capabilities (U1002 at the second); it may shadow a module-level name only as a local binding may (`spec/10 §11`).
   - **`do var`.** A later step may pass `x` as an `edit` argument (`spec/17 §3`); a `do` line stays an expression and never assigns. A `do var` that no later step edits gets no diagnostic of its own; it is accepted as a `do const` would be.
   - **One machine.** All steps of one run share its handlers, its virtual clock (`spec/26 §8`) and its trace. A test with steps and a `for` runs its steps once per case, each case in its own machine.

4. **Failures in steps** (rules 2 and 7 of `spec/08 §2`, read per step):
   - The expectations of a step are checked in order, after its `do` line; the first that does not hold fails the test, and no later step runs.
   - A step whose `do` fails and that has `expect fails V` holds that expectation when the failure is `V`, and the test continues with the next step. `expect fails V` after a `do` that cannot fail is U1001 (ADR 0044), per step.
   - A step whose `do` fails without an `expect fails` line fails the test; no later step runs.
   - A step that binds a name and has an `expect fails` line is an error (U2042, rule 14): when the expected failure happens, the name has no value for the steps after it.
   - `expect e` with `result` in a step whose `do` failed fails the test with the failure shown, as rule 2 of `spec/08 §2`.
   - `expect performed @x.op` and `expect not performed @x.op` look at the events of their own step: those appended from the start of the step's `do` to the start of the next step's `do`, or to the end of the run.
   - `stop after N`, the last line, bounds every loop instance of the whole run, as today; a `diverges` call is allowed in any step's `do` under it, and never in an `expect` (U3027).

5. **Ids of cases.** The id of a case is the value of its field `name` when `T` is a record kind with a field `name: Text`, its value when `T` is `Text`, and none otherwise. Every case has its 0-based index. Two cases with the same id are U1002 at the second element, with the first as a related span. A test whose list of cases is empty is an error (proposed U1012, below).

6. **Independence.** Each case runs in a fresh abstract machine, with fresh handler instances, a virtual clock at 0 and an empty trace. Cases run in list order, and their results are reported in that order. No case can observe another: a case is a constant, handlers hold no state across machines, and `std.testing` has no channel between runs.

### Checking

7. **Typing and flow, once.** The lines of a data-driven test are type-checked and flow-checked once, with `c` a local of type `T` whose label is the label of `T` (`spec/07`). A step's binding has the type of its `do` expression; an annotation is checked as an annotated `const` is. The sink exemption of `spec/07 §4` covers every step. Diagnostics of the body are reported once, not once per case.

8. **Verification, per case.** The obligations of each `do` and `expect` line (`spec/12 §3`) are generated once per case, with the case's value substituted for `c` as a literal, as ADR 0126 rule 8 substitutes a constant at each use. An obligation's id carries the case index, and a refuted one names the case in its message and its counterexample. In a test with steps, the path context of a step holds the facts of the steps before it: each bound name is a `const` of its `do` expression, and a step after an `expect fails V` has the hypothesis that the failure was `V`.

### Output

9. **Human output.** Each result is one line: `test <module> "<name>" [<id>] ... ok` or `... FAILED`, where `[<id>]` is the case's id or `[#<index>]`, and is absent for a test without `for`. A failure names its step when the test has more than one (`step 2: expect result.status == 201`). The summary counts results: `<n> tests: <p> passed, <f> failed`.

10. **`una.test/3`.** A package of edition `0.6` prints `{"schema":"una.test/3",...}`, the document of `una.test/2` with these changes, which consumers dispatch on by `schema`:
    - `tests` holds one object per result: one per case for a data-driven test, in list order, and one for any other test.
    - Each object gains, after `name`, `case` (the id as a string, or `null`) and `case_index` (an integer, or `null` for a test without `for`), and, after `result`, `steps`: an array with one object per step, `{"step": i, "binding": <name or null>, "result": <as result>, "events": [<first seq>, <end seq>]}`, the half-open range of the trace's `seq` values the step appended. `result` stays the value of the last step that ran, so a one-step test reads as before.
    - `expectation` gains `step`, the 0-based index of the step it belongs to.
    - `trace` is the whole run's trace, in one array, as today.
    - Packages of editions `0.3` to `0.5` keep `una.test/2`, and editions `0.1` and `0.2` `una.test/1`, byte for byte.

11. **Core IR** (`spec/09`, `spec/13 §8`). A data-driven test elaborates to one Core test per case, each named by the test's name and carrying `case_index`, with the case substituted. A Core test holds a list of steps, `[{binding, do, expects}]`; the export writes a test with one step and no binding exactly as today, and adds the key `steps` only for one with more than one, which ADR 0076 rule 1 allows within `una.core/1`. The formal track's re-check reports a test with steps as not re-checked until its model has them.

### Canonical form, tools and codes

12. **The canonical form** (`spec/15`). The `for` line is one level under `test`, and the lines it holds one level under it. Steps follow one another with no blank line, as the lines of a test do today. A list literal of cases wraps by ADR 0125. `una fmt` never turns several tests into one, or one into several.

13. **The language server** (ADR 0063). The outline lists a data-driven test once, with its cases as children by id; a code lens may run one case. Completion offers `for` and a second `do` only in edition `0.6`.

14. **Codes.** Numbered at acceptance (2026-12-01) from the free ends of their domains; both were free on `main` at `90dabc3db`:
    - **U1012** (`names`): "the test `<name>` has no cases: its list `<s>` is empty". Error. No repair: the author adds a case or removes the test.
    - **U2042** (`types`): "the step binds `<x>` and expects a failure: when it fails, `<x>` has no value for the next steps". Error. Its first repair, a description, removes the binding or the `expect fails` line.
    - Existing codes take the other cases: U0101 (a `for` or a second step in editions up to `0.5`, with advice that names edition `0.6`, a description that `una fix` does not apply; a misplaced `for`), U1001 (an unknown name, `expect fails` after a `do` that cannot fail), U1002 (duplicate ids, names and capabilities), U2001 (a source that is not a list, types), U2041 (a source that is not a constant expression), U3014, U3015 and U3027 unchanged.

### Edition `0.6` (ADR 0121 rule 10)

15. **Edition `0.6`.**
    - **Words.** None. `for` and `in` are reserved keywords in every edition (`spec/01 §5`), `const` and `var` from edition `0.5`. `case` is an identifier.
    - **Clashes.** None. Every edition `0.5` program checks in edition `0.6` with the same result: the forms this record adds are U0101 in edition `0.5`, so they widen what edition `0.6` accepts (ADR 0121 rule 3), and are `New` entries of the `0.5` to `0.6` pair of the edition test. The change of output schema to `una.test/3` is listed in the ledger as a key change of a report, by edition.
    - **Migration.** None needed. Merging repetitive tests into a data-driven one is a refactoring an author chooses; `una fix` does not do it.
    - **Unsettled points.** The questions above until acceptance; after it, none.
    - **Trust.** Nothing is added to the trusted base or to `out_of_model`: a case is a constant the compiler computes, and the runner is the existing interpreter.
    - **Security.** No authority is added: a case holds no capability and no function (ADR 0126 Question 8), and every capability still comes from `given` (U3014, U3001). Labels flow as for any local of the case's type. A step's trace is redacted as every trace is (`spec/11 §5`).
    - **Opening the edition.** If this record is the first accepted record of edition `0.6`, its implementation opens the edition: `edition 0.6` in `ita.una`, the line of `spec/13 §7`, `una --version` and the ledger (ADR 0121 rules 7 and 9), under ADR 0139.

### Examples

The tests of `examples/orders/src/api.una`, as one data-driven test (edition `0.6`; the list wraps as `una fmt` decides):

```una
-- edition 0.6
--- One request to the orders and the status it must get.
kind Route
  name: Text
  method: Method
  target: Text
  body: Text
  status: Int

const routes: List[Route] = [
  Route(name: "a stored order is read", method: Get, target: "/orders/7", body: "", status: 200),
  Route(name: "an unknown order is 404", method: Get, target: "/orders/8", body: "", status: 404),
  Route(name: "an order is created", method: Post, target: "/orders/9",
    body: "\{\"item\": \"pears\", \"quantity\": 3\}", status: 201
  ),
  Route(name: "a quantity that is not positive is 422", method: Post, target: "/orders/9",
    body: "\{\"item\": \"pears\", \"quantity\": 0\}", status: 422
  ),
  Route(name: "an id that is not a number is 400", method: Get, target: "/orders/seven", body: "",
    status: 400
  ),
  Route(name: "another method is 405", method: Delete, target: "/orders/7", body: "", status: 405)
]

test "each route answers with its status"
  given @orders = one_order()
  for case in routes
    do route(test_request(method: case.method, target: case.target, body: case.body))
    expect result.status == case.status
```

`una test` prints six results, `test api "each route answers with its status" [an unknown order is 404] ... ok` among them; in the original, the 404 test used `no_orders()`, and with one handler for every case that case reads order 8, which `one_order()` does not have either. A case that needs its own handler puts the `given` line under the `for`, with an argument from the case.

The refused targets of `test_request_exchange` as a list of `Text`, whose values are the ids:

```una
-- edition 0.6
test "a target the host would answer 400 is refused"
  for target in ["/a/../b", "/a%2Fb", "/a b", "/a#b", "http://other/a"]
    do route(test_request(method: Get, target: target, body: ""))
    expect fails Refused
```

The metronome, in steps, each from the state the step before it reached:

```una
-- edition 0.6
test "a bar has four beats"
  do const first = advance(init())
  expect result.bar == 1 and result.beat == 1
  do const fourth = advance(advance(advance(first)))
  expect result.bar == 1 and result.beat == 4
  do advance(fourth)
  expect result.bar == 2 and result.beat == 1
```

A step that expects a failure and goes on, with the store of `within_virtual` (the second step's own events are checked):

```una
-- edition 0.6
test "a slow read times out, and the next read is logged"
  given @store = slow_store(delay: 150 * millisecond)
  given @log = memory_log()
  do bounded("k")
  expect result == 0
  expect not performed @log.write
  do logged("k")
  expect result == 7
  expect performed @log.write
```

### Implementation plan (after acceptance)

1. Parser and canonical form: `case_loop`, `step`, the edition gate; conformance cases under `tests/conformance/syntax/` for each form, each U0101 in edition `0.5`, and `una fmt` fixed points.
2. Checker: rules 2 to 5 and 7, the codes U1012 and U2042 with `explain` texts; cases under `tests/conformance/names/` and `types/` for every diagnostic of rule 14.
3. Verifier: rule 8, per-case obligation ids; a refuted case and a case-dependent precondition under `tests/conformance/verification/`.
4. Runner and output: rules 6, 9 and 10, `una.test/3`; `test-pass` and `test-fail` cases under `tests/conformance/runtime/` for steps (an `expect fails` that continues, a failure that stops, per-step `expect performed`), for cases (one failing case among passing ones, ids by name, by `Text` and by index), and their combination; the conformance runner reads `una.test/3` by `schema`; `test-fail` names a result as `"<name>" [<id>]`.
5. Core export and the language server: rules 11 and 13.
6. The guide's testing page and `spec/08 §2`, in the same change as the code they describe (`CLAUDE.md`, "Changing the spec").

## Complexity

Let k be the number of cases, b the size of a test's body, s its number of steps, e the events of a run, and o the obligations of one instance of the body.

| Part | Recommended (Decision) | Alternative |
| --- | --- | --- |
| Parsing | O(b) per test | the same |
| Typing and flow (rule 7) | O(b) once per test | per-case checking: O(k · b), and k copies of each diagnostic |
| Verification (rule 8) | O(k · o) queries, each the size of a one-case test's | one symbolic set: O(o) queries, each with a k-way disjunction, O(k) larger, and `unknown` where a precondition holds per case for different reasons |
| Case ids (rule 5) | O(k log k) with an ordered set, deterministic | none, with index-only ids |
| Running | O(Σ cost of each case's run), memory O(max one machine), since machines are fresh and sequential | a shared machine for all cases: memory O(Σ), and cases no longer independent |
| Step segmentation (rule 4) | O(1) per step to record the start `seq`; `expect performed` O(1) per check with a per-step set of (instance, op) built in O(e) | scanning the whole trace per expectation: O(e) per check |
| Output (rule 10) | O(Σ trace sizes) | the same |
| Core size (rule 11) | O(k · b) Core, as the obligations need the substituted case | O(b) with a symbolic case, at the verification cost above |

Nothing is quadratic. The largest term, O(k · o), is the work of the k tests the construct replaces, and each query is as small as theirs; the proof cache reuses the obligations of unchanged cases.

## Consequences

- Repetitive tests become one test and a table of cases; a reviewer reads the table, and a new case is one line.
- Session-like behavior (store then read, fail then recover, advance a state machine) is tested from states the program reaches, not states the author asserts.
- Each case is still its own result, with its own id, trace and verdict, and the evidence stays as fine-grained as k separate tests.
- `una.test/3` is a new schema for edition `0.6` packages; consumers dispatch on `schema` (the conformance runner, `crates/una-cli/tests/runtime.rs`, and the `una-bench` scripts named in ADR 0105 rule 6, before they read edition `0.6` packages). Gate 1, pinned to edition `0.1`, does not move.
- Deferred: lists of cases computed at run time; rebinding `given` between steps and shared setup (issue #1592); property-based generation of cases (tier 3, `spec/12`).

## Alternatives considered

- **A `for` around several tests, or a `cases` table on the `test` line.** Not chosen: the Owner decided on 2026-11-05 that the `for` line goes below the `test` line, with the case's lines nested under it.
- **A new keyword (`cases`, `where`, `examples`, `step`).** Not chosen: no new reserved word (issue #1591), and the existing `for ... in` reads as what it does.
- **Cases computed at run time.** Not chosen (Question 1): no static ids, no per-case proof.
- **Steps as separate tests that name a predecessor.** Not chosen: an order between tests breaks their independence (`spec/08 §2` rule 6) and makes one test's failure another's.
- **A block `do` with several statements and expectations at the end.** Not chosen: it loses the per-step `expect fails` that lets a test continue past a failure, and the per-step `expect performed`.
- **Cumulative `expect performed`** (Question 4) and **`una.test/2` with added keys** (Question 7): not chosen, for the reasons given there.
