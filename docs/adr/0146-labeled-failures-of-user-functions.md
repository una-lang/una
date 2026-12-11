# 0146. Labeled failures of user functions, `fails <label> E`

- Status: Accepted by the Owner on 2026-12-10 (decision 84)
- Decision 84, item 2: every recommended answer. Questions 1 to 5 are answered and written in below as rules 13 to 17: card 1 (the construct) is held until card 2 (T6 re-proven in F1 with declared failure labels) and a hunt family with concurrent and cross-package shapes land; a payload is never more secret than its fields declare; no labeled failures through function values in edition `0.6`; tests may observe labeled failures; `fails internal E` is the one syntax. Task roots are refused, not given a labeled rule (rule 6).
- Date: 2026-12-10 (proposed and accepted the same day)
- Deciders: the Owner (decision 84), on a proposal written from gap 2 of the language gaps found by the covenant example of 2026-12-10. An adversarial review of 2026-12-10 (verdict `changes_requested`; findings F-H1, F-H2, F-M1 to F-M3 and X-L1) is folded in: the task roots of rule 6, the packages and editions of rule 11, the timing rule 12, the payload join of rule 2, and the order of rule 13. The stricter design was taken each time.
- Target: edition `0.6`. Depends on the card that opens edition `0.6` (`Edition` in `crates/una-project/src/manifest.rs` ends at `V0_5`): ADR 0142's first construct (#1596, R0.6.5) or arena card #82 or #906 (R0.6.1), whichever lands first. The construct is listed in the edition `0.6` ledger of ADR 0121 rule 10 and under the changelog heading of ADR 0121 rule 6 for edition `0.6`. Card 1 also depends on card 2 (decision 13).
- Related: ADR 0006 (one error kind per function), ADR 0062 (`fails of p`), ADR 0085, ADR 0087, ADR 0090, ADR 0094, ADR 0098 (labeled failures of operations and policies), ADR 0116 and its amendment of 2026-12-09 (#2866, failure labels in timing labels), ADR 0117, ADR 0121, ADR 0144 (the stabilizing record).
- Specification: changes with card 1, not with this record:
  - `spec/02 §3`, the `fails` clause;
  - `spec/07 §3` rule 3 and `§7` rule 4;
  - `spec/10 §5` and `§13.1`, including §13.1 item 5 ("no program the checker accepts tells the corrected rules from the ones of §4 and §5"), which this record makes false for edition `0.6`;
  - `spec/19 §3` rule 2 and `§6`, `spec/27 §5` and `§6`, `spec/26 §7`, `spec/31 §1`: the task roots of rule 6 and the timing rule 12;
  - the `una.core/1` export (rule 11);
  - `spec/13 §4`, messages only;
  - the formal model F1 (`formal/UnaFormal/F1/LTyping.lean`), with card 2.

## Context

Every host input of the example is `internal`. A `fail BelowFloor(...)` under a branch on the figures is U4002: "this `fail` depends on `internal` data, so its failure would reveal it; return a labeled value instead of failing".

What the sources say:
- **Rule.** `docs/spec/07-information-flow.md` §3 rule 3: "`fail` and handling clauses that fail are allowed only when `pc = public` (U4002). Code that must branch on labeled data returns a labeled value instead of failing." §3 rule 4: a call is allowed under `pc` only if `pc ⊑ bound(f)`, and `bound(f)` is `public` if `f` can fail.
- **Observable channel.** `spec/07 §1`: "failure variants and payloads" are observable channels of T6, termination-insensitive noninterference.
- **Formal rules.** `docs/spec/10-static-semantics.md`:
  - T-Fail (§5) has the premise `pc = ⊥`.
  - §13.1 (ADR 0087) writes a failure with the label of what decides it, `F^ℓ`. In T-Call and T-App that label is `⊥`, "since a function's own failure is decided at the public program counter".
  - T-Let, T-Attempt and T-Handle, as corrected there, run the continuation, the `Result` and the handler under `pc ⊔ ℓ_F`.
- **The formal model has the same shape.** In `formal/UnaFormal/F1/LTyping.lean`:
  - `Eff.fails : Option LExpr` carries a failure label;
  - `fail` and `raise` require `p.le pc .bot`;
  - a lambda body requires `p.le ε.failLabel .bot`.

  T6 is proven for that model.
- **Labeled failures exist, but not for user functions:**
  - host operations: `spec/07 §7` rule 4, ADR 0085;
  - policy calls: ADR 0090, ADR 0098, `spec/10 §13.3` and `§13.4`;
  - operations through a `gives` binding: ADR 0094 rule 2, "a labeled failure passed on is a failure at the program counter joined with the label".

  `attempt` then gives a labeled `Result`, `if error use` runs under the label, and `if error pass` and `if error fail` are U4002 above `public`.
- **Grammar.** `spec/02 §3`: `clause = ... | "fails" upper_ident NEWLINE`. One `fails` per header (U0102), so a function has one error kind (ADR 0006).
- **Related rules:**
  - ADR 0062 E1 and E5: `fails of p`. Inside the callee, calling `p` is allowed only at the public `pc`.
  - ADR 0116 IF1 and IF2: `fail` inside `for until c` and `stop` under a raised `pc` are U4002.
  - `spec/26 §2` rule 2: `step` and `on_stop` must not declare `fails`, and `init`'s failure ends the run as `main`'s does (U6001).
  - `spec/31`: the `serve` entry point is `pub handle(request: internal Request) -> internal Reply`, with no `fails`.
- **Search.** No accepted ADR, spec section or plan gives a user function a failure label. `git grep` on `docs/` found labeled failures only for operations and policies.

So the gap is real and by design: in the current model, a user function's failure is public, so it may only be decided at the public `pc`.

## Options

| Option | Soundness | Decidability | Cost | Notes |
| --- | --- | --- | --- | --- |
| **A. A labeled failure clause**, `fails internal E` | Sound when every observer of the failure reads it at `ℓ_F` or above. The rules are the §13.1 rules with `ℓ_F` from the header in place of `⊥`. T6 must be re-proven in F1. | Lattice checks only. No solver. | Linear in the program. | Generalizes an existing mechanism. No existing program changes verdict. |
| **B. Status quo: return a labeled value** | Sound, and proven by today's T6. | n/a | None. | Callers are not forced to handle the refusal. A chain of validators cannot use `if error pass`. |
| **C. A `trusted` policy that declassifies the verdict** | Sound relative to the policy, but it releases the pass/fail bit to `public`. | Decidable. | A trusted module. | Breaks honest completion: it adds a declassification. |
| **D. Label host input `public`, or exempt the `fail`** | **Unsound.** Whether the function fails reveals the branch. | n/a | n/a | Rejected. |
| **E. Label only the payload** | **Unsound.** Whether the failure happens is itself the leak. | n/a | n/a | Rejected. |

## Decision: option A in edition 0.6; option B documented now as the idiom of editions 0.3 to 0.5

**Rules (edition 0.6):**
1. **Syntax.** `clause = ... | "fails" [ label ] upper_ident NEWLINE`, with `label` the label of `spec/07 §2` (`internal`, `secret[PII]`). There is no new word. Without a label, `fails E` means `fails public E`, which is today's rule. A label with a symbolic part (a type parameter's) is U4002 at the clause: a symbolic program counter already forbids failures (`spec/07 §7`).
2. **T-Fail.** In a function declaring `fails ℓ_F E`, `fail C(ā)` requires `pc ⊑ ℓ_F` (U4002 otherwise). Each argument, **joined with `pc`** (`spec/07 §3` rule 2: values produced under a raised `pc` carry it), flows into its field's declared type (U4001), unchanged. So a `fail` under an `internal` branch needs fields declared `internal` or above. The failure is `E^{ℓ_F}`. A payload is never more secret than its fields declare (rule 14).
3. **T-Call.** A call of `f`, whose failure is `E^{ℓ_F}`, is allowed under `pc` when `pc ⊑ ℓ_F` and `pc ⊑ bound_eff(f)`. Its failure label is `ℓ_F`, in place of the `⊥` of `spec/10 §13.1` item 1. `bound(f)` no longer meets with `⊥`: it meets with `ℓ_F`. `ℓ_F` is always the callee's declared label, read as rule 11 says.
4. **Downstream: the existing corrected rules, unchanged.**
   - T-Let: the rest of the block after a call or `fail` that can fail at `ℓ_F` runs under `pc ⊔ ℓ_F`. So an effect after it at a lower sink is U4003 or U4002.
   - T-Attempt: `attempt` gives `Result[τ, E]^{ℓ_F}`.
   - T-Handle: `if error use` runs under `pc ⊔ ℓ_F`, and its value is raised by `ℓ_F`.
