# Canonical form on output only: draft texts and plan (#2565)

Status: draft. The texts below follow the acceptance of the amendments of 2026-12-03 to ADR 0011, ADR 0020 and ADR 0125 (Status: Proposed). None of them is in the specification, and nothing is implemented. If the Owner changes a decision, these drafts change with it.

## 1. Places that require canonical source today

| Place | What it does today | After acceptance |
| --- | --- | --- |
| `spec/15` opening paragraph and §10 | `una check` MUST report every difference as U7001 | editions 0.1 to 0.4 unchanged; edition 0.5 and later, U7017 (note) |
| `spec/13 §1` (`fixable`), §4 (table), §5 (`una fmt --check`, `una fix`) | U7001 an error; `fixable` counts U7001 edits | U7017 added; `fixable` counts U7017 edits too |
| `spec/01 §2` rule 6 | trailing whitespace is U7001, reported by `una check` | names U7017 for edition 0.5 |
| `spec/04 §3` rule 5, ADR 0081 | a constructor out of declaration order is U7001 | edition 0.5: accepted, evaluated in declaration order |
| `spec/30 §15` rule 3 (`una ita publish`) | refuses when `una check` at tier 1 reports any diagnostic, so U7001 refuses | refuses on any error, and on any non-canonical module (U7001) |
| `spec/30 §16` rule 3 (registry) | does not look at the form | refuses an archive with a non-canonical module (U7010) |
| `crates/una-check/src/types/elab.rs` `ordered_values` | evaluates arguments as written, then places them | constructor arguments bound in declaration order |
| `crates/una-fmt/src/diff.rs`, `crates/una-cli/src/lib.rs`, `recovery.rs`, `fix.rs`, `ita.rs`, `ita_registry.rs` | U7001 from the comparison | the comparison's code and severity by edition |
| `crates/una-diag/src/codes.rs`, `crates/una-explain` | U7001 | U7017 registered and explained |
| `ops/pr-check.sh` | no `una fmt --check` step; `una check` of tests and examples catches U7001 | a `una fmt --check` step over edition 0.5 and later modules, outside a list of deliberate fixtures |
| `una-by-example` `check.py`, website Learn snippets | `una check` catches U7001 | a `una fmt --check` step |
| `docs/guide/una-for-agents.md` line 38 and 80, `docs/guide/syntax-reference.md` §13 and the code table | "the canonical form is part of the language: `una check` reports any other layout" | the edition 0.5 rule |
| `vscode-una` | no format on save by default | `editor.formatOnSave` on for `[una]` by default (una-web session) |

`una fmt --check` of `ita.una`, `itaty.una` and the configuration files of ADR 0131 keeps U7001: those files are formatted, never checked by `una check`, and this change does not touch them.

## 2. Draft: `spec/15`

Opening paragraph, replacing its second sentence:

> Every source file has one canonical form (charter P4, ADR 0011). `una fmt` MUST rewrite a file into it, and `una fmt --check` MUST report every difference from it as U7001. In editions 0.1 to 0.4, `una check` MUST report every difference as U7001, an error. In edition 0.5 and later, `una check` MUST report every difference as U7017, a note, and MUST NOT fail for it; the canonical form is required where a file leaves its author: `una ita publish` refuses a module that is not in it (`spec/30 §15` rule 3), and so does the registry (`spec/30 §16` rule 3) (ADR 0020, amendment of 2026-12-03). A file of edition 0.5 or later means what its canonical form means: `una fmt` never changes what a program does (§6).

§6, a sentence added:

> (v0.5, ADR 0020 amendment of 2026-12-03.) In edition 0.5 and later, a constructor whose arguments a file writes in another order is accepted, with U7017, and its arguments are evaluated in the order its kind declares its fields, the order this rule gives them (`spec/04 §3` rule 5).

§10, rewritten:

> `una check` compares each file with its canonical form line by line and reports one diagnostic per changed region, at its first source line, with a mechanical edit that replaces the region with its canonical text. The message names the difference: trailing whitespace, a missing or extra blank line, a missing final line break, or lines that are not in canonical form. A file with `\r\n` line breaks gets one diagnostic at the first of them, without an edit, since positions count decoded text. The diagnostic is U7001, an error, in editions 0.1 to 0.4, and U7017, a note, in edition 0.5 and later. `una fmt --check` reports the same regions as U7001 in every edition.

## 3. Draft: `spec/13`

§1, the `severity` row:

> `error`, `warning` or `note`. A note never changes an exit code. v0.1 defines errors only; U7017 (edition 0.5 and later) is a note.

§1, the `fixable` paragraph, its second sentence:

> A U7001 or U7017 with an edit counts too, since `una fix`'s format step applies it.

§4, a paragraph before the table, and a row:

