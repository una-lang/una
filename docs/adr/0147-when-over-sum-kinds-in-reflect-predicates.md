# 0147. `when` over sum kinds in `reflect` predicates

- Status: Accepted by the Owner on 2026-12-10 (decision 84)
- Decision 84, item 3: every recommended answer. Questions 1 to 5 are answered and written in below as rules 8 to 12: variant patterns and `else` only; `Option` and `Result` are included; never option A's shorter form; no expansion at each call; the U1001 message fix lands now, with no edition.
- Date: 2026-12-10 (proposed and accepted the same day)
- Deciders: the Owner (decision 84), on a proposal written from gap 3 of the language gaps found by the covenant example of 2026-12-10. An adversarial review of 2026-12-10 (verdict `changes_requested`; findings W-M1, W-L1, W-L2 and X-L1, and P-M2 applied here) is folded in: the tag-range facts of rule 4, the scrutinee shapes of rule 1, the two accessor namespaces of rule 3, and the encoding version of rule 6.
- Target: edition `0.6` for the construct. The U1001 message fix needs no edition. Depends on the card that opens edition `0.6` (`Edition` in `crates/una-project/src/manifest.rs` ends at `V0_5`): ADR 0142's first construct (#1596, R0.6.5) or arena card #82 or #906 (R0.6.1), whichever lands first. The construct is listed in the edition `0.6` ledger of ADR 0121 rule 10 and under the changelog heading of ADR 0121 rule 6 for edition `0.6`.
- Related: ADR 0033 (rule 4, the tag fact; its amendment of 2026-12-10, the encoding `una-smt-2`), ADR 0053, ADR 0057 and its amendment of 2026-10-06, ADR 0095, ADR 0121, ADR 0144 (the stabilizing record).
- Specification: changes with card 1, not with this record: `spec/03 §3` and `§4`; `spec/12 §4`, the `predicate reflect` row; `spec/12 §9` for `una-smt-2`, unless the bounded-products card lands first; `spec/13 §4`, messages only (card 2).

## Context

The example's `assess` returns `Verdict = Meets(headroom: Cents) | BelowFloor(shortfall: Cents)`. An `ensures` that reads `result.shortfall` is U1001. So the link between the verdict and its payloads holds by construction, not by proof.

What the sources say:
- **The refinement language** (`docs/spec/03-types.md` §3) admits:
  - "field access on" parameters, `it` and `result`;
  - `is Variant`, without bindings.

  `when` is not in it, and neither is `if ... then ... else`.
- **Predicates** (`spec/03 §4`). The body of a `predicate reflect` "MUST be in RL and MUST NOT call itself", or it is U2015. Its body may be a block, since `predicate_decl` ends in `inline_or_block` (`spec/02 §3`). So a `when` parses there today. The checker then rejects it: `crates/una-check/src/types/stmt.rs:1797` calls `outside_rl(when.span, "`when`")`, which is U2015 in a `reflect` body.
- **A `reflect` body is typed as code that runs** (`spec/18 §2.4`, ADR 0057 amendment of 2026-10-06). It is encoded as a non-recursive `define-fun` (`spec/12 §4`).
- **Field access works only on records.** `crates/una-check/src/types/call.rs`: `record_field` reads only a kind's `record` fields. Otherwise `unknown_member` gives U1001: "`Verdict` has no field `shortfall`, and no function `shortfall` in scope applies". It lists only record fields as close names. A sum's fields are reached only through a pattern (`spec/02 §6`, `pattern = "is" upper_ident [ "(" bind ... ")" ]`).
- **The encoder can already read them.**
  - `spec/12 §4` names the accessor of a variant's field `u!f!<field>!<Variant>!<Sort>`. `crates/una-verify/src/generate.rs:4755-4784` builds it.
  - The `case` row of `spec/12 §3` gives `tag(a) = k_C` and the field equations for code.
  - ADR 0033 rule 4 adds the ground fact `0 <= tag < n` per term.
- **Exhaustiveness over variants is syntactic** (`spec/10 §4`, U2007). Exhaustiveness of literal and range arms is an obligation, `exhaustive` (ADR 0033 rule 1).
- **Search.** No accepted ADR or spec section admits `when`, or a variant's field, in the refinement language. ADR 0095 mentions `reflect` only as a repair route for U2016.

So this is a real limitation of the refinement language, and it is not documented in `known-limits.md`. The U1001 message is also a small diagnostic defect: it calls a variant's field an unknown name and offers no repair.

## Options

