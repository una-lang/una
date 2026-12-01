# The `std.testing` plan: fakes, builders, comparators, scripted peers and the recorder

- Issue: #1590
- Date: 2026-11-30
- Status: accepted by the Owner on 2026-12-01: option B for where a fake keeps its state (a test-only store, §3), with the plan's other defaults (§6, answered). Planning only: each phase that changes the surface is decided by its own record (§5).
- Related: ADR 0142 (data-driven and multi-step tests, issue #1591, accepted by the Owner on 2026-12-01), issue #1592 (test lifecycle), issue #1593 (contract testing in Pact v4), ADR 0043 and `spec/14 §4` (`std.testing` is test code only), ADR 0116 rule 19 and `spec/26 §8` (virtual time), ADR 0123 rule 21 and `spec/31 §8` (`test_request`, `test_exchange`, scripts of connections), ADR 0126 (module constants), ADR 0139 (edition `0.6`, closed by R0.6, holds the testing family).

The card asks for an inventory of what `std.testing` offers and a plan for the library, "and an ADR if the surface changes". This document is the plan. It changes no rule: each phase that adds a name to `std.testing` or a key to an output is decided by its own record, named in §5, written once the Owner confirms the phase. No new reserved word is proposed anywhere (issue #1590).

## 1. Inventory: what exists today

On `main` at `18364dbf4`:

| Item | Edition | Where | What it does |
| --- | --- | --- | --- |
| `fake_hash(seed: Int) -> internal Hashed` | `0.1` | `spec/14 §4` | A deterministic `Hashed` for tests; equal seeds give equal values |
| `elapse(d: Int of Millisecond) -> Unit` | `0.4` | `spec/14 §4`, `spec/26 §8` | Moves the test's virtual clock forward at once |
| `test_request(method, target, body) -> Request fails TestRequestError` | `0.4` | `spec/31 §8` rule 1 | The request the host's own reader would read, with `host: test` |
| `test_exchange(request) -> Exchange` | `0.4` | `spec/31 §8` rule 3 | An exchange with a fresh reply right, for a handler of `HttpServer` |
| `kind TestRequestError = Refused` | `0.4` | `spec/31 §8` rule 2 | Where the host would answer `400` |
| `--serve-script` / `--serve-out` | `0.4` | `spec/31 §8` rule 6 | Scripted peers of a server, byte level, in the toolchain's own test builds only; a shipped `una` refuses them |

And the rules around them:

- **Confinement** (ADR 0043, U3015): a function of `std.testing` is called only in test lines and in the operation bodies of handlers that only `given` lines install; a handler that uses it and is installed by `with` is U3015, and so is a `std.testing` function used as a value.
- **Fakes are user handlers.** Every fake today is a handler the test author writes in Una, checked against its capability's declaration like any handler (`spec/05 §9` rule 3): `no_orders()` and `one_order()` in `examples/orders/src/api.una`, `slow_store` and `memory_log` in `tests/conformance/runtime/within_virtual`. Host capabilities in a test come only from `given` (U3014), so a test never touches the machine.
- **Handlers hold no state.** `handler_decl` (`spec/02 §5`) has parameters and operations and nothing else; an operation's body sees its parameters and the handler's arguments. A fake can answer from fixed data, but it cannot remember a write and answer a later read with it: `memory_log` above accepts `write` and forgets the line.
- **What a test can observe.** The result of its `do` line, its failure, and whether an operation was performed (`expect performed @x.op`), with no condition on the arguments. The full trace, arguments and outcomes included, is in `una test --json` (`spec/11 §5`), redacted by labels.
- **Tests run in the interpreter only** (`spec/31 §8` rule 5); native code never reaches `std.testing`.
- **Time is virtual** in every test (`spec/26 §8`): from 0 at the start of the run, moved only by `elapse` and by waits that nothing else can end.

## 2. The gaps, by the card's list

| The card asks for | Today | The gap |
| --- | --- | --- |
| Fakes for the standard capabilities: virtual clock, console, in-memory files, scripted HTTP | Each author writes stateless handlers; `elapse` moves time, but no handler can read the virtual clock | A fake that remembers (files, console lines, a script's position) cannot be written; every package rewrites the same fixed fakes |
| Input builders | Constructors with labels; module constants from edition `0.5` (ADR 0126); field edits on a `var` (`spec/17 §2`) | No gap in the language: the pattern needs a page in the guide, not a library |
| Comparators with readable differences | `expect a == b` fails with the expectation's text and the result | For a large record or a list, the reader must find the difference by eye; an agent gets no path to it in the JSON |
| Scripted peers | `test_request` and `test_exchange` for one exchange; `--serve-script` in the toolchain's own builds only | A user's test cannot run a server's loop over several scripted requests and read what it replied |
| An interaction recorder that feeds the contract export | The trace of each test records every operation on its `given` instances, with arguments and outcomes | Nothing exports it as a consumer contract; that export is issue #1593's |

## 3. The central decision: where a fake keeps its state

Every gap of the first row comes down to one question, so the plan decides it first, and its record (§5, record A) states it normatively.

**Option A: built-in fakes.** `std.testing` declares handlers implemented by the interpreter, one per standard capability: `memory_files`, `captured_console`, `scripted_http`, `scripted_server`, each keeping its state in the test's machine.
- Each fake is one `given` line. Its operations are host code, trusted, and outside the checker's view.
- Every new fake, and every user capability that needs a stateful fake, needs interpreter code. A user's `Orders` capability gets no help.
- **Complexity:** per operation as its data structure gives (O(log n) for a map of n files); each fake adds code to the trusted base.

**Option B (recommended): one primitive store, and fakes written in Una.** `std.testing` gains a few functions over a store that belongs to the test's machine, as `elapse` acts on its clock: put a value under a key, get it, append to a sequence, take a counter's next value, read a sequence. The fakes of the standard capabilities are then ordinary handlers written in Una, shipped in `std.testing`, and a user writes a stateful fake for a capability of its own the same way.
- **Typed by the value's type.** The store is keyed by the value's type and a `Text` key: a put of an `Order` is seen only by a get of an `Order`, so no get can return a value of the wrong type, and no run-time check is needed. A type that holds a capability or a function cannot be stored, as for a module constant (ADR 0126 Question 8).
- **Checked like any code.** The fakes are type-checked, flow-checked and verified against their capabilities' declarations by the existing rules: the "fakes checked against the capability declaration" direction of the testing family.
- **The trusted base grows by the store alone,** a few operations on a map, in the interpreter only, reachable only from test code (U3015).
- **One point for the record:** a get is not a function of its arguments, since a put between two gets changes its answer. The verifier must encode each call as an operation's result is encoded, a fresh value of its type, never as an application of a function that two equal calls share (`spec/12 §3`). This is the soundness point of record A, and its adversarial review (lane S) checks it.
- **Labels:** recommended, the store accepts values up to `internal` and every get is `internal`, joined with the label of the value's type (`spec/07`). That covers the fakes of `Files` and `Http`, whose results are `internal`, and a value stored from a `public` print, read back as `internal`, only constrains the test; no label is lowered. A put of a value above `internal` is U4003.
- **Complexity:** an ordered map per machine, so any listing is deterministic: put and get O(log n) for n keys, append O(1) amortized, a counter O(1); memory O(size of the stored values), freed with the machine. A fake costs its own Una code on top.

**Option C: handlers with state in the language,** a `var` in a handler declaration, kept per installed instance.
- The most natural fakes, and the same construct would serve production handlers.
- A change of the language outside testing: mutable state reachable from every call through the handler, which `spec/17` rules out today (no mutable aliasing), with its own soundness, information-flow and concurrency questions (`spec/19`, `spec/27`). It is not a decision a testing record should make.
- **Complexity:** O(1) per access to the instance's state; the cost is in the checker and the verifier, which must track a state that every operation may change.

**Recommendation: B.** It keeps fakes inside the checked language, the trusted addition minimal and test-only, and gives users the same tool the standard fakes use. A deferred C stays possible: if the language gains stateful handlers, the fakes of `std.testing` move to them without changing their names or their `given` lines.

## 4. The library, by area

Each area names what it adds, the record that decides it (§5), and an example drawn from the corpus. The examples are edition `0.6` sketches: the exact names and signatures are the records' to fix.

### 4.1 Fakes of the standard capabilities (record A)

Written in Una over the store of §3, shipped in `std.testing`:

| Fake | Capability | State | What a test reads back |
| --- | --- | --- | --- |
| `captured_console()` | `Console` | the printed lines, in order | `printed_lines() -> List[Text]` |
| `memory_files(files: List[FileEntry])` | `Files` | a map of path to content, starting from `files` | `file_content(path: Text) -> Option[Text]` |
| `table_env(entries: List[EnvEntry])` | `Env` | none: a fixed table (it can be written today; it is shipped so every package stops rewriting it) | |
| `virtual_clock()` | `Clock` | none: `now` reads the test's virtual clock (`spec/26 §8`), so `elapse` moves what the program reads | |
| `seeded_keys()` | `Keys` | none: `hmac` returns `fake_hash` of its inputs, with the label of `data` (`spec/14 §3`, ADR 0039) | |
| `scripted_http(replies: List[ScriptedReply])` | `Http` | the position in the script, and the requests made | `http_requests() -> List[...]` |

- **Paths in `memory_files`** follow the rules of the host's `Files` that a program can observe: a `..` that leaves the root and an absolute path fail with `Denied` (`spec/14 §3` rule 1). Links, races and the other host-only rules have no meaning in memory, and the record says so.
- **`virtual_clock`** needs one primitive, the reading of the virtual clock, since a handler of `Clock` cannot read the host's (`spec/14 §3`, labels of `Clock` readings). Its label is the record's to state, from the timing rules of ADR 0116's amendment of 2026-11-09.
- **A script that does not match.** When `scripted_http` gets a request its script does not expect, or one after the last, the recommended behavior is to fail the test with a reason that names the request, through a primitive `fail_test(reason: Text)`, rather than to fail the operation with an `HttpError` variant the program may handle and hide.

With the steps of ADR 0142, a test acts and then inspects (the orders of `examples/orders`, with a stateful fake of the user's own `Orders` written over the store):

```una
-- edition 0.6
test "an order is created, then read back"
  given @orders = memory_orders()
  do route(test_request(method: Post, target: "/orders/9",
      body: "\{\"item\": \"pears\", \"quantity\": 3\}"
    ))
  expect result.status == 201
  do route(test_request(method: Get, target: "/orders/9", body: ""))
  expect result.status == 200
```

### 4.2 Scripted peers (record A)

- **`scripted_server(requests: List[ScriptedRequest])`,** a handler of `HttpServer` written in Una: `next` gives `test_exchange(test_request(...))` of the next scripted request, and fails `Closed` after the last; `reply` records the reply under the exchange's position. A test runs the server's loop to its end and reads `served_replies()`. It reuses `test_request`, `test_exchange` and the reply-right rules of `spec/31 §1` unchanged.
- **`--serve-script` stays as it is:** the byte-level engine of the toolchain's own tests and of the security hunt (`spec/31 §8` rule 6). The plan does not expose it to `una test`, since a test works at the level of requests and replies, not of bytes and connections.

### 4.3 Builders (no new surface; the guide)

The language already has what builders need:
- a module constant for the typical value (ADR 0126): `const sample_order: Order = Order(id: 7, item: "apples", quantity: 2)`;
- a function that edits a copy (`spec/17 §2`): `var order = sample_order`, `order.quantity = q`, `order`;
- the cases of ADR 0142 for tables of inputs.

The plan adds a page to the guide's testing chapter, with these patterns. A record-update expression, if the Owner wants one later, is a language record, not a testing one.

### 4.4 Comparators with readable differences (record B, tooling)

- **No new function.** An `assert_equal(a, b)` would be a second way to write `expect a == b` (charter §6).
- **The runner explains a failed equality.** When an expectation of the form `expect a == b` fails, `una test` adds a `difference` to the failed expectation: the path of the first position where the values differ (field names, list indexes, map keys in their order), the two values there in Una form, and the number of differing leaves. The human output prints the path and the two sides. Values are redacted exactly as the result is (`spec/11 §5`).
- **Complexity:** one lockstep walk of both values, O(size of the smaller value up to the first difference) for the path, and O(size) for the count; no allocation beyond the path.
- **The output key** is additive (ADR 0076 rule 1), so it stays within the schema of the package's edition, `una.test/3` in edition `0.6` (ADR 0142).
- **Approximate equality of `F64`** is not part of this plan; whether a tolerance belongs in the language or the library is a question for the Owner (§6).

### 4.5 The recorder (issue #1593; no change to `std.testing`)

- **The trace already is the recording.** Each test's trace lists every operation on its `given` instances, in order, with the instance, the capability, the operation, the arguments and the outcome (`spec/11 §5`); ADR 0142 adds the case and the step of each event.
- **The consumer contract is an export of it,** decided by the record of issue #1593 (Pact v4 interactions, provider states mapped to `given` setups). This plan fixes only what that export may rely on from tests: stable instance names (`given:<name>`), the capability and operation of each event, and redaction. A labeled argument is written `<redacted:level>`, so the contract records its shape (a Pact matcher by type), never its value, and no `internal` data leaves through a contract.

## 5. Phases and the records they need

| Phase | Content | Record | Depends on | Edition |
| --- | --- | --- | --- | --- |
| 0 | Guide: the testing page, builders (§4.3), the inventory of §1 | none (documentation) | none | |
| 1 | The store of §3, `fail_test`, the fakes of §4.1, `scripted_server` of §4.2 | **Record A**, "stateful fakes in `std.testing`" (Proposed after confirmation) | ADR 0142 for act-then-inspect tests; ADR 0126 for scripts as constants | `0.6` |
| 2 | Differences of §4.4 | **Record B**, a short record or an amendment of ADR 0142 rule 10 | ADR 0142 (`una.test/3`) | output of `0.6` |
| 3 | The recorder and the contract export of §4.5 | the record of issue #1593 | ADR 0142, phase 1 | issue #1593's |

Each record states the complexity of its options, its diagnostics, its edition section (ADR 0121 rule 10) and its conformance cases. The new names of record A are added to the edition ledger as names of a standard module (ADR 0121 rule 9); a package sees them only through `import std.testing (...)`, so no existing program gains a clash.

**Security across the phases.** U3015 is unchanged and covers every new name: no fake, no store and no script is reachable from production code. The production trusted base is unchanged; the test-only trusted additions (the store, the virtual-clock reading, `fail_test`) are listed by record A, so that a test verdict states what it trusts. No capability or function value can enter the store or a script.

## 6. Questions for the Owner, answered by the Owner on 2026-12-01

The Owner chose option B for question 2 and the plan's recommended default for every other question.

1. **Plan, then records.** Confirm that this card's output is this plan, with record A (and B) written once the phases are confirmed, rather than one ADR now. Recommended: yes, since record A's soundness point (§3) deserves its own review.
   - **Answer:** yes, as recommended: this plan is the card's output; record A (and B) are written once their phases start.
2. **Where a fake keeps its state** (§3): B, a primitive store with fakes in Una (recommended), A, built-in fakes, or C, stateful handlers in the language.
   - **Answer:** B, a primitive test-only store with the fakes written in Una.
3. **The label of the store** (§3): `internal` for every get, puts up to `internal` (recommended), or a label per key.
   - **Answer:** as recommended: `internal` for every get, puts up to `internal`.
4. **A script that does not match** (§4.1): fail the test through `fail_test` (recommended), or fail the operation with an `HttpError`.
   - **Answer:** as recommended: the test fails through `fail_test`.
5. **Comparators as tooling only** (§4.4), with no `assert_equal`: recommended. And whether approximate equality of `F64` should be planned, and where.
   - **Answer:** as recommended: comparators are tooling only, with no `assert_equal`. The plan states no default for approximate equality of `F64`; it is not planned now and stays open for record B.
6. **The recorder belongs to issue #1593** (§4.5), with nothing added to `std.testing`: recommended.
   - **Answer:** as recommended: the recorder belongs to issue #1593, with nothing added to `std.testing`.
7. **The order:** phases 0 and 1 in R0.6 with ADR 0142, phase 2 with them if it fits the week, phase 3 with issue #1593 (R0.9). The execution order of the family stays the Owner's decision.
   - **Answer:** as recommended: phases 0 and 1 in R0.6 with ADR 0142, phase 2 with them if it fits the week, phase 3 with issue #1593 (R0.9).
