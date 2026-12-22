# 0103. Refined elements of collections

- Status: Accepted
- Date: 2026-10-14
- Deciders: Una project (accepted on 2026-10-14)
- Resolves: issue #39 (v0.1 review R-012, deferred by ADR 0040)
- Target: edition `0.3`. Editions `0.1` and `0.2` keep ADR 0040: a refined type argument stays U2002 there. The Gate 1 pin (v0.1.9, edition `0.1`) does not move.
- Loosens: edition `0.3` accepts programs that edition `0.2` rejects (rule 9). This needs an amendment of the preview rule of `spec/13 §7` (ADR 0056, amendments of 2026-10-13), which this record proposes with it.
- Amends, in edition `0.3`: ADR 0040 rules 1 and 2; `spec/03 §3`, `§6`, `§7`; `spec/12 §3`, `§4`; `spec/13 §7`; `spec/14 §1`; `spec/17 §2` rule 4; `spec/21 §2`, `§4`

## Context

ADR 0040 rejects a refined type as a type argument: `List[Pos]`, `Option[Seats]`, `Map[Text, Pos]` and `Box[Pos]` are U2002, and a type argument inferred from a refined value is its base. That closed R-012, where such signatures were shown by `una contract` but never checked. It also took away a common way to state a fact once: "every price in this list is positive" has to be checked again wherever an element is used, with a guard or `checked`.

ADR 0040 recorded the alternative (E5 B): obligations where a collection is built, and facts where an element is read. It was set aside because it seemed to need quantifiers, "for every element", which `spec/12 §2` keeps out of every query. This record shows that it does not:

- **The refinement of a kind is closed.** A kind's `where` clause speaks only of `it`, of literals and of predicates (`spec/03 §3`); a range's bounds are literals. So "every element of `xs` satisfies `φ`" never depends on another variable of the program. Two element types compare by one quantifier-free query over a fresh binder: `φ_A(e) ∧ ¬φ_B(e)` is unsatisfiable exactly when `∀e. φ_A(e) ⇒ φ_B(e)` holds. ADR 0037 already compares the refinements of function types this way.
- **Elements reach code only through binders and projections.** Una has no indexing operator and no element projection in the encoding. An element is read through a prelude function's result (`first`, `at`, `first_where`, `or_else`, a map's `get`), a pattern variable (`Some(x)`, a payload field), a loop variable (`for x in xs`) or a lambda's parameter (`map`, `filter`, `fold`). Each of these is a term the query already names, so the element's refinement is a ground fact about that term, as the refinement of a record field is today (`spec/12 §3`).
- **Values are immutable.** A list never changes after it is built. `set`, `append` and a map's `set` give a new value (`spec/17`, `spec/21 §5`). A fact proven when a value is built holds for as long as the value exists.

## Decision

1. **Refined type arguments are well-formed in edition `0.3`.** A refined kind, a type with range sugar, or a type that contains one MAY be a type argument: `List[Pos]`, `Option[Int in 0..5]`, `Result[Seats, E]`, `Map[Text, Pos]`, `Map[Pos, Text]`, `Box[Pos]`, and `List[List[Pos]]`, in a signature, a kind's fields, a function type, an annotation and a written type argument. ADR 0040 rule 1 stays in force for editions `0.1` and `0.2`. A refined type satisfies a constraint of `spec/20 §1` when its base does: `Pos` satisfies `Integer`, so `Map[Pos, V]` is well-formed.