> (v0.5, ADR 0020 amendment of 2026-12-03.) **U7017**, in the table, is the note of `una check` at a region of a file of edition 0.5 or later that is not in canonical form, with the message and edit that U7001 has in earlier editions (`spec/15 §10`). It is a note: it never changes an exit code, and `una run`, `una test` and `una build` run a package that has only notes. U7001 stays an error, reported by `una fmt --check` in every edition, by `una check` in editions 0.1 to 0.4, and by `una ita publish`.

| Code | Domain | Meaning |
| --- | --- | --- |
| U7017 | project | (Note.) A region not in canonical form, in edition 0.5 and later; `una fmt` writes it |

§5, the `una fmt` row: unchanged ("`--check` reports U7001 without writing"). The `una check` row gains: "(v0.5) a region not in canonical form is a note, U7017 (`spec/15 §10`)".

§5, human output: each U7017 is one line, as every diagnostic, rendered as a note without a source excerpt: `note[U7017]: src/a/b.una:12: lines 12 to 13 are not in canonical form; una fmt writes them` (Owner decision D4, option (a)).

§5, `una fix`: unchanged. Its candidates exclude U7001 (and, by the same reason, U7017): its format step formats every module that parses.

The `--json` shape does not change: `una.diagnostics/1` holds U7017 objects with `"severity": "note"`; `code` is an open field and `note` is already in the closed set of `severity` (§1, ADR 0076 rule 1), so no schema version moves.

## 4. Draft: other chapters

- `spec/01 §2` rule 6: "Trailing whitespace is non-canonical (U7001, reported by `una check` in editions 0.1 to 0.4 and by `una fmt --check`; U7017, a note, of `una check` in edition 0.5 and later; fixed by `una fmt`)."
- `spec/04 §3` rule 5: "... so the two orders agree on every canonical program. A source that writes them in another order is U7001 in editions 0.1 to 0.4 (ADR 0081); in edition 0.5 and later it is accepted with the note U7017, and its arguments are still evaluated in declaration order."
- `spec/30 §15` rule 3, the first item, after "then one whose `una check` at tier 1 reports any diagnostic, an obligation not proven included": "any diagnostic but a note; then one with a module of edition 0.5 or later that is not in canonical form, with U7001 at each region, whose repair is `una fmt`".
- `spec/30 §16` rule 3: "its modules of edition 0.5 or later in canonical form", among the checks of a release's archive, U7010 otherwise.

## 5. Implementation plan, after acceptance

One card per step, R0.5 (the edition must change while it is a preview). Lane C, except step 2, which changes evaluation order in the checker's elaboration and is lane S.

1. **Code and severity** (`una-diag`, `una-explain`): register U7017 (domain `project`, severity `note`), its explain text with a failing and fixed example, the registry test, the JSON shape test.
2. **Constructor order** (`una-check` elaboration, both engines; lane S): bind a constructor's arguments in declaration order whatever the written order, in every edition (canonical programs do not change, since the two orders agree there). Conformance case with two failing arguments in both engines; native case.
3. **`una check`, `run`, `test`, `build`** (`una-fmt/src/diff.rs`, `una-cli/src/lib.rs`, `recovery.rs`): the comparison returns U7017 notes for edition 0.5 and later, U7001 errors otherwise; exit codes ignore notes; `fixable` counts U7017 edits. Conformance pairs per kind of difference (0.4 twin keeps U7001), the `\r\n` case, a file with a syntax error. `una fmt --check` cases unchanged.
4. **Publication and registry** (`una-cli/src/ita_registry.rs`, the registry's verification): `una ita publish` refuses a non-canonical module of edition 0.5 or later with U7001; the registry's acceptance refuses one with U7010. Tests in `crates/una-cli/tests/ita.rs` and the registry tests.
5. **Merge checks**: a `una fmt --check` step in `ops/pr-check.sh` over the Una modules of edition 0.5 and later under `examples/`, `tests/` and the guide snippets, with an explicit list of the fixtures that are non-canonical on purpose; the same step in `una-by-example` and in the website's Learn check.
6. **Editor**: `una lsp` shows U7017 as information (it already maps `note` to severity 3); the VS Code extension turns on format on save for Una by default (handed to the una-web session).
7. **Docs**: `spec/15`, `spec/13`, `spec/01`, `spec/04`, `spec/30` as drafted above; `docs/guide/una-for-agents.md` ("write, then `una fix` or `una fmt`; `una check` does not fail on layout in edition 0.5"), `docs/guide/syntax-reference.md` §13 and its code table, the changelog fragment, the dated notes to ADR 0081 and ADR 0121 rule 12.
8. **Before shipping**: #2566 records the baseline (the amendment's "Revisit" section); if una-lang/una-bench#56 has not run, the historical reference of `full-b.md` stands alone and the revisit says so.

Complexity: no new pass. `una check` already formats each file, O(n); publication and the registry format each module once, O(n); constructor binding is O(k) for k arguments.
