# 33. Guarantee diff

Status: Draft (ADR 0128, accepted on 2026-11-02 with its decisions of acceptance, and its amendments of 2026-12-03, #2568, 2026-12-10 and 2026-12-25, all accepted; where they differ, the later amendment governs). Each section becomes normative with the slice that implements it (ADR 0128 section J and amendment section N), with its fixtures. **Normative** with slice #1316, "snapshot and facts": §1, §2 without `--gate`, `--sarif` and `--initial`, §3, §4, §6 as §6 rule 5 states it, rules 2, 3 and 7 of §7, rules 2 and the subjects of rule 3 of §8, §10.2, §11 and §12. The rest is Draft and not normative, and no command implements it: a report names each such part as not compared (§10.2 rule 5). Each rule names the rule of ADR 0128 it comes from; a rule marked "(§15.2)" fixes a form that the record leaves to this chapter.

The guarantee diff compares a package with a baseline and lists what changed in what a reader can trust: contracts, assumptions, authority, `trusted` code, `checked` escapes, declassifications, obligations, the verifier's lock and requirements. It is the mechanism that keeps a change, by a person or an agent, from weakening a contract unseen: a change that deletes an `ensures`, adds an operation to `uses` or moves code into a `trusted` module still passes `una check`, and the guarantee diff is where it shows. Slice #1316 lists changes of facts (§6 and §7), such as the operation and the `trusted` module. It does not compare contracts: a removed `ensures` is no change of its report, which names the function whose contract differs under the part `contracts`, not compared (§10.2 rule 5). It is a command of the toolchain, `una diff`; it adds no syntax, no construct and no `U` diagnostic code, changes no edition, and never changes what `una check` accepts (ADR 0128, "Target").

**Relation to Una Quality.** The guarantee diff shares with `spec/32` the symbol identity (`spec/32 §3` rule 4), the snapshot header (`spec/32 §17.2`), the finding record (`spec/32 §16`), the analysis statuses (`spec/32 §2`) and the `UQ` registry (`spec/32 §18`). It is built before the rest of Una Quality and reads no part of it that is not listed in §11 (ADR 0128 rules 3, 29 to 31).

## 1. Terms

(ADR 0128, Glossary.)

1. A **fact** is a value the compiler states about the package in the build report (`spec/13 §6`) or the obligation listing (`spec/13 §2`), such as a function's `uses` or a trusted module. Facts are compared as values.
2. A **relation** is a conclusion the diff infers: two contracts compared by implication, two symbols matched by fingerprint. Every relation states its basis (§3 rule 2).
3. A **change** is one difference between the baseline and the current package, with a category, a verdict and a stable id (§8 rule 2).
4. A **verdict** is `regression`, `review_required`, `inconclusive` or `change` (§3 rule 1).
5. An **approval** is a recorded, expiring acceptance of one change, by its change id (§8).
6. A **guarantee snapshot** is the document of every fact and contract of a package that the diff compares, `una.guarantee-snapshot/1` (§2.2). A **baseline** is the snapshot a run compares the current package with.
7. The **base revision** is the revision of the package that the change under review starts from; the **head** is the revision that the change produces. The tool never names either: it reads files only (§2.1 rule 3).

## 2. The command and the snapshot

Slice: #1316.

### 2.1. `una diff`

(ADR 0128 rule 1, amendment rule 34.)

1. `una diff [path] --baseline <snapshot>` MUST check the package at `path` at tier 1, with the proof cache (`spec/12 §9`), build its guarantee snapshot in memory, and compare it with the baseline.
2. `una diff --from <snapshot> --to <snapshot>` MUST compare two snapshot files and check no package. The report MUST say that both sides came from files.
3. `una diff snapshot [path] --out <file>` MUST check the package at tier 1 and write its `una.guarantee-snapshot/1`. With `--initial`, it MUST write the initial baseline of §9 rule 5 instead (amendment rule 40).
4. The flags are:
   - `--json`: one `una.guarantee-diff/1` document (§10.2);
   - `--sarif`: one SARIF 2.1.0 log (§10.3); `--sarif` with `--json` is a usage error;
   - `--gate`: apply the gate (§9);
   - `--date <YYYY-MM-DD>`: the date approvals expire against, as for waivers (`spec/32 §14.4` rule 2, ADR 0127 rule 30);
   - the solver flags of `una check`.

   `--gate`, `--sarif` and `--initial` arrive with slice #1319; before it, each is a usage error, never ignored.
5. A baseline MUST be a file. `una diff` MUST NOT accept a version-control reference as a baseline, and MUST NOT run or emulate a version-control system (ADR 0127 rule 25).
6. Under `--gate`, a `--baseline` path inside the root of the package being compared MUST be a usage error (exit code 2): such a file is part of the change under review (amendment rule 34).
7. **Editions** (§15.2). `una diff` MUST read every edition that `una check` of the same binary accepts. How contracts compare across editions is §5 rule 7; the edition change itself is `toolchain.edition.changed` (§7 rule 2).
8. **`--gate` needs a package** (amendment rule 41). `--gate` with `--from` and `--to` MUST be a usage error (exit code 2). The gate blocks when the current package does not pass `una check` (§9 rule 1), `--from`/`--to` checks no package, and a `--to` snapshot is a file the change under review could have written; the gate therefore always checks the head's package itself.

### 2.2. `una.guarantee-snapshot/1`

(ADR 0128 rule 2, amendment rule 29.)

1. **Header.** A snapshot MUST carry the header it shares with `una.quality-snapshot/1` (`spec/32 §17.2`): `schema`, `tool` (the version and the digest of the built-in solver), `package` (name, version, edition), `source_digest`, `date`, and `symbols`, each with its kind, qualified name and body fingerprint (`spec/32 §3` rule 4). A test pins the shared header, so the two snapshot families cannot diverge.
2. **Project.** `project` MUST hold the SHA-256 of each project file (`una.toml` or `ita.una`, `verification.lock` or `ita.lock`, `quality.toml`, `guarantees.toml`, or `quality.una` and `guarantees.una` once ADR 0131's slices land), and the parsed values the diff compares: grants, `[boundaries]`, `[contracts]`, `[trusted]`, `[escape_budget]`, `[labels]`, the lock's fields, and the dependencies with their sources, digests and ceilings.
3. **Signatures and contracts.** Per function and handler operation, a snapshot MUST hold `public`, the parameters with their types, the result type, `fails`, `uses` with operations, conditions and labels, and the contract: every `requires` and `ensures` clause and every refinement the parameters and result carry, as `una.core/1` terms (`spec/13 §8`). The snapshot MUST record the `una.core` schema version and the version of the encoding of `spec/12 §4` that produced the terms (§15.2; used by §5 rule 7).
4. **Context.** `context` MUST hold every kind, predicate and capability the contracts name, with its definition as `una.core/1` and its fingerprint, so a comparison can be made from two snapshots without sources.
5. **Obligations.** Per symbol, a snapshot MUST hold its obligations, each with id, kind, normalized goal, status, reason and the digest of its query.
6. **Facts.** A snapshot MUST hold the build report's facts `authority`, `handler_authority`, `boundary_grants`, `dependencies`, `information`, `escapes`, `assumptions`, `premises`, `tcb`, `requirements` and `coverage` (`spec/13 §6`), and the `checked` sites with their spans (ADR 0128 rule 2, amendment of 2026-12-25, item C).
7. **Approvals.** `approvals` MUST hold the entries of `guarantees.toml` (§8), so the next diff can tell an approval that the change under review adds.
8. A snapshot MUST NOT hold any value of a run.
9. **A snapshot is untrusted input.** The report MUST print its path and digest. A snapshot is parsed as data under §11 rule 2.
10. The build report alone is not a baseline: it has no contract terms, no context and no symbol fingerprints, so it can compare lists but never decide an implication or follow a rename.

11. **The forms of the document** (§15.2).
   - It is one line of compact JSON and a final line feed, with every key present: a value that is absent is `null`. The keys after the header are `project`, `core` (the `una.core` schema and the encoding of `spec/12 §4`), `signatures`, `context`, `obligations`, `facts` and `approvals`, in this order. A symbol has a key `runs`, the fingerprints that step 3 of `spec/32 §3` rule 4 reads, sorted and one for each run, when it has any, so two files match as a package and a file do.
   - Every list that is a set is sorted and has no entry twice, and a reader refuses one that is not; the lists of sites and of obligations are in the order of their place or declaration. A term is written as `una.core/1` writes it, without spans: a declaration that moved in its file has not changed.
   - A handler's operation has the contract of the capability operation it implements, named under `implements`. `context` holds every kind, predicate and capability of the program, a predicate with the SHA-256 of its body.
   - A site in a test, which is not a symbol, is declared by `@test.<module>.<name>`.
   - A policy call is recorded with its text, on one line.
   - `boundary_grants` lists each boundary that a call grants something, with one entry for each capability, provider and handler, whose operations are those of every such call together. It is `[]` when no call grants a boundary anything. A capability has the name the build report gives it.
   - `premises` lists each host premise by its id, with its `uses`. A use has the keys `symbol`, `capability`, `host`, `operation` and `label`. For H1 to H4 and Env it is an operation of a host capability, and `symbol` and `label` are `null`. For H5 it is an operation that the header of a function or a handler labels, once for each binding that labels it.
   - `approvals` is `[]` without an approvals file, and a reader refuses any other pair of the two. When one exists it is `null` until slice #1319 reads its entries, and the part `approvals` of the analysis is not complete.
   - A package with dependencies has no snapshot until its program has a Core document (`una.core/2`, ADR 0122 rule 59), and a single file has none: both are usage errors. So is a package whose snapshot would pass the limit of rule 12, and the message says that the package is too large for one.
12. **Reading and writing.** A reader MUST refuse a file larger than 64 MiB, nested past 128 levels, of another schema, with an unknown key, or that is not byte for byte what writing its value gives. `una diff snapshot` MUST NOT write over a file that is not a guarantee snapshot. It prints the file's path and SHA-256, and with `--json` the snapshot itself.

## 3. Verdicts, basis and scope

Slice: #1316.

1. **Verdicts.** Each change MUST have exactly one verdict (ADR 0128 rule 4):
   - `regression`: the current package promises less, assumes more, can do more, or trusts more than the baseline;
   - `review_required`: the change is outside what the diff can decide: a comparison outside the fragment of `spec/12 §2`, an opaque predicate whose body changed, a signature that cannot be mapped;
   - `inconclusive`: a decision was attempted and failed: the solver answered `unknown`, or reached its budget or its wall-clock guard;
   - `change`: a difference that is reported and does not block, such as a stronger `ensures` or a removed `trusted` module.
2. **Unchanged only when decided.** A comparison MUST be `unchanged` only when it was decided: the two sides are equal as values, or equivalent by two proven implications. Nothing undecided is `unchanged`. `review_required` and `inconclusive` block under `--gate` like a regression (§9 rule 1).
3. **Basis.** Each change MUST state how it was found (ADR 0128 rule 5):
   - `fact`: two values of the build report or the project files differ;
   - `solver`: an implication query, with its digest and, when refuted, the solver's model as a witness;
   - `match`: a symbol matched by fingerprint;
   - `heuristic`: a symbol matched as `extracted_from`.

   The human report and the documents MUST keep facts and inferred relations apart.
4. **Scope.** Each comparison MUST state what it covered: the clauses compared, the context it assumed (§5 rule 3), the logic of its query, and what it left out (ADR 0128 rule 6).
5. **Limits, once.** The report MUST list, once, what the diff never compares (§12) and the `out_of_model` channels of `spec/13 §6` (ADR 0128 rule 6).

## 4. Symbol identity

Slice: #1316, on the foundation card #2569.

(ADR 0128 rule 7, amendment rule 29.)

1. Symbols MUST be matched by `spec/32 §3` rule 4, unchanged: equal qualified names; then equal and unique body fingerprints (`renamed`); then `extracted_from` (`heuristic`); the rest are `new` or `removed`.
2. A `renamed` public function MUST be compared as one function, so its contract change shows as such, not as one removal and one addition.
3. An `extracted_from` match MUST be reported and MUST NOT be used to call a contract `unchanged`: the extracted function is compared as new.
4. A removed public function MUST be a regression, category `symbol.public.removed`, since its callers lose it. A new public function is a `change`, and its authority and trust count in §6.
5. Ambiguous fingerprints match nothing (`spec/32 §3` rule 4), so an ambiguity can only add regressions, never hide one.

## 5. Contracts and assumptions

Slice: #1317.

1. **Effective conditions** (ADR 0128 rule 8). For a matched public function or handler operation, with parameters mapped (rule 4), the **effective precondition** `P` is the conjunction of its `requires` clauses and the refinements of its parameters' types; the **effective postcondition** `Q` is the conjunction of its `ensures` clauses and the refinement of its result type. Moving a condition between a clause and a refined kind therefore changes nothing.
2. **The queries** (ADR 0128 rule 8). With `Γ` the context of rule 3, the diff MUST decide `Γ ∧ P_old ⇒ P_new` and `Γ ∧ P_new ⇒ P_old`, and `Γ ∧ P_old ∧ P_new ∧ Q_new ⇒ Q_old` and its converse, each as the satisfiability of its negation, one query each, in the encoding of `spec/12 §4`. The outcomes:

   | Precondition | Category | Verdict |
   | --- | --- | --- |
   | equivalent | none | unchanged |
   | stronger: an input the old one accepted is now rejected | `contract.requires.strengthened` | `regression`: breaks callers |
   | weaker: an input the old one rejected is now accepted | `contract.requires.relaxed` | `regression` |
   | neither implies the other | `contract.requires.incomparable` | `regression` |

   | Postcondition | Category | Verdict |
   | --- | --- | --- |
   | equivalent | none | unchanged |
   | weaker: a result the old one excluded is now allowed | `contract.ensures.weakened` | `regression`: promises less |
   | stronger | `contract.ensures.strengthened` | `change` |
   | neither implies the other | `contract.ensures.incomparable` | `regression` |

   - A relaxed precondition of a public function is a regression, since a precondition is also a restriction the program enforces: removing `requires is_admin(user)` lets every caller reach the function (ADR 0128, Decisions of acceptance 1).
   - A refuted implication MUST give a witness: the solver's model over the parameters (and `result`), shown as `spec/12 §7` shows a counterexample, labeled as a model of the query, not a run. For a relaxed precondition, the witness is an input the new precondition accepts and the old one refused.
   - A text-equal contract whose context fingerprints are equal on both sides is `unchanged` by `fact`, with no query.
   - `fails`: a variant added to the declared error kind MUST be a regression, `contract.fails.widened`, since callers must handle more; a removed variant is a `change`.
   - The queries are cached in the proof cache like obligations (`spec/12 §9`), keyed by their text.
3. **The context** (ADR 0128 rule 9). `Γ` holds the ground facts of `spec/12 §3` and the definitions the contracts name:
   - a kind, reflected predicate or capability whose fingerprint is equal on both sides is one symbol in the query;
   - one whose fingerprint differs is declared twice, once per side, with each side's definition, so the comparison sees the difference; a definition outside the encoding makes the comparison `review_required`;
   - an opaque predicate is one uninterpreted symbol when its fingerprint is equal on both sides; when its body changed, every comparison that names it MUST be `review_required`, with the predicate named;
   - a query with an `F64` term is sent in the logic `ALL` (`spec/12 §9`); an `unknown` there is `inconclusive`.
4. **Mapping signatures** (ADR 0128 rule 10). Parameters are mapped by name and type; a parameter renamed at the same position with the same type is mapped by position, with basis `match`. A parameter added, removed or retyped, or a changed result type, is `signature.changed`, a regression for a public function, and its contract comparison is `review_required`, since the two formulas range over different inputs.
5. **Assumptions** (ADR 0128 rule 11). The operations of a capability declaration are assumptions about the environment (`spec/13 §6` `assumptions`): their `ensures` are hypotheses for every caller. The direction is reversed: an operation's `ensures` that became stronger assumes more and MUST be a regression, `assumption.strengthened`; a weaker one is a `change`. A new operation of a capability is a `change`; its use counts in §6 rule 1.
6. **Locks** (ADR 0128 rule 12). A `[contracts]` entry (ADR 0092 rule 8) removed, an operation added to it, or a lock condition `C_lock` that became weaker, decided by implication as in rule 2, MUST be a regression, `contract.lock.weakened`. A new or stronger lock is a `change`.
7. **Across editions** (§15.2). Contracts of two sides of different editions MUST be compared in Core (`una.core/1`) as rules 1 to 6 state only when both snapshots record the same `una.core` schema version and the same encoding version of `spec/12 §4` (§2.2 rule 3); otherwise every contract comparison MUST be `review_required`. The edition change itself is a regression (§7 rule 2), so a package moved by `una migrate` never passes the gate unapproved.

## 6. Authority, trust, escapes and information

Slice: #1316.

1. **Authority** (ADR 0128 rule 13, UQ9101). Each of these MUST be a regression, by `fact` unless stated:
   - an operation `(capability, operation)` that the package's footprint did not have: `authority.footprint.widened`;
   - a public function's or handler's `uses` gaining an operation or a binding: `authority.uses.widened`; a private function's is a `change`, since its callers' headers bound it;
   - a `where` condition on an operation (ADR 0092) removed, or replaced by one the old condition does not imply, decided by implication with basis `solver`: `authority.condition.relaxed`;
   - an operation's label (ADR 0094) raised so that it answers on behalf of more, or made not comparable: `authority.label.widened`; or lowered or removed, so that its answers may flow where they could not: `authority.label.lowered`;
   - a grant of `[run] grants` added or widened, a `[boundaries]` ceiling (ADR 0093) widened or removed, a dependency's ceiling or effective ceiling widened, a new host capability: `authority.grant.widened`, `authority.ceiling.widened`;
   - a boundary that the calls of the package grant a capability or an operation it was not granted, or grant one by another provider or another handler, unless a `binding` became a `narrowed binding`: `authority.boundary_grant.widened`. A grant that goes while every module the boundary covered is still covered, or a `binding` that became a `narrowed binding`, is a `change`, `authority.boundary_grant.narrowed`;
   - a function or a handler that leaves the extent of a boundary, unless its new ceiling allows no more: `authority.ceiling.widened`.
2. **Trust** (ADR 0128 rule 14, UQ9102). Each of these MUST be a regression: a module added to `[trusted]`, `trusted.module.added`; a trusted module whose content digest changed, `trusted.module.changed`, since its body is outside proof and any change in it is unproven; a dependency's trusted module that the root newly consents to, or a new registry source, `trusted.dependency.added`; a host premise (`spec/13 §6` `premises`) that rests on a use the baseline did not have, `trusted.premise.added`. For H1 to H4 and Env a use is an operation of a host capability. For H5 it is a labeled operation of a function or a handler, compared after the matching of §4 by the matched symbol, the capability, the operation and the label, and counted, so a renamed function or binding is not a new use, and a symbol that matches nothing is. A removed trusted module is a `change`, and so is a use that goes, `trusted.premise.removed`.
3. **Escapes** (ADR 0128 rule 15, UQ9105). Each of these MUST be a regression: a new `checked` site, matched within a matched symbol by its predicate text and ordinal, `escape.checked.added`; a raised `[escape_budget]`, `escape.budget.raised`. A removed site is a `change`.
4. **Information** (ADR 0128 rule 16, UQ9103). Each of these MUST be a regression: a new policy call site, `information.declassification.added`; a policy whose `from` or `to` label, `via` function, purpose or owner changed, `information.policy.changed`; a label category removed from `[labels]`, `information.category.removed`; a new entry of `information.timing`, `information.timing.added`; a label removed, lowered or made not comparable in a field of a kind, in an alias or in a result of a capability's operation, and any difference of a label in a parameter or an `accepts` of an operation or inside a function type, `information.label.lowered`. Any other label raised is a `change`, `information.label.raised`. A removed policy call is a `change`.
5. **What slice #1316 decides** (§15.2). Facts are compared by value:
   - a `where` condition removed is a regression by `fact`; one whose term differs from the old one's is `review_required` until the implication of rule 1 is asked of the solver (slice #1317);
   - a function or handler that became public is compared as new, with an empty `uses`;
   - grants are compared per capability, as texts, with whether the package uses the capability of the host: a grant text that the baseline did not have is `authority.grant.widened`, and so is a manifest that no longer lists its grants, with the subject `@grant.*`;
   - every difference of an operation's label is a regression. The label is the least that the operation's answers carry (ADR 0094 rule 1): removed or lowered, `authority.label.lowered`, its answers may flow where they could not; raised, or not comparable, it is `authority.label.widened`;
   - each operation that `authority.uses.widened` or `authority.uses.narrowed` states has its condition and its label, so the change's id covers them (§8 rule 2);
   - an operation whose binding was renamed is compared, by its capability and name, with one that went, so its condition and its label are compared too;
   - ceilings are compared twice, as entries and as what binds the code. An entry of `[boundaries]` is compared with the same key of the other side: one that allows more or is gone is `authority.ceiling.widened`, and so is a new one below an entry that covered its module, when it allows what that one did not; any other new entry is `authority.ceiling.added`, which says nothing of its width;
   - a matched function or handler's operation whose module left the extent of the entry that bound it (ADR 0093 rule 9) is `authority.ceiling.widened`, with the symbol as its subject and both entries as its values, when no entry binds it now or the one that does allows more. Code that stays in the extent has the entry's own change. Code that was moved and edited at once, extracted, or whose body another symbol shares, is compared as new (§4), so the ceiling that bound it before is not compared, and the detail of the part `authority` says so. When a function or handler's operation that a ceiling bound matches nothing, and a new one is bound by no ceiling or by one that allows more, `authority` is `partial` and names the one that is gone;
   - what the calls grant a boundary is compared by operation and provider, and the change states all that the boundary is granted on each side. A renamed handler is the same one. "Still covered" is read strictly: each module of the baseline that holds a function or a handler and that the boundary covered is there, and the nearest entry that covers it now is the same one or one below it. Otherwise a grant that went is no `change`: the part `boundary_grants` is `partial` and names it, since the code may now do the same without a grant;
   - each use of a premise that came or went is a change of its own;
   - the labels of a kind, an alias or a capability are compared by position, one change for each, whose values state the position and the label: `phone` for a field, `Card.number` for one in a kind of several variants, `target` for an alias, `ask(file)`, `ask()` and `ask accepts` for a parameter, the result and the `accepts` of an operation. Inside a type, `[0]` is an argument of its kind, `.0` an item of a tuple, `(0)` a parameter of a function type, `()` its result, and `uses @c.op` what an operation of its `uses` gives. An operation without `accepts` has the label `null`. A label at a position that only one side has is not compared, and the part `information` names its definition;
   - an operation of the footprint is the host's or a package's, so a capability of the package replaced by the host's of the same name is `authority.footprint.widened`;
   - a policy call is matched by its policy, its text and its ordinal among the equal ones of its symbol, so a call that releases another value is a new one; how the value is computed is not compared;
   - a requirement that leaves `active` is `requirement.deactivated`, a regression: a requirement that is no longer in force promises less;
   - a `checked` site is matched by its predicate as a term, so its layout does not count, and by its ordinal among the equal ones of its symbol.
6. **The other direction** (§15.2). The opposite of a regression is a `change` with a category of its own: `authority.footprint.narrowed`, `authority.uses.narrowed`, `authority.condition.added`, `authority.grant.narrowed`, `authority.ceiling.narrowed`, `authority.ceiling.added`, `authority.boundary_grant.narrowed`, `trusted.module.removed`, `trusted.premise.removed`, `escape.checked.removed`, `escape.budget.lowered`, `information.declassification.removed`, `information.policy.added`, `information.policy.removed`, `information.category.added`, `information.timing.removed`, `information.label.raised`. Of §4, `symbol.public.added`, `symbol.renamed` and `symbol.extracted`; of §7 rule 2, `toolchain.verifier.changed`; of §7 rule 3, `requirement.added`, `requirement.owner.changed` and `requirement.derivation.added`; of §7 rule 7, `policy.approvals.changed`. Each takes the code of its family; the symbol categories take UQ9104 and `policy.approvals.changed` UQ9202.

## 7. Obligations, toolchain, requirements, specification quality and policy files

1. **Obligations** (ADR 0128 rule 17, UQ9106; slice #1318). Within a matched symbol, obligations are matched by kind and normalized goal, as multisets, since the id of `spec/12 §8` includes the module path and changes on a rename:
   - a status that fell from `proven` to `unknown` or `refuted` MUST be a regression, `obligation.regressed`;
   - a new or removed obligation is a `change`; a removed one is listed with its goal, and the loss of the property it proved is caught, where it matters, by the contract comparison of §5;
   - an obligation whose goal is equal and whose query digest differs is `obligation.reproved`, a `change`: its context changed and the proof was redone;
   - the report MUST print the counts by status of both sides, eligible included. More proven obligations MUST NOT be reported as an improvement: the summary states the counts, the number added and removed, and no direction.
2. **Toolchain** (ADR 0128 rule 18, UQ9107; slice #1316). A changed `verification.lock` field or `ita.lock` solver section, a changed edition, or a changed profile or memory limit of the manifest MUST be a regression, `toolchain.lock.changed`, `toolchain.edition.changed` or `toolchain.profile.changed`, one change for each field that differs, since every proof, or the program that runs, then rests on different rules. When the two snapshots were made by different versions of `una` or different built-in solvers, the change `toolchain.verifier.changed` MUST be reported, and every obligation and comparison of the report MUST carry the marker `verifier_changed`. That change does not block by itself, because the lock pins the solver the project chose.
3. **Requirements** (ADR 0128 rule 19, UQ9108; slice #1316), from the build report's `requirements` and `spec/08 §1`. Each of these MUST be a regression:
   - a requirement removed, or its `text` changed: `requirement.removed`, `requirement.text.changed`;
   - a requirement whose `status` became `active` or whose `source` changed: `requirement.activated`, `requirement.source.changed`; `spec/08 §1` rule 2 makes activation a person's decision, and this is where the diff surfaces it;
   - a requirement whose `status` left `active`, since it is no longer in force: `requirement.deactivated`;
   - a requirement that lost a derived function or its last test: `requirement.derivation.lost`.

   `requirement.traceability` (#1289) is reported with numerator and denominator on both sides when that card lands; until then it is `not_measured`. A new requirement, `requirement.added`, a new derived function, `requirement.derivation.added`, and a changed owner, `requirement.owner.changed`, are each a `change`.
4. **Specification quality** (ADR 0128 rule 20). New and resolved trivial-contract findings of ADR 0129 and the change of `spec.sensitivity` per contract are reported with raw counts as `change` entries, except as rule 5 states.
5. **Exact trivial-contract findings** (amendment rule 36). A trivial-contract finding of ADR 0129 rule 14 whose label is `exact`, on a public function or handler operation, new against the baseline, MUST be a `regression`, with code UQ9104 and the check named in the record. Its category is one of:

   | Category | The finding |
   | --- | --- |
   | `spec.trivial.unsatisfiable_requires` | a `requires` no call can meet |
   | `spec.trivial.valid_ensures` | an `ensures` valid with no hypothesis (`spec/13 §6` `trivial_ensures`) |
   | `spec.trivial.ensures_from_requires` | an `ensures` implied by the precondition alone |
   | `spec.trivial.vacuous_implication` | an implication or `when` guard whose premise cannot hold |
   | `spec.trivial.no_output` | no clause constrains `result` or the final value of an `edit` parameter |
   | `spec.trivial.met_by_constant` | a constant witness meets the postcondition |
   | `spec.trivial.requirement` | a requirement whose derived functions have only trivial contracts and no test |

   - A check whose query is `inconclusive` (outside the fragment, `unknown`, or out of budget) MUST give the change with verdict `review_required`, which blocks as every undecided comparison does (§3 rule 2).
   - `spec.trivial.requirement` is a finding on a requirement, not on a function: it blocks for every requirement of the package, whatever the visibility of its derived functions.
   - A finding on a private function stays a `change`, reported and not blocking.
   - Heuristic findings, such as a function tested only by expected successes, and every sampled result (mutation scores, `spec.sensitivity`) MUST stay `change` entries: they are estimates, and an estimate never blocks.
   - A resolved finding is a `change`, never an improvement that offsets anything.
   - The match follows the symbol (§4) and the clause: a finding of a renamed function that the baseline already had is not new.
   - The findings are compared as facts once ADR 0129's slice 1 (#1320) writes them into the build report (amendment section N).
6. **A package with no baseline** (amendment rule 37). Under `--gate`, at the first gated run of a package, or at the run of a package that the base revision does not hold, every existing exact finding of rule 5 on a public function or handler operation MUST count as new: each blocks unless an approval that the baseline already holds covers it (§8 rule 6). The baseline is still recomputed from the base revision (§9 rule 3), so it supplies the approvals; its findings are not subtracted. A run without a baseline MUST NOT be compared with an empty set in the package's favor. A package adopting the gate fixes its findings, or approves them once in a reviewed change of its own before its first gated run. A package new in the change under review has no earlier approvals file, so it lands without exact findings on its public functions. The first gated run, and the run of a package that the base revision does not hold, use the initial baseline of §9 rule 5, against which every category, not only these findings, is compared with an empty package (amendment rule 40).
7. **Policy files** (ADR 0128 rule 21). A changed `quality.toml` MUST be reported with its digests and the rules it lowered against the baseline's: `policy.quality.weakened`, a regression; otherwise a `change` (ADR 0127 rule 21). A changed `guarantees.toml` is a `change`, `policy.approvals.changed`, with the code UQ9202, which reports and never blocks by itself, and its approvals are listed by §8 rule 5. Until Una Quality lands, `una diff` reads no `quality.toml`: the snapshot still records its digest in `project` (§2.2 rule 2), and the report states that the file changed (amendment rule 30).
   - **Before Una Quality** (§15.2). Until `una diff` reads the quality configuration, a quality configuration file whose digest differs from the baseline's MUST be `review_required`, category `policy.quality.changed`, and blocks under `--gate` unless an approval that the baseline holds covers it (§8 rule 6). The diff cannot decide whether the change lowered a rule, and an undecided comparison is never `unchanged` and never a mere `change` (§3 rule 2). Once Una Quality lands, the first sentence of this rule applies as written. Every edit of the quality configuration of a gated package therefore takes the two changes of §8 rule 7 until then.

## 8. Approvals

Slice: #1319.

1. **The approvals file** (ADR 0128 rule 22). Approvals MUST be read from `guarantees.toml` at the package root, and from that path only: no flag, environment variable or configuration names another. Its TOML form is interim: the final form is `guarantees.una`, in Una's own data syntax (ADR 0131), and `una migrate` converts the file as it converts `quality.toml`. The interim form:

   ```toml
   schema = "una.guarantee-approvals/1"

   [[approval]]
   change = "gd-9d80a2053aa821fc019f936e1d07e2293aa51160857eae6c9cdb0d09228a825f"
   category = "contract.requires.relaxed"
   symbol = "billing.refunds.issue"
   reason = "refunds of any amount are now allowed for support staff, see the policy change"
   approver = "billing maintainers"
   expires = 2026-12-15
   ```

   **Both files** (ADR 0131 rule 9, applying its rules 10 to 13). After the slice of ADR 0131 that brings `guarantees.una` lands, a package root that holds `guarantees.toml` is UQ0001, and a root that holds both files is UQ0001 at `guarantees.toml`, so a package never has two approvals files that could disagree. For `una diff`, UQ0001 on the approvals file makes it an invalid approvals file: exit code 1 without `--gate`, `block` with it (§9). Before that slice, a package root that holds `guarantees.una` MUST also make the approvals file invalid, so no approvals file is ever silently ignored (§15.2).

2. **The change id** (ADR 0128 rule 22, amendment rule 39). `change` is the change's id: `gd-` and the 64 lowercase hexadecimal digits of SHA-256 over the RFC 8785 (JSON Canonicalization Scheme) serialization, in UTF-8, of the array `["una.guarantee-change/1", <category>, <subject at the baseline>, <subject at the head>, <before digest>, <after digest>]`. A subject is the string of rule 3, `null` when that side has none. Each digest is the 64-digit lowercase hexadecimal SHA-256 of the RFC 8785 serialization of the change record's `before` or `after` value (for a contract, the Core terms of the side and their context fingerprints), `null` when that side has no value. An approval therefore covers exactly one change; any further edit of either side gives another id, and the approval no longer applies. The human report MAY abbreviate the id for display; the approvals file and every document MUST carry it whole. The id in the example above is illustrative.
3. **Validity.** Every key is required. An unknown key, a wrong type, or an entry whose `category` or `symbol` disagrees with its `change` MUST make the entry invalid. The file is data: nothing in it is executed.
   - **The subject of a change with no symbol** (ADR 0128 rule 42; §15.2 for the forms it does not list). `symbol` holds the change's subject. For a change on a symbol it is the symbol's qualified name, and for one of a policy, a kind, an alias or a capability the qualified name of that declaration; for a package-level change it is one of the forms below, which begin with `@` and which no qualified name of a Una symbol can take, so a package-level subject never collides with a symbol:

     | Category | Subject |
     | --- | --- |
     | `toolchain.edition.changed`, `toolchain.profile.changed`, `toolchain.verifier.changed`, `policy.quality.weakened`, `policy.quality.changed`, `policy.approvals.changed`, `escape.budget.*` | `@package` |
     | `toolchain.lock.changed` | `@lock.<field>` |
     | `authority.footprint.*` | `@footprint.<capability>.<operation>` |
     | `authority.grant.*` | `@grant.<capability>`, and `@grant.*` for whether the manifest lists its grants |
     | `authority.ceiling.*` | `@boundary.<module>` for a `[boundaries]` ceiling, the symbol for code that left its boundary (§6 rule 5), `@dependency.<name>` for a dependency's ceiling |
     | `authority.boundary_grant.*` | `@boundary.<module>` |
     | `trusted.dependency.added` | `@dependency.<name>` |
     | `trusted.module.*` | `@module.<module>` |
     | `trusted.premise.*` | `@premise.<id>` |
     | `escape.checked.*`, `information.declassification.*` in a test | `@test.<module>.<name>` |
     | `information.timing.*` outside a function | `@package` |
     | `information.category.*` | `@label.<category>` |
     | `requirement.*`, `spec.trivial.requirement` | `@requirement.<id>` |

     The subject is the narrowest unit that the category's rule defines: one operation, one requirement, one lock field, one grant. A difference that spans several units gives one change for each, and each is approved on its own.

     An entry whose `symbol` is not of the form its category takes MUST be invalid.
4. **Expiry** (ADR 0128 rule 22, Decisions of acceptance 6, amendment rule 30). For an approval new against the baseline, `expires` MUST be at most the preset's `max_days` after the run's date, and never more than 90 days. Until Una Quality lands, the preset is the default, `standard`, and the bound is 90 days.
   - **The preset after Una Quality lands** (§15.2). `una diff` MUST read the preset from the quality configuration at its fixed path (`quality.toml`, `quality.una` once ADR 0131's slice lands) on both sides, the baseline's and the current package's, and the bound is the smaller of the two presets' `max_days`, and never more than 90 days. A change therefore cannot loosen the bound for its own new approvals by changing the preset in the same change. No flag, environment variable or configuration names the file.
5. **States** (ADR 0128 rule 23, amendment rule 33). Every report, with or without `--gate`, MUST list every approval with its state: `active` (it covered a change in this run), `unused` (no change has its id), `lapsed` (expired by the run's date) or `invalid`. An approval new against the baseline's `approvals` MUST be marked `added_in_this_change`, so a reviewer sees an approval that a change brings for itself.
   - **The lapse day** (§15.2), as for waivers (`spec/32 §14.4` rule 2, ADR 0127 rule 30). An approval is `active` through the date in `expires` and `lapsed` from the next day, by the run's date. The run's date is `--date`, else the system date in UTC, and the report MUST record the date it used, so a rerun with `--date` reproduces the bytes (§11 rule 1). The recipe of §13 passes no `--date`, so an author cannot keep an approval alive by choosing a date.
6. **Self-approval covers nothing under `--gate`** (amendment rule 32). An approval marked `added_in_this_change` MUST NOT cover its change under `--gate`: the change still blocks, with the approval listed beside it. An approval covers a change only when the baseline already holds it, so that it came in through a separate change that its own review accepted. An approval whose text differs from the baseline's entry of the same `change` id is a new approval. `spec/32 §14.4` rule 4 and `§15` rule 1 state the same rule for the assurance gate of `una quality`.
7. **Two steps for a legitimate regression** (amendment rule 35). A regression that a project accepts therefore lands in two changes: first a change that adds the approval, reviewed on its own; then the change that makes the regression, which the approval, now in the baseline, covers. The approval expires within the bound of rule 4, so the second step follows soon or the approval lapses. Until an authenticated approval (#1449) replaces the two steps by a record of its own, the separate review is the only evidence that someone other than the change's author approved it.
8. **The approver** (ADR 0128, Decisions of acceptance 3). The tool records the approver's text and cannot verify it. Signed approvals are deferred (§12).
9. **No tool writes an approval** (ADR 0128 rule 23). `una fix`, Una Quality's recommendations and every repair MUST NOT add, edit or suggest an approval.
10. **Reviewed equivalent mutants** (ADR 0128 rule 22, ADR 0129 rule 12). The same file holds the reviewed equivalent mutants of ADR 0129 rule 12 (`spec/32 §8` rule 4), as entries of their own, `[[mutation.equivalent]]`. Such an entry MUST NOT approve a change. A new one against the baseline is reported by Una Quality's evolution gate with its own code, UQ9302 (`spec/32 §18`).
11. Approvals as waivers in `quality.toml`, and approvals by a command-line flag, are not approvals: a waiver of UQ9101 to UQ9109 is UQ0001 (`spec/32 §14.4` rule 3).

## 9. The gate and exit codes

Slice: #1319.

1. **Outcome** (ADR 0128 rule 24, amendment rule 32). With `--gate`, the outcome MUST be `block` when:
   - any change is a `regression`, `review_required` or `inconclusive` without an `active` approval that the baseline already holds;
   - an approval is `invalid`;
   - the current package does not pass `una check`;
   - a part of the analysis is not `complete` (statuses of `spec/32 §2`), for example when the solver is missing, or the baseline's schema or a metric version is not comparable.

   Otherwise the outcome is `pass`.
2. **No severities.** The diff has no configuration of severities: under `--gate`, every guarantee regression blocks. Una Quality cannot lower them either: UQ9101 to UQ9109 take no severity below `block` in `quality.toml`, and a configuration that sets one lower, or waives one of them, is UQ0001 (`spec/32 §15` rule 5, ADR 0127 rules 21 and 28). So `una quality --gate` never passes a change that `una diff --gate` blocks (ADR 0128, Decisions of acceptance 5).
3. **The baseline of a gate is recomputed from the base revision** (amendment rule 34). Under `--gate`, the baseline MUST be computed from the base revision, never read from the change under review: a baseline file taken from the change could carry its own approval in. The tool cannot see where a file came from, so this requirement binds the pipeline (§13), and the tool enforces what it can see:
   - a `--baseline` path inside the package root is a usage error (§2.1 rule 6), and so is `--gate` with `--from` and `--to` (§2.1 rule 8);
   - a baseline whose `approvals` disagree with the `guarantees.toml` digest that its own `project` records is not comparable, so that part of the analysis is not `complete` and the gate blocks (rule 1);
   - the report prints the baseline's path, digest and `source_digest`, so a reviewer can match it with the base revision.
4. **Exit codes** (ADR 0128 rule 24). Without `--gate`, the run reports and exits 0, or 1 for an invalid `guarantees.toml`, 2 for a usage error, 3 for an internal error. With `--gate`:

   | Code | Meaning |
   | --- | --- |
   | `0` | No unapproved regression, review or inconclusive change; every part of the analysis complete |
   | `1` | A blocking change, an invalid approval, a package that `una check` rejects, or an incomplete analysis |
   | `2` | Usage error (`spec/13 §5`) |
   | `3` | Internal error (U8001) |

   Code `4` of `spec/32 §15` rule 6 is not used: an incomplete analysis always blocks the guarantee gate.
5. **The initial baseline** (amendment rule 40). `una diff snapshot --initial [path] --out <file>` MUST write a snapshot of kind `initial`:
   - it is computed from the base revision like every gate baseline (rule 3), and holds the header of §2.2 rule 1 with no symbols, no contracts, no facts and no obligations, and the `approvals` and the digest of the approvals file at `path` in the base revision; when `path` or its approvals file does not exist there, `approvals` MUST be empty and the digest `null`, and that is not an error;
   - under `--gate` against an initial baseline, every category MUST be compared against an empty package: each fact, finding and grant of the current package that §4 to §7 call a regression when new is a regression, and blocks unless an approval that the initial baseline holds covers it. Rule 6 of §7, on exact findings, is one case of this rule;
   - the report's `baseline.kind` MUST be `initial`, so a reviewer sees that nothing was subtracted;
   - a pipeline MUST use an initial baseline when the base revision holds no package at `path`, and for the change that first makes the package's gate a merge condition. An initial baseline is never more lenient than a full one, so a pipeline that is unsure uses it.

   A package therefore adopts the gate by one reviewed change (rule 6) whose approvals file approves, once, each regression the initial comparison lists; the ids come from a run without `--gate` against an initial baseline. The approvals then lapse within the bound of §8 rule 4 and stay `unused`, which blocks nothing. A new package with authority, `trusted` modules, `checked` sites or declassifications lands in two changes, as every other regression does (§8 rule 7).
6. **The protection of the approvals file binds the pipeline** (amendment rule 38). A pipeline that runs `una diff --gate` as a merge condition MUST also hold these properties. The tool runs no version-control system and uses no network (§11), so it cannot see them; like rule 3, this requirement binds the pipeline, and the recipe of §13 writes it:
   1. **Independent review of every approvals file.** A change that adds, edits or removes a file at the fixed path of §8 rule 1 in any package (`guarantees.toml`, and `guarantees.una` once ADR 0131's slice lands) MUST NOT merge without an approving review by an account that is neither the change's author nor an account that pushed a commit to it. The approving review MUST be of the exact head that merges: a new push voids it.
   2. **The same protection on what controls the gate.** The file that names the reviewers of rule 6.1, and the pipeline definitions that run the gate, take the same independent review, so a change cannot remove its own reviewer or its own gate.
   3. **The gate is a required condition.** The merge of a change into the protected branch MUST require the gate's exit code `0` on the exact head that merges.
   4. **The base revision is the protected branch.** The baseline of rule 3 MUST be computed from the revision of the protected branch that the change merges onto, never from another change that has not merged (for example the branch of a stacked change): an unmerged change's approvals have had no review of their own.
   5. **The same tool on both sides.** The baseline and the head MUST be computed by the same `una` binary, which the pipeline takes from outside the change under review, so the change cannot replace the tool that judges it. A difference shows as `toolchain.verifier.changed` (§7 rule 2).

   A forge that cannot express rule 6.1 cannot run the guarantee gate as a merge condition. The report of every gated run MUST list, once, among the limits of §3 rule 5: "this gate assumes that the approvals file and the pipeline are protected by an independent review (ADR 0128 rule 38); the tool cannot verify it". An authenticated approval (#1449) can replace rule 6.1 by a record of its own.

## 10. Codes and output

### 10.1. Codes

Slice: #1319.

1. Each category maps to a code of the `UQ` registry (`spec/32 §18`), assurance gate, for SARIF and for `una quality` (ADR 0128 rule 25):

   | Code | Categories |
   | --- | --- |
   | UQ9101 | authority (§6 rule 1) |
   | UQ9102 | trust (§6 rule 2) |
   | UQ9103 | information (§6 rule 4) |
   | UQ9104 | contracts and public signatures (§5), and the exact trivial-contract findings (§7 rule 5) |
   | UQ9105 | escapes (§6 rule 3) |
   | UQ9106 | obligation regressions (§7 rule 1) |
   | UQ9107 | toolchain (§7 rule 2) |
   | UQ9108 | requirements (§7 rule 3) |
   | UQ9109 | assumptions (§5 rule 5) |

   **Categories the families leave open** (§15.2). Each of these categories takes exactly one code:

   | Category | Code |
   | --- | --- |
   | `symbol.public.removed`, `contract.fails.widened`, `contract.lock.weakened`, `signature.changed` | UQ9104 (contracts and public signatures) |
   | `policy.quality.weakened`, `policy.quality.changed` (§7 rule 7) | UQ9201 (`spec/32 §18`, a quality policy weaker than the baseline's). It has no severity and always blocks; under `una diff --gate` only an approval that the baseline holds covers it, as for every diff regression (§9 rule 1) |
   | `policy.approvals.changed` (§7 rule 7) | UQ9202, which reports and never blocks by itself |
   | `obligation.reproved` | UQ9106 |
   | `toolchain.verifier.changed` | UQ9107 |

   `obligation.reproved`, `policy.approvals.changed` and `toolchain.verifier.changed` are `change` entries, so they never appear in SARIF (§10.3), but `--json` carries their code. A category with no code in these tables MUST be an internal error (U8001), so a new category cannot ship without its code.

2. A `review_required` or `inconclusive` change takes the code of its category, with its verdict in the record.
3. An incomplete analysis is UQ0101; a package that `una check` rejects is UQ0102.
4. Until `una quality` lands, these codes are carried in the diff's own records and SARIF; `una quality` reads them when it lands (amendment rule 30, ADR 0127 rule 17).

### 10.2. The human report and `una.guarantee-diff/1`

Slice: #1316.

1. **The human report** (ADR 0128 rule 26) MUST print, in this order: a header (package, both sides' source digests, tool versions, the baseline's path and digest, the date); the gate's outcome; the changes grouped by verdict (unapproved regressions first, then review, inconclusive, approved, changes), each with its category, symbol, basis, the before and after values or clauses, the witness when there is one, and its approval; the obligation counts of §7 rule 1; the requirement counts; the approvals (§8 rule 5); the parts of the analysis that are not complete; and the limits of §3 rule 5. Names and texts from the sources MUST be escaped (ADR 0127 rule 31).
2. **`--json`** prints one `una.guarantee-diff/1` document, compact, keys in this order:

   ```text
   schema        "una.guarantee-diff/1"
   tool
   package
   baseline      { path, digest, tool_version, source_digest, kind }
   current       { path, digest, tool_version, source_digest, kind: "package" | "snapshot" }
   date          "YYYY-MM-DD"
   outcome       "pass" | "block"
   summary       counts by verdict and by category
   changes       [ { id, category, code, verdict, basis, symbol: { baseline, current, match },
                     before, after, scope, witness, approval, markers } ]
   obligations   counts by status per side, added, removed, reproved
   requirements
   approvals
   analysis      each part with its status and reason
   out_of_model
   ```

3. Changes are ordered by verdict, then category, then file and position. Adding a key keeps the version. `category` is an open field; `verdict`, `basis` and `outcome` are closed.
4. **Without `--gate`** (§15.2) the outcome is the one the gate would give with no approval, and the exit code is 0 (§9 rule 4), which says that the report was made and nothing about its outcome. When an obligation of the current side is not proven, the run says so on stderr, in human mode and with `--json`, and the part `check` is not complete. `una diff snapshot` writes the snapshot and exits 1 when an obligation is not proven, as `una report` does. A package that `una check --tier 0` rejects, or whose obligations could not be checked at all, gives its diagnostics and exit code 1, with no report and no file.
5. **The parts of the analysis** (§15.2). `analysis` has each part once, with its `status` and `reason`, a `detail` that states what the part covers and leaves out, and `differs`: what the two snapshots record differently for it and no change states, by name. A weakening that no category states yet is therefore named, never passed over. A part is `not_measured` with the reason `off` when this release does not compare it, and the outcome is `block` while any part is not complete. The parts, in this order:

   | Part | With slice #1316 |
   | --- | --- |
   | `package` | `inconclusive`, `disagreement`, when the two sides are of packages of different names |
   | `symbols` | complete, over the symbols of `spec/32 §3` rule 4 |
   | `contracts` | not measured: names each function whose signature or contract differs |
   | `definitions` | not measured: names each kind, predicate and capability that differs or is on one side only |
   | `assumptions`, `contract_locks` | not measured: name each capability and each locked function that differs |
   | `authority` | complete, and its detail says what it leaves out (§6 rule 5); `partial` when capabilities of different modules, on one side or one on each, have one name, which a `uses` entry does not tell apart, or when code that a ceiling bound is gone and new code may do more (§6 rule 5) |
   | `boundary_grants` | complete; `partial` when a grant went and its boundary no longer covers each module it covered, with the grant (§6 rule 5), or when a grant is of a capability whose name two modules declare, on one side or one on each |
   | `premises` | complete; `partial` when a labeled operation is of such a capability; `inconclusive`, `disagreement`, when the two sides do not list the same premises |
   | `trust`, `escapes` | complete |
   | `information` | always `partial`: a label in a handler's parameters or in a body is not recorded, and one at a position that only one side has is not compared. It names each kind, alias and capability with such a position, and each that only one side has |
   | `obligations` | not measured: names each declaration whose obligations differ |
   | `toolchain`, `requirements` | complete |
   | `requirement.traceability`, `requirement.tests` | not measured |
   | `specification_quality` | not measured: names each count of `coverage` that differs |
   | `project_files` | `partial` when the manifest or the lock differs, with the file's name, since a snapshot does not record every setting |
   | `policy_files` | complete |
   | `approvals` | complete when no side has an approvals file |
   | `profile` | complete (§7 rule 2) |
   | `out_of_model` | not measured when the channels outside the verification model differ, with each |
   | `check` | `partial`, `check_failed`, when an obligation of the current side is not proven |

   When the two sides record different versions of `una.core` or of the encoding (§2.2 rule 3), `authority`, `escapes` and `information` are `inconclusive` with the reason `disagreement`, since equal terms may then differ in meaning.
6. **The first line** (§15.2). The human report's header starts with one line that states the outcome, the number of changes in the parts compared, and each part that is not complete, by name; `summary.not_compared` lists the same names. While a part is not complete, no line of the report MAY say that nothing differs.
7. **Absent values** (§15.2). `added`, `removed` and `reproved` of `obligations` are `null` until slice #1318. Each side has the key `package`, its package's name, and the key `limits`, after `out_of_model`, lists §12.
8. **One escape** (§15.2). Every line of the human report is escaped whole, so no name, path or text of a package or of a snapshot writes a line of its own or a control character.

### 10.3. SARIF

Slice: #1319.

1. `--sarif` prints one SARIF 2.1.0 log as `spec/32 §17.3`, with `tool.driver.name` `"una diff"`, one result per change whose verdict is not `change`, `ruleId` its code, `level` `error` when it blocks and `note` when approved, and the category, verdict, basis and change id in `properties` (ADR 0128 rule 26).

## 11. Determinism and security

1. **Determinism** (ADR 0128 rule 27). The same baseline, sources, project files, tool version, date and solver flags MUST give the same output bytes. Comparisons run under the lock's step budget; a wall-clock result is `inconclusive` and marked non-deterministic, as `spec/12 §5` rule 4 marks an obligation.
2. **Security** (ADR 0128 rule 28, ADR 0127 rule 31). Snapshots and `guarantees.toml` are data, parsed with size and depth limits, unknown keys rejected; nothing in them is executed. The diff starts only the solver children of `una check` (ADR 0124). It reads the package's files and the paths given on the command line. It MUST NOT run `git` and MUST NOT use the network.
3. **Witnesses** (ADR 0128 rule 28). The witness of a refuted comparison is a solver model over the contract's variables, never a value of a run. Snapshots and reports hold no value of a run (ADR 0128, "Information flow").
4. **What it adds to the trusted base.** Nothing: the diff never changes what `una check` accepts (ADR 0128, "Security").
5. **Dependencies on Una Quality** (amendment rules 29 to 31). The guarantee diff needs, from Una Quality, only the symbol identity of `spec/32 §3` rule 4 and the snapshot header of `spec/32 §17.2`, built first by the foundation card #2569. The configuration, the presets, `quality.toml` and `una quality` come with epic #1292. Building the diff first changes no format: the later Una Quality work reads what the diff wrote.

## 12. Out of scope

(ADR 0128 section I, rule 29.) The report lists these once (§3 rule 5):

1. a guarantee graph (requirement, contract, function, authority, obligation, proof and artifact as one linked structure);
2. behavior changes that change no contract, fact or obligation: the diff compares what the package states and proves, not what its code does;
3. the quality diff of structure, tests and coverage (`spec/32`, ADR 0127);
4. signing of snapshots and approvals, and provenance in the style of SLSA (ADR 0088 §6);
5. a review of the toolchain's own source: the marker `verifier_changed` (§7 rule 2) flags proofs made by a different verifier;
6. the internals of dependencies beyond their facts in the build report and the contracts the root package calls;
7. comparison of contracts outside the fragment of `spec/12 §2`, which gives `review_required` (§3 rule 1).

## 13. The pipeline (informative)

This section is informative. It writes the requirements of §9 rules 3, 5 and 6 as a recipe (amendment rule 34: "the requirement binds the pipeline, the recipe of `spec/33` writes it"; amendment rules 38 and 40). It names no version-control command, since the tool runs none; the pipeline supplies the two checkouts. It is forge-neutral; the GitHub example is marked as one.

1. **Protect the approvals file and the gate** (§9 rule 6). Require an approving review by an account other than the change's author and other than anyone who pushed to it, on the exact head, for every change to `guarantees.toml` or `guarantees.una` in any package, to the file that names those reviewers, and to the pipeline definitions that run the gate. Make the gate a required condition of every merge into the protected branch. *GitHub example:* `CODEOWNERS` with `**/guarantees.toml`, `**/guarantees.una`, `/.github/CODEOWNERS` and `/.github/workflows/` owned by the approvers; a branch rule on the protected branch requiring a code-owner review, the approval of the most recent push and the gate's status check, with no bypass.
2. **Take one `una` binary from outside the change.** Install the pinned version in the pipeline; never build or take it from the change under review.
3. **Check out the base revision**: the commit of the protected branch that the change merges onto, in a directory apart from the head's checkout. Never a stacked change's branch.
4. **Snapshot it**, to a file outside the head's package root (§2.1 rule 6):
   - the package exists at the base revision and its gate was already a merge condition there: `una diff snapshot <base-checkout>/<package> --out <file>`;
   - otherwise (a new package, or the change that adopts the gate): `una diff snapshot --initial <base-checkout>/<package> --out <file>` (§9 rule 5).
5. **Gate the head**: `una diff <head-checkout>/<package> --baseline <file> --gate`, with no `--date` (§8 rule 5). Exit code 0 passes; any other code fails the pipeline.
6. **Keep the evidence**: the report's baseline path, digest, `source_digest` and kind, with the run, so a reviewer can match the baseline with the base revision (§9 rule 3).
7. **To accept a regression, use two changes** (§8 rule 7): the first adds the approval, with the reason, and gets the independent review of step 1; the second makes the regression and is gated against a baseline that holds the approval. Attach the ungated report of the intended change to the first one, so the reviewer sees what the id stands for.

## 14. Conformance (informative)

(ADR 0128, "Conformance", and amendment section N.) The slices land these fixtures:

1. **Seeded regressions:** one fixture per category of §4 to §7, each blocking under `--gate`, and one approved copy of each that passes.
2. **The cosmetic-improvement fixture.** The baseline has a public function `billing.refunds.issue` whose cognitive complexity is 24, whose test coverage is low, and whose contract carries an authorization condition. The change rewrites it to cognitive complexity 9 with 92% line coverage, all obligations proven, and removes the authorization in one of three forms, each a fixture:
   1. `requires is_support(agent)` removed: `contract.requires.relaxed`, UQ9104;
   2. `ensures result.issued implies is_support(agent)` removed: `contract.ensures.weakened`, UQ9104;
   3. `uses @ledger: Ledger[credit where is_support(agent)]` written without its `where`: `authority.condition.relaxed`, UQ9101.

   Each makes `una diff --gate` exit 1 with no approval, and makes the assurance gate of `una quality --gate --baseline` block whatever its structural results.
3. **Equivalent rewrites** report `unchanged`: `x < 10` against `x <= 9`; a `requires` moved into a refined parameter kind.
4. **Undecided comparisons** are never `unchanged`: an opaque predicate whose body changed gives `review_required`; a query forced to `unknown` gives `inconclusive`; both block without an approval.
5. **Renames:** a public function moved to another module with its contract weakened gives one `contract.ensures.weakened` on a `renamed` match, not a removal and an addition.
6. **Approvals:** an approval of a different change id is `unused` and covers nothing; an expired one is `lapsed`; one added in the change is marked `added_in_this_change` and leaves its regression blocking under `--gate`, and the same approval in the baseline covers it.
7. **Baseline path:** a baseline path inside the package root under `--gate` is a usage error.
8. **Exact findings:** each exact check gives its `spec.trivial.<check>` regression on a public function and a `change` on a private one; an `inconclusive` check gives `review_required` and blocks; a heuristic finding and a lower `spec.sensitivity` never block.
9. **First gated run:** it blocks on an existing exact finding, and passes once an approval in the baseline covers it. An initial baseline of a base revision with no package gives a `null` digest and empty approvals; a gated run against it blocks on a new `trusted` module, a new grant and an exact finding, and passes once an approval held by the initial baseline covers each (amendment rule 40).
10. **Counts:** a change that splits one obligation into two reports the counts and no improvement.
11. **Determinism and isolation:** two runs give identical bytes; the tests use no network and run no `git`.
12. **Change ids** (amendment rule 39): two changes of one category on one symbol give ids that differ in the full 64 digits, and a test pins the id of one fixed change byte for byte.
13. **Usage and limits** (amendment rules 38 and 41): `--gate` with `--from` and `--to` exits 2; the limit line of §9 rule 6 appears once in every gated report.

## 15. Forms this chapter fixes

### 15.1. Points settled by the amendment of 2026-12-10

1. **The first gated run:** the initial baseline (§9 rule 5, amendment rule 40).
2. **An independent review of the approvals file:** a forge-neutral requirement on the pipeline, with CODEOWNERS as the GitHub example (§9 rule 6, §13 step 1, amendment rule 38).
3. **The bytes and the length of the change id:** the full SHA-256 over RFC 8785 bytes (§8 rule 2, amendment rule 39).
4. **`--from` and `--to` under `--gate`:** a usage error, exit code 2 (§2.1 rule 8, amendment rule 41).

### 15.2. Forms the record leaves to this chapter

Each is marked "(§15.2)" where it appears, takes the stricter reading, and changes no rule of ADR 0128.

1. The preset that bounds an approval's expiry after Una Quality lands: the smaller `max_days` of both sides, at most 90 days (§8 rule 4). Slice: #1319.
2. The subject of a change with no symbol (§8 rule 3). Slice: #1319.
3. A changed quality configuration before Una Quality is `review_required`, `policy.quality.changed` (§7 rule 7). Slice: #1316.
4. The codes of the categories the families leave open (§10.1). Slice: #1319.
5. The lapse day of an approval and the run's date (§8 rule 5). Slice: #1319.
6. The editions `una diff` reads, and the comparison of contracts across editions (§2.1 rule 7, §2.2 rule 3, §5 rule 7). Slice: #1316.
7. A `guarantees.una` at a package root before ADR 0131's slice makes the approvals file invalid (§8 rule 1). Slice: #1319.

8. The forms of the snapshot and of the report, the positions of labels, the subject `@premise.<id>` and the qualified name of a declaration that is no symbol, and the categories of the changes that do not block (§2.2 rule 11, §6 rules 5 and 6, §8 rule 3, §10.2 rules 4 to 8). Slice: #1316.

Which approvals file wins when a package holds both is ADR 0131 rule 9 (§8 rule 1).
