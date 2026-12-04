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

## Amendment (2026-12-04, Proposed): a comment does not exempt a constructor from declaration order

- Status: Proposed, for the Owner's acceptance (una#2658). The accepted text of this record above this amendment, and its amendments of 2026-10-23 and 2026-10-25, are unchanged; once this amendment is accepted, where they differ, it governs.
- Issue: #2658. Related: #2645 and PR #2646 (a constructor's arguments are evaluated in declaration order), ADR 0081 rule 1, ADR 0011, ADR 0121, ADR 0125 and its amendment of 2026-10-25, ADR 0140, `ops/coordination/releases/R0.5.5-OWNER-DECISIONS.md` items 5 and 6.

### Why

The Owner decided on 2026-12-04: "`Point(x, y)` is correct; if the user calls `Point(y, x)` it must be an error." Canonical form stays required on input, and U7001 stays an error in every edition, argument order included.

Rule 6 orders a constructor's arguments by the declaration of its fields, with exemptions under which an out-of-order constructor is canonical and accepted. Measured with `una 0.5.4` in edition 0.5:

- **A comment in the logical line.** "Arguments are not reordered on a line with a comment inside", so this is canonical and passes `una check`:

  ```una
  const p = Point(y: 2, -- a comment
    x: 1)
  ```

  So is a comment on its own line between two arguments, or any comment elsewhere in the same logical line.
- **A kind declared outside the package.** Rule 6 covers the kinds a file declares or imports from a module of its own package. A kind of the prelude, of a standard module or of a dependency is never ordered: `Header(value: "v", name: "n")` is canonical in every edition, and so are `Reply`, `Response`, `Request` and `Param` with their arguments in any order.

ADR 0081 rule 1 rests on the premise that "every program that runs writes a constructor's arguments in field declaration order". The exemptions make that premise false. PR #2646 (#2645) made evaluation follow declaration order in every case, so an exempt program means what its declaration says; but its text still shows another order, which is what the Owner's decision forbids, and two agents can still write the same constructor in two canonical spellings, against ADR 0011.

Found on the way: the comment exemption checks only a comment *inside* the logical line. In editions 0.4 and 0.5 a comment at the *end* of a logical line also keeps its source line breaks (ADR 0125, amendment of 2026-10-25, item 6), and the formatter then reorders a constructor whose arguments sit on several source lines without being able to print it: with `una 0.5.4`,

```una
const p = Point(y: 2,
  x: 1) -- trailing
```

is formatted, by `una fmt` and by the U7001 edit that `una fix` applies, into `Point(` / `, y: 2` / `x: 1` / `) -- trailing`, a syntax error (U0101), with exit code 0. That defect needs its own card; item 3 below defines the output it must give.

### Decision

1. **No exemption for comments.** In editions 0.3, 0.4 and 0.5 (item 7), the arguments of a record or variant constructor whose arguments are all labeled or punned follow the order in which the kind declares the fields, whatever comments the constructor or its logical line holds. A constructor that does not is not canonical: `una check` reports U7001, and `una fmt` and the U7001 edit reorder it by items 2 and 3. The sentence "Arguments are not reordered on a line with a comment inside" of rule 6 (`spec/15 §6`) no longer applies in those editions.

2. **Which argument a comment belongs to.** Comments are line comments (`spec/01 §3`): each runs to the end of its source line. For one constructor with arguments `a1` to `an` in source order:
   - The **range** of argument `ai` is its tokens from its first through its last, and, for every argument but the last, the comma after it. The opener `(` and the closer `)` are in no range.
   - An **end-of-line comment** (code before it on its source line) belongs to the argument whose range holds the last token before it on that line. When that token is the opener, the comment belongs to the opener. When it is the closer or a token after it, the comment is outside the constructor and belongs to the logical line, as rule 9 already says.
   - A **comment line** (a comment alone on its source line) belongs to the argument whose range holds the first token after it. When that token is the closer, the comment belongs to the closer.
   - A comment of a constructor that is itself inside an argument of another constructor belongs to the innermost argument whose range holds the token that decides it. Inner constructors are ordered first, and each argument moves with everything its range holds.

   So in `Point(y: 2, -- a comment` / `x: 1)` the comment belongs to `y`; a comment line between `y: 2,` and `x: 1` belongs to `x`; and a comment after `)` stays at the end of its line. The rule reads only the tokens beside each comment, so every comment has exactly one owner, and the same source always gives the same owners.

