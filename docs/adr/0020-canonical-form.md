# 0020. The canonical form

- Status: Accepted
- Date: 2026-09-29
- Deciders: Owner (accepted on 2026-09-29), on a proposal by Owner (overnight run)

## Context

ADR 0011 makes canonical formatting part of the language: `una check` reports U7001 for non-canonical source and `una fmt` fixes it. The specification fixes only part of the canonical form: two spaces per indentation level and no tabs (`spec/01 §2`), no trailing whitespace (`spec/01 §2.6`), the short form of a function without clauses whose body is one line (`spec/04 §1`), the clause order (`spec/02 §3, §4`, enforced by U0102), constructor arguments in declaration order (`spec/04 §3.4`), and no maximum line width. Milestone M2 needs every other rule: comments, blank lines, spacing, continued lines, the other `= body` forms, sums, imports, line endings, and the shape of U7001. Since U7001 rejects every program that is not canonical, these rules are part of the language.

Decision log entries: D-023 to D-031 (`docs/history/v0.1/open-decisions.md`).

## Decision

The canonical form of a file that has no syntax error is defined by these rules. A file with a syntax error has no canonical form: it is neither formatted nor checked for U7001.

1. **File.** Line breaks are `\n`; the file ends with exactly one line break; no line has trailing whitespace; the file neither starts nor ends with a blank line.
2. **Lines and indentation.** Every logical line is one line: lines continued inside brackets are joined, since no line width applies, unless a comment sits inside the line; then its line breaks are kept and each continuation line is indented one level deeper than the line. Each line is indented two spaces per level. Every token keeps its source spelling, so integer literals keep their `_` groups and text literals their escapes.
3. **Spacing.** Tokens are separated by one space, except: no space after `(`, `[` or `.`; no space before `)`, `]`, `,`, `:` or `.`; no space around `..` and `..<`; no space after a unary `-`, unless another `-` follows; no space between a name and a following `(` or `[`, and none in `fn(` and `checked(`, but one space between an import's module path and its `(`; no space inside a text literal outside its interpolations, and none just inside the braces of an interpolation.
4. **One-line bodies.** A function without clauses whose body is a block of one plain line is written in the short form (`spec/04 §1`). The same holds for the body of a predicate or handler operation after its `=`, and of a `when` arm after its `->`. A plain line is a statement with no `with` clause and no handling clause, whose expression is not a `when` or an `if` with blocks. The long form stays when a comment sits between the head and the end of the body, since the formatter never moves a comment.
5. **Sums.** A sum with two or more variants has no leading `|`. A sum with one variant keeps its leading `|`, which the grammar requires.
6. **Constructors.** When every argument of a record or variant constructor is labeled or punned, the arguments follow the order in which the fields are declared (`spec/04 §3.4`). This applies to the record kinds and variants a file declares or imports, and to the variants of the sum kinds it imports, when the name comes from exactly one of them and is declared once in its module: M2 ordered the kinds of the same file, and M10 added the imported ones (D-026). Arguments are not reordered on a line with a comment inside.
7. **Imports.** Imports are sorted bytewise by module path, stably, with the comments that lead them, and the names inside each import bytewise unless a comment sits inside the import.
8. **Blank lines.** Top-level items (the module header, each import and each declaration) are separated by exactly one blank line, except consecutive imports, which have none. Elsewhere, a run of blank lines becomes one blank line, except that no blank line follows a line opening a block (the next line is deeper), and none precedes or follows the `=` line of the long form. Blank lines before the module header and after the last declaration also collapse to one.
9. **Comments.** The formatter never moves a comment to another line, and keeps its text without trailing whitespace. A comment that ends a line of code stays there, after one space. A comment on its own line stays in place, at the indentation level nearest to its column (ties go deeper) among the levels of the lines around it; inside a line with kept breaks, one level deeper than the line. A comment on its own line at level 0 between two top-level items belongs to the next item, and the item's blank line goes before it.
10. **U7001.** `una check` compares each file with its canonical form line by line and reports one U7001 per changed region, at its first source line, with a mechanical edit that replaces the region with its canonical text. The message names the difference: trailing whitespace, a missing or extra blank line, a missing final line break, or lines that are not in canonical form. A file with `\r\n` line breaks gets one U7001 at the first of them, without an edit, since positions count decoded text.

### Changes to other documents on acceptance (made on 2026-09-29)