| Option | Soundness | Decidability | Cost | Syntax |
| --- | --- | --- | --- | --- |
| **A. Guarded field access in clauses**: `result is BelowFloor implies result.shortfall > 0` | Sound only if a dominating `is V` is enforced. Without it, the wrong variant's accessor is an arbitrary value. | QF_UFLIA. | O(1) per access. | A form legal in clauses and illegal in code. The refinement language stops being a subset of code. |
| **B. `when` in the body of a `reflect` predicate** (chosen) | Sound: each accessor is read only under its variant's tag test, and exhaustiveness makes the predicate total. | QF_UFLIA: an `ite` chain. | Linear in the arms. | No new form. The refinement language stays a subset of code. |
| **C. `is V(x)` binding as an expression**, in code and clauses | Sound, with scope rules. | QF_UFLIA. | O(1). | A second way to destructure next to `when`. Against "one syntax" (Owner, 2026-12-04). |
| **D. Status quo**: a contract on each payload's producer, or a record in place of the sum | Sound. | n/a | n/a | A record loses the variants and exhaustiveness. |

## Decision: option B, in edition 0.6

1. **The body shape.** In edition 0.6, the body of a `predicate reflect` may be a `when` whose:
   - scrutinee, of a sum kind (user or prelude: `Option`, `Result`), is one of:
     - a parameter;
     - a field path on a parameter **through record fields only** (`v.inner` where `v` is a record; `e.f` on a sum stays U1001, rule 7);
     - an arm binding of an enclosing `when` of this same shape (`is A(inner) -> when inner ...`), or a record-field path on one;
   - arms are `is V(binds)` patterns over that kind's variants, plus an optional last `else`;
   - arm bodies are each one line in the refinement language, or a nested `when` of this same shape.

   Literal and range patterns, statement blocks, `const` and `var` in an arm are U2015 (rule 8). Clauses themselves are unchanged. They call the predicate.
2. **Typing.** The body is typed as code that runs (`spec/18 §2.4`). Exhaustiveness is the existing syntactic check (U2007). Arm bindings are pattern variables, as in code.
3. **Encoding.** `define-fun u!p!<name> (...) Bool` with the body an `ite` chain:
   - each arm but the last tests `(= (i!tag!S v) k_V)`;
   - in each arm, each binding is replaced by its accessor applied to the scrutinee term: `(u!f!<field>!<V>!S v)` for a variant of a user sum, and `(i!f!<field>!<S> v)` for the prelude's `Option` and `Result` (`i!f!value!<S>`, `i!f!failure!<S>`, `spec/12 §4` Namespaces);
   - the last arm, or `else`, is the chain's final branch with no test.

   So the definition is total by construction and does not need the `0 <= tag < n` fact, which a definition's bound variables cannot carry. The accessor of a variant is read only on the branch where its tag holds.