3. **Where comments go when arguments are reordered.**
   - **One source line, no comment between the parentheses.** When the constructor's tokens from `(` to `)` sit on one source line and no comment lies between them, the arguments are reordered in place on that line, whatever comments the rest of the logical line holds. A trailing comment stays at the end of its line (rule 9).
   - **Otherwise, one argument per line.** When the arguments sit on more than one source line, or a comment lies between the parentheses, and the order changes, the constructor is printed with one argument per line, as continuation lines of a line with kept breaks (rule 2): each line one level deeper than the logical line, as rule 9 already indents them:
     - the opener ends its line, followed, after one space, by the comment that belongs to the opener, if there is one;
     - then each argument in declaration order: first the comment lines that belong to it, each on its own line; then the argument's own text, from its first to its last token, with the line breaks and comments that lie between them; then, right after its last token, the comma that separates it from the next argument, if one follows; then its other end-of-line comments (those after its last token or after its source comma): the first ends that line, after one space, and each further one takes a line of its own right after it;
     - then the comment lines that belong to the closer;
     - the closer follows the last argument on its line when that line has no comment and no comment line belongs to the closer; otherwise it starts its own line. The text of the logical line after the closer follows the closer on its line, then that line's comment.

   - **The output is canonical.** Formatting it again changes nothing: its arguments are in order, so no rewrite applies, and its comments keep its line breaks. A constructor already in declaration order keeps its source line breaks, as before.

   For example,

   ```una
   const p = Point(y: 2, -- a comment
     x: 1)
   ```

   becomes

   ```una
   const p = Point(
     x: 1,
     y: 2 -- a comment
     )
   ```

   where the comment belongs to `y`, so it ends `y`'s line and the closer starts its own; and

   ```una
   const p = Point(
     -- the ordinate
     y: 2,
     -- the abscissa
     x: 1)
   ```

   becomes

   ```una
   const p = Point(
     -- the abscissa
     x: 1,
     -- the ordinate
     y: 2)
   ```

   The defect of the Why section, `Point(y: 2,` / `x: 1) -- trailing`, becomes `Point(` / `x: 1,` / `y: 2) -- trailing`.

4. **No other exemption for a kind the checker resolves.** In the editions of item 7, rule 6 applies to every record kind and variant that the constructor's name resolves to in the file: those the file declares, those it imports from its own package, those of the prelude of its edition (such as `Header`, `Response`, `Request`, `Param` and `Reply`), of a standard module it imports, and of a dependency's module it imports. `una fmt`, `una check` and the editor take the field order from the same resolution that `una check` uses, so the three never disagree.

5. **What stays outside rule 6, because it is already an error.** The formatter leaves the arguments as written when the name does not resolve to one kind: a name declared twice or defined both as a kind and as a variant (U1002), a name imported from two modules (U1002), a module path that two files claim, or an unknown name (U1001); and when an argument is neither labeled nor punned, a label is unknown (U2009) or repeated (U2006). Each of these programs is rejected by its own diagnostic, so no program that checks keeps an out-of-order constructor. This is a fail-safe of the formatter, not an exemption of the language.

6. **The message of U7001.** Rule 10's message names the difference. When a changed region holds a constructor whose arguments are not in declaration order, the message says so and names the order: "the arguments of `Point` are not in the order of its fields: `x`, `y`". The edit is unchanged: it replaces the region with its canonical text, which `una fix` applies. Better messages are allowed in every edition (ADR 0121 rule 16).

