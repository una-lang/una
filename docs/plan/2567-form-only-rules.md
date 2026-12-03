# Form-only rules: audit of the diagnostics of edition 0.5 (#2567)

Status: **audit and proposal, for the Owner.** Nothing here is implemented, and no specification text changes before the Owner accepts the amendments it names. Written on 2026-12-03 from `main` at `b497bc7dd`.

The Owner decided on 2026-12-02: **a rule that exists only for the form of the source is applied by the tool, never returned to the agent as an error.** The agent's turns go to guarantees (types, authority, information flow, failures, contracts), not to layout. U7001 is handled by #2565 (PR #2640, the amendments of ADR 0011, 0020 and 0125, Proposed). This document covers every other code.

## 1. Method

**Sources.** The code registry of `spec/13 §4` (125 codes), the codes of `crates/una-diag/src/codes.rs` (the same 125; it also mentions U4006, U6002 and U9999 as unassigned numbers), and the `una explain` texts of `crates/una-explain/explain/` (one per code). Which codes carry a mechanical edit was read from the checker (`una-syntax`, `una-check`, `una-fmt`), and each candidate was confirmed at its source.

**Classes.** Each code is classified by the card's definitions, strictly:

- **form only**: the program's meaning and guarantees are the same whichever spelling the author wrote, and the repair is mechanical and unique.
- **guarantee**: the rule protects meaning, authority, information flow, failure handling or a proof obligation.
- **mixed**: the code covers a form-only case and a guarantee case.

Rules applied to stay strict:

1. If the spelling an agent writes could mean something else to a reader, the code is not form only.
2. If the "unique" repair depends on inference (which level, which name, which parameter the agent meant), the code is not form only.
3. A repair that introduces a name chosen by the tool (a rename, a hoisted binding) is not unique in the card's sense: the agent keeps writing the old name, and the new one is the tool's choice.
4. A code reported only by the runtime or by a tool's own input (U6xxx, U7013 to U7016, U8001) has no source spelling to normalize; it is classified **guarantee**, with that reason.

