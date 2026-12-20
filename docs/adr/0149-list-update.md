# 0149. `List.update`: change one element of a list, in place when the list is held once

- Status: Accepted (2026-12-20) by the Owner, decision 147
- Decision 147: every recommended default, option (a) for each of the six questions of the proposal. The six choices are recorded below as decisions D1 to D6 (§9), and the rejected options are in "Alternatives considered".
- Date: 2026-12-20 (proposed and accepted the same day)
- Deciders: the Owner. Decision 132 (2026-12-20): write this record now, for edition `0.6`, with the method named `update`. Decision 147 (2026-12-20): accept it with every recommended default.
- Resolves: the list half of #3063. The map half needs no new surface and is carded as #3290 to #3293, all open on 2026-12-20; nothing of it has shipped.
- Target: edition `0.6`. Depends on the card that opens edition `0.6`: `Edition` in `crates/una-project/src/manifest.rs:309-325` ends at `V0_5`, and ADR 0147 (`docs/adr/0147-when-over-sum-kinds-in-reflect-predicates.md:7`) names the cards that may open it. The construct is listed in the edition `0.6` ledger of ADR 0121 rule 9 and under the changelog heading of ADR 0121 rule 6 for edition `0.6`.
- Related: ADR 0056 (`set`), ADR 0062 (`uses of`, `fails of`), ADR 0069 and ADR 0119 rule 18 (`Map.update`), ADR 0072 (arguments that move into the callee), ADR 0103 (refined elements), ADR 0107 (the `copies` counter), ADR 0120 (`Array.update`; dense methods resolved to internal prelude functions), ADR 0121 (the terms of a preview edition), ADR 0132 (costs), ADR 0139 (edition numbering); issues #2998, #3026, #3065, #3290 to #3293, #3302; pull request #3297.
- Specification: changes with the implementation cards, not with this record: `spec/14 §2` and `§5` (the method and its cost row), `spec/17 §8` (beside `set`), `spec/16 §4` rule 7 ("Which updates"), `spec/07 §7` rule 9 (the program counter of `change`), `spec/13 §4` (messages) and `§7` (the edition `0.6` bullet).
- Basis: `main` at `12017dfca`, read with `git show`. Paths are relative to the repository root. Line numbers are those of that commit. Nothing was built, run or measured for this record.

## Context

### The problem

The #3026 comment "list growth in a record field, in a nested list and in a map value (una 0.5.5)" measured variant c, an element of a `List[List[Int]]` grown by one item per turn:

```una
-- edition 0.5
const row = rows.at(index: 0).or_else(default: [])
edit rows.set(index: 0, item: row.append(item: turn))
```

Native user times were 0.13 s, 0.48 s and 1.86 s at 8,000, 16,000 and 32,000 turns: about 4x per doubling, so quadratic. These are one run each, on a loaded machine, from that comment; they were not measured again for this record.

The copy follows from value semantics, not from a defect:

- `at` gives `Some` of the element and keeps the list's own reference: the interpreter clones it (`crates/una-interp/src/machine.rs:4723-4730`), and native code retains it (`crates/una-rt/src/values.rs:3543-3548`, `:3555-3567`).
- So the row has two holders while `append` runs. `append` updates in place only when its list is held once: `Rc::make_mut` in the interpreter (`machine.rs:5494`), and `if unique(xs)` natively (`values.rs:3582-3590`, `unique` at `:875-884`). Here it copies the row, in O(its length), every turn.

There is no way to write variant c without that second holder:

- There is no assignment to list elements; elements change through `set` (`docs/spec/17-memory-model.md:54`).
- `set` is the list's one update besides `append` (`docs/adr/0119-collections.md:118`), and it takes an item, not a change of the item there (`spec/17:161-165`).
- A hand swap-out (read the row, `set` the slot to `[]`, append, `set` it back) still copies once per turn in native code; that is open card #3302.
- An engine could pair a raw `at` with a later `set` at the same index. The cost would then depend on how the code is written (a `when` scrutinee is pinned, `spec/16:73`), and no cost row could state it (Alternatives, F).

The map half is different. `Map.update` and `HashMap.update` already exist in edition `0.5` (`docs/spec/21-maps.md:35`, `:44-50`; `docs/spec/28-collections.md:173`), so cards #3291 and #3292 (open) make them lend the value out of its entry with no new surface. Lists have no such form, which is why this record is needed.

### What the language has today