7. **Editions.**
   - **Editions 0.4 and 0.5** are previews under ADR 0121: "Stricter is always allowed" (rule 5). Items 1 to 6 apply to them.
   - **Edition 0.3** is a preview that "only ever gets stricter" (`spec/13 §7`, ADR 0121 rule 13): a program that edition 0.2 can express keeps its result or gains errors. A new U7001 is a new error, so items 1 to 6 apply to it too. This narrows the amendment of 2026-10-25 to ADR 0125, item 8, which kept every source of editions 0.1 to 0.3 unchanged, for the out-of-order constructors items 1 and 4 now reach, and only for those.
   - **Editions 0.1 and 0.2** are stable: a later release MUST NOT change what they accept or reject, except to fix a soundness or security error (ADR 0121 rule 16, `spec/13 §7`). The exemptions are a matter of form, and evaluation already follows declaration order (#2645), so neither applies. In packages of editions 0.1 and 0.2, rule 6, `una fmt` and U7001 stay exactly as they are: a constructor on a line with a comment inside is not reordered, a kind from outside the package is not ordered, and both stay canonical. Only the message of item 6 may change there. From the release that ADR 0140 rule 1 names, `main` no longer serves editions 0.1 and 0.2, and this item has nothing left to say.
   - Each package is formatted and checked in its own edition (ADR 0122 rules 48 and 49), so a dependency of edition 0.2 keeps its form under a root of edition 0.5.
   - The changelog of the release that implements this amendment lists it under the heading of ADR 0121 rule 6 for editions 0.3, 0.4 and 0.5: what was accepted (an out-of-order constructor with a comment, or of a kind from outside the package), what it is now (U7001), and the migration (`una fmt` or `una fix`).

8. **ADR 0011 is reinforced.** In editions 0.3 to 0.5, every constructor that checks spells its arguments in one order, so two agents that write the same constructor converge on the same argument order, comments or not, which is ADR 0011's goal of identical bytes. Line breaks on a line with comments stay the author's, as rule 2 keeps them; this amendment does not change that.

### Questions for acceptance

Each question has the recommended default, which is the strict one. The decision above is written with every default.

1. **Comments (items 1 to 3).** Remove the comment exemption in editions 0.3 to 0.5, with the ownership rule of item 2 and the placement of item 3. **Recommended: accept.**
2. **Kinds from outside the package (item 4).** Order the constructors of the prelude, the standard modules and the dependencies too. Without it, `Header(value: "v", name: "n")` stays canonical, which the Owner's decision forbids for `Point`. **Recommended: accept.**
3. **Unresolved names and bad labels (item 5).** Keep the fail-safe; the program is rejected anyway. **Recommended: keep.**
4. **Editions (item 7).** 0.3, 0.4 and 0.5; 0.1 and 0.2 unchanged until ADR 0140 removes them. **Recommended: accept.**
5. **Patterns, not decided by this amendment.** The binds of a pattern are not ordered: `is Dot(y, x) -> x + y` is canonical in edition 0.5 with `Dot(x: Int, y: Int)`. A pattern evaluates nothing and binds each field by name, but two spellings of one pattern are against ADR 0011. **Recommended (strict):** a later amendment orders a pattern's binds by declaration in editions 0.3 to 0.5, with the comment rules of items 2 and 3; its own card.
6. **Import names, not decided by this amendment.** Rule 7 sorts the names of an import "unless a comment sits inside the import". The names carry no order of meaning, but the exemption gives two spellings of one import. **Recommended (strict):** the same treatment by a later amendment, a comment belonging to a name as item 2 defines it for an argument; its own card.

### Cost

Finding the owner of each comment reads the token before or after it, located by a binary search over the tokens: O(log t) per comment, O(c log t) for a file of `t` tokens and `c` comments. Sorting the `k` arguments of a constructor is O(k log k), as before. Printing one argument per line reads each token and comment once: linear in the constructor's length. The field order of a kind from outside the package is one lookup in the table that name resolution already builds, O(log m) for `m` kinds. The formatter stays linear in the file, apart from the sorts.

### Implementation plan (after acceptance; nothing is implemented by this amendment)

1. **Defect first (its own bug card).** The formatter must never print a syntax error: in editions 0.4 and 0.5, a constructor with arguments on several source lines and a comment only at the end of its logical line gives the output of item 3. Regression cases at once: the example of the Why section in `una fmt`, in the U7001 edit and in `una fix`, edition 0.4 and 0.5.
2. **Specification.** `spec/15 §6`: the rule of items 1, 4 and 5, edition-marked as `spec/15 §2` is, with the sentence on comments kept for editions 0.1 and 0.2; `§9`: the ownership and placement of items 2 and 3; `§10`: the message of item 6. `spec/04 §3` rule 4: "The formatter orders them by declaration" gains "in every case from edition 0.3 (`spec/15 §6`)". The guide's page on `una fmt` and the canonical form, with the two examples of item 3.
3. **Formatter (`crates/una-fmt`).** `rewrite.rs`: `Collector::constructor` no longer calls `line_has_comment` through `region` in editions 0.3 and later (imports keep it until question 6 is decided); a region records, per part, the comments it owns (item 2). `layout.rs`: `code_elements` prints a reordered region of a line with kept breaks by item 3 (in place, or one argument per line), instead of placing tokens by their source line; `emit_part` keeps its recursion for nested regions. The edition comes from the keyword set, as soft wrapping's does.
4. **Field orders from resolution (item 4).** `Constructors` gains the kinds of the prelude and standard modules of the file's edition, read from the same sources `una-check` embeds, and those of the dependencies' modules, from the package graph that `una check` loads. `una fmt`, `una check`, `una fix` and `una-lsp` build it the same way; when a dependency cannot be loaded, `una check` already stops with its error, and `una fmt` leaves that dependency's constructors as written.
5. **U7001 (`crates/una-fmt/src/diff.rs`, `una-diag`).** The message of item 6 when a changed region holds a reordered constructor; the `explain` text of U7001 gains the constructor case.
6. **`una fix`.** No new repair: it applies the U7001 edit. Tests that the repaired file checks and that a second `una fix` changes nothing.
7. **Changelog fragment** under the heading of ADR 0121 rule 6, for editions 0.3, 0.4 and 0.5 (item 7).

### Tests and fixtures

New conformance cases in `tests/conformance/fmt/`, each an edition 0.5 package expecting U7001 at the constructor's first line, with its canonical text pinned by `una fmt` (`gives_canonical` style), and edition 0.3 and 0.4 twins where the layout differs (soft wrapping, a trailing comment):

- `constructor_order_inline_comment`: `Point(y: 2, -- c` / `x: 1)` (the Owner's example).
- `constructor_order_comment_after_opener`: `Point( -- c` / `y: 2,` / `x: 1)`, the comment stays after `(`.
- `constructor_order_comment_line_between`: a comment line between the arguments moves with the next one.
- `constructor_order_comment_line_before_closer`: a comment line before `)` stays before it.
- `constructor_order_comment_before_comma`: `y: 2 -- c` / `, x: 1)`, the comment belongs to `y`.
- `constructor_order_comment_inside_argument`: an argument whose value spans lines with a comment inside moves whole.
- `constructor_order_trailing_one_line`: `Point(y: 2, x: 1) -- c`, reordered in place (pins today's output).
- `constructor_order_trailing_multi_line`: the defect of the Why section (editions 0.4 and 0.5).
- `constructor_order_comment_elsewhere`: a one-line constructor in a logical line whose comment is outside it, reordered in place.
- `constructor_order_nested`: an inner and an outer constructor, both out of order, each with a comment.
- `constructor_order_prelude_kind`: `Header(value: "v", name: "n")`; `constructor_order_host_kind`: `Reply(...)` in edition 0.5; `constructor_order_dependency_kind`: a kind of a dependency package.
- `constructor_order_comment_0_2`: the Owner's example in edition 0.2, expecting no diagnostic (the stable editions do not change), and its edition 0.3 twin expecting U7001.
- A `una fix` case in `crates/una-cli/tests/` per placement: the repaired file checks clean and is a fixpoint.

Existing tests the change touches:

- `crates/una-fmt/tests/format.rs`: `a_comment_inside_a_line_keeps_its_breaks_and_blocks_rewrites` ("No reordering across a comment") formats in edition 0.2 and stays as the stable-edition pin; it gains an edition 0.5 twin with the reordered output. `constructor_arguments_follow_the_declaration` ("An imported name is not reordered until M3 resolves it") gains cases for an imported kind of the package and of the prelude. `a_comment_after_a_wrapped_call_keeps_its_line_breaks` gains a constructor out of order.
- `crates/una-fmt/tests/properties.rs`: `every_file_is_formatted_idempotently_and_keeps_its_tree_and_comments` gains generated constructors out of order with comments at every placement of item 2, checking idempotence, the tree up to argument order, every comment kept with its owner, and the absence of syntax errors in the output.
- `tests/conformance/fmt/constructor_field_order.una` and `imported_constructor_order/` are unchanged.
- Every package, example, guide snippet and fixture of editions 0.3 to 0.5 that the new rule makes non-canonical: the implementation card lists them by running `una fmt --check` over the corpus with the new formatter, and fixes them with `una fmt` in the same change.