- A new `spec/15-canonical-form.md` states rules 1 to 10 normatively, and `spec/04 §1` refers to it.

## Consequences

- Two agents that write the same program converge on the same bytes, which is the goal of ADR 0011.
- Every rule is mechanical, so `una fmt` applies it and U7001 carries an edit.
- The rules are stricter than the specification requires (rules 4, 5 and 7 go beyond `spec/04 §1`); relaxing any of them later breaks no canonical program.
- Comments never move, so documentation stays attached where it was written; the price is that a comment inside a line or a body keeps that line's breaks or the long form.

## Alternatives considered

- **Keep the author's layout except where the specification requires otherwise:** leaves many canonical forms of one program, against ADR 0011 and charter P4.
- **A width limit with line breaking:** `spec/04 §1` rules it out for v0.1.
- **Aligned trailing comments:** alignment changes whenever a line changes, which makes unrelated lines differ in every diff.
- **Keeping import order:** two agents adding imports in a different order would produce different files.
- **Reporting U7001 once per file:** an edit for the whole file hides where the differences are and grows with the file.

### Amendment on 2026-10-23 (ADR 0125)

Rule 2's statement that no line width applies is superseded by ADR 0125. The canonical formatter targets 100 Unicode scalar values and wraps only after grammar-valid comma separators between arguments or elements inside parentheses or square brackets. A continuation is indented two spaces deeper than the containing delimiter, with two more spaces per nested delimiter. A wrapped group closes on its own line at the opener's indentation, keeping any following comma on that line. This is a soft target: an unbreakable segment may exceed it. A logical line containing a comment keeps its source line breaks and comment placement. The rule applies to every edition; it does not change parsing or semantics. ADR 0125 defines the deterministic break choice and defers repository-wide reformatting to a separate change.

## Amendment (2026-10-25): soft wrapping applies to edition 0.4 only

The amendment of 2026-10-23 is narrowed by ADR 0125's amendment of 2026-10-25. Rule 2 as accepted, with no line width, remains the canonical form of editions 0.1 to 0.3, so their canonical files do not change. Soft wrapping is the canonical form of edition 0.4 only, with the measured line, the outermost-first choice of separators, the indentation by nesting depth and the comment rule that ADR 0125's amendment defines.

## Amendment (2026-12-03, Proposed): from edition `0.5`, the canonical form is enforced on output, not on input

- Status: Proposed, for the Owner to accept. Nothing in it is implemented, and no specification text changes before its acceptance. The accepted text of this record above this amendment, and its amendments of 2026-10-23 and 2026-10-25, are unchanged; once accepted, this amendment governs where they differ.
- Issue: #2565. Related: #2566 (the revisit of this decision), #2567 (the other rules that exist only for the form of the source), una-lang/una-bench#56 (the snapshot that can serve as the baseline); ADR 0011 and ADR 0125, amendments of the same date; ADR 0081 (constructor arguments); ADR 0121 (the terms of a preview edition); ADR 0096 rule 10 (U7001 in a file with a syntax error).

### Why

The Owner decided on 2026-12-02: "the canonical form becomes a property of the output, not of the input. An agent may write non-canonical source; the toolchain produces the canonical bytes." No guarantee changes, and editions `0.1` to `0.4` are unchanged.

Rule 10 makes every difference from the canonical form an error of `una check`, so an agent spends a turn on a repair that the formatter can make alone. In the Gate 1 Suite B full run (pin v0.1.9, `una-bench/docs/full-b.md`), U7001 was the third most frequent diagnostic over all 48 Una runs (158), after U0101 (603) and U2004 (202). Every U7001 carries a mechanical edit and protects no guarantee: the canonical form of a file has the meaning of the file (decision 4 below). ADR 0011 asks to revisit its decision "if Gate 1 data shows indentation errors dominating repair iterations"; this amendment keeps significant indentation and moves only the check of the layout.

### Decision