2. **A refined position is a fact about every value at it.** Each position of a type (its top, a list's element, each type argument of `Option`, `Result`, `Map` or a kind, and the parameters and result of a function type: the positions of `spec/13 §5`, ADR 0067) may carry a refinement. The invariant that every rule below keeps is: **every value at a refined position satisfies its refinement**. Rules 3 to 5 keep it where values are built. Rule 6 uses it where they are read.

3. **Obligations at construction.** A value flows into a refined position only at a flow site of `spec/12 §3` (an argument, a constructor field, an annotated `let`, an assignment, an `edit` call, a join, a return or a lambda's result) or at a list literal's element. Each such flow is a `refinement` obligation:
   - **A list literal** with element type `T`: one obligation per element, `φ_T` of that element, under the path context of the literal. `[]` gives none.
   - **A constructor of a generic kind,** `Some(x)` or `Ok(x)` included: the field whose type is the parameter, instantiated with the refined type, is a constructor field, so its obligation is the one `spec/12 §3` already generates for a refined field.
   - **A prelude function** whose parameter has the refined type after instantiation: `append`'s `item`, `set`'s `item`, `or_else`'s `default`, and a map's `with` and `set`, at `key` and `value`. Each is an argument flow.
   - **A function's result** that becomes an element: the result of `map`'s `each` flows into the element type of the result list, and `fold`'s `step` into the accumulator type. These are lambda results, so a lambda's body gets one obligation over every normal return path (ADR 0037 rule 7), with the refinement of its parameters as hypotheses.
   - **The body of a `together for`** (`spec/19 §2` rule 2), which makes one element per task. When the element type is refined, given by an annotated `let`, an assignment's place or another expected type, the body's value flows into it. That is one obligation over the body's normal return paths, as for a lambda's result, with the loop variable's refinement as a hypothesis. Without an expected type, the element type follows rule 5, the body's value being the one value that determines it.
   - **A whole collection** flowing into a type with a refined position (rule 4).

   No obligation arises where the elements come from a value already at that type. `filter`, `sort`, `first_where`, a map's `without`, `remove`, `keys`, `values` and `entries`, `first` and `at` only return elements they received.

4. **Subtyping of collections, by variance.** A flow of a value of type `C[σ̄]` into `C[τ̄]` compares each refined position as ADR 0046 compares labels:
   - **Covariant positions,** that is the element of `List`, both arguments of `Map`, the arguments of `Option` and `Result`, the result of a function type, and a covariant parameter of a user kind: one obligation `φ_σ(e) ⇒ φ_τ(e)` over a fresh binder `e`, when `τ` carries a refinement that `σ` does not carry as the same refined kind or the same range.
   - **Contravariant positions,** the parameters of a function type: the implication the other way (ADR 0037 rule 1).
   - **Invariant positions,** a parameter of a user kind that appears in a function type (ADR 0046): both implications.

   The obligation is closed. It holds no hypothesis of the path context, since a kind's refinement speaks of nothing else (Context). So the same pair of refinements gives the same query wherever it is compared, and the proof cache answers it after the first time.
   - `List[Pos]` flows into `List[Int]` with no obligation. `List[Int]` flows into `List[Pos]` with the obligation `true ⇒ e > 0`, which is refuted: a list of integers is not known to hold only positive ones. A list is converted by building it at the refined type (Consequences).
   - **`edit` arguments are invariant in effect.** An `edit` argument flows in at the call and its final value flows back into the caller's place (`spec/17 §5` rule 2). So passing a `List[Pos]` place to an `edit xs: List[Int]` parameter gives the refuted obligation of the flow back. A callee that may write any integer into the list cannot be given a list of positive ones. No rule is added: the flow back is already a flow site.

5. **Instantiation.** A type argument that is written, or fixed by the expected type, is that type, refinement included. One fixed by `edit` arguments' places is their type when every such place agrees on the refinement, as the same refined kind or range. Otherwise it is the base, and each refined place then gets the refuted flow back of rule 4, which names it. The expected type fixes it where it determines it, as `List[Pos]` does for `append`'s result. A type argument inferred from values keeps a refinement only when both of these hold:
   - every value that determines it has that refinement at that position, as the same refined kind or the same range. A lambda's result counts as such a value, typed with the type arguments at their base;
   - the type parameter occurs only at covariant positions of the callee's result type. In `make[T](x: T) -> fn(T) -> Bool`, `T` is at a contravariant position, so `make(p)` gives `fn(Int) -> Bool`.

   Otherwise the type argument is the base, as in ADR 0040 rule 2. The base of a type is the type with every refinement removed, at every position.
   - So `Some(p)` and `[p, q]` with `p, q: Pos` are `Option[Pos]` and `List[Pos]`; `[p, 1]` is `List[Int]`. `contains(prices, item: n)` with `n: Int` instantiates `T` with `Int`, and asks nothing of `n`.
   - In a generic kind whose parameter is invariant (ADR 0046), an inferred type argument is the base. Only a written or expected type gives it a refinement, so an inferred refinement never meets an invariant flow.
   - An editable binding without an annotation has the type of its initial value with every refinement removed, at every position (`spec/17 §2` rule 4, extended from the top). An annotation, as `let edit out: List[Pos] = []`, makes each refinement an invariant of the binding, and so of a loop that updates it (`spec/17 §5` rule 3).
   - **Map lookups take the key's base.** `has`, `get`, `remove` and `without` take `key` at the base of `K`. A lookup stores nothing, so a key outside the refinement only finds no entry. `with` and `set` take `key` at `K` (rule 3).

6. **Facts on access.** The hypotheses of `spec/12 §3` gain the refinements of nested positions:
   - **Binders.** A binder whose type is refined at its top gets that refinement, as today. So a pattern variable (`when o is Some(x)`), the value of `if none fail` and `if error fail`, a loop variable (`for x in xs`), a lambda's parameter and the result of a call each get the refinement of the position they come from, once rule 5 has given them that type. A join (`if`, `when`, `if none use e`, `if error use e`) keeps a refinement at a nested position when every branch has it there, as the same refined kind or range, or when the expected type gives it, and then every branch flows into it. At the top, a join's type is as today. So `o if none use 0` with `o: Option[Pos]` is an `Int`.
   - **Projections.** The ground facts of `spec/12 §3` already apply the refinement of a record field to the term of that field. They extend to the instantiated type: the refinement of a position applied to each term in the query that projects it, under the tag of its variant. These positions are the `value` of an `Option` or `Result`, the field of a generic kind's value at a refined argument, and the `value` of a map's `get` under its tag `Some`.
   - **Prelude results.** `first(xs)` and `at(xs, i)` on a `List[Pos]` are `Option[Pos]`, `first_where` too, `or_else` is `Pos` when both its arguments are, and a map's `get` is `Option[V]` with `V` refined. With rule 5, these follow from the generic signatures of `spec/14 §1` and `spec/21 §2` without a special case.
   - In a generic body, nothing changes: the type parameter carries no refinement, and its sort has no facts.

7. **Why the facts are sound.** A fact on access is assumed, never proven, so it relies on the invariant of rule 2. A value at a refined position comes from one of these:
   - a flow site, where rules 3 and 4 put an obligation, which tier 1 proves;
   - a prelude function that returns values it received at the same position, as `filter`, `sort` and `first` do (the trusted signatures of `spec/14 §1` and `spec/21 §2` say which, Decision 3);
   - a user generic function, instantiated with a refined type argument. Its body is verified once for an abstract `T` (`spec/20 §5`). It has no way to make a value of `T` but from values of `T` it received: Una has no literal, conversion, default or decoder of a type parameter, no arithmetic on one (`spec/20 §1` rule 6), `to_int()` only leaves `T`, and the prelude functions it calls are parametric too. So every `T` it returns came from a `T` its caller proved, by rule 3;
   - a handler operation's result, which flows into the operation's declared type (`spec/12 §3`), or a host operation, whose declared types hold no refined argument (`spec/14 §3`).

   Runtime values are unchanged: refinements are erased in the interpreter and the native backend, and no check is added at run time.

8. **The verifier's encoding** (`spec/12 §4`).
   - **Sorts erase refinements.** `List[Pos]` and `List[Int]` are the same sort, `i!List_Int`, as `Pos` and `Int` are both `Int` today. A value keeps its term when it flows from one to the other, so a fact proven of it stays attached through every flow, and no conversion function enters the query.
   - **The fresh binder** of a collection obligation (rule 4) is declared like ADR 0037's binders: a `u!v!` constant named by the position's path of `spec/13 §5` (`element`, `arg 2`), never bound by a quantifier. The query stays in `QF_UFLIA`.
   - **Goal and message.** The goal prints as `<position> of <value>: <refinement>`, as ADR 0037 prints `parameter x of f: x > 0`. For example, `element of prices: element > 0`, `arg 2 of stock: arg_2 >= 0`. The message is "refinement `<goal>` is refuted", and the counterexample binds the binder by its name (`spec/12 §7`).
   - **Repairs** (`spec/13 §3`). At a list element or an argument, the repairs of a `refinement` obligation are as today. At a collection flow, the one repair is the refined type at the source, where the collection is built.

9. **Editions, and what this loosens.** Every rule above applies only in edition `0.3`.
   - **Edition `0.3` accepts programs that edition `0.2` rejects.** It accepts refined type arguments, which `0.2` rejects with U2002, and that is a construct edition `0.3` adds. It also accepts some programs that `0.2` can express: `when Some(p) is Some(x)` followed by a call that needs `x > 0` is refuted in `0.2`, where the option is `Option[Int]`, and proven in `0.3`. Erasing the refinements does not give a program `0.2` accepts, so this is not one of the narrowing constructs that the preview rule of `spec/13 §7` admits. This record therefore amends that rule: "A later `0.3.x` release MAY also accept refined type arguments, and the facts on access they give (ADR 0103), in a package of edition `0.3`."
   - **What it does not loosen.** No obligation of edition `0.2` is dropped or weakened. Every program that edition `0.3` newly accepts is accepted on facts that rule 7 shows sound.
   - **A program of edition `0.2`, checked as `0.3`,** may see a type with more refinements than before (rules 5 and 6). It gains no obligation from that:
     - every such refinement is inferred, at a nested position, and covariant (rule 5);
     - it flows only into the base, which a program of edition `0.2` writes, or into a position that rule 5 inferred from the same refinement. Neither gives an obligation (rule 4);
     - an editable binding without an annotation drops it (rule 5).

     Only the added facts change its queries. A query may then take another number of solver steps, so under the fixed `step_budget` an obligation proven in `0.2` can become unknown (U5002) in `0.3`. Such a program can gain an error under the step budget, and can lose one where the added facts prove an obligation that edition `0.2` refuted (the loosening above). A check over the conformance cases and examples of edition `0.2`, run as `0.3`, pins that their outcomes stay the same, or lose only the U5001 and U5002 of obligations that the added facts prove.

10. **Diagnostic codes.** None is added.
    - U2002 keeps its meaning for a refined type argument in editions `0.1` and `0.2`. Its explanation (`una explain U2002`) gains a line saying that edition `0.3` accepts them (ADR 0103).
    - The obligations of rules 3 and 4 are of the kind `refinement`, so they are U5001 when refuted and U5002 when unknown, as today.
    - A `where` clause of an element type outside the refinement language is U2014 where the kind is declared, as today.
    - U2025 still requires a map's key type to satisfy `Ord`, by its base (rule 1).

## Labels

Labels and refinements are independent at every position (`spec/03 §5`). `List[secret[PII] Pos]` has a `secret[PII]` element whose base is refined. Every rule of `spec/07` reads only labels and stays unchanged:
- flows compare the labels of each position by ADR 0046, and the refinements by rule 4, separately;
- the symbolic labels of a generic function (`spec/07 §7` rule 8) are replaced at a call by the labels of the type argument, whatever its refinement;
- the verifier erases labels (`spec/12 §4`). So an obligation, or a fact on access, is a judgment at compile time over every run, and it makes no value depend on another at run time. A fact about a `secret` element that discharges an obligation on a `public` value creates no flow: neither value is read to prove it, and nothing of it remains in the executable.

The re-check of the formal track (F1) models information flow and erases refinements (`docs/plan/formal-track-status.md`). So this record changes no theorem of F1, below.

## Generics

- **Constraints** (`spec/20`, ADR 0066). A refined type satisfies a constraint by its base (rule 1). Inside a generic body nothing changes: `T` has no refinement, and its order and `to_int()` stay uninterpreted.
- **Instantiation** is rule 5. A generic function's contract is instantiated with the refined type argument as with any other, so its `ensures` about `T` values hold together with the refinement facts of rule 6.
- **Parametricity** carries the soundness of rule 6 through user generic functions (rule 7). It is a property of the language as it stands. A future construct that can make a value of a type parameter other than by passing one on MUST either be unavailable at a refined `T` or check the refinement where it makes the value. Its ADR states which. Such constructs include a decoder `decode[T]`, a default value of `T`, a literal of an `Integer` `T`, and a constraint that allows `+` or `-` on `T`: with the last, `x - x` at `T = Pos` would be a `Pos` that is `0`.

## The formal track (F1)

- **No theorem changes.** F1 proves information flow, authority and trace safety over the Core IR that `una core --json` exports. Refinements are outside that model by design: a predicate is counted "outside the flow model", and labels are what its theorems speak of.
- **The importer.** The Core IR already gives every position a refinement (`spec/09 §2`, `τ ::= {ν: b | φ}^ℓ`), so the export keeps its schema, `una.core/1`. A refinement now appears at nested positions where it never did. The importer of the re-check MUST read it and ignore it, as it ignores top-level refinements. Until it does, a declaration that holds a refined type argument is "not re-checked", never accepted. The corpus delta of the implementation PR shows which.
- **Refinement soundness** is not a theorem of F1 today, at the top level or nested. Rule 7 is the argument for the nested case. A theorem of refinement typing, "every value at a refined position satisfies its refinement", is an open obligation for a later milestone of the formal track. This record adds it to the formal-track status page as "accepted, not proved", as ADR 0092 did for trace safety.

## Complexity

Let `n` be the size of the program, `d` the depth of a type, and `t` the number of terms of a query.
- **Type checking.** A flow compares two types position by position: O(d). Instantiation (rule 5) is one pass over the values that determine each type argument, so it is linear in the call's arguments.
- **Obligations.** A list literal of `k` elements gives `k` obligations, as `k` arguments of a call do. A collection flow gives at most one obligation per refined position of the type, two at an invariant one: O(d), and none when the refinements are the same kind. Each is a closed query of size O(|φ_A| + |φ_B|) over one binder. The same pair of refinements gives the same query text, so the proof cache solves it once per package.
- **Facts.** Each projection term of the query at a refined position adds one ground instance of the refinement: O(t · |φ|) per query, as the record-field facts of `spec/12 §3` already cost.
- **Overall**, the number of obligations and the size of each query grow linearly in `n` for types of bounded depth, and no query holds a quantifier. Scaling tests pin it: a list literal of 10, 100 and 1,000 elements; a chain of 1,000 `append`s into a `List[Pos]` binding in a loop; and types nested 1 to 8 deep. The per-element cost of each stays within a fixed ratio.

## Tests

Conformance cases, each rejected and accepted forms, in edition `0.3`, and the same programs in editions `0.1` and `0.2`, where U2002 stays:
- a list literal with one element outside the refinement: U5001 at that element;
- `append`, `set`, `or_else` and a map's `with` and `set` with an argument outside the refinement;
- `map` whose lambda returns a value outside the element refinement, and one whose lambda's parameter fact proves it;
- a `together for` under an annotated `List[Pos]`, whose body is sometimes outside the refinement: U5001;
- two `edit` arguments whose places fix one type parameter with different refinements: the refined place's flow back is refuted;
- the conformance cases and examples of edition `0.2`, checked as `0.3`, keep their outcomes, or lose only the U5001 and U5002 of obligations that the added facts prove;
- `List[Int]` into `List[Pos]` (refuted, with the binder `element` in the counterexample), `List[Pos]` into `List[Int]` (no obligation), and the same through `Option`, `Result`, `Map` and a covariant user kind;
- an invariant user kind with two different refinements (refuted both ways);
- an `edit` argument of `List[Pos]` to an `edit xs: List[Int]` parameter: refuted by the flow back;
- facts on access through `first`, `at`, `first_where`, `or_else`, `when ... is Some(x)`, `for x in xs`, a lambda's parameter, `fold`'s accumulator and a map's `get`, each proving an obligation that edition `0.2` refutes;
- a loop that builds a `let edit out: List[Pos]` by `append` under a guard, and keeps the refinement as its invariant;
- a map lookup with a key outside a refined key type: no obligation;
- a generic user function instantiated with `Pos`: an argument outside it is refuted, and its result gives the fact;
- labels: a `List[secret Pos]` keeps every label check of `spec/07` unchanged (one rejected flow, one accepted);
- inference: `[p, 1]` is `List[Int]`; an un-annotated `let edit xs = [p]` accepts a later `append` of a negative value;
- the scaling tests of Complexity.

## Consequences

- `una contract` and the report show refined type arguments, and each is checked where values are built, which closes what R-012 found missing without the rejection of ADR 0040.
- **How a list becomes refined.** A list of a base type is not converted by a flow (rule 4). It is built at the refined type: a literal, a `map` whose function returns the refined type, or a loop that appends to an annotated binding under a guard. A `filter` whose predicate implies the refinement does not narrow the type (Alternatives).
- Agents and readers state an element fact once, in the type, and the verifier carries it to every access. The guard or `checked` at each use is no longer needed.
- Runtime behavior, the interpreter and the native backend are unchanged.
- Edition `0.3` gains a looser rule than its preview rule allowed (rule 9). That is the reason this record needs acceptance by the project before it is implemented.

## Alternatives considered

- **Quantified facts in tier 2,** as ADR 0040 expected: `∀i. 0 ≤ i < len(xs) ⇒ φ(at(xs, i))`. Not chosen: quantifiers leave the decidable fragment of `spec/12 §2`, make `unknown` common, and are not needed, since elements are only reached through named terms (Context).
- **An element function in the encoding** (`i!at!List`), with the refinement of every element term. Not chosen: Una has no indexing operator, so there is no term to apply it to, and it would add a second way to name an element beside the binders that already exist.
- **Narrowing `filter`,** a `filter` whose result has the refinement its predicate implies, `xs.filter(fn(x) -> x > 0)` as a `List[Pos]`. Deferred: it needs a signature whose result type depends on its argument, which the prelude does not have. A loop with a guard (Consequences) expresses it today.
- **Keep the refinement on inferred type arguments always.** Not chosen: `fold(xs, initial: p, step: fn(acc, x) -> acc - x)` would instantiate the accumulator with `Pos` from `initial` and refute the lambda, an obligation that a program accepted by edition `0.2` never had. Rule 5 keeps a refinement only when every value that determines it agrees.
- **Lookups at `K`,** with an obligation on the key of `get`. Not chosen: a lookup stores nothing, and the obligation would reject a correct program that looks up a key the map cannot hold.
- **Allow it in edition `0.2`.** Not chosen: edition `0.2` keeps its promise that a later release does not change what it accepts (`spec/13 §7`).

## Amendment (2026-12-08, Accepted): a join flows into its expected type branch by branch, in the preview editions

- Status: Accepted by the Owner on 2026-12-08 (decision 59, item 2). The accepted text of this record above this amendment is unchanged; where they differ, this amendment governs.
- Issue: #2766.

**Why.** Rule 6 says that a join keeps a refinement at a nested position "when every branch has it there, as the same refined kind or range, or when the expected type gives it, and then every branch flows into it". The checker and tier 1 implement only the first clause. A join whose branches carry different refinements at a nested position therefore gets a type with no refinement there. Its flow into a refined expected type is then refuted at the whole value, even when each branch's refinement implies the expected one. #2766 implements the second clause. That accepts programs that today's releases reject, including function types that edition `0.2` can express (ADR 0037). This amendment names that loosening, so that it does not rest on a reading of rule 9.

**The change.**

1. **The rule.** Take a join (`if`, `when`, `if none use e`, `if error use e`) that flows into an expected type at a flow site of `spec/12 §3`. At each nested position that the expected type gives, the join takes the expected type, refinements included (rule 5). A position is given when the declaration spells it, as a parameter, field, annotation or result type does. Each branch that completes normally then flows into the expected type on its own:
   - **Site.** The flow is at the branch's span, under the branch's own path context. That context is the hypotheses of the path that reaches the branch's value, its condition or arm included.
   - **Obligations.** Each refinement of the expected type that the branch's type does not carry, as the same refined kind or range, is one `refinement` obligation of that branch. Positions compare by variance as rule 4 states, and function types as ADR 0037 rule 1 states. No obligation for these positions is generated at the whole join.
   - **Failing branches.** A branch that ends in `fail`, an exit or an unreachable point gives no value, so it owes nothing.
   - **Nested joins.** A join nested in a branch applies the rule again, so the obligations sit at the innermost branches.
2. **What it accepts.** Branches whose different refinements each imply the expected one are accepted. For example, results `{x > 1}` and `{x > 2}` flowing into `fn(Int) -> Pos` were refused at the whole `if` and are now proven at each branch. A branch whose refinement does not imply the expected one is refused at that branch. A join with `k` such branches reports `k` U5001.
3. **What it leaves as today.**
   - **The top of the type.** At the top, a join's type and its obligation are as today (rule 6).
   - **No given expected type.** A join without one keeps rule 6's first clause: only a refinement every branch carries survives, and no branch obligation arises.
   - **Type variables.** A position that the expected type leaves to a type variable of a generic callee keeps its flow at the whole value.
   - **Labels and effects.** The join's labels, `uses` and `fails` are never taken from the expected type. Their checks (U4001, U3003, U3009) stay at the whole value.
4. **Rule 9, "What it does not loosen."** That bullet reads with this sentence added: "At a join of rule 6, the whole-value obligation at a nested position is replaced by one obligation per completing branch. Each proves the same refinement of every value that reaches the flow site (amendment of 2026-12-08)."

**Editions.**
- The rule applies in every preview edition: `0.3`, `0.4` and `0.5`, each marked "is a preview" in `spec/13 §7`. Later editions get it by cumulativity.
- **Edition `0.3`.** ADR 0121 rule 13 keeps edition `0.3` on the preview rule of `spec/13 §7`, with the allowances of ADRs 0103, 0104 and 0114 as its only exceptions. This amendment widens ADR 0103's allowance. `spec/13 §7` gains, after the sentence of ADR 0103: "(ADR 0103, amendment of 2026-12-08.) A later release MAY also accept, in a package of edition `0.3` or later, a join whose branches carry different refinements at a nested position, function types included, when each branch's refinement implies the one the expected type gives there; each branch is then proven against the expected type under its own path (`spec/12 §3`)."
- **Editions `0.4` and `0.5`.** ADR 0121 rule 3 allows a preview to accept what earlier releases reject. Editions `0.3` and `0.4` both get the change, so a program that edition `0.3` can express keeps its result in edition `0.4` (ADR 0121 rule 18). The change adds no ledger entry and no clash, and the pinned differences of the edition test do not move.
- **Editions `0.1` and `0.2`** are unchanged. They keep their stability promise (`spec/13 §7`), and `main` stops serving them at ADR 0140 card 5 (#2523).

**Why it is sound.**
- **Every value is covered.** Every value that reaches the flow site is the value of exactly one branch that completes normally. A failing branch produces no value.
- **Each value is proven.** Each branch's value is obligated against the expected type at every refined position, under that branch's own path facts. Covariant positions prove `φ_branch ⇒ φ_E` over a fresh binder that holds the branch's refinements. Contravariant positions prove `φ_E ⇒ φ_branch`. Invariant positions prove both.
- **Function types.** Function types are compared position by position, nested ones included, as ADR 0037 rule 1 and `spec/12 §3` ("Function types") state. If the expected type gives no refinement at a parameter, a branch whose parameter is refined is refused at that branch.
- **The invariant of rule 2 holds.** Once every branch obligation is proven, every value at the expected type's refined position satisfies its refinement. The facts on access of rule 6 stay sound by rule 7's argument. No hypothesis is added and no obligation is dropped without a branch obligation in its place.
- **The fragment.** Every query stays in `QF_UFLIA`, and the binders are never quantified. An `unknown` branch obligation is U5002, never accepted.
- **Evidence and limits.** This argument was checked by the adversarial review of the #2766 design (review 2, 2026-12-08). It is human-reviewed, not proven: refinement soundness is not a theorem of F1 (The formal track). A branch obligation is a different query from the whole-value one, so under the fixed `step_budget` a U5002 can appear or disappear. Either way it is reported.

**Conformance.** Edition `0.5` packages in `tests/conformance/verification/` unless stated otherwise. Each `_ok` case is accepted with no obligation at the join, and each `_bad` case fails without the change:
- `join_branch_sites`:
  - `distinct_refinements_ok`: results `{x > 1}` and `{x > 2}` into `fn(Int) -> Pos`, accepted;
  - `distinct_refinements_bad`: one branch `{x > -1}`, U5001 at that branch only;
  - `distinct_elements_ok` / `_bad`: `List[{x > 1}]` and `List[{x > 2}]` into `List[Pos]`, and a `List[Int]` branch refused at that branch. This pair is not in design v2's table and must be added;
  - `arg_fn_param_bad` / `_ok`: the contravariant case, refused at the branch;
  - `top_bad` / `top_ok`: the top refinement, still at the whole `if`.
- `join_branch_fail`: a failing branch owes nothing, and the other branch is refused at its own span.
- `join_branch_nested`: obligations at the innermost branch only.
- `join_branch_generic`: a type-variable position, still at the whole value.
- `join_branch_hint` and the existing `fn_type_join_not_refined`: no given expected type, so the result is unchanged.
- `tests/conformance/security/join_branch_labels`: U4001 still at the whole value.
- **The edition test:** the pair `0.3` against `0.4` shows no new difference.

**Cost.** Let `d` be the number of refined positions of the expected type, and `k` the number of completing leaf branches of the join, nested joins included.
- **Before:** at most `d` obligations at the whole value, two at an invariant position.
- **After:** at most `k · d` obligations, each the size of today's query plus its branch's path context.
- This is linear in the size of the join for types of bounded depth. Type checking is unchanged, O(d) per flow (Complexity).

**Changelog** (fragment `changelog.d/2766-join-branch-obligations.md`, PR 3):

`- **A join whose branches carry different refinements, each implying the expected one, is accepted in edition 0.3 and later** (#2766, ADR 0103 amendment of 2026-12-08). Each branch is proven against the expected type under its own path, function types position by position, where the whole join was refused before. Editions 0.1 and 0.2 are unchanged.`

## Amendment (2026-12-20, Accepted): the site of a join's nested function-type flows, what the expected type gives, and the element of a `together for` (#2766, second)

- Status: Accepted by the Owner on 2026-12-20 (decision 133). It completes the amendment of 2026-12-08 (decision 59, item 2), which is unchanged. It records Owner decision 55 item 5 (2026-12-08), whose `together for` part applies from edition `0.6` (decision 133). The accepted text of this record above this amendment, and the amendment of 2026-12-08, are unchanged. Where they differ, this amendment governs.
- Amends, in editions `0.3` and later: `spec/03 §7`; the reading of rule 6 and of `spec/12 §3` (Function types, rule 1) at a join (items 1 and 2); and rules 3 and 5, by a note for editions `0.3` to `0.5` (item 4). From edition `0.6`: rule 3; rule 9; `spec/19 §2` rule 2; `spec/13 §7`.
- Issue: #2766.

**Why.** The amendment of 2026-12-08 moves a join's nested obligations to its branches. A comparison of the checker and tier 1 at edition `0.3` (#2758) found four gaps in the record:
- It does not say where "the value's span" of `spec/12 §3` (Function types, rule 1) is at a join. Tier 1 places a join's collection flows at each branch, but its function-type flows at the whole join.
- `spec/03 §7` states only the first clause of rule 6.
- Rule 3 makes the body of a `together for` flow into its element type "when the element type is refined". Read literally, a function type with no refinement then gets no check. Tier 1 has checked it since #2858. This amendment puts that in the record.
- Rule 5 fixes the element type of a `together for` from the expected type. The element is still typed from the body. Tier 1 then generates obligations into that inferred type, which the body's own type proves.

This amendment closes the first two in editions `0.3` and later, and the last two from edition `0.6`. In editions `0.3` to `0.5`, the element of a `together for` keeps its typing (item 4). It names what it removes (item 6), so that nothing rests on a reading.

**The change.**

1. **The value's span at a join.** At a join, "the value's span" of `spec/12 §3` (Function types, rule 1) is the span of the completing branch whose value flows, at the innermost join. So the site rule of the amendment of 2026-12-08 holds for function-type positions at any depth, contravariant ones included, as for every other given nested position. It holds at every flow site of `spec/12 §3` and of rule 3.
   - No obligation for a given nested position (item 2) is at the join's span.
   - A branch that is itself a flow site puts the obligation where its own flow puts it. A call whose type argument the given type fixes (rule 5) puts it at the argument. A constructor puts it at the field. A nested join puts it at its innermost branch.
   - What the amendment of 2026-12-08 leaves as today stays (its item 3): the top of the type; a position that the expected type leaves to a type variable of a generic callee, which keeps its flow at the whole value; and the labels, `uses` and `fails`, whose checks (U4001, U3003, U3009) stay at the whole value.

2. **What the expected type gives.**
   - A position is given when the declaration that supplies the expected type spells it concretely.
   - A position that the declaration states through a type parameter, such as a field of `Some` or of a generic kind, is given only when the expected type of the construct that holds it is itself given.
   - A branch of a join whose expected type is given has that type given, recursively. So does the body of a `together for` whose element type is given. In editions `0.3` to `0.5`, item 4's note states what that gives.
   - A type that the checker only infers or hints is never given. This includes a join's first branch, an unannotated `let` and a type variable of a generic callee.
   - Where nothing is given, rule 6's first clause applies, and no branch obligation arises.

3. **`spec/03 §7`.** In the note tagged "(v0.3, ADR 0103 rule 5.)", the tag reads "(v0.3, ADR 0103 rules 5 and 6.)". Its sentence "A join (`if`, `when`, `if none use`, `if error use`) keeps a nested refinement only when every branch has it." is replaced by:
   > A join (`if`, `when`, `if none use`, `if error use`) keeps a nested refinement when every branch has it, or when the expected type gives it (ADR 0103, amendment of 2026-12-20, item 2). In that case each branch flows into the expected type at its own span (`spec/12 §3`; ADR 0103 rule 6, amendments of 2026-12-08 and 2026-12-20).

4. **Rule 3, the body of a `together for`.** From edition `0.6`, the second and third sentences of its bullet change. The bullet's first sentence ("**The body of a `together for`** ... which makes one element per task.") and its last sentence ("Without an expected type, ...") are unchanged.
   - **Old:** "When the element type is refined, given by an annotated `let`, an assignment's place or another expected type, the body's value flows into it. That is one obligation over the body's normal return paths, as for a lambda's result, with the loop variable's refinement as a hypothesis."
   - **Reads:**
     > When an annotated `let`, an assignment's place or another expected type gives the element type (amendment of 2026-12-20, item 2), the element type is that type, refinements included (rule 5). Only refinements come from it. The labels, `uses` and `fails` of the element come from the body, and their checks are as before. The body's value flows into the element type. That is one flow over the body's normal return paths, each at its value's span, with the loop variable's refinement as a hypothesis, as for a lambda's result. The top refinements of the element are proven under the facts of each path. Nested positions are compared by rule 4, closed. A function type at any position is compared by ADR 0037 rule 1, under the path context of the flow (`spec/12 §3`). The flow is always made. It gives an obligation wherever rule 4 or ADR 0037 rule 1 gives one, in either direction, by variance, the invariance of ADR 0046 included. No test on the element type alone may skip it.
   - `first of` is not changed by this amendment.
   - **Editions `0.3` to `0.5`.** The bullet gains this note, after its last sentence. In those editions it is also a note on rule 5:
     > (Amendment of 2026-12-20, Owner decision 133.) In editions `0.3`, `0.4` and `0.5`, item 4 of this amendment and loosening 1 of rule 9 do not apply. The second and third sentences of this bullet hold there as this note states them, and the note governs where they differ. The element type of a `together for` is the one the release gave it before this amendment:
     > - Where the construct is the value of an annotated `let` (`const` or `var` in edition `0.5`) or of an assignment, the element type is that of the binder or the place, refinements included. The same holds where the construct is the last line of the body of a function with an `edit` parameter, or of a branch that is that last line, where the element type is that of the declared result, refinements included. Each task's value flows into it over the body's normal return paths: the top refinements under the facts of each path, the nested positions by rule 4, closed, and a function type by ADR 0037 rule 1. The exception is an annotated `let`, or an assignment to a name, whose type holds a function type at a position of rule 2 and is not the construct's type. There the element type is as in the next point, and the list then flows into the binder as a whole collection, as in the next point.
     > - Elsewhere, a return included, the element type is inferred from the body, even where rule 5 would fix it from the expected type. Each task's value flows into it. Where the construct is the last line of a branch of an `if` or `when` that updates a binding of the enclosing scope, the element type is that of the join of the branches' types (rule 6, first clause): it carries a refinement only where every branch carries it, never one that the body does not give, and the join's value then flows into the expected type as a whole collection. Where the expected type is given (item 2), the list flows into it as a whole collection: its refined positions by rule 4, closed, and its function types by ADR 0037 rule 1.
     > - In those editions, this departure from rule 5 stands.
     > - The checker checks the body's type against the element of the expected type, as today. Where the element type is as in the second point, this gives no tier 1 obligation into that element. Only the element type of the list is as stated above.
     > - The body's value always flows into the element type, function types included, as tier 1 does since #2858 (`spec/12 §3`).
     > - The checker records each task's flow into the element type as a pending flow. This only adds forecasts, and changes no outcome in those editions.
     > - No obligation is dropped, and no site moves, in those editions. Item 4 of this amendment, and loosening 1 of rule 9, apply from edition `0.6`.

5. **`spec/19 §2` rule 2.** It gains this note:
   > (v0.6, ADR 0103 rules 3 and 5, amendment of 2026-12-20.) In edition `0.6` and later, when an expected type gives the element type, `T` is that type, and the body's value flows into it (ADR 0103 rule 3). Otherwise `T` is inferred from the body by ADR 0103 rule 5.

6. **Rule 9, "What it does not loosen."** That bullet gains this sentence, after the sentence of the amendment of 2026-12-08:
   > Loosening 1 (#2766), from edition `0.6`. Where the expected type gives the element type of a `together for` (rule 3), each task's value flows into that type, and not into a type inferred from the body. Every obligation into the given type stays, contravariant and invariant ones included. Without an expected type, the element type is inferred from the body (rule 5). A task's value then owes no flow into it only when its own type carries every refinement of the element as the same formula, at every position, and no flow of ADR 0037 rule 1 is pending. Any other value flows into it as rule 3 states. The obligations that go are those of a value into a type inferred from the body's own values. By the construction of rule 5 each one is valid, so dropping it changes an outcome only where it was unknown under the step budget (U5002). No fact rests on them. The facts of the result (`spec/19 §4` rule 2) are those of the given element type, or, without one, those that every value's own type carries (amendment of 2026-12-20).
   > Loosening 1b (#2766), from edition `0.6`. Where the expected type gives the element type of a `together for` at a site where edition `0.5` infers the element from the body and compares the list with the expected type as a whole collection (rule 4, closed, and ADR 0037 rule 1 for its function types), such as a return, or an annotated binder whose function type keeps the temporary, each task's value is proven against the given element under the facts of its path (rule 3). No obligation goes: the closed flow of the list is replaced by the flow of each task's value, which has at least its hypotheses. So a program that edition `0.5` refutes there with U5001, or leaves unknown with U5002, can be accepted, and a U5001 that stays moves from the `together for` to the task's value, or turns into U5002 or U5001 there.

**Editions.**
- Items 1 and 2 apply where the amendment of 2026-12-08 applies: editions `0.3`, `0.4` and `0.5`, each a preview (`spec/13 §7`). Later editions get them by cumulativity.
- Items 4 to 6 apply from edition `0.6` (Owner decision 133, under decision 77 item 2). Later editions get them by cumulativity. In editions `0.3` to `0.5`, item 4's note applies. The checker's records that it asks for add forecasts only, and change no outcome in those editions.
- Item 3 is a note of `spec/03 §7`, tagged `v0.3`. Item 5 is a note of `spec/19 §2`, tagged `v0.6`.
- Editions `0.1` and `0.2` are unchanged.
- **The preview rule.** ADR 0121 rule 13 keeps the allowances of ADRs 0103, 0104 and 0114 as the only exceptions for edition `0.3`.
  - Items 1 and 2 stay inside the allowance that the amendment of 2026-12-08 widened.
- **Edition `0.6`.** Items 4 to 6 target edition `0.6`. They depend on the card that opens edition `0.6` (`Edition` in `crates/una-project/src/manifest.rs` ends at `V0_5`). Their changes are listed in the edition `0.6` ledger (ADR 0121 rule 9) and under the changelog heading of ADR 0121 rule 6 for edition `0.6`.
  - Item 4 moves sites and refuses at a task's value. That is stricter.
  - Loosening 1 removes obligations that come from the refinements rule 5 infers. ADR 0121 rule 18 allows it as a clash that the edition `0.6` ledger lists (rule 9) and the edition test pins, of kind `Looser` (rule 11). `spec/13 §7` gains, in the paragraph that the card opening edition `0.6` adds:
    > (ADR 0103, amendment of 2026-12-20.) A later release MAY also omit, in a package of edition `0.6` or later, the obligations of a `together for` body's value into an element type inferred from that body, as ADR 0103 rule 9 names them (loosening 1). Every value still flows into the element type the expected type gives.
    > (ADR 0103, amendment of 2026-12-20.) In a package of edition `0.6` or later, a later release MAY also prove each value of a `together for` body against the element type that the expected type gives under the facts of its path, at a return and wherever edition `0.5` compares the list with the expected type as a whole collection (ADR 0103 rule 9, loosening 1b). Such a package can then be accepted where edition `0.5` rejects it.
  - The section that ADR 0121 rule 10 requires:
    - **Words:** none.
    - **Clashes,** for a program that edition `0.5` can express, checked in edition `0.6`. The `0.5` to `0.6` pair of the edition test pins each one, as the run shows it (ADR 0121 rules 11 and 18).
      1. The element type of a `together for` under an expected type, and the facts of its result, are those of the given type, not those inferred from the body (items 4 and 6). Diagnostic: U5001, or U5002, at a later obligation that relied on a fact of the inferred element that the given type lacks, where a program has one.
      2. A U5001 moves from the binder to a task's value (item 4, stricter; looser where the task's path facts prove it (loosening 1b)). Diagnostic: U5001 at the task's value.
      3. An outcome changes where an obligation that loosening 1 removes was U5002 (looser). Diagnostic: that U5002 is gone.
      4. A U5001 or U5002 at a `together for` whose list flowed into the expected type as a whole collection (rule 4, closed, and ADR 0037 rule 1 for its function types), such as at a return, or at an annotated binder whose function type keeps the temporary, where edition `0.5` infers the element from the body, is now an obligation of each task's value under its path's facts (loosening 1b, looser). Diagnostic: the U5001 at the `together for` is gone, or moves to the task's value, or turns into U5002 or U5001 there. Migration: none needed where the program is accepted; a U5001 that stays is repaired at the task's value.
    - **Migration:** no mechanical repair, since a refinement repair has no mechanical edit (`spec/13 §3`). Clash 1: give the element of the expected type the refinement that the later obligation relies on. Clash 2: repair the U5001 at the task's value, by the repairs of `spec/13 §3` for a function value. Clash 3: none needed.
    - **Unsettled points:** none.
    - **Trust:** no change. No new `checked`, `trusted` or declassification.
    - **Security:** the labels, `uses` and `fails` of the element come from the body, and their checks are as before (item 4). Nothing new in `tcb` or `out_of_model`.
- **ADR 0144 G1.** This amendment and the amendment of 2026-12-08 together are the G1 entry "ADR 0103 loosening 2 (#2766)", for what they change in editions `0.3` to `0.5`. Both record Owner decision 55 item 5, made before decision 77. Loosening 1 is not part of that entry. For G1, items 4 to 6 are moved to edition `0.6` by this dated amendment (decision 133), as G1 allows: "or a dated amendment moves it".
- Editions `0.3` and `0.4` change together. The pinned differences of the edition test do not move for editions `0.3` to `0.5` (ADR 0121 rule 18).

**Why it is sound.**
- **Joins.** This is the argument of the amendment of 2026-12-08, unchanged:
  - every value that reaches the flow site is the value of exactly one branch that completes normally;
  - each such value is obligated at every given position, under its own path;
  - item 1 makes function-type positions follow the same rule;
  - every position that is not given keeps its flow at the whole value (item 1, last bullet). So no position loses its check.
- **What "given" means (item 2).** Item 2 only narrows when the expected type counts as given. Where it does not count, rule 6's first clause applies. That clause adds no fact that a branch did not carry, and the whole-value flow stays.
- **`together for`, from edition `0.6` (items 4 and 6).**
  - Every element is the value of one task's normal return.
  - Item 4 obligates each such value against the given element type at every position, function types and invariant positions included, under its path. So rule 2's invariant holds for that type.
  - The facts on access (rule 6, `spec/19 §4` rule 2) come from that type only. No fact comes from the inferred type.
  - Without an expected type, a value skips its flow only when its own type carries every refinement of the element as the same formula at every position. So each fact of the inferred element is a fact of every value's own type.
  - The obligations that item 6 removes are valid by the construction of rule 5. A covariant position keeps a refinement only when every value carries it. A contravariant position meets the values' refinements, so its goal is implied by a conjunction that holds the value's own formula. This is argued, not proven. Soundness does not rest on it, only the claim about outcomes does.
- **`together for`, editions `0.3` to `0.5` (item 4's note).** The facts on access come from the element type the release gives, and tier 1 proves each task's value into it under its path, so rule 2's invariant holds for that type. Where that type is inferred from the body, the list's flow into the expected type obligates every given position, closed. Nothing is dropped, and the checker's added records are forecasts only.
- **The fragment.** Every query stays in `QF_UFLIA`. An unknown obligation is U5002, never accepted.
- **Evidence and limits.**
  - The join argument for loosening 2 was checked by review 2 of the #2766 design, in its section "Checked and sound" (2026-12-08).
  - The rule that the `together for` flow is always made answers that review's H1. The guard on the inferred-element skip answers its M3.
  - Review 2 found no program on `main` where a value's type and the inferred element differ below the top, and it warned not to rely on that (its M3).
  - This is human-reviewed, not proven. Refinement soundness is not a theorem of F1 (The formal track).

**What changes for programs.**
- **Positions** (stricter):
  - The U5001 of a bad branch at a nested function-type position moves from the join to the branch, or to the argument of a generic call in it.
  - From edition `0.6`, the U5001 of a `together for` value whose function type does not fit the given element moves from the binder to the task's value.
- **Acceptance.**
  - Loosening 2 of the amendment of 2026-12-08 is unchanged in scope.
  - A join with `k` failing branches reports `k` U5001.
  - A branch query differs from the whole-join query, so a U5002 can appear or disappear.
  - From edition `0.6`, loosening 1 can change an outcome only where a removed obligation was U5002.
  - From edition `0.6`, loosening 1b: wherever edition `0.5` compared the list of a `together for` with the expected type as a whole collection (rule 4, closed, and ADR 0037 rule 1 for its function types), such as a return, or an annotated binder whose function type keeps the temporary, each task's value is proven under its path's facts. A U5001 of edition `0.5` at the `together for` can then be accepted, or move to the task's value.
- **Item 2** keeps today's outcome where an expected type was only hinted.

**Cost.**
- Joins: as in the amendment of 2026-12-08, at most `k · d` obligations.
- `together for`: one flow per normal return path of the body, as before. From edition `0.6`, there are fewer obligations where item 6 applies. In editions `0.3` to `0.5`, the obligations are today's; the checker's added records are forecasts, not queries.
- Type checking is unchanged, O(d) per flow.

**Changelog.** Two fragments.

The fragment `changelog.d/2766-join-sites.md` is listed under the headings "Edition `0.3` preview", "Edition `0.4` preview" and "Edition `0.5` preview: changes that may need edits":

```
- **Edition 0.3 and later: a join's function-type obligations are proven at each branch** (#2766, ADR 0103 amendment of 2026-12-20; kind: stricter, U5001). A U5001 at a nested position of a join, at a function type's parameter or result included, moves from the join to the failing branch, or to the argument of a generic call inside it. Editions 0.1 and 0.2 are unchanged.
```

The fragment `changelog.d/2766-together-element.md` is listed under the heading "Edition `0.6` preview: changes that may need edits":

```
- **Edition 0.6 and later: a `together for` takes its element type from the expected type** (#2766, ADR 0103 amendment of 2026-12-20; kind: stricter, looser, U5001). A `together for` task's value is checked at its own span against the element type the expected type gives, at function types and invariant positions included. Loosening 1: the obligations of a task's value into a type inferred from the body itself are no longer generated. They hold by construction, so loosening 1 changes a result only where one was unknown (U5002). Loosening 1b: at a return, or wherever edition 0.5 compared the list with the expected type as a whole, each task's value is now proven under the facts of its own path, so a U5001 of edition 0.5 at the `together for` can disappear or move to the task's value. Editions 0.1 to 0.5 are unchanged.
```
