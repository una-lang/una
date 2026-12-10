# 0089. A `checked` predicate's other reads label its failure

- Status: Accepted (coordinator, 2026-10-10, under the standing security rule, for the owner's review)
- Date: 2026-10-10
- Deciders: the coordinator, for the owner's review; written by the builder session
- Resolves: #488 (S-17)
- Amends: `spec/10 §7` (T-Checked), by an appended correction (§13.2), and ADR 0031 by an appended amendment

## Context

`checked(a, φ) else fail C` evaluates the predicate φ at run time with `it` bound to `a`, and fails with `C` when φ is false (`spec/06 §6`). T-Checked (`spec/10 §7`, ADR 0031) requires $pc \sqcup \ell^{*}(a) = \bot$ (U4002 otherwise), because the failure reveals whether φ holds of `a`. The checker computed exactly that label, from the operand's type.

But φ is an expression in scope: it may read any value besides `a`. The interpreter evaluates it in the whole environment (`crates/una-interp/src/machine.rs`, `Rhs::Checked`), and so does native code.

**S-17.** Found by the builder session while widening the formal model with `checked` (#453). Confirmed in both editions on `main` and on the v0.3.4 release binary:

```una
pub kind LenError = | TooLong

pub short(raw: Text, limit: secret Int) -> Text
  fails LenError
=
  checked(raw, raw.len < limit) else fail TooLong
```

- `una check` accepted it, with `[escape_budget] checked_per_module = 1`. The failure was public, because `raw` is public.
- A caller that gave `short` an `internal` number from the environment, and branched on `attempt short("abc", limit: n)`, printed "PIN > 3" for one value of the number and "PIN <= 3" for another.
- That is a comparison with an `internal` value, reaching a `public` sink with no policy.

`checked` is an escape hatch, whose uses the budget counts and the build report lists. But an escape replaces a proof, not a label rule: it was never meant to bypass information flow.

**The audit (#488):** every construct whose predicate or condition is evaluated at run time and decides a success or a failure.

| Construct | What it reads | Labels counted, before this ADR |
| --- | --- | --- |
| `checked(a, φ) else fail C` | `a`, and every free variable of φ | `a` only: **the leak** |
| `if`, `when`, `if … is` conditions, `if error`/`if none` | their scrutinee | yes (T-If, T-Case, `spec/07 §7` rule 4) |
| A refinement (`where`), `requires`, `ensures` | static obligations, never evaluated at run time | not applicable |
| `unreachable` (a `when` without `else`) | it aborts, which is termination, outside the model | not applicable |
| `set` and native list operations out of range | they abort (#480), termination | not applicable |
| `expect` and examples | only `una test`, never a run of `main` | not applicable |

Edition 0.1 has the same `checked` and the same checker code, so it has the same leak.

## Decision

1. **The rule.** T-Checked's premise and the failure's label take every label of every value φ reads:

   $$pc \sqcup \ell^{*}(a) \sqcup \bigsqcup_{x \in \mathrm{fv}(\varphi) \setminus \{\mathtt{it}\}} \ell^{*}(x) = \bot$$

   - Otherwise it is U4002 at the `checked`, with the predicate as its related span when a read value is what makes the label non-public, and the operand otherwise.
   - $\ell^{*}(x)$ joins every label of the type of the local `x`, so a field path such as `limits.most` counts every label of `limits`, the field's included.
   - Names in φ that are not locals, such as predicates and functions, are pure, and their arguments are counted as reads.
2. **Both editions** get the rule: `main` for v0.3.6, and `release/v0.1` for v0.1.8.
3. **No other change.** An operand-only `checked`, and a predicate that reads only public values, are accepted as before.

**Complexity.** One pass over φ's syntax tree to collect its names, O(|φ|). Each name is looked up among the locals and its deep label computed, as at any other use. Linear in the predicate's size.

## Consequences

- A `checked` whose predicate reads a labeled value is now U4002, with a message that names the label. The program must make the comparison public first, through a policy, or return a labeled result instead of failing.
- The formal track's model leaves the predicate abstract, as a function of the operand's text (#453). Its re-check marks a `checked` whose formula reads another value as not re-checked, independently of this rule, as defense in depth.

## Alternatives considered

- **Forbid φ from reading anything but `it`.** This is simpler, but it breaks predicates that compare with a public bound passed as a parameter, `checked(raw, raw.len < limit)`, which are safe.
- **Label the result instead of the failure.** `checked` fails, so its failure is what reveals φ; a labeled result does not stop the failure from being observed. Rejected.

## Amendment (2026-12-10, Accepted): a `checked` predicate's reads that are not locals (#2846)

- Status: Accepted by the Owner on 2026-12-10 (decision 83, una#2846).
- Card: #2846. Settles this record against ADR 0126 (module constants), and adds one rule. ADR 0126 is not amended and carries no pointer to this amendment.
- The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.

**Context.** Rule 1 counts the locals that φ reads. It calls every other name in φ "pure" and counts only its arguments. When this record was accepted, every such name was a predicate or a function. ADR 0126 added module constants, whose declared label applies to each use (ADR 0126, Question 3 and "Information flow"). Read literally, rule 1 gave a constant in φ no label, and `checked(x, it < limit)` with `const limit: secret Int` had a public failure that reveals `limit`. A predicate declared with a labeled result, whose body reads such a constant, carried the same leak through a call.

**Decision.**

1. **Constants.** A module constant `c` that φ names, directly, through an import, or as the root of a field path, is in $\mathrm{fv}(\varphi)$. $\ell^{*}(c)$ joins every label of `c`'s declared type, its fields' included, as $\ell^{*}(x)$ does for a local.
2. **Predicate calls.** A call of a predicate `p` in φ, in call or method syntax, reads its arguments, as rule 1 says, and its result. The result's label is the top label of `p`'s declared result type, $\ell(\tau_p)$.
3. **The whole predicate.** The top label of φ's own type, as the checker types φ, $\ell(\varphi)$, is joined too. It counts any read that items 1 and 2 do not name, such as a call in method syntax.
4. **"Pure"** in rule 1 means that the name performs no effect. It does not mean that the name carries no label.
5. **The rule** of rule 1 therefore reads:

   $$pc \sqcup \ell^{*}(a) \sqcup \bigsqcup_{x \in \mathrm{fv}(\varphi) \setminus \{\mathtt{it}\}} \ell^{*}(x) \sqcup \bigsqcup_{p(\bar e) \in \varphi} \ell(\tau_p) \sqcup \ell(\varphi) = \bot$$

   where $\mathrm{fv}(\varphi)$ includes module constants (item 1). Otherwise it is U4002 at the `checked`, with the predicate as its related span when a read value is what makes the label non-public, and the operand otherwise, as before.
6. **Why the walk does not enter a predicate's body.** A predicate's body is checked against its declared result type, with labels checked (`spec/07 §7`). A constant that the body reads either raises the declared result, which item 2 counts, or is U4001 in the body. So the label of a constant read through a predicate is counted at the call, and no body is walked.
7. **Before substitution.** The check runs on the source, before ADR 0126 rule 8 replaces each constant with its literal. A check on Core IR alone would see a public literal, and does not discharge this rule.
8. **Editions.** The rule applies in every edition the release serves. Item 1 has effect only in edition `0.5` and later, the editions with module constants. Items 2 and 3 apply in every edition. The change only refuses programs, and it is breaking in each served edition, `0.1` to `0.5`, with no edition gate. Under `spec/13 §7`, a stable edition may change to fix a soundness or security error, and a preview edition may become stricter.

**Complexity.** One pass over φ's syntax tree collects its names, O(|φ|). Each name is looked up among the locals, then among the module's names, O(log s) for `s` names in scope, and its deep label is computed as at any other use. $\ell(\varphi)$ comes from typing φ, which the checker already does. No predicate body is walked, so nothing grows with call depth. In total, O(|φ| log s).

**Consequences.**

- A `checked` whose predicate reads a module constant labeled above `public`, or calls a predicate whose declared result is labeled above `public`, is now U4002 under a `public` program counter. To repair it, compare against a public bound, or return a labeled result instead of failing.
- A program that used this path in edition `0.5` (v0.5.2 to v0.5.5) leaked one bit per failure about the constant. This is a security fix, and the program is refused.
- `spec/10 §13.5` states this rule and cites this amendment.