- **`set`.** `set[T](edit xs: List[T], index: Int, item: T) -> Unit`, with `requires 0 <= index and index < xs.len` and `ensures xs.len == old(xs).len` (`crates/una-check/src/std/prelude_0_2.una:1-6`; `spec/17:161-165`; `docs/spec/14-standard-library.md:53`). Cost row: O(1) when `xs` is held once, O(n) otherwise (`spec/14:185`).
- **An index out of range is a precondition, not a failure.** `set` declares no `fails` clause. The verifier proves its `requires` at each call (`docs/spec/12-verification.md:46`, kind `precondition`). If a run still reaches an out-of-range `set`, which a checked program cannot do, it aborts at the call: in the interpreter with a fault (`machine.rs:5498-5512`), and natively with U8001 (`values.rs:3592-3594`, `:3608-3615`, `:3628-3630`). U8001 ends the run with exit code 3 (`docs/spec/11-dynamic-semantics.md:107`). No program handles it.
- **`at`** never fails and gives `None` out of range (`spec/14:26`, `:77`; `crates/una-check/src/std/prelude.una:112-117`).
- **The verifier's lists.** `List[T]` is an uninterpreted sort with a length function only (`spec/12:90`, `:92`). There is no element term, so no contract states an element's value, and `set`'s contract states only the length. The length frame keeps a list's length through a loop when each update's callee ensures exactly `p.len == old(p).len`, "as `set` does" (`spec/17:120`).
- **Updates in place.** A backend MAY update a uniquely held value in place and move an argument into a call at its last use; none of this is observable (`spec/17:154-155`). An argument moves into the callee only when nothing after the call reads it, on success or on failure (`docs/adr/0072-arguments-that-move-into-the-callee.md:26-29`; `docs/spec/16-native-backend.md:74`). A lambda owns every parameter (ADR 0072, amendment of 2026-10-07, item 1, `0072:76`).
- **Failure keeps `edit` arguments.** A call that fails leaves every `edit` argument unchanged for the caller; effects already performed stay performed (`spec/17:137-138`).
- **Function parameters with effects.** `uses of p` and `fails of p` (`docs/spec/05-capabilities-and-effects.md:163-170`); the program counter of such a parameter's argument (`docs/spec/07-information-flow.md:121-128`).
- **Two patterns for built-in methods.**
  - `Map.update` is a built-in method reached only by method syntax: no name enters scope, and a package function `update` on a `Map` or a type parameter is U1002 (`spec/21:48`, `spec/28:33`). Its stub has no contract (`crates/una-check/src/std/map_0_4.una:1-14`); elaboration writes each call as a lookup, a call of `change` and an insertion (`crates/una-check/src/types/elab.rs:6166`).
  - The methods of dense values resolve by receiver to internal prelude functions "which no name in a program reaches: their contracts are the methods' `requires` and `ensures`, so the verifier proves each shape precondition at the call, and both engines run them by name" (`crates/una-check/src/types/dense.rs:4-7`, table at `:49-51`; for example `dense_array_set` with its `requires`, `crates/una-check/src/std/prelude_0_4.una:79-84`).
- **The name.** `Array.update` already exists and means something else: it applies `each` to every element, in O(n) with n calls (`spec/14:524`). `Map.update` changes the value of one key (`spec/14:306`).
- **Editions.** Edition `0.6` does not exist in code (`manifest.rs:309-335`). A construct lands in the current preview edition (ADR 0139, amendment item 5, `docs/adr/0139-edition-numbering-follows-the-release-that-closes-it.md:203`). A program accepted earlier must keep its result or be rejected with a diagnostic (ADR 0121 rule 4, `docs/adr/0121-the-terms-of-a-preview-edition.md:184-186`). A record that targets an edition has an edition section (ADR 0121 rule 10, `0121:225-230`), and generated clash checks cover new built-in method names by receiver (rule 11, `0121:236`). The precedent for a method gated by edition is `Map.update` in edition `0.4`: U1001 at `m.update(...)`, with advice that names the edition that has it (`docs/spec/13-diagnostics-and-abi.md:477`).
- **Counters.** The native debug runtime counts copies of lists, maps and texts (`values.rs:726-732`). The interpreter counts only the copies made by `append` and `set` (`machine.rs:5464-5478`); card #3290 (open) extends it to every clone site.

## Decision

### 1. Surface

In edition `0.6`, `List[T]` gains one built-in method (D1):

```una
-- edition 0.6
edit xs.update(index: i, change: f)
```

- `xs` is the receiver, taken as `edit`: a place, and the call is the whole expression of its statement (`spec/17 §3` rules 2 and 5). A call without `edit` is U2020; a call that is not a whole statement is U3013.
- `index: Int` and `change: fn(T) -> T`, both labeled, in this order. The type is `Unit`.
- It is a built-in method resolved by the receiver, as `Map.update` is: reached only by method syntax, and no name `update` enters scope (`spec/21:48`). There is no free-function form `update(edit xs, ...)`.
- Its contract and signature are those of an internal prelude function that no name in a program reaches, as the dense methods' are (`dense.rs:4-7`). Its declaration, under a name the implementation chooses:

  ```una
  -- edition 0.6 (internal; reached only as `edit xs.update(...)`)
  --- Replaces the element at `index` of `xs` with `change` of it. `change` is called exactly
  --- once; when it fails, `xs` keeps its value from before the call.
  pub update[T](edit xs: List[T], index: Int, change: fn(T) -> T) -> Unit
    uses of change
    fails of change
    requires 0 <= index and index < xs.len
    ensures xs.len == old(xs).len
  =
    unit
  ```

  This differs from `Map.update`'s stub, which carries no contract (`map_0_4.una:10-14`): a list update needs a precondition that the verifier proves at the call, and the dense pattern gives it with no new elaboration.

