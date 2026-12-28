# 0033. Verification details the specification leaves open

- Status: Accepted
- Date: 2026-09-29
- Deciders: Owner (accepted on 2026-09-29), on a proposal by Owner (overnight run)

## Context

M8 generates proof obligations from Core IR (`spec/12 §3`), encodes them in SMT-LIB (`§4`), runs Z3 (`§5`), maps models back to source names (`§7`), caches results (`§9`) and reports U5001 to U5003 with repairs (`spec/13 §1 to §3`). The specification fixes the kinds, the hypotheses, the logic, the preamble, the statuses and the shapes, but not how Core IR carries formulas and the spans that diagnostics need, which declarations are verified, how an obligation over several return paths is formed, which ground facts a query holds, several encoding and protocol details, the cache layout, how goals and hypotheses become text, how counterexamples show values of uninterpreted sorts, which repairs are proposed, or the output of `una obligations`.

Decision log entries: D-111 to D-121, and D-131 from M10 (`docs/history/v0.1/open-decisions.md`).

## Decision

1. **Formulas and spans in Core IR.** Refinements, `requires` and `ensures` clauses, the bodies of reflect predicates and the predicates of `checked` are terms of the refinement language (`spec/03 §3`): trees over binders, `it` and `result`, not A-normal expressions. A clause keeps its source text and span. The contracts of the standard library are signatures in the program. Returned atoms, the value of each `let` (with whether its type is written), each argument, each division and each exhaustiveness check carry their source spans. A `when` over literals or ranges without `else` ends in an `unreachable` branch, whose `exhaustive` obligation proves it cannot be taken; reaching it at run time is a fault.
2. **What is verified, and when.** Functions, handler operations (against the contract of their operation), opaque predicate bodies, and the `do` and `expect` lines of examples, an `expect` line with `result` the value of one of the `do` line's paths. Tier 1 runs once tier 0 reports nothing. The standard library is trusted: its contracts are hypotheses, and its bodies are not verified.
3. **Return obligations per clause.** An `ensures` clause, and the refinement of a declared result type, give one obligation over every normal return path, `Π ∧ (path₁ ∨ … ∨ pathₙ) ∧ ¬goal`, whose diagnostic points at the returned expression of the path the model takes. Every other obligation belongs to one site.
4. **Hypotheses and ground facts.** Besides the table of `spec/12 §3`, a query holds, for every term in it: `len ≥ 0`; `0 ≤ tag < n`; the refinement of a record field applied to the field's term, under the tag of its variant for a sum. Constructors add their tag and field equations, list literals their length, and text literals their length.
5. **Encoding.** One sort per instantiated type, named `Int`, `Bool`, `Text`, `Hashed`, `Unit`, `List_<T>`, `Option_<T>`, `Result_<T>_<E>`, `Kind_<module>_<Name>[_<args>]` with each `_` of a module segment doubled, and `Param_<name>` for a type parameter; field, `len` and `tag` functions named `<field>!<Sort>`, `len!<Sort>` and `tag!<Sort>`; predicates by qualified name; binders as quoted symbols, where `_`, `as`, `xor` and `distinct`, which Z3 5.1.0 rejects even quoted, gain a `!` suffix. Ordering on `Text`, `concat` and `to_text` are uninterpreted functions without axioms. QF_UFLIA has no nonlinear terms, and Z3 rejects them (it drops the assertion with an error), so multiplication of two values that are not literals, and division or remainder by a value that is not a nonzero literal, are the uninterpreted functions `mul!Int`, `div!Int` and `mod!Int`; `spec/12 §2` models such a division with SMT-LIB `div`, which the logic does not allow.
6. **The solver protocol.** One `z3 -in -smt2` process per query receives the whole script: the preamble of `spec/12 §5`, declarations, assertions, `(check-sat)`, `(get-model)`, a `(get-value ...)` of the source-level terms, and `(get-info :reason-unknown)`. The wall-clock guard kills the process and yields `unknown` with reason `wallclock`. The solver's version is read once per run with `z3 --version`, and only when a query is not in the cache; a missing binary or another version is one U5003 at the `solver_version` value of `verification.lock`, or at 1:1 of the package root without one (ADR 0022). An `(error ...)` before the status means the encoding produced an invalid query: U8001, never a status.
7. **The proof cache.** One JSON file per query in `.una/cache/proofs/`, named by the hex SHA-256 of the lock's contents and the query text, holding the status, reason and model; written through a temporary file and a rename; an unreadable entry is solved again; `unknown` with reason `wallclock` is never cached.
8. **Goals, hypotheses and ids.** Terms print in the surface syntax, with `it` replaced by the source text of the value; a normalized goal collapses white space. The `source` of an obligation is the declaring clause for return obligations, and the site otherwise; its hypotheses are the refinements of record fields that the query assumes, then the path context at the site, or at the function's entry for return obligations, as `spec/13 §2` shows them.
9. **Counterexamples.** Bindings for the parameters, `result`, named `let`s and pattern variables, and for the field and `len` terms over them that occur in the query, by name; a value of a sum shows its variant, a text equal to a literal of the query shows as that literal, and another uninterpreted value shows as `<Kind>#<n>`.
10. **Repairs.** A refuted or unknown `refinement` or `precondition` proposes, in order, a stronger parameter type when the value is a parameter (cost 0), a `requires` clause for a private function (cost 0), a guard (cost 0) and `checked` (cost 1); a `postcondition` proposes a guard or a changed `ensures` clause (cost 0); a `division` a guard (cost 0); an `exhaustive` an `else` arm (cost 0). Edits are `null`.
11. **`una obligations`.** Human output prints one line per obligation, `<status> <id> <kind> <file>:<line>:<col> <goal>`, with `(cached)` for cached results; the exit code is 1 when an obligation is not proven or tier 0 reports diagnostics, which it prints as `una check` does. In `una.obligations/1`, `domain` is `semantic` for every obligation of v0.1.
12. **`attempt`** (added in M10). The value `x` of an `attempt` gets the hypothesis `x is Ok implies P`, where `P` says that one of the normal return paths of the attempted call was taken, with its facts, among them the callee's `ensures`, and with `x.value` equal to its value. `x is Err` carries nothing, since failures have no postcondition (`spec/04 §2` rule 2). This holds wherever the value of an `attempt` flows: a `let`, a return, the `do` line of an example.

