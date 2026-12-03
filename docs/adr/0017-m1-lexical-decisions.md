# 0017. Lexical and syntactic decisions for M1

- Status: Accepted
- Date: 2026-09-29
- Deciders: Owner

## Context

Implementing the lexer and parser of M1 (`spec/01`, `spec/02`) raised questions the specification did not answer: which code reports a malformed integer, whether ASCII control characters and invisible Unicode controls may appear in literals and comments, which code reports characters that cannot start a token, what a bare `}` in text means, how a missing interpolation `}` is reported, whether capability operation clauses have a canonical order, what an orphan doc comment is, and how to state the M1 robustness criterion, which as written ("always yields diagnostics") cannot hold because some truncated examples are valid programs.

## Decision

1. **U0007 "Malformed literal"** (domain `syntax`) is a new code. It reports:
   - an integer literal with a leading zero other than `0` itself, a doubled underscore, or a leading or trailing underscore, with the message "malformed integer literal `007`" and a mechanical edit to the canonical spelling (`007` to `7`, `1_` to `1`, `1__0` to `1_0`);
   - an unescaped `}` in a text literal outside an interpolation, with the message "unescaped `}` in text; write `\}`" and the mechanical edit.
2. **Control characters.** U+0000 to U+001F other than tab and line feed, U+007F, and the Unicode bidirectional controls U+202A to U+202E and U+2066 to U+2069 are U0001 anywhere in a file, including text literals and comments. Text that needs them writes `\u{...}` escapes. This defends reviewed code against Trojan Source attacks.
3. **Characters that cannot start a token** are U0001, one diagnostic per character. The message adds a hint for `;` (statements end at line breaks), `!` not followed by `=` (use `not`), `&` (use `and`), `'` (text literals use double quotes) and `_` starting a name (names start with a letter).
4. **A missing interpolation `}`**, as in `"hello {name"`, is a single U0004 at the outer opening quote.
5. **Capability operation clauses** have a canonical order checked by U0102: every `requires`, then every `ensures`, then at most one `fails`, then at most one `accepts`.
6. **A doc comment not followed by a declaration** is a plain comment, without error.
7. **The M1 robustness criterion** reads: for every example and every line boundary, parsing the prefix never panics and every reported position lies inside the prefix; a prefix that ends right after the first line of a multi-line declaration, or right after the `=` line of a long-form function, yields at least one diagnostic.

The design choices of the approved M1 plan (`history/v0.1/runs/M1-plan.md` §6) apply: positions and recovery per code, mechanical edits for U0002 and U0003, the explain file format, and `--tier` values 0 and 1.

### Changes to other documents

- `spec/13 §4` gains U0007.
- `spec/01 §1` gains decision 2 and the U0001 rule of decision 3; `spec/01 §3` gains decision 6; `spec/01 §6` gains decisions 1 and 4.
- `spec/02 §4` gains decision 5.
- `plan/milestones-v0.1.md` M1: acceptance covers U0001 to U0007 and uses the wording of decision 7.

## Consequences

- Agents get a precise code and a mechanical repair for malformed numbers and braces instead of a generic unexpected token.
- Reviewed source can no longer hide code behind bidirectional overrides or invisible control characters; the same text stays expressible through escapes.
- Capability declarations have one canonical form, which the M2 formatter can rely on.
- The robustness test checks a property that holds, while still catching truncations that the parser would otherwise accept silently.

## Alternatives considered

- **U0101 for malformed integers and braces:** no new code, but a generic message without a repair for a lexical mistake.
- **Allowing control characters in literals and comments, as `spec/01 §1` implied:** invisible in review, and the escapes already cover every legitimate use.
- **Leaving operation clauses unordered until M2:** would let two canonical-looking forms coexist until the formatter decides.
- **Keeping "always yields diagnostics":** unsatisfiable, because `hello.una` cut after its `module` line is a valid program.

## Amendment (2026-12-03, Proposed): from edition `0.5`, the order of header and operation clauses is canonical form, not a check