Example (not checked: edition `0.6` does not exist yet):

```una
-- edition 0.6
pub kind Edge
  from: Int
  to: Int

--- The adjacency lists of a graph of `size` nodes: the targets of the edges that leave each
--- node, in the order of `edges`. Each edge is one amortized O(1) append, so the whole build is
--- O(size + edges.len).
pub adjacency(size: Nat, edges: List[Edge]) -> List[List[Int]]
=
  var out: List[List[Int]] = []
  for node in 0..<size
    out = out.append(item: [])
  for edge in edges
    if 0 <= edge.from and edge.from < out.len
      edit out.update(index: edge.from, change: fn(targets) -> targets.append(item: edge.to))
  out
```

### 2. Semantics

1. The arguments are evaluated in written order and placed in parameter order, as for any call (`spec/04 §3` rule 5).
2. **Index out of range: a precondition, exactly as `set` (D2).** The `requires` is a `precondition` obligation at each call (`spec/12:46`). A checked and verified program never reaches an out-of-range `update`. If a run reaches one anyway, it aborts at the call before `change` is called: the interpreter's fault and native U8001, with exit code 3 (`spec/11:107`), and the message "`update` at an index outside the list, which its precondition excludes", in the form of `set`'s (`values.rs:3592-3594`). This is not a failure that a program handles: `update` adds no failure of its own.
3. Otherwise `change` is called exactly once, with the element at `index`. On success, `xs` becomes `xs` with that element replaced by the result, and every other binding that held the old list keeps it (`spec/17 §7`).
4. When `change` fails, the call fails with that failure, and `xs` keeps its value from before the call (`spec/17:137`). Effects that `change` performed before it failed stay performed and are in the trace (`spec/17:138`).
5. The meaning is that of reading the element, calling `change` on it and then `set` at `index` with the result, with one difference in cost only (rule 6). Nothing of rule 6 is observable (`spec/17:154`).

### 3. The verifier

1. **Contract.** At each call, the `requires` is proven and the `ensures` becomes a hypothesis, as for any call with an `edit` parameter (`spec/17 §4`, `§5`). No fact about any element is given, since the encoding has no element term (`spec/12:90-92`); this is `set`'s contract, no more and no less.
2. **The length frame.** The `ensures` is exactly `xs.len == old(xs).len`, so a loop whose body updates a list only through `update` and `set` keeps its length (`spec/17:120`).
3. **`change`.** The argument flows into the position `fn(T) -> T`, with the obligations of function types (`spec/12:74`); a lambda takes its result type from that position, and its body's returns flow into it (`spec/12:80`). The stored result is a flow site into `T` with a `refinement` obligation ("the store of `update`", `spec/12:74`; ADR 0119 `0119:186`).
4. **Refined elements and #2998 (D5).** For `Map.update` into a `Map[Text, Pos]`, the lambda's result is never proven today: issue #2998 (open), pinned as the V3 `lambda-result` case with U5001 (`docs/release-gates.md:279`). `List.update` into a `List[Pos]` goes through the same rules, so it will most likely show the same gap **[inference, not run]**. This record takes #2998's answer for lists as it lands, with no list-specific encoding. Cards 1 to 3 do not wait for #2998: the refined-element case is pinned as a known rejection under #2998 until #2998 lands, and is proven from then on. The gap makes a valid program rejected (U5001), never an invalid one accepted.
5. **No new encoding** **[inference]**: the call is a call of a prelude function with a contract, over the existing sort and length function. No `una-smt-2` is needed for this record. The lane S review of the implementation confirms it.

### 4. Effects and capabilities

1. `update` declares `uses of change` and `fails of change`, as `Map.update` and `map` do (`spec/21:47`; `spec/14:40`) (D6). At the call, its effects and failures are those of the argument, and count for the caller (`spec/05:168`). The rules for malformed clauses (U3017 to U3019) and for one error kind (U3009) apply unchanged (`spec/05:164-169`).
2. `change` is a function value. It has no `edit` or `take` parameter (U2021, `spec/17:81`), holds no capability as a value (`spec/17:82`), and runs on the capability bindings where it is written (`spec/05:161`). A function whose `uses` carry a condition is not a value (U3006, `spec/05:160`). So `update` adds no authority: every effect it can cause is an effect the caller already holds and declares.
3. Inside a lambda, a call with `edit` or `take` is U3013 (`spec/17:75`). So `change` cannot update anything in place by an `edit` call: it returns a new value, such as `targets.append(item: x)`, or calls a named function that takes its argument and updates it.
4. **The receiver inside `change`.** An `edit` argument together with any other use of its root binding in the same call is U2018 (`spec/17:72`). This record reads a capture of `xs` by the lambda given as `change` as such a use, so `edit xs.update(index: 0, change: fn(r) -> r.append(item: xs.len))` is U2018. A conformance case pins it (R5). If it were accepted, rule 6 still keeps it correct: a capture holds a reference, so the list is not held once and nothing is lent.

