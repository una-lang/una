# Form-only rules: audit of the diagnostics of edition 0.5 (#2567)

Status: **classification record; the Owner decided on 2026-12-04 that every rule audited here stays an error.** Nothing is relaxed, no specification text and no accepted record changes. Audit written on 2026-12-03 from `main` at `b497bc7dd`; decision recorded in `ops/coordination/releases/R0.5.5-OWNER-DECISIONS.md`, item 6.

The Owner decided on 2026-12-02: **a rule that exists only for the form of the source is applied by the tool, never returned to the agent as an error.** The agent's turns go to guarantees (types, authority, information flow, failures, contracts), not to layout. U7001 was the subject of #2565 (PR #2640); the Owner later withdrew that change on 2026-12-04: the canonical form stays required on input, and **U7001 stays an error in every edition**, layout and constructor argument order included (PR #2640 closed; #2565 and #2566 closed as not planned). This document classifies every code of edition 0.5 against the rule of 2026-12-02.

The audit proposed three relaxations (clause order, `let`, and the exact shapes of ADR 0096) as Proposed amendments. **The Owner rejected all of them on 2026-12-04**, kept U2004 an error, and kept U7001 an error: the compiler stays strict, and only sharper messages and single-turn repairs that accept no new program proceed (§5, §6).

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

**Mechanisms** the card offered for a form-only rule: (a) `una fmt` on output, as #2565 proposed; (b) `una fix` applied without a turn; (c) the checker accepting the alternative spelling and normalizing it. The audit proposed (a) for three parts, from edition 0.5; the Owner rejected each (§5). The classification below still records which codes are form only, mixed or guarantee, as the card asked.

## 2. Summary

| Class | Codes | Which |
| --- | --- | --- |
| form only | 1 | U7001 (stays an error, Owner 2026-12-04) |
| mixed | 13 | U0001, U0002, U0006, U0007, U0101, U0102, U1005, U1008, U2004, U2008, U2040, U7007, U7008 |
| guarantee | 111 | every other code |
| total | 125 | `spec/13 §4` |

Of the 13 mixed codes, three have a form-only part that the audit proposed to apply by the tool. **The Owner rejected each on 2026-12-04; they stay errors:**

| Form-only part | Code | Owner decision |
| --- | --- | --- |
| Header and operation clauses out of order (not repeated) | U0102 | stays an error |
| `let` and `let edit` in edition 0.5 | U7007 | stays an error: `const` and `var` are the forms |
| The exact, non-rename shapes of ADR 0096 rule 3 | U0101 | stays an error: one syntax (charter P4) |

U2004 (mixed) stays an error too, and so does U7001, the one form-only code, constructor argument order (ADR 0020 rule 6) included (§5.4). The two non-relaxing follow-ups are cards: #2643 (U2004 repair text) and #2644 (U3013 exact repair), R0.5 / R0.5.6, Backlog.

## 3. Frequency data

From `una-bench/docs/full-b.md` (Gate 1 Suite B full run, pin v0.1.9, edition 0.1, `claude-haiku-4-5-20251001`, 48 Una runs), the most frequent codes over all Una runs:

