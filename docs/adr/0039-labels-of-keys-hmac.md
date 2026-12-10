# 0039. Labels of `Keys.hmac`

- Status: Accepted
- Date: 2026-09-30
- Deciders: Owner (answer E4 A to the v0.1 review, on 2026-09-30), on the reviewer's recommendation
- Resolves: review findings R-014 and R-015

## Context

`spec/07 §5` says that labels are lowered only through a policy declared in a trusted module. `spec/14 §3` gives `Keys.hmac(key_name: Text, data: Text) -> internal Hashed`, which accepts any label: a `secret` value hashed anywhere became `internal`, outside any policy and outside the report (R-014). Its failure `KeyError.UnknownKey` depends on `key_name`, so a labeled key name was revealed by whether the operation failed (R-015).

## Decision

1. **The result carries the label of `data`.** The result of `@k.hmac(key_name: n, data: d)` is labeled `internal ⊔ ℓ*(d)`, where `ℓ*(d)` joins every label of the type of `d`. Lowering it below that label needs a declared policy, as for every lowering (`spec/07 §5`).
2. **`key_name` is `public`.** The `accepts` label of `hmac` is `public` for `key_name` and every label for `data`. A labeled key name, or a call under a raised program counter, is U4003 by T-Op (`spec/07 §7` rule 4). A failure of `hmac` then depends only on public data.
3. **Handlers of `Keys`.** A user handler of `Keys` is checked against the worst caller (ADR 0038 D4): its `key_name` parameter is `public`, its `data` parameter carries every label, and its result may carry the label of `data`.
4. `spec/14 §3` and `spec/07 §7` rule 4 state these rules.

## Consequences

- Code that relied on the implicit lowering needs a policy. The reference example already hashes through the policy `attendee_key`, whose `via` function is exempt from label checks (`spec/07 §5` rule 3).
- The build report lists every lowering of a hashed value, since each goes through a policy call site.
- The trace of `una test` redacts the result of `hmac` by its label, now the label of `data` (for the reference example, `secret` instead of `internal`).

## Alternatives considered

- **A built-in declassification, reported by call site, with its failure labeled by the pc (E4 B).** Not chosen: it adds a second declassification path outside trusted modules.

## Amendment (2026-12-10, Accepted): the label of `data` in a `Keys` handler (rule 3, #2865)

- Status: Accepted by the Owner on 2026-12-10 (decision 83, una#3019).
- Issue: #2865 (lane S, an information-flow rule), PR #2954; record card #3019. Related: ADR 0038 D4 (the worst caller), ADR 0094 rule 4 (a handler cannot lower a label), `spec/07 §7` rules 4 and 8, `spec/27 §8` rule 5. The accepted text of this record above is unchanged; this amendment governs where they differ.

### Context

Rule 3 says that a user handler of `Keys` is checked against the worst caller: its `data` parameter "carries every label", and "its result may carry the label of `data`". The checker read the first half as `⊤` and then let the answer carry `⊤`. The call site labels the result `internal ⊔ ℓ*(data)` from the `data` argument alone (`call.rs`, the `carried` join). So a handler could answer from its own `secret` parameters: `handler salted(salt: secret Text) for Keys`, installed by `digest() with @keys = salted(salt: t)` for a `secret` `t`, gave an `internal Hashed` that depended on `t`, with no policy and no line in the report (#2865). Rule 3 did not say what "the label of `data`" is inside the handler, where no caller has passed one yet.

### Decision

1. **`data` has a symbolic label of its own.** In the body of a handler's `hmac`, the parameter that `Keys.hmac` carries (`data`) is labeled with a symbol named after the parameter, written `data*`. The symbol stands for every label a caller may pass. As the symbol of a type parameter (`spec/07 §7` rule 8), it flows into a declared label only where that label contains it or is `⊤`. Every flow, sink and effect check in the body therefore refuses `data` where it refused `⊤` before.
2. **The answer is bounded by `internal ⊔ data*`.** The answer flows into the operation's declared result, `internal Hashed`, joined with `data*`. An answer that depends, above that bound, on the handler's own parameters, on its state, or on an answer it receives, is U4001 at the answer. This follows from rule 3 with ADR 0094 rule 4.
3. **Where no code counts the concrete label, the symbol counts as `⊤`.** An analysis that drops a type parameter's symbol because the callers of its function count it may drop `data*` only where the caller of the operation counts the concrete label of `data` inside the same `within` or task. The task-switch check of `spec/27 §8` rule 5 has no such count for a handler's operation: a generic call in it has no calling function that instantiates the symbol. There `data*` counts as `⊤`, as `data` did before this amendment, so that check refuses no less than it did.
4. **Failures are unchanged.** A `fail`, or a failure passed on, under a program counter above `public`, the symbol included, stays U4002 (`spec/07 §7` rule 4). Whether `hmac` fails stays decided by public data.

Editions: `0.3`, `0.4` and `0.5`, and every later edition. The checker applies items 1 to 4 with no edition test. Under decision 77 item 2, this is a security and soundness fix, so it may change those editions.

### Consequences

- A handler that answers with a value labeled above `internal` is now U4001. An example is the result of a function whose `data` parameter is declared `restricted`, which is labeled `restricted` by its type (`via_hmac_handler_forwards`, `via_hmac_handler_delegates`). The repair: answer from `key_name`, `data` and state up to `internal`.
- Item 3 keeps the earlier refusals. In a package whose program can run started tasks, a generic call in a handler's operation that `data` decides is U4002, as before (`keys_handler_task_switch_generic`). The same call on `key_name`, which is `public`, is accepted (`keys_handler_task_switch_generic_public`).
- The timing analyses of `within` and of tasks drop `data*` from the values a handler computes. The operation's caller computes the argument `data` inside every `within` or task that runs the handler, and that value is counted there with its concrete label. A read of `data` inside a `within` written in the handler's own body keeps `data*`, which counts as `⊤` where a declared label bounds it.
- Diagnostics in a handler may name the symbol (`label(data*)`) and use the type-parameter wording. A check point under a branch on `data` can be reported as U4002 where it was U4003 before. Both still refuse.
- Complexity: O(1) more per handler operation (one symbol per carried parameter, one join for the expected answer). The task-switch check stays O((sites + calls) log n).

### Alternatives considered

- **Keep `data` at `⊤` and bound the answer by `⊤` minus the handler's own state.** Not chosen: the label lattice cannot express "minus" without a symbol, so it needs a new mechanism.
- **Record the deep label of the handler's arguments at each installation, and join it into the result of every call served by that instance** (the second fix of #2865). Not chosen: it is not local to the handler, and it misses data the handler reaches other than through its parameters.
- **Drop `data*` everywhere, as for a type parameter.** Not chosen: in the task-switch check no caller counts it, so a schedule leak that `main` refused before #2865 would be accepted (lane S review 1 of PR #2954, finding M1).
- **Leave ADR 0039 unchanged and keep the rule in the spec only.** Not chosen: the spec would state a MUST rule with no record behind it.