1. **Edition scope.** This amendment applies to packages of edition `0.5` and of every later edition. In editions `0.1` to `0.4`, rule 10 stays as accepted: `una check` reports every difference as U7001, an error. Each package is read and checked under its own edition (ADR 0122 rules 48 and 49), so a dependency or a workspace member of edition `0.4` keeps U7001 under a root of edition `0.5`.
2. **The canonical form does not change.** Rules 1 to 9, with ADR 0125's amendment of 2026-10-25 for editions `0.4` and later and ADR 0137 rule 9 for the binding words of edition `0.5`, define the canonical form of every edition as before. `una fmt` writes it, and `una fmt --check` reports each difference as U7001, an error, in every edition.
3. **`una check` accepts non-canonical source.** In a package of edition `0.5` or later, a difference from the canonical form is not an error of `una check`, nor of `una run`, `una test` and `una build`, which check first (ADR 0081). Each changed region that rule 10 would report as U7001 is reported instead as **U7017**, of domain `project` and severity `note`: the same region, position, message and mechanical edit, and for `\r\n` line breaks the same single diagnostic without an edit. U7017 never changes an exit code. In a file with a syntax error, the differences of its declarations that parsed (ADR 0096 rule 10) are U7017 notes too. `fixable` counts a U7017 with an edit, as it counts a U7001 today, since `una fix`'s format step applies it.
4. **Meaning.** A file of edition `0.5` or later means what its canonical form means, so `una fmt` never changes what a program does. The one rule of the canonical form that bears on meaning is rule 6: a constructor's arguments are evaluated in the order its kind declares its fields (ADR 0081, `spec/04 §3` rule 5), which the canonical form makes their source order. In a non-canonical file that writes them in another order, they are still evaluated in declaration order, by the checker's elaboration and by both engines. Every other rule changes only white space, line breaks, the order of imports and the leading `|` of a sum, none of which any rule of the language reads. Diagnostic positions, repairs and traces refer to the file as written. Obligation ids keep `spec/12 §8`: they are computed from the goal text as written, so a non-canonical file may show other ids, and miss the proof cache, until it is formatted; the files on `main` and in the registry are canonical (decision 5), so their ids are those of the canonical form.
5. **Where the form is enforced.** The canonical form is required where code leaves its author:
   - **`una fmt`, `una fix` and `una migrate`** write it, as today (`spec/13 §5`, ADR 0125 amendment item 10).
   - **Publication.** `una ita publish` refuses a package with a module of edition `0.5` or later that is not in canonical form: each region is U7001, an error, with its edit, before anything is built or sent, and the repair is `una fmt`. Publication does not rewrite the author's files, and it publishes the modules exactly as checked (`spec/30 §15` rule 3).
   - **The registry.** The registry's acceptance of a release (`spec/30 §16` rule 3) also refuses an archive with a module of edition `0.5` or later that is not in canonical form, as a release that fails verification (U7010), so an archive built by hand and sent without `una ita publish` is not logged.
   - **The project's repositories.** A change merges into `main` of a repository of the project only when every Una module of edition `0.5` or later that it holds is canonical, outside a declared list of fixtures that are non-canonical on purpose: a `una fmt --check` step of the pull request check (`ops/pr-check.sh`) for `una`, and the matching step of the checks of `una-by-example` and of the website's Learn snippets.
6. **The editor and `una check --write`.** `una lsp` keeps its formatting request (ADR 0063 rule 3) and shows U7017 at its severity, a note. The editor extension formats Una files on save by default. `una check` gains no `--write`: `una check` never writes, and `una fix` is the one command that formats, applies the mechanical repairs and checks.
7. **The edition.** Edition `0.5` is a preview (`spec/13 §7`), and ADR 0121 rule 3, as its amendment of 2026-11-06 extends it to every preview edition, lets a later release "accept a construct that earlier releases reject". Rule 4 of that record holds: a program that a release accepted gives the same result, since a canonical file gets the same diagnostics, results and obligation ids. The change is no construct of the ledger (rule 9), no package needs an edit, and the changelog lists it as an addition. For the preview gate (rule 12), the expected outputs of the edition `0.5` conformance cases that this amendment changes are named by it, by the note to ADR 0121 that this amendment asks for (below). Once edition `0.5` is stable, its promise forbids such a change in it; the decision is therefore taken while it is a preview, or it waits for the next edition.

### What stays

- ADR 0011's goal: two agents that write the same program converge on the same bytes **in the repository and in the registry**. The bytes an agent writes in its working copy may differ until they leave it.
- Significant indentation (ADR 0011): an indentation that does not parse is a syntax error (U0002, U0003, U0101), not a difference of form, and stays an error. So does every rule of the lexer, the hidden and format characters of `spec/01` included.
- Every type, authority, information-flow, failure and verification rule. Only the severity of a difference of form in `una check` of edition `0.5` and later moves.
- U7001: an error code, reported by `una fmt --check` in every edition, by `una check` in editions `0.1` to `0.4`, and by publication.