### 5. Information flow

1. **IF-a, the index is `public` (D3).** Where the result of `change` lands reveals the index, so an `index` labeled above `public` is U4001 at the index, as for the dense `set` (`docs/spec/29-numerics.md:362`; ADR 0120 IF4 in its strict form, `docs/adr/0120-the-numeric-foundation.md:875`). This is the stricter rule; a later record may loosen it.
2. **IF-b, the program counter of `change`.** Its body runs under the program counter of the call joined with the top label of `xs`, as the body of `Map.update`'s `change` runs under the map's top label (ADR 0119 IF7, `0119:618`), and as the lambda of an `of` parameter does at the call (`spec/07:123`). `change` is called exactly once whenever the call does not abort, so nothing else decides whether it runs.
3. **IF-c, its argument.** The element given to `change` carries the labels of the element position joined with the top label of `xs` and every label of `index`, as the result of `at` does (`spec/14:61`; `crates/una-check/src/types/call.rs:3435`). Under IF-a, the labels of `index` are `public`.
4. **IF-d, its result.** The result flows into the element position, joined with the program counter, as `set`'s `item` does. An editable binding keeps its declared labels (`spec/17:127-129`), so a result labeled above the element position is U4001; the conformance case `security/edit_flow_generic` pins this for `set` (`tests/conformance/security/edit_flow_generic/src/edit_flow.una:1-12`).
5. **IF-e, final labels.** The rule of final labels for `of` parameters (`spec/07:128`), which names "the `update` of a map", gains "the `update` of a list". The checker chooses the raise of an `of` argument by the prelude name: `(Some("update"), Some(map)) => (OfRaise::Update(map, key()), false),` (`crates/una-check/src/types/effects.rs:713`). The list method needs its own case there, raising by the list's top label; the implementation must not reach the map's case **[inference from reading; not run]**.
6. **Quiet code.** A call that can perform an operation under a raised program counter is marked `quiet` by elaboration (`docs/spec/26-long-running-programs.md:174-178`), as `Map.update`'s call of `change` is (`elab.rs:6136-6157`). The cost difference of rule 6 is time, which the noninterference model leaves out except a `within`'s timing (`spec/26:182`).
7. **Nothing new** in `tcb` or `out_of_model`, and no new `checked`, `trusted` or declassification.

### 6. Ownership and the update in place

1. **The lend.** When the receiver moves into the call, because nothing after the call reads `xs`, on success or on failure (ADR 0072 D1, `0072:26-29`; `spec/16:74`; `spec/17:155`), and nothing else holds the list (reference count 1), the engine moves the element out of its slot and leaves a hole there. It gives the element to `change`, which owns it (ADR 0072 `0072:76`), and stores the result back into the same slot.
2. **What it gives.** Inside `change`, an update of the element, such as `append`, is then in place whenever nothing else holds the element: amortized O(1) for an `append`.
3. **Otherwise, a copy.** When the receiver does not move, or the list is held more than once, the element is read with a kept reference, as `at` does; `change` copies it if it updates it; and storing the result copies the list first, in O(n), as `set` does (`values.rs:3637-3652`). When the caller reads the list after a failure of `change`, the receiver does not move, so the update copies: that is the price of `spec/17 §7` rule 1 under D6.
4. **One decision.** The engine decides to lend once, at the call, and a lent call always stores back into the same list in place. A debug assertion checks it. Without this, a copying store would copy the hole into a list that another holder can read.
5. **Why no code sees the hole.**
   - The caller does not read `xs` after the call, on any path: that is the condition of the move.
   - `change` cannot reach the list: a capture is U2018 (rule 4.4), and in any case a capture holds a reference, so the count is above 1 and nothing is lent (lambdas capture by value, `spec/17:122`).
   - A task copies values at the fork and the join (`spec/16:70`), so it never shares the list.
   - When `change` fails after a lend, the list, hole included, is released whole; by the move condition nothing reads it. Natively the hole is the word `0`, which is not a handle (`values.rs:479-481`, `:484-490`), and `release` skips it (`:645-650`). In the interpreter it is `Value::Unit`.