- Status: Proposed, for the Owner to accept. Nothing in it is implemented, and no specification text changes before its acceptance. Rule 5 above, and the function-header order of `spec/02 §3`, are unchanged for editions `0.1` to `0.4`.
- Issue: #2567 (audit: `docs/plan/2567-form-only-rules.md` §5.1). Depends on the amendments of ADR 0011, 0020 and 0125 of 2026-12-03 (#2565, Proposed): the canonical form enforced on output, and the note U7017. If they are not accepted, this amendment lapses.

### Why

The Owner decided on 2026-12-02 that a rule that exists only for the form of the source is applied by the tool, never returned to the agent as an error. The order of a header's or an operation's clauses is such a rule. No rule of the language reads the relative position of clauses of different kinds: `requires` clauses are hypotheses of the path context (`spec/12 §3`); each `ensures` clause is its own obligation; an obligation's id hashes the module, the declaration, the kind and the goal text, not a position (`spec/12 §8`); `uses` is a set; `una contract` already prints every header in canonical order (ADR 0029 rule 2). ADR 0020 counts the clause order among the rules of the canonical form, and its Consequences say that relaxing one "breaks no canonical program".

### Decision

1. **Edition scope.** Packages of edition `0.5` and every later edition. Editions `0.1` to `0.4` keep rule 5 and `spec/02 §3` as accepted.
2. **Any order is read.** In a function, handler or predicate header, the clauses `requires`, `ensures`, `uses`, `fails`, `fails of`, `diverges` and `derived from` may appear in any order; in a capability operation, `requires`, `ensures`, `fails` and `accepts` may. A clause out of the canonical order is not U0102.
3. **What stays U0102**, an error, in every edition: a repeated `fails`, `fails of`, `diverges`, `derived from` or `accepts`; and the order and repetition of the handling clauses `if error` and `if none` (`spec/06 §3`), which compose: the value an `if error use` recovers is the value `if none` reads, so their order is meaning, not form.
4. **The canonical form orders them.** The canonical form of edition `0.5` and later writes the clauses in the order of rule 5 and `spec/02 §3`, stably: clauses of the same kind keep their source order, so the hypotheses and obligations of the header are listed as before. A comment on its own line that leads a clause, and a comment that ends a clause's line, move with the clause, as ADR 0020 rule 7 moves the comments that lead an import.
5. **Reporting.** A header written out of order differs from its canonical form, so `una check` reports the region as U7017, a note with its mechanical edit (#2565 decision 3); `una fmt` and `una fix` write the canonical order; `una fmt --check` reports U7001; publication and the project's repositories refuse it (#2565 decision 5).
6. **Meaning.** A header means what its canonical form means; by the Why above, the order changes no diagnostic, obligation, obligation id or result.

### Costs

The parser drops one check: O(1) per clause. The canonical form sorts the c clauses of a header stably by kind, O(c log c), with c a handful. Nothing at run time.

### Security

No guarantee changes. The clauses a header holds, their number and their text are unchanged; only their order on the page moves, and every reviewed, merged or published file is canonical.

### Tests

Conformance cases in edition `0.5`, each with a twin in edition `0.4` that keeps U0102: a function header with `ensures` before `requires` and `uses` before `ensures`, and an operation with `accepts` before `fails`, each checking with exit code 0, one U7017 with its edit, and the same obligation ids as its canonical form; a leading comment that moves with its clause under `una fmt`. The existing cases `syntax/repeated_fails`, `repeated_derived_from`, `repeated_operation_accepts`, `repeated_if_error` and `handling_clause_out_of_order` gain edition `0.5` twins that still expect U0102.

### Changes to other documents on acceptance

With the implementation: `spec/02 §3` and `§4` (the edition note), `spec/15` (the clause order as a rule of the canonical form of edition `0.5` and later), `spec/13 §4` (U0102's meaning, "Clause repeated, or a handling clause out of order; from edition `0.5`, a header or operation clause out of order is a difference of canonical form"), `una explain U0102`, and a dated note to ADR 0020 with #2565's implementation.

### Alternatives considered

- **Keep U0102 for the order, with a mechanical edit that `una fix` applies.** The agent still spends a turn.
- **Read any order without a canonical order.** Two agents would write different bytes for one header, against ADR 0011's goal for the bytes that leave the author.
- **Also merge a repeated `derived from` into one list.** It is a rewrite of the clause, not a layout, and no measurement shows it; left to the revisit of #2566.