| Code | Count | Class here | Proposal |
| --- | --- | --- | --- |
| U0101 | 603 | mixed | stays an error (Owner, 2026-12-04) |
| U2004 | 202 | mixed | stays an error; sharper repair text, #2643 (§6.2) |
| U7001 | 158 | form only | stays an error (Owner, 2026-12-04; #2565 withdrawn) |
| U3013 | 114 | guarantee | stays an error; exact repair, #2644 (§6.3) |
| U0001 | 85 | mixed | stays an error; mostly `_name`, which already has a rename edit (ADR 0096) |
| U2001 | 76 | guarantee | unchanged |
| U3007 | 73 | guarantee | stays an error; repair text idea (§6.4), no card |
| U4001 | 32 | guarantee | unchanged |

Per run, medians: 35.5 turns, 8.0 repair iterations; syntax is the first diagnostic in a median 75% of repair iterations. Runs meeting each authority or flow code: U3001 2, U3002 1, U3003 13, U3007 15, U3008 4, U3013 19, U4001 9, U4002 3, U4003 1.

The shapes inside U0101 come from the measurement that ADR 0096 cites (its Context, item 1, the `full-c` campaign): twelve shapes cover 89% of 1,733 syntax errors, led by an `if … then … else` wrapped across lines (562), `=` at the end of a function header (282), a name starting with `_` (116, U0001), a handling clause on the line of its expression (102), and a lambda body over several lines (78).

Limits: the counts are of edition 0.1 at v0.1.9, one model, one task suite. There is no count of U0102 or U7007 in that run (U7007 did not exist; U0102 is not among the listed codes). The raw transcripts are not in the `una-bench` checkout, so U0101 cannot be split further here. With #2565 and #2566 closed, the snapshot of una-lang/una-bench#56 on the newest edition is the place to measure the repairs of #2643 and #2644.

## 4. The table

Column "Decision": what happens to the code. "none" means it stays as it is; every code stays an error. Column "ADR or rule": where the rule is stated. "Not in 0.5" marks a code that a package of edition 0.5 cannot report.

### 4.1 Syntax (U0xxx)

| Code | Class | Evidence | Decision | ADR or rule |
| --- | --- | --- | --- | --- |
| U0001 | mixed | A byte order mark at the start is form only (deleting it changes nothing); control and bidirectional characters can hide code from a reviewer (Trojan Source), a lone `\r` has two readings, and `_name` needs a rename the tool chooses | none: the lexer's rules stay errors | ADR 0017 rules 2, 3; `spec/01 §1` |
| U0002 | mixed | A tab is ambiguous indentation: its width decides block structure when tabs and spaces mix; a file of tabs only would convert uniquely | none: indentation that does not parse stays an error | ADR 0011; `spec/01 §2` |
| U0003 | guarantee | Indentation is block structure (ADR 0011); which level a line meant is inference | none | ADR 0011; `spec/01 §2` |
| U0004 | guarantee | Where an unterminated literal was meant to end is unknown | none | `spec/01 §6` |
| U0005 | guarantee | Which escape was meant is unknown | none | `spec/01 §6` |
| U0006 | mixed | The meaning is the same once the inner text is bound first, but the repair introduces a binding whose name the tool would choose (method rule 3) | none | `spec/01 §6` |
| U0007 | mixed | `1__0` and `1_` have one reading (form only); `010` reads as octal 8 to a C or older JavaScript reader, and an unescaped `}` may be a missing `{` of an interpolation | none: rare, and a lexer rule | ADR 0017 rule 1 |
| U0101 | mixed | A token with no reading has no meaning (guarantee); but a shape of ADR 0096 rule 3 whose exact edit applies is read "token for token" as one Una form (rule 2(c)), which is form only, except the rows that rename | stays an error (Owner, 2026-12-04; §5.3) | ADR 0096 rules 1 to 3 |
| U0102 | mixed | Order of header and operation clauses reads nothing (`requires` are conjoined in Π, `spec/12 §3`; ids come from goal text, `spec/12 §8`): form only. A repeated `fails` or `accepts` has two error kinds or labels, and handling clauses compose in order (`if error use e` gives the value that `if none` reads): guarantee | stays an error (Owner, 2026-12-04; §5.1) | `spec/02 §3`, ADR 0017 rule 5, `spec/06 §3` |
| U0103 | guarantee | A reserved word marks an edition boundary; using it as a name needs a rename the tool would choose | none | `spec/01 §5` |

### 4.2 Names (U1xxx)

| Code | Class | Evidence | Decision | ADR or rule |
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

| Code | Class | Evidence | Decision | ADR or rule |
| --- | --- | --- | --- | --- |
| U2001 | guarantee | Type mismatch | none | `spec/03` |
| U2002 | guarantee | Unknown or ill-formed type | none | `spec/03` |
| U2003 | guarantee | Arity of a type | none | `spec/03 §2` |
| U2004 | mixed | The compiler binds a positional argument uniquely, and the edit labels it with the parameter at its position; but the label is what shows the reader, and makes the agent decide, which parameter gets a value when two have the same type: labeling by position would cement a swapped argument without a turn | stays an error (Owner, 2026-12-04); repair text #2643 (§6.2) | `spec/04 §3` |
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

| Code | Class | Evidence | Decision | ADR or rule |
| --- | --- | --- | --- | --- |
| U3001 | guarantee | Capability in scope | none | `spec/05` |
| U3002 | guarantee | Operation permitted | none | `spec/05` |
| U3003 | guarantee | Effects within `uses` | none | `spec/05` |
| U3004 | guarantee | Purity | none | `spec/05` |
| U3005 | guarantee | Capabilities are second class | none | `spec/05 §6` |
| U3006 | guarantee | Effectful lambda escaping | none | `spec/05` |
| U3007 | guarantee | Failures never propagate implicitly | none; repair text idea (§6.4) | `spec/06 §3` |
| U3008 | guarantee | Error kind of `pass` | none | `spec/06 §3` |
| U3009 | guarantee | Failure variant | none | `spec/06` |
| U3010 | guarantee | Handler matches its capability | none | `spec/05 §5` |
| U3011 | guarantee | Handler complete | none | `spec/05 §5` |
| U3012 | guarantee | Host grants | none | `spec/05` |
| U3013 | guarantee | Effects and failures happen in statement order, visible at statement level; hoisting a nested call can change what runs (under `and`, `or`, a branch, a lambda) and needs a name | none; exact repair #2644 (§6.3) | `spec/05`, `spec/06` |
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

| Code | Class | Evidence | Decision | ADR or rule |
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
| U7001 | form only | Every difference carries a mechanical edit; layout changes no meaning, and constructor argument order would not once the evaluation order of ADR 0081 is implemented (#2645) | stays an error in every edition (Owner, 2026-12-04; #2565 withdrawn; §5.4) | ADR 0011, 0020, 0125 |
| U7002 | guarantee | Manifest validity; not in 0.5 (`una.toml` holds editions 0.1 to 0.3) | none | ADR 0021 |
| U7003 | guarantee | Escape budget | none | `spec/12` |
| U7004 | guarantee | Solver lock; not in 0.5 (`ita.lock` from 0.4, U7009) | none | `spec/12 §9` |
| U7005 | guarantee | Trusted computing base declared in both places | none | `spec/07 §5` |
| U7007 | mixed | The `let` instance is form only: ADR 0137 rule 11 says its rewrite "changes no meaning" and is unique (`let edit x` to `var x`, `let x` to `const x`), and the parser already reads the binding (`una-syntax/src/parser.rs`: "the binding parses"). The code also covers any later form a release changes, which may have no mechanical rewrite (ADR 0121 rule 19) | stays an error (Owner, 2026-12-04; §5.2) | ADR 0137 rules 1, 9, 11 |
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

## 5. The form-only parts and the Owner's decision

The Owner rejected every relaxation on 2026-12-04 (`ops/coordination/releases/R0.5.5-OWNER-DECISIONS.md`, item 6): "The compiler stays strict." Each part below records what the audit found, what it proposed, and the decision with its reasons. No amendment is made; ADR 0017, ADR 0096 and ADR 0137 stay as accepted.

### 5.1 Clause order in headers and operations (U0102): stays an error

- **Rule.** `spec/02 §3`: "Clause order is canonical: all `requires`, then all `ensures`, then all `uses`, then `fails`, then `derived from`"; the parser's order also places `fails of` and `diverges` (`FUNCTION_CLAUSES` in `una-syntax/src/parser.rs`). `spec/02 §4` and ADR 0017 rule 5: operations take `requires`, `ensures`, `fails`, `accepts`. Handling clauses: `if error` before `if none` (`spec/06 §3`).
- **Audit.** The relative order of clauses of different kinds is read by no rule: `requires` clauses are hypotheses of Π (`spec/12 §3`), an obligation id hashes the goal text, not a position (`spec/12 §8`), and `uses` is a set. So the order part is form only. A repeated `fails` or `accepts`, and the order of handling clauses, which compose (`if error use e` gives the value that `if none` reads), are guarantee.
- **Proposed.** Accept any order from edition 0.5 and let the canonical form sort it.
- **Decision: stays an error** in every edition, repeats and handling clauses included. Reasons: one order of a contract on every page an agent or a person writes and reads, not only in the bytes that leave the author; a fixed order "lets people and tools find each part of a contract at a glance" (`una explain U0102`); and the strict compiler is the Owner's choice over the turns it costs.

### 5.2 `let` in edition 0.5 (U7007): stays an error

- **Rule.** ADR 0137 rule 1: in edition 0.5, `let` is U7007, with the exact rewrite (`let edit x` to `var x`, `let x` to `const x`) as first repair (rule 11), which `una fix` applies.
- **Audit.** The rewrite is unique and "changes no meaning" (rule 11), so the `let` instance is form only; the code in general covers any form a release changes, which may have no mechanical rewrite.
- **Proposed.** Read `let` as `const` or `var` from edition 0.5 and let the canonical form write the new words.
- **Decision: stays an error.** `const` and `var` are the forms of edition 0.5. Reasons: ADR 0137 changed the words because `let` means opposite things to readers of different languages (its Context); accepting it would keep the misleading word alive in every working copy and every agent's habits. The repair stays exact and `una fix` applies it.

### 5.3 The exact shapes of ADR 0096 (U0101): stay errors

- **Rule.** ADR 0096 rule 1: "The shapes stay errors"; rule 3 gives each shape an exact edit where its condition holds.
- **Audit.** An exact edit is, by rule 2(c), one reading token for token, so the non-rename shapes are form only by the card's definition. They are the largest measured share of syntax errors (ADR 0096 Context: 562 and 282 of 1,733 for the first two rows).
- **Proposed.** Read those shapes as Una's form from edition 0.5.
- **Decision: stay errors.** No foreign syntax is accepted, and charter principle P4, one syntax, is not weakened, not even in working copies. This is the reason ADR 0096 already gave in its Alternatives: "Two spellings of one construct make the canonical form a choice, and every agent and reader would meet both." The exact edits stay, and `una fix` applies them.

### 5.4 Constructor argument order (ADR 0020 rule 6)

Rule 6 is part of the canonical form, so its difference is U7001. **Decision (Owner, 2026-12-04): U7001 stays an error in every edition, constructor argument order included**; a constructor written out of declaration order, as `Point(y: 1, x: 2)`, is an error. The remaining gap: ADR 0020 rule 6 exempts a line with a comment inside from reordering, so such a constructor on that line is canonical and accepted, and the implementation then evaluates its arguments as written (`ordered_values` in `una-check/src/types/elab.rs`), not in the declaration order of `spec/04 §3` rule 5 and ADR 0081; card #2645 fixes the evaluation order, and whether the exemption itself goes (a dated ADR 0020 amendment, so that a comment does not exempt a constructor from the order) is a pending question for the Owner.

### 5.5 Form-only parts the audit did not propose

| Part | Code | Why not proposed |
| --- | --- | --- |
| A byte order mark at the start of a file | U0001 | A lexer rule; a mark is invisible, and the measurement shows none |
| `1__0`, `1_` | U0007 | A lexer rule; no occurrence measured |
| A repeated `derived from`, merged into one list | U0102 | A rewrite of the clause list, not a layout; no occurrence measured |
| A misplaced line or section of `ita.una` | U7008 | `una ita` writes the manifest in canonical order; the manifest bears authority (`trust`, `may`) |

All four stay errors, consistent with the Owner's decision.

## 6. Frequent codes: sharper messages and single-turn repairs

None of these relaxes a rule or accepts a new program. They change repair texts and edits, which `spec/13 §3` allows ("Other diagnostics MAY include repairs"), so they need no amendment. The Owner's decision lets them proceed; two are cards.

### 6.1 U0101

- The exact edits of ADR 0096 stay as they are.
- The rows with a description only (lambda body over lines, list patterns, tuples) keep it. Candidates for new description rows, from the cases `una-bench/findings/una-issues.md` lists as "generic parse errors with no hint or repair": `when` right after `=` in the short form, and `expect result is Err(X)` in a test.
- una-lang/una-bench#56 should record the message of every U0101, so new rows are ranked by data. No card is opened here.

### 6.2 U2004 (202): card #2643

- **Today.** One diagnostic per unlabeled argument, "argument 2 of max needs a label; only the first argument may go without one", with the edit `b: 10`.
- **Design.**
  - The repair's description gives the callee's parameter list, "label it `b`; `max` takes `(a: Int, b: Int)`", so the agent sees the whole binding in the turn it fixes the call. Constructors list their fields the same way.
  - When the argument's type is also the type of another parameter of the call, the description says so: "`from` and `to` are both `Account`; check which one this argument is". That is the case the label protects.
  - The message stays about the problem (ADR 0095 rule 4); the edit, its position and one diagnostic per argument are unchanged.
- U2004 stays an error; no code, severity, location or exit code changes.

### 6.3 U3013 (114): card #2644

- **Today.** Advice only: bind the result with `const` first.
- **Design: an exact edit** that binds the nested call with `const` on the line before the statement, only when:
  - the nested call cannot fail (a fallible one needs a handling clause, whose choice is the agent's: advice only);
  - it is not inside an operand of `and` or `or`, a branch of `if` or `when`, a lambda or a `first of`, since moving it would run it where it did not run;
  - the statement is a plain statement, `const`, `var` or final line, not a `together` branch or a clause;
  - several such calls in one statement are bound in evaluation order, one `const` each, or none is;
  - the name follows ADR 0096 rule 3a (visible nowhere it would be written), derived from the callee, as `now` or `read_value`.
- U3013 stays an error. The repair is a `una fix` candidate (escape cost 0, widens nothing); `una check` never applies it.

### 6.4 U3007 (73)

- An idea, no card: the first repair could name the three handling forms with the actual kinds filled in ("`if error pass` (both fail with `StoreError`)", "`if error fail V(...)` with a variant of `LookupError`", "`attempt`"). No edit: which handling is right is a decision about failure.

## 7. Records

- No amendment. ADR 0017, ADR 0096 and ADR 0137 are unchanged; the Proposed amendments of the first draft of PR #2641 were withdrawn after the Owner's decision.
- Cards: #2643 (U2004 repair text) and #2644 (U3013 exact repair), Release R0.5, Increment R0.5.6, Backlog. Neither accepts a new program.
