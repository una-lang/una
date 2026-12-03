# 0011. Significant indentation with enforced canonical form

- Status: Accepted
- Date: 2026-09-28

## Context

Reviews raised the risk that generated patches break indentation. Braces are more robust to naive text edits, but indentation is more readable and removes a class of stylistic variation.

## Decision

Keep significant indentation (2 spaces, no tabs) and make canonical formatting part of the language: `una check` reports U7001 for non-canonical source, `una fmt` fixes it, and the Agent ABI returns mechanical edits for indentation errors.

## Consequences

- One canonical form, so diffs from different agents converge.
- Agents must produce correctly indented code; the formatter and precise diagnostics make repairs cheap.
- Revisit if Gate 1 data shows indentation errors dominating repair iterations.

## Alternatives considered

- **Braces and semicolons:** robust to naive edits, more tokens and more stylistic freedom.

## Amendment (2026-12-03, Proposed): from edition `0.5`, the canonical form is a property of the output

- Status: Proposed, for the Owner to accept. Nothing in it is implemented. The accepted text of this record above this amendment is unchanged; once accepted, this amendment governs where the two differ. Its rules are those of ADR 0020's amendment of the same date, which this amendment summarizes.
- Issue: #2565. Related: #2566 (revisit), #2567 (the other form-only rules).

**Why.** The Owner decided on 2026-12-02 that the canonical form becomes a property of the output, not of the input: an agent may write non-canonical source, and the toolchain produces the canonical bytes. This record's own revisit clause asks for Gate 1 data on repair iterations; in the Suite B full run (`una-bench/docs/full-b.md`, pin v0.1.9), U7001 was the third most frequent diagnostic of the Una runs (158), each with a mechanical edit that protects no guarantee.

**The change.**

1. In packages of edition `0.5` and later, the Decision's "make canonical formatting part of the language: `una check` reports U7001 for non-canonical source" reads: the canonical form is part of the language and is required of every file that leaves its author; `una fmt` writes it, `una fmt --check` reports each difference as U7001, publication and the project's merge checks refuse non-canonical source, and `una check` accepts it, reporting each difference as a note with its edit (ADR 0020, amendment of 2026-12-03, decisions 3 and 5). In editions `0.1` to `0.4`, the Decision stands as written.
2. Significant indentation is unchanged: two spaces per level and no tabs, and an indentation that does not parse is a syntax error in every edition. Only a difference that parses the same as the canonical form moves.
3. The first Consequence, "one canonical form, so diffs from different agents converge", holds for the bytes in the repository and in the registry. The second reads, from edition `0.5`: agents must produce code that parses; the formatter, applied by the agent, by `una fix`, by the editor on save or at publication, makes the layout canonical.

**Revisit.** The decision is revisited under #2566, against the baseline that ADR 0020's amendment of 2026-12-03 names, and is kept, adjusted or reverted by a further dated amendment.