5. **Passing a failure on.** `if error pass` and `if error fail` in a function declaring `fails ℓ_G G` require `ℓ_F ⊔ pc ⊑ ℓ_G` (U4002 otherwise).
6. **Roots that observe failures stay public.** Code whose failure reaches the host, the console, or the scheduler of tasks has a public failure label, whatever the enclosing function declares. There are two kinds of root.
   - **Functions.** A function whose failure reaches the host or the console must declare a public failure: U4002 at a labeled `fails` clause. These are:
     - `main`, whose failure is printed by U6001;
     - `init` of a `drive` module;
     - handler operations, whose failure is their operation's contract (`spec/07 §7` rule 4).

     `step`, `on_stop` and `handle` of `serve` already cannot fail.
   - **Task roots** (refused, not given a labeled rule). These are checked as if the enclosing failure label were `public`:
     - the body of each branch of `together`;
     - the body of `together for`;
     - the body of each branch of `first of`;
     - the body of a `start`ed task, including a task of `serve` that holds reply rights (`spec/31 §1` rule 3 item 5).

     Inside a task root, a `fail` under a `pc` above `public` is U4002, as today; and a call whose failure is labeled above `public` is U4002 at its handling clause when that clause is `if error pass` or `if error fail`, or at the call when no clause handles it. The failure must be handled inside the root, with `attempt` or `if error use`, which raise the rest of the root's code by `ℓ_F` (T-Let) without ending it. So every failure that ends a task is decided at the public `pc`, which is the premise of `spec/19 §3` rule 2: which tasks a failure cancels (`spec/19 §6` rule 3), whether an ordered run's later siblings run at all, whether a `serve` task's reply is `500` or `503`, which branch of `first of` can win (a failing branch cannot, `spec/27 §6`), and which failure is "the lowest-indexed" when all fail, all depend on public data only.

     A labeled rule for task roots (a failure of a task at `ℓ_F` that raises the join of its siblings' effects and the reply by `ℓ_F`) is not adopted: it would need a soundness argument over cancellation and schedules that F1 does not model, and it would put a labeled bit into the `500`/`503` status that a peer reads. Refusal is the stricter design.
   - **Not roots.** The body of a `within` is sequential: its failure passes on through rule 5, and its timing is rule 12's. A lambda's body has a public failure label, as in F1 (`p.le ε.failLabel .bot`): `if error pass` of a labeled failure in a lambda is U4002.
7. **Function values.** A function that declares a label above `public` cannot flow into a function type, which has only `fails E`. That flow is U4001 at the argument. A function with a `fails of p` clause may not also declare a labeled `fails` (U4002 at the clause). Labeled failures through function values are left to a later record (rule 15).
8. **Tests.** `do` lines run at `pc = ⊥`. An `expect fails V` observes the failure for the test harness, and `expect` lines are exempt from label checks (`spec/07 §4`, `§7` rule 6). So a test may observe a labeled failure.
9. **`stop` and `for until`** (ADR 0116 IF1 and IF2) are unchanged. `stop` is not a failure, and the later iterations' effects are what it decides.
   - `fail` inside `for until c` under `pc ⊔ ℓ(c)` follows rule 2: it is allowed when `pc ⊔ ℓ(c) ⊑ ℓ_F`.
   - `stop` keeps IF2 whatever the function's failure label.
10. **No inference.** A failure label is never inferred, including for private functions. No clause means `public`.
11. **Across packages and editions.** `ℓ_F` is part of a function's exported header.
    - **The export.** `una.core/1` gains an additive key for the failure label (as ADR 0094 rule 8 added `gives`). For a package of edition `0.6`, the key is emitted for every function that can fail, `public` included. For packages of editions `0.3` to `0.5` it is not emitted, so their Core export stays byte for byte as rule 16 of ADR 0144 (the stabilizing record) requires; there it means `public`, which is the only label those editions can declare (U0101 otherwise). Wherever the interface is digested or compared, the key is part of it.
    - **Every call site applies the callee's declared `ℓ_F`,** whether the checker reads the callee's header from the dependency's source or from an exported interface (which one it does is not settled here; card 1 establishes it). An interface of an edition `0.6` package that lacks the key is refused as malformed; it is never read as `public`.
    - **Older callers.** A call from a package of edition `0.5` or earlier of a function whose declared `ℓ_F` is above `public` is U4002 at the call, whatever clause handles it, `attempt` included. The message names edition `0.6`. The `0.5` checker is not taught the new T-Call; it refuses. No program that exists today makes such a call (no function can declare a label before `0.6`), so no verdict of editions `0.3` to `0.5` changes.
12. **Timing labels** (the shape of #2866, ADR 0116 amendment of 2026-12-09). Whether `f` fails early decides how long the code that calls it runs, so whether a deadline cuts a later interruptible operation, and which branch of `first of` finishes first. So the timing label `τ` of any code that can reach a call of a function declaring `fails ℓ_F E` joins `ℓ_F`, whether or not the failure is handled. The checker's timing summaries carry, beside each node's label and its reachable listed operations, the join of the failure labels of the functions it reaches, closed in the same pass over the strongly connected components. A call of a function value already has `τ = ⊤` (IF5 item 4, the node `Λ`). The existing checks then apply unchanged with the raised `τ`:
    - IF8's U4001 at a `for ever within` and at `[drive]`: `τ ⊑` the declared failure label of each listed operation the body can reach (`internal` for `Http` and `acquire`, `public` for `HttpServer.next`), and IF8's U4003 timing floor on each argument;
    - the U4001 at a `within` (ADR 0117 IF2, item 4 of the amendment);
    - the race timing floor of `first of` (ADR 0117 IF3), and item 6 of the amendment for `acquire`.

    The join may duplicate what IF5 already gives through the branches inside `f`; it is stated so that the bound does not rest on how `f` decides its failure (through a callee, a handler or a loop).

13. **Order of the cards** (question 1). Card 1 is held until card 2 lands: F1 with declared failure labels and T6 re-proven. It also needs, before it merges, the hunt family with concurrent and cross-package shapes and the amendment of `spec/10 §13.1` item 5. This is the stricter order. `spec/10 §13.1` item 5 says no accepted program tells the corrected rules from the old ones; this record ends that, and F1's T6 covers labeled failures only for operations and policies today. Landing card 1 in preview with the report marking "accepted on the checker's rules alone", as ADR 0094 did for `gives`, is not adopted for a lane S information-flow rule of this reach.
14. **Payloads** (question 2). A payload is never more secret than its fields declare (rule 2). A payload is not raised by `ℓ_F`: the kind declares its fields' labels where readers see them.
15. **Function values** (question 3). Labeled failures through function values (`fn ... fails ℓ E`, `fails of p`) are excluded in edition `0.6` (rule 7). A later record can add them with subtyping on `ℓ_F`.
16. **Tests** (question 4). Tests may observe labeled failures (rule 8), following the existing exemption of `expect` lines.
17. **One syntax** (question 5). `fails internal E`, with the label before the kind as in a type, is the one syntax. It is the label syntax of `spec/07 §2`, and there is no other form.

## Edition

**Edition 0.6.** In editions 0.1 to 0.5, a label after `fails` is U0101, and the message names edition 0.6, as ADR 0142 does for its forms.

The section that ADR 0121 rule 10 requires:
- **Words:** none. `fails` already exists, and labels are already words.
- **Clashes:** none. No program accepted in edition `0.5` is rejected in edition `0.6`, and no result changes: an unlabeled `fails E` is `fails public E`, which is today's rule, and the task roots of rule 6 already require a public failure today. Rule 11's U4002 for an older caller reaches only calls of a `0.6` function with a labeled failure, which no existing program makes.
- **Migration:** none needed. A program that returns a labeled verdict (option B) stays valid.
- **Unsettled points:** none at merge: card 2 (F1) lands before card 1 (rule 13).
- **Trust:** no new `checked`, `trusted` or declassification.
- **Security:** rules 2 to 7, 11 and 12 are information-flow rules. `out_of_model` is unchanged. F1 does not model tasks, timing or packages (to be confirmed by card 2); for those constructs the guarantee rests on rules 6, 11 and 12, the conformance twins and the hunt, and the report lists labeled user failures in those positions as "checked by the checker's rules", not "proven".

## Soundness argument

Let an observer sit at label `l`. Two runs differ only in inputs above `l`. Take a function declaring `fails ℓ_F E`.
1. **`ℓ_F ⊑ l`.** Every `fail` and every failing call in the function happens under `pc ⊑ ℓ_F ⊑ l` (rules 2 and 3), so its decision depends only on data at or below `l`. The two runs fail at the same point with the same variant. The payload flows into fields at their declared labels: a field above `l` may differ, and the observer reads it at its label.
2. **`ℓ_F` not below `l`.** Every place that observes the failure reads it at `ℓ_F` or above:
   - `attempt` labels the `Result` by `ℓ_F`;
   - `if error use` raises `pc` and its value by `ℓ_F`;
   - the rest of the block runs under `pc ⊔ ℓ_F` (T-Let), so no effect at a sink below `ℓ_F` depends on whether the failure happened;
   - `if error pass` and `if error fail` raise the caller's failure label to at least `ℓ_F` (rule 5);
   - the roots that print or export a failure (rule 6) require `public`;
   - function values and lambdas cannot carry a labeled failure (rules 6 and 7);
   - a task root (rule 6) never ends with a failure above `public`, so cancellation, the order of an ordered run, the `500`/`503` reply and the choice of a `first of` result are functions of public failures only (below);
   - a caller in another package applies the declared `ℓ_F`, and a caller of an older edition is refused (rule 11);
   - the timing of code that reaches the call carries `ℓ_F` (rule 12).

   So nothing at `l` depends on the failure.
3. **Concurrency.** `spec/19 §3` rule 2 rests on "failures happen under a public program counter". Rule 6 keeps that premise true for every failure that reaches a task boundary: a labeled failure is either handled inside the root, where it only raises the root's own continuation by `ℓ_F` (point 2), or it is U4002. Which tasks are canceled (`spec/19 §6` rule 3), whether later siblings of an ordered run start, the status of a `serve` reply (`spec/31 §1` rule 3 item 5), and which branch of `first of` can win or which failure is the lowest-indexed (`spec/27 §6`) are then decided by public failures, as today. The effects of a branch after a handled labeled failure run under `pc ⊔ ℓ_F`, so T-Let and U4003 keep them off sinks below `ℓ_F`.
4. **Packages and editions.** Points 1 and 2 use `ℓ_F` at every call. Rule 11 makes that true across packages (the label is in the exported header and is never defaulted to `public` for a `0.6` interface) and across editions (an older caller cannot call such a function at all). So no caller reads a failure decided at `ℓ_F` as public.
5. **Timing.** Timing is outside T6 (`spec/07 §1`), but editions `0.4` and later check timing labels at deadlines and races. With rule 12, `τ` of code that reaches the call is at least `ℓ_F`. IF8, the `within` check and IF3 compare `τ` with the bound of each interruptible operation and with the race's sinks, so whether a deadline cuts an operation, or which branch of a race wins, is at or above every label it depends on, as #2866 argues for the operations' own failure labels.

This is the argument that T6 already has for `F^ℓ` of host operations and policies in `spec/10 §13.1`, with `ℓ_F` declared instead of computed. In F1, the change is:
- `fail` and `raise` take the premise `p.le pc ℓ_F`, in place of `.bot`;
- a function type carries `ℓ_F`;
- `call` passes `some ℓ_F` into `Eff.fails`.

That is the shape `Eff.fails : Option LExpr` already has. It is proof work, comparable to #563 for operation labels, and **it is not done**. Until it is, the guarantee is "checked by the checker's rules", not "proven".

Termination stays outside the model (`spec/07 §1`), as today.

## Complexity

- **Option A.**
  - **Checking:** O(1) lattice operations per `fail`, per call that can fail and per handling clause. A join or `⊑` costs O(c) in the number of declared categories. Rule 6 adds O(1) per task construct (its root is checked with a public enclosing label). Rule 11 is one lookup per call. Rule 12 adds one label to each node of the timing summaries, joined in the existing pass over the strongly connected components: O((V + E) · c), so the scaling tests (`timing_scaling`, `limit_scaling`, `conc_scaling`) stay linear.
  - **Program cost:** O(n · c) for a program of size `n`.
  - **Fixpoints and solver:** no new fixpoint, since labels are declared, not inferred, and no solver.
  - **Space:** one label per function.
- **Option B:** none.
- **Option C:** one policy call per release, O(1).

## Diagnostics

- **U0101**, editions up to 0.5, at the label after `fails`. The advice names edition 0.6. There is no mechanical repair.
- **U4002**, existing code, with new messages:
  - a `fail` or a failing call under a `pc` above the declared `ℓ_F`: "this `fail` depends on `secret` data, above the `internal` that `fails internal E` declares". Repair: raise the clause's label, cost 0, shown as an edit of the clause.
  - `if error pass` or `if error fail` of a failure above the enclosing `fails` label: "the failure of `assess` is `internal`; declare `fails internal E`, or handle it with `attempt`".
  - a labeled `fails` on `main`, `init` or a handler operation: "the failure of `main` is printed, so it must be `public`".
  - a labeled `fails` together with `fails of p`.
  - a labeled failure that would end a task root (rule 6): "the failure of `assess` is `internal`, and it would end a branch of `together`, which decides which branches are canceled; handle it inside the branch with `attempt`". The message names the construct (`together`, `together for`, `first of`, `start`) and, for a `serve` task with reply rights, the `500`/`503` reply.
  - a call from an edition `0.5` or earlier package of a function with a labeled failure (rule 11): "`assess` fails at `internal`, which edition `0.6` declares; a package of edition `0.5` cannot call it". No mechanical repair.
- **U4001** at a `within`, a `for ever within`, `[drive]` or a `first of`, existing code (rule 12): the message names the labeled failure of the called function as the largest source of `τ`, as #2866's messages name an operation's own failure.
- **U4001** at an argument: a function with a labeled failure passed as a function value.
- **U4003**, unchanged: an effect after a labeled failure point, at a sink below the label.
- The existing U4002 message for `fail` under a raised `pc` in a function with no label gains, in edition 0.6 packages, the repair "declare `fails internal E`" (cost 0), ranked after "return a labeled value". Messages are not frozen (ADR 0144 rule 16).
- No new code.

## Conformance cases, for the implementation

Edition 0.6, **must accept:**
1. `assess(net: internal Cents, sub: internal Cents) -> internal Cents` with `fails internal CovenantError`, whose variants declare their fields `internal Cents`, which fails under a branch on `net`. (A public result or public fields would be U4001 under `spec/07 §3` rules 2 and 5.)
2. `handle` of `serve` that calls `attempt assess(...)` under an `internal` `pc` and maps `Err` to an `internal Reply`.
3. A chain: `check_floor` and `check_ratio` each `fails internal E`, and `validate` with `fails internal E` calls both with `if error pass`.
4. `fails secret[PII] E` with `if error use 0` in a caller. The value is `secret[PII]`, and flowing it into a `secret[PII]` result is accepted.
5. A function with `fails internal E` whose `fail` is at the public `pc`. The label is an upper bound.
6. A test whose `expect fails CovenantError.BelowFloor` observes a labeled failure.
7. A branch of `together` that calls `attempt assess(...)` and maps both cases to an `internal` value it returns; no failure leaves the branch.
8. An edition `0.6` package that calls a dependency's `fails internal E` function with `if error pass`, inside a function that declares `fails internal E`.

Edition 0.6, **must reject:**
1. A `fail` under an `internal` branch in a function with plain `fails E` is U4002, unchanged.
2. `if error pass` of an `internal` failure inside a function that declares `fails E` is U4002.
3. `fails internal E` with a `fail` under a `secret` branch is U4002.
4. A payload `internal Cents` into a field declared `Cents` is U4001.
5. After `const r = assess(...) if error pass` in a function with `fails internal E`, a `Console.print` is U4003. This is the continuation leak twin.
6. `main` declaring `fails internal E` is U4002. `main` calling `assess` with `if error pass` is U4002.
7. `init` of a `drive` module declaring `fails internal E` is U4002.
8. `assess` passed to a parameter of type `fn(Cents, Cents) -> Cents fails CovenantError` is U4001.
9. `fails internal E` together with `fails of p` is U4002.
10. `stop` under an `internal` `pc` in a function with `fails internal E` is U4002 (IF2 unchanged).
11. `fails ℓ_T E` with a symbolic label is U4002.
12. A field declared `Cents` given a payload built under an `internal` branch (rule 2's join with `pc`) is U4001.
13. Task roots (rule 6), each U4002:
    - a branch of `together` with `assess(...) if error pass`, inside a function that declares `fails internal E`;
    - the same in the body of `together for`;
    - the same in a branch of `first of`;
    - the same in a `start`ed task;
    - a `serve` task holding reply rights whose body ends with a failure decided at `internal`;
    - a `fail` under an `internal` branch inside a `together` branch, in a function that declares `fails internal E`;
    - a lambda body with `assess(...) if error pass`.
14. Packages and editions (rule 11):
    - a `0.6` caller in another package that passes an `internal` failure of a dependency with `if error pass` inside a function with plain `fails E` is U4002;
    - an edition `0.5` caller of that dependency function is U4002 at the call, with `attempt` and with `if error use` alike;
    - a `0.6` dependency interface without the failure-label key is refused, never read as `public`.
15. Timing (rule 12), at `secret` and at `internal`:
    - a `within` whose body calls a function with `fails secret E` and can reach `Http`: U4001 (`secret ⋢ internal`);
    - a `for ever within` whose body calls a function with `fails internal E` and can reach `HttpServer.next`: U4001 (`internal ⋢ public`);
    - a `for ever within` whose body calls a function with `fails secret E` and can reach `acquire`: U4001;
    - a `first of` whose branches call a function with `fails internal E` (handled with `attempt`) and can reach `acquire`: U4001 when the label is `secret`; with `internal`, the race's floor (IF3) against a `public` sink after it: U4003;
    - each of the above reached only through a callee, so the bound comes from the timing summaries, not the site.

**Editions 0.3 to 0.5 must reject:** `fails internal E` is U0101, and every other verdict is byte-identical.

**The hunt:** the two-run oracle gains a family for labeled user failures before card 1 merges, including:
- the continuation shape of reject case 5;
- concurrency shapes that observe a sibling's public effects, the cancellation of later siblings in an ordered run, the winner of `first of`, and the `500`/`503` status of a `serve` task;
- cross-package shapes, with the dependency at edition `0.6` and the caller at `0.5` and at `0.6`.

The timing twins of rule 12 also go to the timing oracles' corpus as positive controls.

## Cards

Card numbers are given when the cards are filed.
1. **Information flow: labeled failures of user functions, `fails <label> E` (edition 0.6).**
   - Held until card 2 has landed, and the hunt family below with it (rule 13).
   - Checker rules 1 to 12, the `una.core/1` key, the conformance cases, and the hunt family with its concurrency and cross-package shapes, all before merge.
   - Spec updates, including the amendment of `spec/10 §13.1` item 5.
   - Lane S: information-flow rules. The adversarial review covers concurrency, packages and timing by name.
   - Depends on the card that opens edition `0.6`, and on card 2.
2. **Formal track: F1 with declared failure labels, and T6 re-proven.** It lands before card 1. It also states which of rules 6, 11 and 12 F1 models; what it does not model stays "checked by the checker's rules" in the report.
3. **Docs, no edition: the errors guide gains "refuse outside input with a labeled verdict"** (option B), using the covenant's shape, for editions 0.3 to 0.5.

## Not verified at acceptance

- Nothing was run: no `una`, `cargo`, `lake` or Z3.
- The soundness argument is informal. No proof exists until card 2.
- The checker sites `fail_under_pc`, `call_under_pc` and the handling clauses in `stmt.rs` were not re-read on the current `main`.
- Only parts of `LTyping.lean` were read. That its proofs extend as described is an estimate.
- Whether the `0.5` checker reads a dependency's header from its source or from an exported interface is not established; rule 11 is written to hold either way.
- Whether F1 models tasks, timing or packages is not established; card 2 states it.