6. **The interpreter.** A new arm beside `set` in the prelude's `update` (`machine.rs:4488-4491`, `:5483-5517`): the range check with the fault of `set` (`:5498-5512`); the lend when `Rc::get_mut` on the list succeeds; the call of `change` through `self.apply`, as `fold` calls its step (`:4760-4766`); the store with `Rc::make_mut`, which does not copy a list held once. Whether the receiver is given up follows the interpreter's dead-after test (`:1977-1989`), which must count the code a failure of `change` reaches (ADR 0072 D3); card 2 checks whether it does; if not, card 2 makes it count that code before the lend is used.
7. **Native code.** Lowered at the call, as the higher-order prelude functions are (`crates/una-codegen/src/lower.rs:4298-4301`, `higher_order` at `:4429`, `apply` at `:3996`, `stop_on_failure` at `:4716`), with two runtime entries in the pattern of `set` and `set_owned` (`values.rs:3637-3680`): a lend for a receiver that moved, and a read with a kept reference otherwise; and a store, in place for a list held once.
8. **No shape matcher.** Unlike the map half (#3291), which recognizes the steps that elaboration emits for `Map.update`, the list method is one call, and the existing move analysis decides whether its receiver is given up **[inference]**.

### 7. Costs

`spec/14 §5` gains one row in the table of built-in methods (`spec/14:290`), in the fixed form of ADR 0132 rule 23 (`spec/14:169-172`):

| Operation | Cost | Space |
| --- | --- | --- |
| `List.update` | O(1) and one call of `change` when `xs` is held once or given up at the call; O(n) and one call of `change` otherwise | O(1) when `xs` is held once or given up at the call; O(n) otherwise |

- Rule 5 of `spec/14 §5` (`spec/14:164`), "Function parameters", gains "the `update` of a list".
- Rule 6 (`spec/14:165`) gains: "In the `update` of a list held once or given up at the call, `change` receives the element held once when nothing else holds it, so an update of it inside `change` is in place: an `append` is amortized O(1). Otherwise `change` receives a shared element, and its update copies it first, in O(its size)."
- `spec/16:72`, "Which updates", gains the `update` of a list.
- The source of the row is this record (ADR 0132 rule 10).

### 8. Edition `0.6`

1. **In edition `0.6`:** the method of rule 1 exists.
2. **In editions `0.2` to `0.5`:** nothing changes in what they accept. `edit xs.update(index: i, change: f)` means `update(edit xs, ...)` with `update` resolved in scope (`docs/spec/04-functions-and-contracts.md:54`).
   - With no function `update` in scope, it is U1001 at `update` (D4). The diagnostic gains advice that names edition `0.6`, a description that no `una fix` applies: "`update` on a list exists from edition 0.6 (ADR 0149): write `edition 0.6` in ita.una to use it". This follows the precedent of `Map.update` in edition `0.4` (`spec/13:477`).
   - With a package function `update` whose first parameter is a `List`, the call keeps its result, byte for byte.
3. **In edition `0.1`:** `edit` is not a keyword, and gives the U0103 message of v0.1 (`spec/17:8`), as today.
4. **U0103 is not used for this gate.** U0103 is "Reserved keyword not available in the package's edition" (`spec/13:164`), and `update` is not a keyword: it stays an ordinary name in every edition. The gate follows the method precedent of rule 8.2 (D4).

**The edition section (ADR 0121 rule 10):**
- **Words:** none.
- **Clashes:** one, id `0149-list-update-name`. In edition `0.6`, a package function named `update` whose first parameter is a `List`, refined or not, is U1002 at its name, and so is an import of one, since the built-in method would take its method calls silently. The message names the method: "`update` is a built-in method of `List`; rename this function" (the form of `spec/28:33`). A function `update` whose first parameter is a type parameter is already U1002 in edition `0.5` (`spec/21:48`), so it is not a new clash.
- **Migration:** rename the function and its calls. The diagnostic describes the rename; `una fix` applies no edit, as for the clashes of ADR 0119 rule 0.
- **Unsettled points:** none.
- **Trust:** no new `checked`, `trusted` or declassification. The runtime's new entries (rule 6.7) are toolchain growth under ADR 0121 rule 2 (b) (`0121:171-175`): a security review before merge and a listing in the ledger's `trust` field. The changes to `crates/una-rt/src/values.rs` and to the native lowering get an escalated lane S review (Cards).
- **Security:** §5; nothing new in `tcb` or `out_of_model`.
- **Generated clash checks:** the name `update` on the receiver `List` is a new built-in method name (ADR 0121 rule 11, `0121:236`), so the ledger entry and a generated U1002 case are required.

### 9. Decisions of the Owner (decision 147)

The Owner accepted option (a) for each of the six questions of the proposal. The rejected options are in "Alternatives considered".

- **D1. Built-in method.** `update` is a built-in method of `List`, reached only by method syntax, with the cost row `List.update` and U1002 for a package function `update` on a `List` in edition `0.6`. It has one spelling, as `Map.update` has (rule 1; §8).
- **D2. An index out of range is a precondition.** It is proven at each call, and a run that reaches one anyway aborts with U8001, exactly as `set` does (`spec/17:163`; `values.rs:3628-3630`) (rule 2.2).
- **D3. The index is `public`.** A labeled index is U4001 (IF-a), as for the dense `set` (§5.1).
- **D4. U1001 in editions `0.2` to `0.5`,** with advice that names edition `0.6`, as `Map.update` had in edition `0.4` (`spec/13:477`) (rule 8.2).
- **D5. Land with #2998 pinned.** Cards 1 to 3 land when edition `0.6` opens, with the refined-element case pinned as a known rejection under #2998 until #2998 lands, then proven (rule 3.4).
- **D6. `change` may have effects and failures:** `uses of change` and `fails of change`, as `Map.update` (rule 4.1). When the caller reads the list after a failure, the update copies (rule 6.3).

## Soundness argument

- **Contract.** The `requires` is proven at each call, so in a verified program the index is in range whenever `update` runs. The `ensures` holds of the result by rule 2.3: one element is replaced, so the length is unchanged.
- **Failure.** Rule 2.4 is `spec/17 §7` rule 1 for an `edit` argument. The lend never breaks it: it happens only when no code that a failure reaches reads `xs` (rule 6.1), so the old value is not needed on that path.
- **The hole.** By rule 6.5, no reader of the list exists from the lend to the store, and on failure the list is released whole. The release of a hole is a no-op in both engines.
- **Labels.** IF-a to IF-d give `update` no flow that `at` followed by `set` lacks, with the index held to `public`.

## Complexity

n is the length of `xs`; s(e) is the size of the element at `index` (`spec/14:161`); c is the cost of one call of `change`.

| Case | Time | Space |
| --- | --- | --- |
| `xs` held once or given up, element held only by `xs` | O(1) + c, and an `append` inside `change` amortized O(1) | O(1), plus what `change` allocates |
| `xs` held once or given up, element held elsewhere too | O(1) + c, and an update inside `change` copies the element, O(s(e)) | O(s(e)) for that copy |
| `xs` held by another binding | O(n) for the copy of the list, + c, and the element is shared, so O(s(e)) for its update | O(n) + O(s(e)) |
| The decision to lend | O(1): one reference count, after the move analysis that already runs (`spec/16:74`) | none |

Variant c rewritten with `update`: N appends to one row cost O(N) amortized in total, against O(N²) today. N appends spread over k rows cost O(N + k) amortized. The verifier's cost is that of one call with a precondition and a postcondition.

## Diagnostics

- **U1001**, editions `0.2` to `0.5`: `xs.update(...)` with no function `update` in scope, with the advice of §8.
- **U1002**, edition `0.6`: a package function `update` whose first parameter is a `List`, or an import of one.
- **U2020 / U3013**: a call without `edit`, or one that is not a whole statement.
- **U5001**: an index not proven in range (`precondition`), with a counterexample.
- **U4001**: an `index` labeled above `public` (IF-a); a result of `change` above the element position (IF-d).
- **U4002 / U4003**: effects or failures of `change` under a program counter they exceed (`spec/07:121-128`).
- **U2018**: a capture of the receiver in `change` (rule 4.4).
- **U8001**: a run that reaches an out-of-range `update` anyway.

## Consequences

- **Easier.** Growing a list held as a `List` element is linear: grouping into `List[List[T]]`, adjacency lists, buckets by index. The form mirrors `Map.update`, so the guide teaches one pattern for both containers once the map half lands.
- **Harder.**
  - One more built-in name. In edition `0.6`, a package function `update` on a `List` must be renamed (U1002).
  - `update` on `List` changes one element, while `Array.update` changes every element (`spec/14:524`). The guide and the reference state this difference next to both methods.
  - `change` cannot make `edit` calls (U3013). A nested update in place, such as setting an element of an inner list, goes through a named function that takes the inner list and returns it, called from the lambda, which hands it its owned parameter (ADR 0072 amendment items 1 and 3, `0072:76`, `:78`).
- **Deferred.**
  - A proof that `change` keeps a refined element (#2998, D5).
  - A labeled index: D3 keeps it `public`; a later record may admit one.
  - Paths into elements, lenses, and move-out rules (Alternatives).
- **The specification.** The spec changes listed in the header land with the implementation (card 4, after cards 2 and 3 merge), not with this record. Until then `docs/spec` does not describe `List.update`.
- **Follow-up.** A lane S card checks whether a `secret` index into a `public` list's `set` is refused today. No conformance case pins a labeled index for the list's `set` (none was found in `tests/conformance/security`); `set` is not in the table of labeled prelude functions (`call.rs:3294-3419`), and its stub body is `unit`. If such an index is accepted today, that card is a finding of its own.
- **Unchanged.** Every program of editions `0.1` to `0.5` keeps its result. The guide text that shows `update` for lists waits until the implementation merges, so planned work is never presented as shipped.

## Alternatives considered

### The form

| Option | Cost of n appends to one inner list | New surface | Verdict |
| --- | --- | --- | --- |
| **A. `List.update`** (this record) | O(n) amortized | one built-in method, edition `0.6` | chosen |
| **B. Do nothing:** `const row = xs.at(index: i).or_else(default: [])`, then `edit xs.set(index: i, item: row.append(item: x))` | O(n²): each append copies the row, O(its length) | none | rejected: quadratic where a linear form exists (Owner, 2026-10-06) |
| **B'. Do nothing, swap out by hand:** `set` the slot to `[]`, append, `set` it back | O(n²) natively until #3302 lands; linear after that **[inference, not measured]** | none | rejected as the answer: two extra `set`s per update, an easy pattern to get wrong, and its cost depends on code shape |
| **C. The same method named `modify`** | O(n) amortized, as A | one built-in method | rejected: decision 132 names it `update`, which mirrors `Map.update` and `HashMap.update`; `modify` would be a second word for one idea |
| **D. A general lens or element path,** such as an `edit` place into an element (`edit xs[i].push(...)`) or composed accessors | O(n) amortized; O(depth) per access through nested paths | new place syntax, element places in `spec/17 §2`, an element term in the encoding (`spec/12:90-92` has none) | rejected: a second way to update, against one syntax (Owner, 2026-12-04); a larger change to the affine rules and the verifier than the problem needs |
| **E. Move-out and put-back rules** (`take` from an element) | O(n) amortized | changes `spec/17 §3`: `f(take r.f)` is U2020 today (`spec/17:66`) | rejected: it needs its own record, and A covers the cases of #3026 without it |
| **F. An engine optimization of `at` then `set`** | O(n) amortized in some code shapes, O(n²) in others | none | rejected: the cost would depend on how the code is written, and no cost row could state it |
| **G. Persistent vectors** | O(log n) per update of a shared list | none, a representation change | rejected as by ADR 0119 (`0119:713`): a list held once is already O(1) in place |

### The options of decision 147 not chosen

- **D1 (b): a prelude function `update`,** also callable as `update(edit xs, ...)`, as `set` is, with the cost row `update`. Rejected: the name `update` would enter every edition `0.6` module's scope, where a module's own `update` shadows it silently (`docs/spec/10-static-semantics.md:201`), so `xs.update(...)` would reach the module's function instead; and it gives two spellings of one call.
- **D2 (b): an explicit failure,** such as `fails IndexError`, that the caller handles. Rejected: every caller would need a handling clause, `update` would get a different contract from `set`, and the error kind would combine with `fails of change` under the U3009 rules.
- **D2 (c): silence out of range** (do nothing). Rejected: it hides a bug.
- **D3 (b): admit a labeled index,** raising the element position of the list by every label of the index. Rejected for now: the `public` rule is the stricter one, and a later record can loosen it.
- **D4 (b): U0103 in editions `0.2` to `0.5`.** Rejected: U0103 is for reserved keywords (`spec/13:164`), and `update` is not one, so this would give U0103 a second meaning.
- **D5 (b): wait for #2998 before card 1.** Rejected: the gap rejects a valid program (U5001) and never accepts an invalid one, and most uses (`List[List[T]]`) have no refined element.
- **D6 (b): a pure, non-failing `change` only.** The lend would then be possible whenever the list is held once. Rejected: `update` would differ from `Map.update`, and effects would need a second form.

## Conformance tests

Each case runs in both engines: the interpreter, and a built executable compared by `crates/una-cli/tests/native.rs`. Outputs, failures and traces must be equal (`spec/16 §5`). No snippet below has been checked: edition `0.6` does not exist, so the implementation card writes and checks each one.

**Edition `0.6`, must accept:**
1. **Basic.** Variant c rewritten: `edit rows.update(index: 0, change: fn(row) -> row.append(item: turn))` in a loop; the output equals the variant written with `at` and `set`.
2. **Length frame.** A loop that updates a list only through `update`; after the loop an index below the starting length is proven in range (`spec/17:120`).
3. **Precondition from a guard.** `if 0 <= i and i < xs.len` before the call is enough; no U5001.
4. **Effects.** A `change` that prints, in a function that declares the capability; the trace has the event once, in order.
5. **Failure, read after.** A `change` that appends and then fails, the failure recovered with `if error use` (`docs/spec/06-errors.md:31`), then the list printed: it is the list from before the call. This pins that the receiver does not move and no lend happens.
6. **Failure, dead after.** The same with `if error pass` (`spec/06:30`) and nothing reading the list on that path: the debug runtime's fault count is unchanged and reference counts balance (no double release, no leak).
7. **Shared list.** `const keep = rows` before the update: `keep` is unchanged afterwards, and the copy counters show exactly one list copy.
8. **Shared element.** The same inner list stored at two indices; updating one leaves the other unchanged.
9. **Generic.** `update` inside a function generic in `T`.
10. **Raised program counter.** `update` under a branch on a labeled condition, so the `quiet` path runs, with a `change` that performs no operation.
11. **Tasks and loops.** `update` inside a `together` task, and inside a `for ever` whose `on stop` reads the list.
12. **Refined element.** `List[Pos]` with `fn(n) -> n + 1`: pinned to #2998's answer (proven once it lands; until then a known rejection with its card, as V3 is, `docs/release-gates.md:279`).

**Edition `0.6`, must reject:**
- R1. An index not proven in range: U5001 (`precondition`) with a counterexample.
- R2. `xs.update(...)` without `edit`: U2020. The call inside a lambda body or an expression: U3013.
- R3. A `change` of the wrong type, such as `fn(Int) -> Text`: a type error.
- R4. A `change` whose error kind differs from the caller's own `fails E`: U3009.
- R5. A `change` that captures the receiver: U2018 (rule 4.4).
- R6. An `index` labeled `secret`: U4001 at the index (IF-a).
- R7. A `change` that returns a `secret` value into a `List[Int]`: U4001 (IF-d).
- R8. A `change` that prints under a `secret` top label of the list: U4003 (IF-b).
- R9. A package function `update(xs: List[Int], ...)`, and an import of one: U1002.

**Editions `0.2` to `0.5`:**
- `edit xs.update(index: 0, change: f)` with no function `update` in scope: U1001 with the advice of §8.
- A package with its own `update(edit xs: List[Int], index: Int, change: fn(Int) -> Int)` keeps its result byte for byte. The edition test (`crates/una-cli/tests/editions.rs`) gains the pair `0.5` to `0.6` with this package as a `Stricter` entry citing the clash id, and a `New` package for the method (ADR 0121 rule 11).

**Runtime unit tests:**
- The interpreter's out-of-range fault at the call, beside `a_set_outside_the_list_faults_at_the_call` (`machine.rs:5525`).
- The native abort with U8001 at the call site, and the store into a hole releasing nothing.

**Scaling (ADR 0132 rules 16 to 22):**
- **Counters, every pull request.** In `crates/una-cli/tests/std_lists_scaling.rs`: test 1's program at 3,200 and 32,000 turns, one row and 64 rows round robin; list copies equal at both sizes, by the native counter (`values::copies`, `values.rs:726-732`) and the interpreter's counter (card #3290). Test 7's program: copies grow with n (`assert_count_growth`).
- **Timed, nightly only.** The same programs at two sizes 10x apart, ratio 10, threshold 30 ("amortized O(1), n calls", ADR 0132 `0132:98`), marked `#[ignore = "std timing scaling: run by the nightly release gates"]` (rule 18, `0132:89`).

## Cards

Card numbers are given when the cards are filed. None starts before this record is on `main`.

1. **`List.update` in the checker and the verifier, edition `0.6`.** The built-in method, the internal prelude function and its contract, the U1001 advice and U1002 clash, the label rules IF-a to IF-e, the ledger entry, the edition test pair. Lane S (IFC rules of una-check, una-verify). Depends on the card that opens edition `0.6`; its refined-element case is pinned under #2998 (D5).
2. **The interpreter.** The arm of rule 6.6, the lend, the conformance cases in the interpreter, the interpreter halves of the counters. Lane S (una-interp). Depends on card 1 and on #3290.
3. **Native code.** The lowering and the two runtime entries of rule 6.7, their FFI exports, the native halves. Lane S (FFI); `values.rs` and codegen escalated. Depends on card 2.
4. **Spec and guide.** The text of §7 and §8 in `spec/14`, `spec/16`, `spec/17`, `spec/07` and `spec/13`, and the guide's per-index growth pattern. Starts only when cards 2 and 3 have merged.
5. **Lane S check of a labeled index into the list's `set`** (Consequences, Follow-up). Independent of cards 1 to 4.

## Not verified at acceptance

- Nothing was run for this record: no `una`, `cargo` or Z3. Every snippet is unchecked; the implementation cards (1 to 3) write and check each.
- The timings of #3026 come from that issue's comment, one run each on a loaded machine. The scaling tests of the implementation measure the new form.
- The implementation checks each of these before relying on it; where a check fails, the card changes its design and its record says so:
  - card 1 checks whether the checker reports U2018 for a capture of the receiver in `change` (rule 4.4; R5); whether it does today for `Map.update` is not known;
  - card 1 checks whether an internal prelude function of the dense pattern accepts `uses of` and `fails of` clauses (the map stub has them, `map_0_4.una:11-12`);
  - card 1 checks that the list method does not reach the map's `OfRaise::Update` case (IF-e);
  - card 2 checks whether the interpreter's dead-after test counts the code a failure reaches (rule 6.6);
  - card 5 checks how a labeled index into the list's `set` is checked today.
- "No new encoding" (rule 3.5) and "no shape matcher" (rule 6.8) are inferences from reading; the lane S reviews of cards 1 and 3 check them. That `List.update` into a `List[Pos]` shows the #2998 gap (rule 3.4) is an inference, not run.