4. **The tag range at each call.** The definition needs no tag fact, but a query does: a predicate's argument may occur only inside `u!p!name(t̄)`, where no ground fact of ADR 0033 rule 4 ranges its tag, and a model with `tag(t) = 7` would take the last arm and read its accessor at a value no run has. So for each application `u!p!name(t̄)` of a predicate whose body has a `when`, in a query's assertions and outside a definition, the query holds, for each scrutinee of the body with the parameters replaced by `t̄` (a nested scrutinee becomes its accessor path on `t̄`), the ground fact `0 <= (i!tag!S s) < n_S`, with `n_S` the number of variants of `S`. The facts follow the application's other facts, in the order the applications first occur (`spec/12 §10`). Each fact is true of every run-time value. On a path through an arm binding, the accessor may name a field of a variant the value does not have; the fact then only restricts the solver's choice for a term with no run-time meaning to a value of the sort, which always exists, so it never excludes a model that agrees with a run. This rule does not rely on ADR 0053's agreement check validating tags (that is not established).
5. **Inside a definition, no ground facts**, as for every `define-fun` today. A field's refinement (ADR 0033 rule 4) is not known inside the predicate. That can leave an obligation `unknown`, never wrongly `proven`. The guide says so (rule 11).
6. **The encoding version.** The new `define-fun` shape and the facts of rule 4 are part of the encoding of edition `0.6`, `una-smt-2`, which the lock of an edition `0.6` package pins (ADR 0033 amendment of 2026-12-10, its decision 6; if this record's implementation lands first, it introduces `una-smt-2` on the same terms). Editions `0.3` to `0.5` stay on `una-smt-1`, byte for byte.
7. **Unchanged:** `e.f` on a sum stays U1001 in every edition and position (Option A is not adopted), with the new message below.

8. **Variant patterns and `else` only** (question 1). A literal or range `when` without `else` needs an `exhaustive` obligation, which a definition has no place for.
9. **`Option` and `Result` are included** (question 2). They have accessors already (`i!f!value!<Sort>`, `i!f!failure!<Sort>`), which rule 3 names beside the `u!f!` accessors of user sums, and the shape is the same.
10. **Never option A's shorter form** (question 3). Guarded field access in clauses would make the refinement language differ from code, against "one syntax".
11. **No expansion at each call** (question 4). The `define-fun` keeps the encoding of `spec/12 §4`. A change of encoding for every `reflect` predicate, so that field refinements apply inside it, would be its own proposal.
12. **The U1001 message fix lands now, with no edition** (question 5). Messages are not frozen.

## Edition

**Edition 0.6.** Editions 0.1 to 0.5 keep U2015 for a `when` in a `reflect` body, with a message that names edition 0.6.

The section that ADR 0121 rule 10 requires:
- **Words:** none.
- **Clashes:** none. Every edition 0.5 program gets the same result in edition 0.6. A body that was U2015 is accepted, and nothing accepted changes.
- **Migration:** none needed.
- **Unsettled points:** none.
- **Trust:** no new `checked`, `trusted` or declassification.
- **Security:**
  - Clauses are exempt from labels (`spec/07 §7` rule 6).
  - When the predicate is called in code, its `when` raises `pc` by the scrutinee's label as any `when` does (`spec/07 §3` rule 2). Its result already carries its arguments' labels, and a predicate has no effects or failures.
  - Nothing new in `tcb` or `out_of_model`.

**The U1001 message fix: no edition change.** Messages and repairs are outside the frozen surface (ADR 0144 rule 16).

## Soundness argument

- **Agreement with the run-time meaning.** The `ite` chain is the run-time meaning of the `when`: the interpreter picks the arm whose variant matches, and it reads the bound fields of that variant only. Each arm tests the tag of its variant, and the final branch is taken only when no earlier tag matched. By exhaustiveness (U2007), the final arm's variant, or `else`, covers every remaining value. So in every model where `tag` and the accessors mean what the run-time values mean, the definition equals the predicate's value.
- **Accessors.** The accessor of a variant is applied only under its tag test, so the arbitrary value an accessor takes on another variant never decides the result. This is why Option A needs an enforced guard and Option B does not.
- **Tag range.** The facts of rule 4 are true of every run-time value, so they keep `proven` sound; they exclude the models in which a predicate's argument has a tag outside `[0, n)`, so a `refuted` result no longer rests on a value no run produces.
- **The standard model.** The definition is non-recursive (U2015 forbids cycles, `spec/10 §12` rule 11), so it expands. Proven stays sound, and refuted keeps real counterexamples, with the same argument as every `reflect` predicate today.
- **No new logic.** The query stays in QF_UFLIA: `ite`, `=`, and uninterpreted accessors.

## Complexity

- **Option B.**
  - **Checking:** linear in the body. Exhaustiveness is O(v) per `when` over `v` variants.
  - **Encoding:** linear in the arms times each arm's size.
  - **Each call:** expands the definition once, as today.
  - **Solver:** an `ite` chain of length `v`, which is linear.
  - **Tag facts:** one per scrutinee per distinct application, O(d) for a body with `d` scrutinees.
- **Option A:** O(1) per access, plus a dominator check per clause, which is linear.
- **Option C:** O(1) per binding.
- **Option D:** none.

## Diagnostics

- **U2015**, editions up to 0.5: a `when` in a `reflect` body. The message gains "edition 0.6 admits a `when` over a sum kind here".
- **U2015**, edition 0.6: an arm with a literal or range pattern, a statement block, `const` or `var`, or a body outside the refinement language. Each names the arm. Recursion is U2015 as today.
- **U2007:** a non-exhaustive `when`, unchanged.
- **U1001, every edition, now.** For `e.f` where `f` is a field of one or more variants of `e`'s sum kind:
  - "`shortfall` is a field of the variant `BelowFloor` of `Verdict`; read it with `when`".
  - In a clause, it adds "or, in edition 0.6, in a `reflect` predicate with `when`".
  - The repair is a description, not an edit (cost 0): it shows the predicate shape.
  - The close-name search stays limited to record fields and functions.

## Conformance cases, for the implementation

Edition 0.6, **must accept:**
1. `predicate reflect short_by(v: Verdict, at_least: Int) -> Bool` with two arms, `is BelowFloor(shortfall) -> shortfall >= at_least` and `is Meets -> false`. `assess` with `ensures result is BelowFloor implies short_by(result, at_least: 1)` is `proven`.
2. The same shape over `Option[Cents]` with `is Some(value)` and `is None`.
3. A predicate with an `else` last arm.
4. A nested `when` on a field path through a record: `v: Holder`, a record with a field `inner: Verdict`, and `when v.inner`.
5. The predicate called in code returns the same value as its definition, in the interpreter and in a built executable, for every variant.
6. The predicate used in a `requires`, and a caller that proves it.
7. A nested `when` on an arm binding: `is Wrapped(inner) -> when inner` with `inner` of a sum kind.
8. A twin of rule 4: a predicate over `Verdict` whose only violating model, without the tag fact, sets `tag(result)` outside `[0, 2)`. The obligation is `proven`, never U5001.

Edition 0.6, **must reject:**
1. A missing variant with no `else` is U2007.
2. An arm `is BelowFloor(shortfall) ->` with a statement block is U2015.
3. A `when` on an `Int` with range arms is U2015.
4. An arm body that calls a function, or uses `if ... then ... else`, is U2015.
5. A predicate that calls itself through an arm is U2015.
6. Case 1 with `at_least: 2` on an input where the shortfall is 1 is U5001, with a counterexample.
7. `ensures result.shortfall > 0` is U1001 with the new message.
8. A scrutinee `v.inner` where `v` is a sum: U1001 (rule 1), with the new message.
9. A case whose obligation is false and whose only counterexamples have in-range tags: U5001, and the counterexample's tag is in `[0, n)`.

**Editions 0.3 to 0.5 must reject:** a `when` in a `reflect` body is U2015. Every verdict is byte-identical. Messages may change.

## Cards

Card numbers are given when the cards are filed.
1. **Refinement language: `when` over sum kinds in `reflect` predicates (edition 0.6).**
   - The checker's shape rules, and the encoding.
   - The conformance cases above.
   - The `spec/03 §4` and `spec/12 §4` updates, and `spec/12 §9` for `una-smt-2` (unless the bounded-products card lands first).
   - Depends on the card that opens edition `0.6`.
   - Lane S: it changes the verifier's encoding.
2. **Diagnostics, no edition: U1001 on a variant's field names the variant and the `when` form.** It lands now, in every edition (rule 12), through its own card, separately from this record.
3. **Docs, no edition:** a `known-limits.md` entry on reading a variant's field in a contract, with the workaround for editions up to 0.5: state the property on the producer of the payload.

## Not verified at acceptance

- Nothing was run: no `una`, `cargo` or Z3.
- The U1001 in the covenant example is taken from its README. No evidence file records it.
- Not checked: that the interpreter and the native backend evaluate a `reflect` predicate whose body is a `when`; how `una.core/1` exports a predicate's body; whether `una fmt` has a canonical layout for a block body of a predicate. Card 1 checks each first.

## Amendment (2026-12-24): the status of a proof that needs a fact a definition does not hold

- Status: Accepted by the Owner on 2026-12-25 (decision 214). The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Issue: #3051.

**Why.** Inside a definition the solver holds no ground fact: not the declared range of a field, the range of a fixed-width type, a length of at least 0, or the range of a tag, except the tags that rule 4 states. The query of a true contract that needs one of them is then satisfiable, which `spec/12 §6` reports as `refuted`, U5001 with a counterexample. The record says `unknown`. No obligation is wrongly `proven` in either case, and no rule of the encoding changes.

1. **Rule 5.**
   - Old: "That can leave an obligation `unknown`, never wrongly `proven`."
   - New: "That can leave an obligation without a proof, never wrongly `proven`: it is `refuted` (U5001), with a value that no run has, or `unknown`. The same holds for every ground fact that a definition does not hold, such as a length of at least 0, a tag that an arm tests with `is`, or the tag of a scrutinee of a predicate that another predicate applies, since rule 4 reads the applications outside a definition and states the tags of scrutinees only."
2. **Soundness argument, "Tag range".**
   - Old: "they exclude the models in which a predicate's argument has a tag outside `[0, n)`, so a `refuted` result no longer rests on a value no run produces."
   - New: "for each application outside a definition, they exclude the models in which a scrutinee of the predicate has a tag outside `[0, n)`. A `refuted` result can still rest on a value that no run has, where a proof needs a fact that rule 5 leaves out."
3. **Soundness argument, "The standard model".**
   - Old: "Proven stays sound, and refuted keeps real counterexamples, with the same argument as every `reflect` predicate today."
   - New: "Proven stays sound. A refuted result keeps a real counterexample unless it rests on what rule 5 leaves out."