**Mechanisms** for a form-only rule (the card's three):

- **(a)** accept the spelling, and let the canonical form normalize it on output, as #2565 does for U7001: `una check` reports the difference as the note U7017 that #2565 proposes, `una fmt` and `una fix` write the canonical bytes, and publication and the project's repositories refuse non-canonical modules (#2565 decision 5).
- **(b)** `una fix` applied without a turn (for example `una check --fix`).
- **(c)** the checker accepts the alternative spelling and normalizes it.

Under #2565, (a) and (c) are one mechanism: the checker reads the spelling, and the canonical form, written by `una fmt` and required where code leaves its author, normalizes it. This document proposes (a) in that sense. It never proposes (b): #2565 decision 6 recommends that `una check` gain no `--write`, and an agent that must run `una fix` still spends the turn.

**Edition.** Every proposal applies to packages of **edition 0.5 and every later edition**, as #2565 decision 1 recommends, under ADR 0121 rule 3 (a preview may accept a construct that earlier releases reject). Editions 0.1 to 0.4 are unchanged.

## 2. Summary

| Class | Codes | Which |
| --- | --- | --- |
| form only | 1 | U7001 (#2565) |
| mixed | 13 | U0001, U0002, U0006, U0007, U0101, U0102, U1005, U1008, U2004, U2008, U2040, U7007, U7008 |
| guarantee | 111 | every other code |
| total | 125 | `spec/13 §4` |

Of the 13 mixed codes, three have a form-only part that this document proposes to apply by the tool, each with a dated amendment drafted as Proposed:

| Form-only part | Code today | Proposed mechanism | Amendment |
| --- | --- | --- | --- |
| Header and operation clauses out of order (not repeated) | U0102 | (a) | ADR 0017, amendment of 2026-12-03 |
| `let` and `let edit` in edition 0.5 | U7007 | (a) | ADR 0137, amendment of 2026-12-03 |
| The exact, non-rename shapes of ADR 0096 rule 3 | U0101 | (a) | ADR 0096, amendment of 2026-12-03 |

Constructor argument order (ADR 0020 rule 6) is part of U7001 and is covered by #2565 (its decision 5 on meaning); it needs no amendment here. The form-only parts of U0001, U0007 and U7008, and the merge of a repeated `derived from`, are named in §5 and not proposed, with the reason.

Two codes the card named are **not** form only: U2004 (mixed, kept an error) and U3013 (guarantee). §6 proposes a single-turn repair for each, and for U0101's remaining cases, without relaxing them.

## 3. Frequency data

From `una-bench/docs/full-b.md` (Gate 1 Suite B full run, pin v0.1.9, edition 0.1, `claude-haiku-4-5-20251001`, 48 Una runs), the most frequent codes over all Una runs:

| Code | Count | Class here | Proposal |
| --- | --- | --- | --- |
| U0101 | 603 | mixed | read the exact shapes of ADR 0096 (§4.3); the rest stays an error |
| U2004 | 202 | mixed | stays an error; single-turn repair (§6.2) |
| U7001 | 158 | form only | #2565 |
| U3013 | 114 | guarantee | stays an error; exact hoisting edit (§6.3) |
| U0001 | 85 | mixed | stays an error; mostly `_name`, which already has a rename edit (ADR 0096) |
| U2001 | 76 | guarantee | unchanged |
| U3007 | 73 | guarantee | stays an error; repair text (§6.4) |
| U4001 | 32 | guarantee | unchanged |

Per run, medians: 35.5 turns, 8.0 repair iterations; syntax is the first diagnostic in a median 75% of repair iterations. Runs meeting each authority or flow code: U3001 2, U3002 1, U3003 13, U3007 15, U3008 4, U3013 19, U4001 9, U4002 3, U4003 1.

The shapes inside U0101 come from the measurement that ADR 0096 cites (its Context, item 1, the `full-c` campaign): twelve shapes cover 89% of 1,733 syntax errors, led by an `if … then … else` wrapped across lines (562), `=` at the end of a function header (282), a name starting with `_` (116, U0001), a handling clause on the line of its expression (102), and a lambda body over several lines (78).

Limits: the counts are of edition 0.1 at v0.1.9, one model, one task suite. There is no count of U0102 or U7007 in that run (U7007 did not exist; U0102 is not among the listed codes). The raw transcripts are not in the `una-bench` checkout, so U0101 cannot be split further here. The revisit of #2566 and the snapshot of una-lang/una-bench#56 on the newest edition are the place to measure each proposal, by counting U7017 per source (layout, clause order, `let`, ADR 0096 shape).

## 4. The table

Column "Mechanism": for a form-only part, the proposed mechanism; "none" means the code stays as it is (a guarantee is never relaxed here). Column "ADR or rule": where the rule is stated, and the amendment when one is proposed. "Not in 0.5" marks a code that a package of edition 0.5 cannot report.

### 4.1 Syntax (U0xxx)

| Code | Class | Evidence | Mechanism | ADR or rule |
| --- | --- | --- | --- | --- |
| U0001 | mixed | A byte order mark at the start is form only (deleting it changes nothing); control and bidirectional characters can hide code from a reviewer (Trojan Source), a lone `\r` has two readings, and `_name` needs a rename the tool chooses | none: the lexer's rules stay, as #2565 "What stays" says | ADR 0017 rules 2, 3; `spec/01 §1` |
| U0002 | mixed | A tab is ambiguous indentation: its width decides block structure when tabs and spaces mix; a file of tabs only would convert uniquely | none (#2565 "What stays": indentation that does not parse stays an error) | ADR 0011; `spec/01 §2` |
| U0003 | guarantee | Indentation is block structure (ADR 0011); which level a line meant is inference | none | ADR 0011; `spec/01 §2` |
| U0004 | guarantee | Where an unterminated literal was meant to end is unknown | none | `spec/01 §6` |
| U0005 | guarantee | Which escape was meant is unknown | none | `spec/01 §6` |
| U0006 | mixed | The meaning is the same once the inner text is bound first, but the repair introduces a binding whose name the tool would choose (method rule 3) | none | `spec/01 §6` |
| U0007 | mixed | `1__0` and `1_` have one reading (form only); `010` reads as octal 8 to a C or older JavaScript reader, and an unescaped `}` may be a missing `{` of an interpolation | none: rare, and a lexer rule (#2565 "What stays") | ADR 0017 rule 1 |
| U0101 | mixed | A token with no reading has no meaning (guarantee); but a shape of ADR 0096 rule 3 whose exact edit applies is read "token for token" as one Una form (rule 2(c)), which is form only, except the rows that rename | (a) for the exact, non-rename shapes (§5.3) | ADR 0096 rules 1 to 3; amendment of 2026-12-03 (Proposed) |
| U0102 | mixed | Order of header and operation clauses reads nothing (`requires` are conjoined in Π, `spec/12 §3`; ids come from goal text, `spec/12 §8`): form only. A repeated `fails` or `accepts` has two error kinds or labels, and handling clauses compose in order (`if error use e` gives the value that `if none` reads): guarantee | (a) for the order of header and operation clauses | `spec/02 §3`, ADR 0017 rule 5, `spec/06 §3`; ADR 0017 amendment of 2026-12-03 (Proposed) |
| U0103 | guarantee | A reserved word marks an edition boundary; using it as a name needs a rename the tool would choose | none | `spec/01 §5` |

### 4.2 Names (U1xxx)

| Code | Class | Evidence | Mechanism | ADR or rule |
| --- | --- | --- | --- | --- |
| U1001 | guarantee | Which declaration was meant is unknown | none | `spec/10` |
| U1002 | guarantee | Which of two definitions was meant is unknown | none | `spec/10` |
| U1003 | guarantee | An import cycle is a structural error | none | `spec/10` |
| U1004 | guarantee | Visibility; its repair widens (ADR 0097) | none | `spec/10`, ADR 0097 |
| U1005 | mixed | Case is read: in a pattern an upper-case name is a variant and a lower-case one binds; the rename spans every use and a public interface | none | `spec/01 §4` |
| U1006 | guarantee | Traceability to a declared requirement | none | `spec/08 §1` |
| U1007 | guarantee | Only a person activates a requirement | none | `spec/08 §1` |
| U1008 | mixed | Two repairs (edit the header, or move the file), and the module path is the import identity | none | ADR 0021 rule 1, `spec/13 §7` |
| U1009 | guarantee | Reserved standard-library paths | none | `spec/10 §11` |
| U1010 | guarantee | A dependency's local name would be shadowed | none | ADR 0122 rule 47 |
| U1011 | guarantee | A constant has no value | none | ADR 0126 |

### 4.3 Types (U2xxx)

| Code | Class | Evidence | Mechanism | ADR or rule |
| --- | --- | --- | --- | --- |
| U2001 | guarantee | Type mismatch | none | `spec/03` |
| U2002 | guarantee | Unknown or ill-formed type | none | `spec/03` |
| U2003 | guarantee | Arity of a type | none | `spec/03 §2` |
| U2004 | mixed | The compiler binds a positional argument uniquely, and the edit labels it with the parameter at its position; but the label is what shows the reader, and makes the agent decide, which parameter gets a value when two have the same type: labeling by position would cement a swapped argument without a turn | none; single-turn repair (§6.2) | `spec/04 §3` |
| U2005 | guarantee | Which parameter an unknown label meant is unknown | none | `spec/04 §3` |
| U2006 | guarantee | Which of two arguments was meant is unknown | none | `spec/04 §3` |
| U2007 | guarantee | Exhaustiveness | none | `spec/10 §4` |
| U2008 | mixed | Deleting an arm no value reaches keeps behavior, but the arm shows that its author expected it to run: a reader reads intent that the program does not have | none | `spec/02 §8` |
| U2009 | guarantee | Missing or unknown field | none | `spec/04 §3` rule 4 |
| U2010 | guarantee | A lambda parameter's type | none | `spec/03 §7` |
| U2011 | guarantee | A non-`Unit` value would be discarded silently | none | `spec/02 §6` |
| U2012 | guarantee | `result` outside `ensures` or `expect` | none | `spec/02 §8` |
| U2013 | guarantee | `it` or `error` outside its position | none | `spec/02 §8` |
| U2014 | guarantee | The refinement language bounds what is proved | none | `spec/12 §2` |
| U2015 | guarantee | Predicate validity | none | `spec/03` |
| U2016 | guarantee | Opaque predicates only in `checked` | none | `spec/03`, `spec/06` |
| U2017 | guarantee | Use after `take` | none | `spec/17 §3` |
| U2018 | guarantee | Aliasing of an `edit` argument | none | `spec/17 §3` rule 4 |
| U2019 | guarantee | Mutability | none | `spec/17 §2` |
| U2020 | guarantee | The edit is unique (insert `edit` or `take` at the call), but the call-site marker is what makes mutation and moves visible to the reader | none | `spec/17 §3` |
| U2021 | guarantee | Function types have no conventions | none | `spec/17 §3` rule 7 |
| U2022 | guarantee | Literal out of range | none | `spec/18` |
| U2023 | guarantee | A task writing a binding it does not own | none | `spec/19` |
| U2024 | guarantee | Structure of `together` | none | `spec/19 §1` |
| U2025 | guarantee | Constraint not satisfied | none | `spec/20` |
| U2026 | guarantee | The edit adds the constraint, but a public function's constraint is part of its interface | none | `spec/20 §3` |
| U2027 | guarantee | Unknown constraint | none | `spec/20 §1` |
| U2028 | guarantee | Units | none | `spec/25` |
| U2029 | guarantee | Units | none | `spec/25` |
| U2030 | guarantee | Units | none | `spec/25` |
| U2031 | guarantee | A float literal that rounds to infinity or zero | none | `spec/29` |
| U2032 | guarantee | Which float equality a pattern means | none | ADR 0114 |
| U2033 | guarantee | `-0.0` and `0.0` | none | ADR 0114 |
| U2034 | guarantee | `stop` or `skip` outside its loop | none | `spec/26` |
| U2035 | guarantee | Structure of `first of` and `start` | none | `spec/27` |
| U2037 | guarantee | Decimal scale | none | `spec/29` |
| U2038 | guarantee | Tensor shapes | none | `spec/29` |
| U2039 | guarantee | `simd required` vectorization | none | `spec/13 §4` |
| U2040 | mixed | Deleting a statement that never runs keeps behavior, but a reader reads a statement that runs | none | `spec/26` |
| U2041 | guarantee | A constant must be computable and fit | none | ADR 0126 |

### 4.4 Authority and failures (U3xxx)

| Code | Class | Evidence | Mechanism | ADR or rule |
| --- | --- | --- | --- | --- |
| U3001 | guarantee | Capability in scope | none | `spec/05` |
| U3002 | guarantee | Operation permitted | none | `spec/05` |
| U3003 | guarantee | Effects within `uses` | none | `spec/05` |
| U3004 | guarantee | Purity | none | `spec/05` |
| U3005 | guarantee | Capabilities are second class | none | `spec/05 §6` |
| U3006 | guarantee | Effectful lambda escaping | none | `spec/05` |
| U3007 | guarantee | Failures never propagate implicitly | none; repair text (§6.4) | `spec/06 §3` |
| U3008 | guarantee | Error kind of `pass` | none | `spec/06 §3` |
| U3009 | guarantee | Failure variant | none | `spec/06` |
| U3010 | guarantee | Handler matches its capability | none | `spec/05 §5` |
| U3011 | guarantee | Handler complete | none | `spec/05 §5` |
| U3012 | guarantee | Host grants | none | `spec/05` |
| U3013 | guarantee | Effects and failures happen in statement order, visible at statement level; hoisting a nested call can change what runs (under `and`, `or`, a branch, a lambda) and needs a name | none; exact hoisting edit (§6.3) | `spec/05`, `spec/06` |
| U3014 | guarantee | Tests are deterministic | none | `spec/08 §2` |
| U3015 | guarantee | `std.testing` scope | none | `spec/14` |
| U3016 | guarantee | Second-class types | none | `spec/05` |
| U3017 | guarantee | `of` clause | none | ADR 0062 |
| U3018 | guarantee | `of` clause | none | ADR 0062 |
| U3019 | guarantee | `of` clause | none | ADR 0062 |
| U3020 | guarantee | Boundary grants | none | ADR 0093 |
| U3021 | guarantee | Boundary ceiling | none | ADR 0093 |
| U3022 | guarantee | Labeled operations | none | ADR 0094 |
| U3023 | guarantee | Contract lock | none | `spec/05 §3` |
| U3024 | guarantee | Release reachable from a boundary | none | ADR 0093 |
| U3025 | guarantee | Deleting the dead clause can change the function's inferred error kind ("its `fail V` still decides an inferred kind", `spec/06 §3`), and the clause shows a wrong belief about failure | none | ADR 0100 |
| U3026 | guarantee | Removing `attempt` changes the type from `Result[T, E]` to `T`; the repair is advice | none | ADR 0100 |
| U3027 | guarantee | Divergence | none | `spec/26 §5` |
| U3028 | guarantee | Divergence | none | ADR 0116 rule 8 |
| U3029 | guarantee | Unhandled failure | none | `spec/26` |
| U3032 | guarantee | `simd required` scope | none | `spec/13 §4` |
| U3033 | guarantee | `HttpServer` in tasks | none | `spec/31` |

### 4.5 Security, verification, runtime, project (U4xxx to U8xxx)

| Code | Class | Evidence | Mechanism | ADR or rule |
| --- | --- | --- | --- | --- |
| U4001 | guarantee | Information flow | none | `spec/07` |
| U4002 | guarantee | Implicit flow | none | `spec/07 §3` |
| U4003 | guarantee | Sink label | none | `spec/07` |
| U4004 | guarantee | Trusted policy | none | `spec/07 §6` |
| U4005 | guarantee | Policy validity | none | `spec/07` |
| U4007 | guarantee | Label categories | none | `spec/07 §2` |
| U4008 | guarantee | Interpolation in a pattern | none | `spec/02`, `spec/07` |
| U5001 | guarantee | Refuted obligation | none | `spec/12` |
| U5002 | guarantee | `unknown` never passes | none | `spec/12` |
| U5003 | guarantee | Solver missing | none | `spec/12 §9` |
| U6001 | guarantee | Runtime, no source spelling | none | `spec/04 §8` |
| U6003 | guarantee | Runtime | none | `spec/11 §7` |
| U6004 | guarantee | Runtime | none | `spec/24 §1` |
| U6005 | guarantee | Runtime | none | ADR 0086 |
| U6006 | guarantee | Runtime | none | ADR 0114 |
| U6007 | guarantee | Runtime | none | ADR 0116 rule 16 |
| U6009 | guarantee | Runtime | none | ADR 0119 rule 9 |
| U7001 | form only | Every difference carries a mechanical edit and changes no meaning, once #2565 decision 4 fixes the evaluation order of constructor arguments (ADR 0020 rule 6, ADR 0081) | (a), #2565 | ADR 0011, 0020, 0125; amendments of 2026-12-03 in PR #2640 |
| U7002 | guarantee | Manifest validity; not in 0.5 (`una.toml` holds editions 0.1 to 0.3) | none | ADR 0021 |
| U7003 | guarantee | Escape budget | none | `spec/12` |
| U7004 | guarantee | Solver lock; not in 0.5 (`ita.lock` from 0.4, U7009) | none | `spec/12 §9` |
| U7005 | guarantee | Trusted computing base declared in both places | none | `spec/07 §5` |
| U7007 | mixed | The `let` instance is form only: ADR 0137 rule 11 says its rewrite "changes no meaning" and is unique (`let edit x` to `var x`, `let x` to `const x`), and the parser already reads the binding (`una-syntax/src/parser.rs`: "the binding parses"). The code also covers any later form a release changes, which may have no mechanical rewrite (ADR 0121 rule 19) | (a) for `let` | ADR 0137 rules 1, 9, 11; amendment of 2026-12-03 (Proposed) |
| U7008 | mixed | A misplaced (not repeated) head line or section of `ita.una` is form only (ADR 0122 rule 5, "Order and repetition"); every other U7008 is a malformed manifest | none (§5) | ADR 0122 rule 5 |
| U7009 | guarantee | Lock integrity | none | `spec/30` |
| U7010 | guarantee | Verification of packages and the log | none | ADR 0122 |
| U7011 | guarantee | Provenance | none | ADR 0122 |
| U7012 | guarantee | Root's terms of use | none | ADR 0122 |
| U7013 | guarantee | Resolution; registry documents only | none | ADR 0122 |
| U7014 | guarantee | Advisories and keys; `una ita` only | none | ADR 0122 |
| U7015 | guarantee | Linker limits; `una build` only | none | ADR 0124 |
| U7016 | guarantee | `una lsp` input; no source | none | #2156 |
| U8001 | guarantee | A bug of the compiler; no source spelling | none | ADR 0034 |

## 5. The form-only parts, one by one

### 5.1 Clause order in headers and operations (U0102), proposed

- **Rule today.** `spec/02 §3`: "Clause order is canonical: all `requires`, then all `ensures`, then all `uses`, then `fails`, then `derived from`"; the parser's order also places `fails of` and `diverges` (`FUNCTION_CLAUSES` in `una-syntax/src/parser.rs`). `spec/02 §4` and ADR 0017 rule 5: operations take `requires`, `ensures`, `fails`, `accepts`. ADR 0020's Context counts this order among the rules of the canonical form, and its Consequences say "relaxing any of them later breaks no canonical program".
- **Why form only.** No rule reads the relative position of clauses of different kinds. `requires` clauses are hypotheses of Π (`spec/12 §3`); each `ensures` is its own obligation; an obligation's id hashes its module, declaration, kind and goal text (`spec/12 §8`), not its position; `uses` is a set; `una contract` already prints the header in canonical order (ADR 0029 rule 2). A stable reorder by kind keeps the relative order of the clauses of each kind, so even the order of hypotheses listed in a counterexample is unchanged.
- **What stays U0102**, an error: a repeated `fails`, `fails of`, `diverges`, `derived from` or `accepts`, and the order and repetition of the handling clauses `if error` and `if none`. Handling clauses compose: in `if error use None` followed by `if none fail NotFound`, the value that recovers the failure is the one `if none` reads; written the other way, a reader may read the opposite.
- **Mechanism (a).** In edition 0.5 and later, the parser accepts the header and operation clauses in any order; the canonical form writes them in the order above, stably, with a comment that leads a clause moving with it (as ADR 0020 rule 7 moves an import's leading comments). The difference is a difference of canonical form, reported by `una check` as U7017 with its edit, written by `una fmt`, and refused at publication (#2565 decisions 3 and 5).
- **Amendment.** ADR 0017, dated 2026-12-03, Proposed.
- **Risk: low.** No program's meaning changes; the parser change is a relaxation of one check. Fallback if #2565 is not accepted: none here (a U0102 that `una fix` repairs still costs a turn); the amendment lapses.

### 5.2 `let` in edition 0.5 (U7007), proposed

- **Rule today.** ADR 0137 rule 1: in edition 0.5, `let` is U7007 at the word, with the exact rewrite as first repair (rule 11); rule 9: `una fmt` refuses a file with U7007.
- **Why form only.** Rule 11 states that the rewrite "changes no meaning: the rewritten program has the result of the original in edition `0.4`". It is unique: `let edit x` becomes `var x`, `let x` becomes `const x`. The parser already reads the binding. ADR 0137's reason for the change, that `let` reads as the mutable form to a reader trained on JavaScript (its Context), is about the bytes a reader sees, which under #2565 decision 5 are always canonical where code is reviewed, merged or published. An agent that writes `let x` meaning a mutable binding and then assigns `x` gets U2019, "declare it `var x`": the misreading is still caught, by a guarantee code.
- **Mechanism (a).** In edition 0.5 and later, `let x` is read as `const x` and `let edit x` as `var x`; the canonical form writes `const` and `var`, so `una fmt` rewrites them instead of refusing the file; `una check` reports each as U7017 with rule 11's edit instead of U7007. U7007 stays the code of every other form a release changes. `let` stays no name.
- **Amendment.** ADR 0137, dated 2026-12-03, Proposed. It is the one exception to #2565's "every rule of the lexer stays", since the lexer reports U7007 today: the Owner's acceptance of both should say so.
- **Risk: low.** Three conformance cases of edition 0.5 change their expected output (`syntax/let_reserved_in_0_5`, `syntax/module_let_in_0_5`, `project/ita_path_dep_0_4_in_0_5`), as do the `una-cli` tests `binding_words_fix`, `editions` and `guide` and the ledger test of `una-project`; ADR 0121 rule 12 needs the note #2565 asks for. Content written in edition 0.5 is unaffected: the canonical form is still `const` and `var`.

### 5.3 The exact shapes of ADR 0096 (U0101), proposed

- **Rule today.** ADR 0096 rule 1: "The shapes stay errors"; rule 3's table gives each shape an exact edit where its condition holds; rule 2 defines exact: computed from the declaration's tokens, no syntax error left in the edited range, "the same conditions, branches, arms, expressions and names, token for token, in Una's form", and deterministic. Its Alternatives rejected accepting foreign forms "by P4. Two spellings of one construct make the canonical form a choice, and every agent and reader would meet both."
- **Why form only.** Rule 2(c) is the card's definition: one reading, the same meaning, a unique repair. Under #2565, readers of reviewed, merged and published code meet one spelling, which answers the P4 objection for those bytes; the agent's working copy is where the second spelling lives, as non-canonical layout does.
- **Which rows.** Read: an `if … then … else` wrapped across lines (three rows), `=` placed at the end of a header or under its clauses, a handling clause on the line of its expression, a `when` with its arms on one line, a guard `if c then fail X` without `else` followed by the rest of the block, `-> let`, `then let` and `-> when` bodies (with the binding words of the edition), `fn` before a declaration, `;`, `priv`, and `_` as a binding or a whole last pattern. Not read: every rename row (`_x`, `result`, `error`, `unit`, `it`, the declaration keywords and the `const` advice of ADR 0137 rule 11), since the tool would choose a name (method rule 3); every shape whose condition fails; and every shape with only a description (lambda bodies over lines, list patterns, tuples, braces, `|>`, `as`, `A | B` in a type, `fail` of a stored value).
- **Mechanism (a).** In edition 0.5 and later, the parser reads each such shape as its Una form, so the syntax tree equals the tree of the rewritten text; the canonical form writes Una's form; `una check` reports U7017 with the rule-3 edit. Rule 4's limit of one U0101 per declaration no longer stops a declaration at a read shape, so its next real error comes in the same check.
- **Amendment.** ADR 0096, dated 2026-12-03, Proposed.
- **Risk: medium.** It is the largest share of the measured friction (562 and 282 of 1,733 syntax errors are the first two rows) and the largest change: the accepted surface of the parser grows by one gated alternative per row; working copies, and the language server reading them, hold foreign forms until formatted; every future row must meet rule 2 to be read, which the amendment states. Diagnostic positions inside a read shape map to the shape's span. Alternative: keep rule 1 (P4), and accept that the agent spends a turn on `una fix`.

### 5.4 Constructor argument order (ADR 0020 rule 6): #2565

Rule 6 is part of the canonical form, so its difference is U7001 and #2565 covers it. It bears on meaning: `spec/04 §3` rule 5 and ADR 0081 evaluate constructor arguments in declaration order, while the implementation evaluates them as written (`ordered_values` in `una-check/src/types/elab.rs`, found by #2565). #2565 decision 4 fixes it: arguments are evaluated in declaration order in every edition, which makes rule 6 form only. No amendment here.

### 5.5 Form-only parts not proposed

| Part | Code | Why not proposed |
| --- | --- | --- |
| A byte order mark at the start of a file | U0001 | #2565 keeps every rule of the lexer, hidden characters included; a mark is invisible, and the measurement shows none |
| `1__0`, `1_` | U0007 | Same: a lexer rule; no occurrence measured |
| A repeated `derived from`, merged into one list | U0102 | Merging is a rewrite of the clause list, not a layout; no occurrence measured. If it appears in #2566's data, it can join §5.1 |
| A misplaced line or section of `ita.una` | U7008 | `una ita` writes the manifest in canonical order (`spec/30`, `una ita add`); a hand-written misplacement is rare, and the manifest bears authority (`trust`, `may`), where an amendment of ADR 0122 should wait for data |

## 6. Frequent guarantee codes: sharper messages and single-turn repairs

None of these relaxes a rule. They change repair texts and edits, which `spec/13 §3` allows ("Other diagnostics MAY include repairs"), so they need no amendment; each becomes its own card after the Owner's reading.

### 6.1 U0101, the rest

- With §5.3 accepted, a read shape no longer ends the declaration's parse, so the next error arrives in the same check instead of the next turn.
- The rows with a description only (lambda body over lines, list patterns, tuples) keep it. Add rows, with descriptions, for the cases `una-bench/findings/una-issues.md` lists as "generic parse errors with no hint or repair": `fail reason` of a stored value (has a description), `when` right after `=` in the short form, and `expect result is Err(X)` in a test.
- Ask una-lang/una-bench#56 to record the message of every U0101, so the next rows are ranked by data, not guessed.

### 6.2 U2004 (202)

- **Today.** One diagnostic per unlabeled argument, "argument 2 of max needs a label; only the first argument may go without one", with the edit `b: 10`.
- **Proposal.**
  - The repair's description gives the callee's parameter list, "label it `b`; `max` takes `(a: Int, b: Int)`", so the agent sees the whole binding in the turn it fixes the call.
  - When the argument's type is also the type of another parameter of the call, the description says so: "`from` and `to` are both `Account`; check which one this argument is". That is the case the label protects, and the case where the agent must look.
  - Keep one diagnostic per argument, each with its edit, so `una fix` and the agent fix the whole call in one pass.

### 6.3 U3013 (114)

- **Today.** Advice only: bind the result with `const` first.
- **Proposal: an exact hoisting edit**, under conditions in the style of ADR 0096 rule 2:
  - the nested call cannot fail (a fallible one needs a handling clause, whose choice is the agent's: advice only);
  - it is not inside an operand of `and` or `or`, a branch of `if` or `when`, a lambda or a `first of`, since hoisting would run it where it did not run;
  - the statement is a plain statement, `const`, `var` or final line, not a `together` branch or a clause;
  - several such calls in one statement are hoisted in evaluation order, one `const` each;
  - the name follows ADR 0096 rule 3a (visible nowhere it would be written), derived from the operation or function name, as `now` or `read_value`.
  This repair introduces a name, so it stays a repair of an error, which `una fix` applies, and never a silent normalization (method rule 3).

### 6.4 U3007 (73)

- The first repair names the three handling forms with the actual kinds filled in: "`if error pass` (both fail with `StoreError`)", "`if error fail V(...)` with a variant of `LookupError`", or "`attempt`", in that order only when `pass` type-checks. No edit: which handling is right is a decision about failure.

## 7. Amendments drafted

All three are appended, dated 2026-12-03, with status Proposed, and depend on #2565's amendments (PR #2640): U7017 and the output-only canonical form. If the Owner does not accept #2565, they lapse.

1. `docs/adr/0017-m1-lexical-decisions.md`: from edition 0.5, header and operation clauses in any order, the canonical form ordering them (§5.1).
2. `docs/adr/0137-const-and-var.md`: from edition 0.5, `let` and `let edit` read as `const` and `var`, normalized by the canonical form (§5.2).
3. `docs/adr/0096-exact-rewrites-and-declaration-recovery.md`: from edition 0.5, the exact, non-rename shapes read as Una's form, normalized by the canonical form (§5.3).

ADR 0011, 0020 and 0125 are #2565's, and are not touched here. On acceptance, ADR 0020 needs a dated note that its canonical form includes the clause order (§5.1, already in its Context), `const` and `var` (already its amendment's decision 2 by ADR 0137 rule 9) and the Una form of the read shapes; it belongs with #2565's implementation. ADR 0121 rule 12 needs the note #2565 asks for, naming these records too.

## 8. Decisions for the Owner

Each with the recommended default; "open decisions never block" applies.

1. **The classification** (§4): 1 form only, 13 mixed, 111 guarantee. Recommended: accept as the record of #2567.
2. **Clause order, U0102** (§5.1, ADR 0017 amendment): recommended **accept**, edition 0.5 and later. Risk low.
3. **`let`, U7007** (§5.2, ADR 0137 amendment): recommended **accept**, edition 0.5 and later, as the one named exception to #2565's "lexer rules stay". Risk low.
4. **ADR 0096 shapes, U0101** (§5.3, ADR 0096 amendment): recommended **accept**, edition 0.5 and later, restricted to exact, non-rename rows. Risk medium (P4 in working copies, parser surface). Alternative: keep rule 1.
5. **U2004 stays an error** (§6.2): recommended **keep**, with the sharper repair text. Alternative: read positional arguments and label them on output, which this audit classifies as unsafe (a swap of two same-typed arguments becomes silent).
6. **U3013 stays an error** (§6.3): recommended **keep**, with the exact hoisting edit.
7. **Not proposed** (§5.5): byte order mark, `1__0`, repeated `derived from`, `ita.una` order. Recommended: no change now; revisit with #2566's data.
8. **Order of work** after acceptance: #2565 first (U7017), then §5.2 (smallest), §5.1, §5.3; the repair cards of §6 independently. Each measured by #2566, counting U7017 by source.