### Changes to other documents on acceptance (made on 2026-09-29)

- `spec/09 §2` gains the terms, clauses, spans and `unreachable` of rule 1; `spec/12 §3` rules 2 to 4; `spec/12 §4` rule 5, and `spec/12 §2` models division by a variable as rule 5 does; `spec/12 §5` rule 6; `spec/12 §9` rule 7; `spec/12 §8` and `spec/13 §2` rule 8; `spec/12 §7` rule 9; `spec/13 §3` rule 10; `spec/13 §5` rule 11; `spec/12 §3` gains a row for `let x = attempt f(ā)` from rule 12.

## Consequences

- The verifier needs no access to the syntax tree or the checker, and its obligations follow `spec/12 §3` over Core IR.
- Every obligation has a unique id and one line in `una obligations`, and a refuted postcondition still points at the failing return.
- Queries are byte-identical for identical programs, so the cache and the snapshots are stable.

## Alternatives considered

- **Formulas as A-normal Core expressions:** one representation for code and formulas, but the encoder would rebuild trees from temporaries, and goals could not be printed as written.
- **One obligation per return path:** simpler queries, but identical ids for the paths of one clause, and a listing that repeats every `ensures` once per path.
- **An interactive solver session:** fewer processes, but a hang in one query would block the others, and a script written at once is the query the cache keys.

## Amendment (2026-11-28, Accepted): the sign of a product of two values