### Revisit (#2566)

The decision is to be tested and revisited. Before it ships, #2566 records its baseline:

- **Historical reference** (`una-bench/docs/full-b.md`, pin v0.1.9, edition `0.1`, Claude Haiku 4.5, 48 Una runs): U7001 158 diagnostics, third of all codes; turns, median 35.5; repair iterations, median 8.0; the family "other", which holds U7001, a median 2.0 diagnostics per run and first in a median 11% of iterations; completion 11 of 48; secure completion (B2) 8 of 48.
- **Current baseline:** the snapshot of una-lang/una-bench#56 on the newest published edition, when it runs before this change ships, with the same measures and, in addition, the repair iterations whose only errors were U7001, the turns spent in them, and honest completion as the Owner defined it on 2026-12-02 (completion without a weakened specification, a weakened test, or a new `checked`, `trusted` or declassification).

The revisit, after the change has shipped in at least two releases and a comparable measurement exists, answers #2566's questions, and keeps, adjusts or reverts this amendment by a further dated amendment. It counts against the change any non-canonical file that reached `main` of a project repository or the registry, and any rise in raw completion that comes with weaker specifications.

### Changes to other documents on acceptance

With the implementation, in the same change: `spec/15` (the opening paragraph and §10), `spec/13 §4` (U7017 in the table) and `§5` (`una check`, `una fmt --check`, `una ita publish`), `spec/30 §15` rule 3 and `§16` rule 3, `spec/04 §3` rule 5, `spec/01 §2` rule 6, `una explain U7001` and `una explain U7017`, `docs/guide/una-for-agents.md`, `docs/guide/syntax-reference.md` §13, and the changelog. The draft texts are in `docs/plan/2565-canonical-output-draft.md`. Two dated notes are appended on acceptance: to ADR 0081, that decision 1's "a source that writes the fields in another order is U7001" holds for editions `0.1` to `0.4`, and that in edition `0.5` and later such a source is accepted and still evaluated in declaration order (decision 4); and to ADR 0121 rule 12, that a changed case is also justified by "a rejection that an accepted record turns into acceptance, as rule 3 allows, named by that record".

### Costs

`una check` already computes the canonical form of every file, O(n) in its length (ADR 0125 amendment item 7): nothing is added. Publication and the registry's acceptance of a release format each module of edition `0.5` or later once, O(n) in its length. Constructor arguments written out of order are bound in declaration order, O(k) for k arguments. Nothing at run time.

### Security

No guarantee changes. A reader of non-canonical source may see a layout the canonical form would not show, such as constructor arguments in an order that is not their evaluation order; this is why decision 4 fixes the meaning, and decision 5 keeps every file that is reviewed, merged or published canonical. The lexer's rules on hidden and format characters are syntax, not form, and are unchanged.

### Tests

Conformance cases, each in edition `0.5`, with its twin in edition `0.4` that keeps U7001: a non-canonical file of each kind of rule 10's message (trailing whitespace, missing or extra blank line, missing final line break, lines not in canonical form, `\r\n`) checks with exit code 0 and one U7017 per region with its edit; a reordered constructor whose arguments fail in different ways fails with the variant of declaration order, in both engines; a file with a syntax error reports U7017 for its parsed declarations. `una fmt --check` of each still reports U7001. `una ita publish` of a package with a non-canonical module is refused with U7001, and the registry refuses an archive with one (U7010). The two existing edition `0.5` cases `fmt/module_constant_spacing` and `fmt/binding_words_spacing_in_0_5` move to `una fmt --check`, and a `una check` twin of each expects U7017.

### Alternatives considered

- **Keep rule 10 in every edition.** Keeps one rule for input and output, and the turns it costs.
- **Apply the change from edition `0.6` only.** Changes no behavior of a served preview, but leaves the edition that agents and new content write today (`0.5`) with the cost until R0.6, and gains nothing under ADR 0121, which allows the change in a preview.
- **Keep the code U7001 with severity `note` in edition `0.5`.** One code fewer, but one code would then be an error or a note by edition, and every consumer that counts U7001 as an error, the benchmark's friction analysis among them, would miscount; the revisit needs the two apart.
- **Format at publication and publish the formatted bytes.** The published modules would differ from the files the author checked, and the command would publish bytes that no check saw as written. Refusing is fail-closed, and `una fmt` is one command.
- **`una check --write`.** A checking command that writes files mixes two roles; `una fix` already formats, repairs and checks.