- Status: Accepted by the Owner on 2026-11-29 (proposed 2026-11-28), for every edition, as proposed (card #838). Nothing in it is implemented yet. The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Amends: rule 4 (ground facts) and rule 5 (the uninterpreted `mul!Int`); and the consequence of ADR 0054 that "a product of two `Nat`s that is negative" stays `unknown`.
- Update (2026-12-01): implemented by #838 (v0.5.4, PR #2515, merged as `ad8b6b0cf`), with the row of `spec/12 §4` that decision 5 names, so "Nothing in it is implemented yet" no longer holds. The encoder adds the facts in `product_signs` (`crates/una-verify/src/generate.rs`); the proven cases and their twins are `tests/conformance/verification/product_sign_proven.una`, `product_sign_twins.una` and `product_sign_kinds`, with the tests of `crates/una-cli/tests/verification.rs` named for #838. On the cost: each fact copies its application's terms, so where products nest the facts have a total size quadratic in the nesting depth of the products in one clause, which the clause bounds, rather than the "O(1) per application" of the Consequences; finding the distinct applications compares terms, each comparison linear in their size.

**Context.** Rule 5 makes the product of two values that are not literals the uninterpreted `i!mul!Int`, since QF_UFLIA has no nonlinear terms, and rule 4 gives it no ground fact. So a query cannot use the sign of a product. `line_cents(quantity: Nat, unit: Cents) -> Cents = quantity * unit` is `unknown` (U5002): the solver picks a negative value for `i!mul!Int(quantity, unit)`, which no run has, and ADR 0054 leaves the obligation `unknown`. Quantity times price is a common shape in business code. Its workaround, widening the result to `Int`, loses the guarantee the type states.

**Decision.**
1. **The sign lemma, as a ground fact.** For each application `i!mul!Int(a, b)` that occurs in a query's assertions, outside the body of a definition, the query holds the ground fact `(=> (and (>= a 0) (>= b 0)) (>= (i!mul!Int a b) 0))`. Here `a` and `b` are the application's own argument terms, as written.
   - The fact is an implication, so it constrains a product only when the query proves both factors non-negative, whatever the source of those facts: a refinement such as `Nat` or `Cents`, a `requires` clause, a guard, or a `len`.
   - It is a ground fact, with no quantifier, like `len ≥ 0` (`spec/12 §2`: "Axioms that would need quantifiers are instantiated as ground facts for the terms that occur in the query").
   - It is added once per distinct application, in the order the applications first occur, so the query stays deterministic (`spec/12 §10`).
2. **Only the non-negative case.** No other lemma is added: no sign rule for negative factors, no zero rule, and no monotonicity or bound. Each would be its own proposal, with its own argument and twins.
3. **Inside a definition**, such as a reflect predicate's `define-fun` body, an application gets no fact: its arguments are bound variables, and a ground fact cannot name them. Such queries are unchanged, and ADR 0053 still counts their models as unchecked.
4. **Every edition.** The fact is part of the encoding, which is not per edition. It can make an `unknown` obligation `proven` or `refuted`, but never changes a `proven` or `refuted` one (the soundness argument below). Before v1.0 the project keeps no compatibility, and accepting more correct programs needs no edition.
5. **`spec/12 §4`**, the row of the uninterpreted arithmetic functions, states the fact with its implementation (#838). Until then, it carries a note that this amendment is accepted and its implementation pending.

**Soundness.** The intended meaning of `i!mul!Int` is the product of mathematical integers. ADR 0054 defines it so in its second query (`(define-fun i!mul!Int ((x Int) (y Int)) Int (* x y))`), and every use of the symbol means that product:
- **`Int` is unbounded** (`spec/11 §7`), so `a * b` in Una is the integer product, and a refinement of the result constrains that product.
- **Fixed-width integers.** A plain `*` is the integer product, and its `overflow` obligation (`spec/18 §3`) checks that the product fits. `wrapping_mul` and `saturating_mul` apply `i!mul!Int` to their operands and then wrap or clamp the result (`wrapped(arithmetic(Mul, a, b))`, `clamped(...)` in the encoder). The fact speaks of the inner product, never of the wrapped or clamped value. A wrapped product of two non-negative `I32` values can be negative, and the fact does not say otherwise.
- **`Decimal`** multiplies the coefficients with `i!mul!Int`. The sign of a decimal is the sign of its coefficient, and any rescaling or rounding after the product is its own term. The fact applies to the exact coefficient product.
- **`F64` and `F32`** use `fp.mul`, which is not this symbol, so they are unaffected.

For all integers `a` and `b`, `a ≥ 0 ∧ b ≥ 0 → a·b ≥ 0`. So each added fact is true in the standard model, the one in which `i!mul!Int` is `*`.
- **Proven stays sound.** A query that holds the facts and is unsatisfiable is unsatisfiable in the standard model too. So a `proven` obligation stays proven relative to the model of `spec/12`.
- **Refuted stays sound.** A model of the query with the facts is a model of the query without them. Every model that ADR 0053 accepts as agreeing, where each application equals the real product, satisfies the facts. So refutation keeps its real counterexamples, and a counterexample never contradicts the fact.
- **Nothing proven or refuted changes status.** A `proven` query stays unsatisfiable with more facts. A `refuted` one has an agreeing model, which satisfies the facts. Only an `unknown` one can change, to `proven` when the facts close it, or to `refuted` when they lead the solver to an agreeing model.

**Refuted twins, for the tests on implementation.** Each proven case has a twin that must stay refuted, with a real counterexample, or `unknown`, never `proven`:

| Proven with the fact | Twin, refuted |
| --- | --- |
| `quantity: Nat`, `unit: Cents`: `quantity * unit` as `Cents` | `quantity: Int`, `unit: Cents`: `quantity * unit` as `Cents` (`quantity = -1, unit = 1`) |
| `a: Nat`, `b: Nat`: `ensures result >= 0` for `a * b` | `ensures result > 0` (`a = 0`), and `ensures result >= 1` (`a = 0`) |
| `a: Nat`, `b: Nat`, `requires a >= 0` (redundant): `a * b >= 0` | `a: Int`, `b: Int`: `a * b >= 0` (`a = -1, b = 1`) |
| `xs.len * k >= 0` with `k: Nat` | `xs.len * k >= 0` with `k: Int` (`k = -1`, `xs.len = 1`) |

In addition, there are two kinds of negative test:
- **Wrapping.** `a: I32`, `b: I32`, both `>= 0`: `a.wrapping_mul(b) >= 0` stays refuted (`a = b = 46341`, whose product 2,147,488,281 wraps to -2,147,479,015).
- **Counterexamples agree with the fact.** A refuted product query whose factors are non-negative in the model never shows a negative product.

**Consequences.**
- `line_cents` and the shapes above are `proven`.
- The consequence of ADR 0054 that a negative product of two `Nat`s stays `unknown` no longer applies: that obligation is `proven`.
- Queries without a product of two non-literal values are byte-identical, so their proof cache entries stay valid.
- A query with such a product gains one assertion per distinct application. Its text and its cache key change, so it is solved once more.
- Cost: O(1) per application, in the encoder and in the query. The facts are linear in the product's term, and the logic stays QF_UFLIA.

**Alternatives considered.**
- **Interpret the product (QF_UFNIA) in the first query.** Not chosen: it leaves the decidable fragment of `spec/12 §2`, and nonlinear integer arithmetic is undecidable, so the solver can give `unknown` or run out of time where it now answers.
- **Add the fact only when both factors are known non-negative at encoding time**, from their refinements. Not chosen: the encoder would have to decide which facts hold, while the implication form lets the solver decide. It is valid whatever the factors, and it covers facts from guards and `requires` too.
- **A quantified axiom** `∀ a b. a ≥ 0 ∧ b ≥ 0 → mul(a, b) ≥ 0`. Not chosen: queries are quantifier-free (`spec/12 §2`).
- **Also add monotonicity** (`b ≥ 1 → mul(a, b) ≥ a`, for `a ≥ 0`). Left to its own proposal. The card asks for it only as a possibility, and each lemma needs its own twins.

## Amendment (2026-12-10, Accepted): bounded products of two variables, edition 0.6

- Status: Accepted by the Owner on 2026-12-10 (decision 84)
- Decision 84, item 1: every recommended answer. Questions 1 to 4 are answered and written in below as decisions 9 to 12: edition `0.6` only, under the encoding `una-smt-2`; bounds from declared types only; the ranges of fixed-width base types count as bounds; products are admitted in `reflect` bodies, with no facts there, and `known-limits.md` says so.
- Amends: rule 5 (the uninterpreted `mul!Int`) and the refinement language of `spec/03 §3`, for edition `0.6`; and decision 4 of the amendment of 2026-11-28, for the range facts only (decision 6 below). The accepted text above is unchanged; where the two differ, this amendment governs. Nothing in it is implemented yet.
- Target: edition `0.6`. Depends on the card that opens edition `0.6` (`Edition` in `crates/una-project/src/manifest.rs` ends at `V0_5`): ADR 0142's first construct (#1596, R0.6.5) or arena card #82 or #906 (R0.6.1), whichever lands first. Every change of this amendment is listed in the edition `0.6` ledger of ADR 0121 rule 10 and under the changelog heading of ADR 0121 rule 6 for edition `0.6`.
- Source: gap 1 of the language gaps found by the covenant example of 2026-12-10. Read against `una` `origin/main` `e46b5658128d`. An adversarial review of 2026-12-10 (verdict `changes_requested`, findings P-M1, P-M2, P-L1 to P-L4 and X-L1) is folded in: the exact fold of decision 2, the encoding version of decisions 6 and 7, and the twins below.
- Specification: `spec/03 §3`, `spec/12 §2`, the row of `spec/12 §4`, `spec/12 §9` and `spec/13 §7` change with the implementation card, not with this amendment.

**Context.** The covenant rule is `subordinated * 10000 >= floor_bps * net_assets`, with `floor_bps` an input. Edition 0.5 rejects it twice:
- in an `ensures`, `floor * net` is U2014, outside the refinement language;
- in code, `floor * net` checks, but its `overflow` obligation is U5002 (`unknown`).

What the sources say:
- **The refinement language.** `docs/spec/03-types.md` §3 admits "`*` where at least one operand is a literal". Any other product in a `where`, `requires` or `ensures` is U2014. The body of a `reflect` predicate must be in the refinement language too (§4, U2015).
- **The fragment.** `docs/spec/12-verification.md` §2: every query is in QF_UFLIA. A product of two values that are not literals is the uninterpreted `i!mul!Int` (rule 5).
- **The one fact a product has.** The amendment of 2026-11-28 adds a ground fact for each application outside a definition: `a >= 0 and b >= 0 implies a * b >= 0`. Its decision 2 says: "no monotonicity or bound. Each would be its own proposal, with its own argument and twins." This amendment is that proposal for bounds.
- **Refutations.** `spec/12 §6` (ADR 0053, ADR 0054): a model that disagrees with real arithmetic at an application of `i!mul!Int` is not a run. The second query in QF_UFNIA can confirm a refutation, and never proves anything. So the overflow of `floor * net` stays `unknown`: nothing bounds the product from above.
- **Fixed-width integers.** `docs/spec/18-fixed-width-integers.md` §3 rule 1: each `*` on a fixed-width type has an `overflow` obligation. Clauses and `reflect` bodies compute exactly and have none.
- **Charter.** P8, "Unknown is not proven" (`docs/00-charter.md`). Verification stays in a decidable fragment.
- **The solver's nonlinear mode stays off** (Owner, 2026-12-03, decision 27). A library of nonlinear lemmas, proven once, is step 3 of the proof-steps plan (#2585, R0.8.0).
- **Editions 0.3 to 0.5 are being stabilized** (ADR 0144, the stabilizing record, rule 16): a release must not change what those editions accept, "nor ... the status of each obligation", except for a soundness or security fix.

The checker is stricter than the encoder. Code may multiply two variables, and the encoder handles that product soundly as `i!mul!Int`. A clause may not.

**Options.** Each is measured on the covenant, with `floor: Bps = I64 in 0..10000` and `net: Cents = I64 in 0..900000000000000`.

| Option | Soundness | Decidability | Cost | Covenant |
| --- | --- | --- | --- | --- |
| **A. Range facts from literal type bounds** (McCormick envelope), plus `*` of two non-literals in the refinement language (chosen) | Each fact is true for all integers. The argument of the sign fact carries over. | QF_UFLIA: the bound products are literals. | 4 ground facts per distinct application. | Expected to prove. Not run. |
| **B. Nonlinear arithmetic under a resource limit** (QF_NIA, accept `unsat`) | Adds Z3's nonlinear engine to what proofs trust. | Undecidable in general. Verdicts depend on the limit and the Z3 version. | Unbounded. It varies by orders of magnitude between queries. | Probably, but not predictably. Excluded by decision 27 and by the alternatives of the amendment of 2026-11-28. |
| **C. A library of lemmas, proven once** (#2585) | Sound if each lemma is proven. | Ground instances stay decidable. | O(1) per use, and the user names the lemma. | Yes, with explicit calls. The general answer, planned for R0.8.0; it needs ghost code first. |
| **D. Status quo:** `checked`, or a literal or module-constant floor | `checked` is sound but conditional, and it spends the escape budget. | Decidable. | None in the solver. | Not as a proof. A new `checked` fails the honest-completion rule. |

**Decision: option A, in edition 0.6.**
1. **The refinement language (edition 0.6).** `*` of two operands that are not literals is in the refinement language. It is encoded as the same `i!mul!Int` that code uses. This covers `where`, `requires` and `ensures` clauses and the bodies of `reflect` predicates. Editions 0.1 to 0.5 keep U2014, byte for byte except for the message (see Diagnostics).
2. **The range facts (edition 0.6).** Take each application `m = i!mul!Int(a, b)` in a query's assertions, outside the body of a definition (the same scope as the sign fact). Let `[la, ua]` be the literal bounds of `a`'s declared type, and `[lb, ub]` those of `b`'s. When both are present, the query holds these four ground facts. Each is guarded by the bounds it uses.
   - `(la <= a and lb <= b) implies m >= lb*a + la*b - la*lb`, from `(a - la)(b - lb) >= 0`
   - `(a <= ua and b <= ub) implies m >= ub*a + ua*b - ua*ub`, from `(ua - a)(ub - b) >= 0`
   - `(a <= ua and lb <= b) implies m <= lb*a + ua*b - ua*lb`, from `(ua - a)(b - lb) >= 0`
   - `(la <= a and b <= ub) implies m <= ub*a + la*b - la*ub`, from `(a - la)(ub - b) >= 0`

   Each `la*b`, `ua*lb` and so on is a literal times a term, or the product of two literals, folded to one literal. So the facts are linear.

   **The fold is exact.** Every product and sum of bounds is computed with exact integer arithmetic (`una-core`'s `BigInt`, `crates/una-core/src/bigint.rs`), never in a machine type, and emitted as an SMT-LIB integer literal of any size. A bound of `U64` gives `ua*ub = (2^64-1)^2 = 2^128 - 2^65 + 1`, above `i128::MAX`; a fold that wrapped or saturated would write a false fact, and a false fact can make a query `proven` that is not. The soundness argument assumes that each folded literal is the true value, and this rule is what makes it so. A fold that cannot be computed exactly (it never happens with finite literals, but an implementation limit could) emits no fact for that application, never an approximate one.
3. **Where bounds come from.** A factor gets bounds only when it is an atom whose declared type has literal bounds. An atom is a binder, a field term or a `.len` term, and `.len` has only the lower bound `0`. Literal bounds come from:
   - a range (`in a..b`, `in a..<b` as `b - 1`);
   - a range whose bound names a module constant (edition 0.5 already folds it to a literal);
   - the range of a fixed-width base type (decision 11).

   A factor without a lower and an upper bound gets no facts, so only the sign fact applies to it. Bounds are never read from `requires` clauses, guards or other hypotheses (decision 10).
4. **Order.** The facts follow the sign fact of each application, in the order the applications first occur, so the query stays deterministic (`spec/12 §10`).
5. **Inside a definition**, such as a `reflect` predicate's `define-fun`, an application gets no fact, as with the sign fact: its arguments are bound variables.
6. **A new encoding version.** The range facts and the admission of `*` in clauses define a new encoding, `una-smt-2`. A package of edition `0.6` pins `encoding_version = "una-smt-2"` in its lock (`spec/12 §9` rule 1, `spec/13 §7`); packages of editions `0.3` to `0.5` stay on `una-smt-1`, byte for byte, and their queries never carry a range fact. So a lock names exactly one encoding, and an auditor or the G6 differential can tell from the lock which facts a proof used. For the range facts, this amendment **supersedes decision 4 of the amendment of 2026-11-28** ("the fact is part of the encoding, which is not per edition"): from this amendment, the encoding is chosen per edition, through the version the lock pins. The sign fact is part of both versions, unchanged. A lock of an edition `0.6` package that pins `una-smt-1`, or an edition `0.5` lock that pins `una-smt-2`, is U5003 with the repair `una ita lock`.
7. **Which edition decides.** The edition that selects the encoding of a query is the edition of the package that owns the obligation, the package whose code or clause the obligation is checked in. A callee's contract inlined into a caller's query is encoded under the caller's version: a `requires a * b <= 1000` of an edition `0.6` function, checked at a call in an edition `0.5` package, gets no range facts (see Edition).
8. **Unchanged:** the sign fact, ADR 0053 and ADR 0054's second query, and the meaning of `wrapping_mul` and `saturating_mul`. The facts speak of the inner product only.
9. **Edition 0.6 only** (question 1). The facts change `unknown` obligations into `proven` ones, which ADR 0144 rule 16 forbids in editions `0.3` to `0.5` outside a soundness or security fix. Decision 82, question 9, admits an encoding change in those editions only when every obligation keeps its status, which the range facts do not do; so "every edition" was not available.
10. **Bounds from declared types only** (question 2), not from `requires` clauses or guards. That is O(1) and deterministic. Bounds from hypotheses need the encoder to choose among many facts, and they belong to a later amendment with their own twins.
11. **Fixed-width ranges count as bounds** (question 3). They are type facts that the query already assumes. They do not close the covenant alone, but they keep `I32 * I32` overflow refutations honest.
12. **Products in `reflect` bodies are admitted, with no facts there** (question 4), and `known-limits.md` says so. Refusing them would make the refinement language differ between clauses and predicates.

Option C stays the general answer: products of three or more variables, comparisons between two variable products, and bounds that come from hypotheses.

**Edition.** Edition 0.6, both parts. Part 1 is new syntax in clauses. Part 2 changes `unknown` obligations into `proven` ones, which changes what an edition accepts. This departs from the sign fact, which applies to every edition (decision 9). The section that ADR 0121 rule 10 requires:
- **Words:** none.
- **Clashes:** none that rejects. No program accepted in edition `0.5` is rejected in edition `0.6`, and no `proven` or `refuted` status changes. Results do change towards acceptance: a clause with a product was U2014 and is accepted, and an obligation can move from `unknown` to `proven`, or to `refuted` with a real counterexample (Soundness). The lock changes from `una-smt-1` to `una-smt-2` (decision 6), which `una ita lock` rewrites when a package moves to `0.6`.
- **Older callers of newer contracts:** an edition `0.6` function whose `requires` contains a product, called from a package of edition `0.5` or earlier, is checked at that call under `una-smt-1` (decision 7), with no range facts. The caller may then get U5002 for a precondition that a `0.6` caller proves. That is sound, and it is a surprise, so `known-limits.md` states it. Admitting the clause in the callee does not change what the `0.5` caller accepts: a `requires` it cannot prove was already U5002.
- **Migration:** none needed. A covenant written with a literal floor may change it to a parameter.
- **Unsettled points:** none.
- **Trust:** no change. No new `checked`, `trusted` or declassification.
- **Security:** no information-flow rule changes. Clauses are exempt from label checks (`spec/07 §7` rule 6). Nothing new in `tcb` or `out_of_model`.

**Soundness.** The standard model reads `i!mul!Int` as integer `*`, as ADR 0054's second query defines it. Each fact is an implication whose consequent follows from a product of two non-negative differences, which is non-negative for all integers. So each fact is true in the standard model, whatever terms `a` and `b` are and whatever bounds the encoder reads. A wrong bound makes the antecedent false, and the fact says nothing. The three points of the amendment of 2026-11-28 then hold unchanged:
- **Proven stays sound.** An unsatisfiable query with true facts added is unsatisfiable in the standard model.
- **Refuted stays sound.** Every model that ADR 0053 accepts as agreeing has each application equal to the real product, so it satisfies the facts. Counterexamples never contradict a fact.
- **Only `unknown` can change**, to `proven` or to `refuted`.

Admitting `*` in clauses is sound for the same reason that code's products are sound today: a clause proven for every interpretation of `i!mul!Int` holds for the standard one, and a `requires` that contains a product must be proven at each call under the same encoding. A `requires` that is false in every run makes the callee vacuously correct, as any false `requires` does today. No caller can prove it, so no run reaches the callee.

On the covenant, by hand, not run: with `a = floor`, `ua = 10000`, `b = net` and `lb = 0`, the third fact gives `m <= 10000 * net <= 9 * 10^18`; `2^63 - 1` is about `9.223 * 10^18`, so the `overflow` obligation closes.

**Complexity.**
- **Encoder:** O(1) per distinct application to read two type bounds, through the binder's type that the walker already holds. It emits 4 facts, each linear in the size of the argument terms.
- **Facts:** 4 facts of O(1) size per distinct application whose factors are both atoms (decision 3). An atom is a binder, a field path or a `.len` term, so a fact's size is bounded by the length of a field path. The quadratic growth in the nesting depth of products noted in the update of 2026-12-01 belongs to the sign fact, not to these facts: a nested product is not an atom and gets none.
- **Distinct applications:** O(k · s) for `k` applications of size `s` with hash-consed terms; O(k^2 · s) with pairwise term comparison, as the sign fact does today. The implementation should hash terms.
- **The fold:** exact arithmetic on literals of at most a few hundred bits (`U64` squared is 128 bits), O(1) for the bounds the language can write.
- **Solver:** the logic stays QF_UFLIA. Its worst case is unchanged in kind: linear integer arithmetic is NP-complete, as today.
- **Average:** 4 assertions per product. Queries without a product of two non-literals are byte-identical, so their cache entries stay valid.
- The options not chosen: B is unbounded (QF_NIA is undecidable); C is O(1) per lemma use; D is O(1) at run time per `checked`.

**Diagnostics.** No new code.
- **U2014, editions 0.1 to 0.5.** Same code and span. The message gains one clause: "edition 0.6 admits a product of two variables". Messages are outside the frozen surface (ADR 0144 rule 16). `una fix` makes no edit: moving a package to a new edition is the user's choice.
- **U5002 for an `overflow` of `a * b`, edition 0.6.** When a factor's type has no literal upper or lower bound, the reason names that factor: "`floor` has no bound in its type, so the product is not bounded". Rule 10's repair "a stronger parameter type" (cost 0) comes first, and it names a range type.
- **U5002 for a comparison of two variable products.** The reason says that the range facts bound one product at a time, and points at `known-limits.md`.

**Conformance cases, for the implementation.** Edition 0.6, **must accept** (status `proven`):
1. `pub scaled(net: Cents, floor: Bps) -> I64 = floor * net`, with the `overflow` obligation proven.
2. The covenant with `floor_bps: Bps` as a parameter: every `ensures` and every `overflow`.
3. `pub at_least(x: I64 in 0..10, y: I64 in 1..10) -> Bool` with `ensures x * y >= x`, from the first fact with `lb = 1`.
4. `ensures result == a * b` for `pub mul(a: Small, b: Small) -> Int = a * b`: the same symbol in code and clause.
5. A `requires a * b <= 1000` that a caller of edition `0.6` proves from its own bounds.
6. A `kind Area = Int where it >= 0` with `w * h` and range-typed `w` and `h`.
7. Byte-identity: a query with no product of two non-literals has the same text as on v0.5.x.
8. `a, b: U64 in 0..4294967295`: the `overflow` of `a * b` at `U64` is `proven` (`(2^32-1)^2 < 2^64`), with the fold of `ua*ub` exact.
9. A `predicate reflect over(x, y, k) = x * y > k`, called in code at the extremes of `U64` and of `I64` (`0`, `1`, the maximum, and for `I64` the minimum and `-1`): the interpreter and a built executable give the same value as the definition, for every pair (`spec/18 §2.4`: `reflect` bodies compute exactly in every engine).
10. The lock of an edition `0.6` package pins `encoding_version = "una-smt-2"`; the lock of an edition `0.5` package in the same workspace pins `una-smt-1`, and its queries are byte-identical to v0.5.x.

**Must reject.** Each must never be `proven`.
1. Edition 0.5: a clause with `floor * net` is U2014, and the `overflow` of `scaled` is U5002, as on v0.5.5 except the message.
2. Edition 0.6: `floor: Nat` has no upper bound, so the `overflow` of `floor * net` is U5001 with a real counterexample, or U5002.
3. Edition 0.6: `net: I64 in 0..4611686018427387904` (`2^62`) with `floor: Bps`: the bounds' product exceeds `I64`, so the result is U5001 with a counterexample that agrees with arithmetic.
4. Edition 0.6: case 3's twin with `y: I64 in 0..10` is U5001 (`x = 1, y = 0`).
5. Edition 0.6: `a.wrapping_mul(b) >= 0` for `a: I32 in 0..2147483647`, `b: I32 in 0..2147483647` stays U5001 (`a = b = 46341`).
6. Edition 0.6: `a * b <= c * d` with equal ranges and no other fact is U5002, which is documented as the remaining limit.
7. Edition 0.6: a refuted product query never shows a product outside the bounds its facts give.
8. Edition 0.6: `a, b: U64` with no `in`: the `overflow` obligation of `a * b` at `U64` is U5001 (`a = b = 2^32`) or U5002, never `proven`. This is the twin of the exact fold: a fold that wrapped `ua*ub` would make it `proven`.
9. Edition 0.6: the same with `a, b: I64`, at the extremes `-2^63` and `2^63-1`: U5001 or U5002, never `proven`.
10. An edition `0.5` package whose lock pins `una-smt-2`, and an edition `0.6` package whose lock pins `una-smt-1`: each is U5003.
11. Edition 0.5 caller, edition 0.6 callee: the callee's `requires a * b <= 1000`, with the caller's `a` and `b` range-typed, is U5002 at the call in the `0.5` package (decision 7), never `proven` through facts the `0.5` encoding does not have.

**Cards.** Card numbers are given when the cards are filed.
1. **Verification: bounded products of two variables, edition 0.6.** The checker admits the product in the refinement language in edition 0.6, and the encoder adds the range facts under `una-smt-2`; the conformance cases above; the specification changes listed in the header. Depends on the card that opens edition `0.6`. Lane S: it changes the verifier's encoding.
2. **Docs, no edition: a `known-limits.md` entry for products in editions up to 0.5.** It names U2014 and U5002, the module-constant workaround (#2581), and the U5002 repair that guards in code.
3. **Docs, with card 1: a `known-limits.md` entry for edition 0.6**, on comparisons between two variable products, bounds that come from hypotheses, and products in a `reflect` body, which get no facts there. It points to #2585. A second line says that a caller of edition `0.5` or earlier gets no range facts for a `0.6` callee's `requires` (decision 7).

**Not verified at acceptance.**
- Nothing was run: no `una`, `cargo` or Z3. The covenant's closure and every conformance outcome are hand arguments.
- That the walker holds each factor's declared type at the point it encodes `i!mul!Int` (decision 3) is not checked. The implementation card checks it first.

## Amendment (2026-12-24, Accepted): where the refinement of a field holds

- Status: Accepted by the Owner on 2026-12-25, decision 212, for every edition. The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs.
- Amends: rule 4 (ground facts), for the refinement of a field; two clauses of decision 6 of the amendment of 2026-12-10; and one sentence of rule 6 of ADR 0147. Decision 4 below quotes the three and says what each now means.

**Decision.**

1. In rule 4, "the refinement of a record field applied to the field's term, under the tag of its variant for a sum" reads: "the refinement of a field applied to the field's term, where the field has a value: under the tag of every variant between the field and the binder its term starts from, where the index of every array element in the term is in range, and on the paths that have that binder". In the same way, a term for the stack under the top of another has a value where that stack has an item.
2. A path has the binders that its own hypotheses name, the binders that all the alternatives of a branch inside it have, and the binders that the paths around it have. The consequent of an implication is a path too, inside the path that has the implication. Every path has the binders in scope where the obligation stands. A fact that holds on every path is asserted once for the query; any other fact is asserted beside the hypotheses of the outermost path that has its binders. A fact with no such path is not part of the query, and neither is a fact about a term of a function whose range of arguments this encoding does not state.
3. The other ground facts of rule 4, `len ≥ 0` and `0 ≤ tag < n`, and the sign of a product hold for every value of their terms and are unchanged. On a path that has a value of a kind, its refinements hold as before; if no value can meet them, every goal on that path is still proven, since no run reaches it. What is new is only that a refinement is not used where there is no such value.
4. **The encoding keeps its names.** The rule is the same in every edition. Editions `0.1` to `0.5` stay on `una-smt-1`, and edition `0.6` keeps the version its lock pins. No lock changes. In editions `0.3` to `0.5` the change lands as a soundness fix under ADR 0144, rules 14, 16 and 19. For the refinement of a field, this decision governs over three earlier texts:
   - Decision 6 of the amendment of 2026-12-10: "packages of editions `0.3` to `0.5` stay on `una-smt-1`, byte for byte". They stay on `una-smt-1`; the text of a query may change by decisions 1 and 2 above, and in nothing else.
   - The same decision: "So a lock names exactly one encoding, and an auditor or the G6 differential can tell from the lock which facts a proof used." The lock names the encoding, and the release of `una` that made a proof tells which form of this rule it used.
   - ADR 0147, rule 6: "Editions `0.3` to `0.5` stay on `una-smt-1`, byte for byte." It reads as the first point does.
5. The key of the proof cache covers the exact text of the query (`spec/12 §9`), and a lock holds no result. So a query whose text changes is solved again, and one whose text stays keeps its answer.

**Cost.** Placing the facts takes O(q · d · log q) for a query of size q whose paths nest d deep, counting a comparison of two terms as one step. A fact is repeated at most once per path that has its term. The logic stays QF_UFLIA, with no quantifier.
