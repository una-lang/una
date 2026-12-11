# 0140. Retiring editions 0.1 and 0.2 from `main` before 1.0

- Status: Accepted by the Owner on 2026-12-01
- Date: 2026-12-01 (proposed 2026-11-29; revised 2026-11-30 after the Owner's forward-only decision, #2483)
- Deciders: the Owner, who accepted this record on 2026-12-01: question 1 answered yes, questions 2 to 4 on their recommended defaults (Questions for the Owner). The Owner decided on 2026-11-05 that editions `0.1` and `0.2` may be retired before 1.0, and on 2026-11-29 that the plan is written first, as documents only: nothing is removed before the Owner accepts this record. On 2026-11-30 the Owner decided that only `main` is long-lived, that no fix is ever backported, and that the v0.1.x and v0.3.x lines are retired (#2483); this record follows that decision.
- Resolves: issue #1585
- Related:
  - ADR 0056 rule 16 (the editions, a single file has edition `0.1`, the Gate 1 benchmark stays on edition `0.1`) and its amendment of 2026-10-13 ("Editions `0.1` and `0.2` keep their promise");
  - ADR 0121 (the terms of a preview edition): its Target, Question 3, rule 2, rule 16, rule 18 and the Glossary entry "Stable edition";
  - ADR 0139 rule 4 (at most two editions on `main`; an older edition leaves `main` only by an accepted plan, "the plan of issue #1585 does so for editions `0.1` and `0.2`"), rule 5 and rule 8;
  - the amendments of 2026-11-30 to ADR 0139 and ADR 0121 (accepted by the Owner on 2026-12-01, issue #2485, PR #2486), which record the Owner's forward-only decision (#2483): only `main` is long-lived, no release lines, no backports, `release/v0.1` frozen as the Gate 1 pin, `release/v0.3` kept as history;
  - ADR 0105 and its amendment of 2026-11-05 (`test` and `example`), issue #1584 (`example` is an ordinary name from edition `0.4`);
  - ADR 0122 and `spec/30 §8` (`una migrate`), ADR 0138 (Proposed: how a manifest with an invalid entry falls back);
  - `spec/13 §5` (`una --version`), `spec/13 §7` (the editions and `una.toml`), `spec/30` (the edition of a single file, #1175), `spec/01 §5` (the reserved words).
- Target: the editions that `main` serves. No rule of editions `0.3`, `0.4` or `0.5` changes, and no guarantee, check or trusted base changes for any program of those editions. No branch other than `main` is touched: `release/v0.1` stays frozen as the Gate 1 pin and `release/v0.3` stays as history (ADR 0139, amendment of 2026-11-30).
- Amends, on acceptance, by the dated amendments of Appendix A: ADRs 0056, 0121 and 0139. The specification, the guide, the code and the tests change with the cards of §9, not with this record.

## Context

`main` serves five editions (`Edition::ALL` in `crates/una-project/src/manifest.rs`): `0.1` and `0.2`, stable; `0.3`, `0.4` and `0.5`, previews (`Edition::is_preview`). ADR 0139 rule 4 limits `main` to two editions, the newest closed one and the current preview, and lets an older edition leave only by an accepted plan. This record is that plan for editions `0.1` and `0.2`.

The Owner's reason (issue #1585): nobody will use editions `0.1` and `0.2` after the public launch; they exist on `main` only for the examples and tests written so far. Keeping them costs every change of the checker, the lexer, the formatter and the tests a branch for two editions that no user writes, and keeps the default edition of a loose file at `0.1`, the language before the memory model, which the guide no longer teaches.

The Owner's forward-only decision of 2026-11-30 (#2483; the Proposed amendments of that date to ADRs 0139 and 0121, PR #2486) settles what happens to the users of the two editions once they leave `main`: the v0.1.x line (last release `v0.1.13`) and the v0.3.x line (last release `v0.3.17`) are retired, get no more releases and no fixes, and no branch other than `main` serves an edition. So no supported release serves editions `0.1` and `0.2` after this plan's switch, and their users move to an edition `main` serves (rule 3).

### Impact on `main` today

Counts on `origin/main` at `15d955b04`, by `git grep` only (no program was run). "Manifest" is a `una.toml` whose `edition` line names the edition; "loose file" is a `.una` file with no `una.toml` or `ita.una` in its directory or above it, which has edition `0.1` today (`spec/30`, #1175).

| Where | Edition `0.1` | Edition `0.2` | For comparison |
| --- | --- | --- | --- |
| `examples/` | 7 manifests (events, greenhouse, hello, journal, pantry, shortlinks, toolshelf), 18 source files | 1 manifest (wordfreq), 1 source file | 4 packages of edition `0.4` (`ita.una`) |
| `tests/conformance/` | 363 manifests, 439 source files | 447 manifests, 484 source files | 314 manifests of `0.3`; 546 and 218 `ita.una` of `0.4` and `0.5` |
| `tests/conformance/` loose files | 636 files (edition `0.1` by default) | | |
| `tests/demo/`, `tests/fixtures/` | 4 manifests; 19 and 22 loose files | | |
| `docs/std/` (examples of the standard library) | | 89 manifests | 6 of `0.3`; 15 and 36 `ita.una` of `0.4` and `0.5` |
| `docs/adr/evidence/` | | 6 manifests | |
| `formal/gen/` | 8 loose files | 5 manifests, 10 source files | 2 of `0.3`, 2 `ita.una` |
| `docs/reviews/` (evidence of past reviews) | 373 manifests, 435 source files; 189 loose files | 597 manifests, 673 source files | |
| `docs/guide/` | 19 files with 61 mentions of `edition = "0.1"`/`"0.2"` or `edition 0.1`/`0.2` (code blocks and text); the page `configure/package/edition.md` | | |
| `docs/spec/` | 20 files with 66 such mentions; the edition rules of `spec/13 §7`, `spec/01 §5`, `spec/17` to `spec/20` | | |
| `crates/` | `Edition::V0_1`/`V0_2` and `KeywordSet::V0_1`/`V0_2`: 121 references in 36 files (una-check 18 files, una-syntax 9, una-cli 4, una-project 3, una-fmt 2, una-itaty 1); `RESERVED_IN_0_2` in 3 files; 139 inline manifests naming `0.1` or `0.2` in 53 files (tests) | | |

Update (2026-12-01): since #2064 (PR #2487, merged as `c92b4efdc`), `examples/wordfreq` is a package of edition `0.5`, described by `ita.una` and pinned by `ita.lock`, with no `una.toml`. The `examples/` row above therefore reads, on `main` from that merge: 7 manifests of edition `0.1` (events, greenhouse, hello, journal, pantry, shortlinks, toolshelf), none of edition `0.2`, and 5 `ita.una` packages, 4 of edition `0.4` and 1 of edition `0.5`. The examples that rule 19 and card 4 of §9 move are those 7 packages, not 8. The other rows, and the decided text of this record, are unchanged.

The code that depends on the two editions, beyond the counts:

- **`una-project`:** `Edition::V0_1` is `#[default]`, the edition of a loose file and of a `una.toml` that is not TOML (`spec/13 §7`); `Edition::parse`, `name`, `listed`, `is_preview`, `test_word` and `tests_word` (`example`/`examples` in editions `0.1` and `0.2`).
- **`una-syntax`:** `KeywordSet::V0_1` and `V0_2`; `RESERVED_FOR_LATER`, whose messages name v0.2 ("reserved for v0.2 (memory model)") and are the U0103 text of edition `0.1`, and which is also the fallback table of every later edition for the words that `RESERVED_IN_0_2` does not list; `RESERVED_IN_0_2`, the rows that edition `0.2` changes and that every later edition inherits; `reserved_in`.
- **`una-check`:** the prelude is parsed in `KeywordSet::V0_1` (`PRELUDE`) and extended by `PRELUDE_0_2`; the standard modules are parsed in `KeywordSet::V0_2` (`parse_standard`). Removing those sets moves the standard library's own source to edition `0.3`'s words.
- **`una-cli`:** the edition test (`crates/una-cli/tests/editions.rs`, ADR 0121 rule 11), which checks every edition `0.2` package of the conformance suite in edition `0.3`, byte for byte except the listed differences; the `una --version` text and its test (`editions: 0.1, 0.2, 0.3, 0.4, 0.5`).
- **`una-fmt`, `una-itaty`, `una-explain`:** edition switches and the explanation texts that name `0.1` or `0.2`.
- The interpreter, the verifier, the code generator and Core IR (`una.core/1`) carry no edition of their own: they see the program the checker produced, so no consumer of `una.core/1` changes.

Outside this repository, read only:

- **una-bench (Gate 1).** `una-bench/una.lock.json` pins tag `v0.1.9`, commit `39a160ecfbf6`, solver `z3` 5.1.0. Its tasks, codebases and primer write 118 manifests of edition `0.1`, and its runs record the pin (`--require-tag v0.1.9`). `v0.1.9` is on `release/v0.1`, whose last release is `v0.1.13`; the branch is frozen as the Gate 1 pin and receives no commits (ADR 0139, amendment of 2026-11-30).
- **una-by-example:** 1 manifest of edition `0.1`, 65 of `0.2`, 4 of `0.3`; the website vendors it (`website/vendor/una-by-example`, 257 files that name `0.1` or `0.2`) and the guide (`website/vendor/una-docs`, 133).
- **website:** Learn pages about editions (`learn-pages.json`, "An edition is part of the package", "Edition 0.3, a preview"), the site map, the preview samples and their tests.
- **vscode-una:** the grammar (`syntaxes/una.tmLanguage.json`, a group commented "Memory model (edition 0.2)"), its test suite and its changelog.

## Decision

### 1. What leaves `main`

1. From the release that ships card 5 of §9 (the switch), the releases built from `main` do not serve editions `0.1` and `0.2`. `Edition::ALL` on `main` is `0.3`, `0.4`, `0.5` and the editions that open later. `una --version` lists them (`editions: 0.3, 0.4, 0.5`, `preview: 0.3, 0.4, 0.5` while all three are previews).
2. Nothing is removed before that release, and nothing before the Owner accepts this record. Until card 5 merges, editions `0.1` and `0.2` stay on `main` with their terms and their promise unchanged (ADR 0139 rule 4, last sentence).

### 2. No supported release serves editions `0.1` and `0.2` after they leave `main`

3. From the release of rule 1, **no supported release serves editions `0.1` and `0.2`**. The releases from `main` do not serve them, and the lines that did are retired (ADR 0139, amendment of 2026-11-30): `v0.1.x` (edition `0.1`, last release `v0.1.13`) and `v0.3.x` (editions `0.1` to `0.3`, last release `v0.3.17`). Those published releases, and every earlier release, stay available unchanged, but they get no more releases and no fixes, a security fix included, and they are not supported. This record changes no file, rule or gate of `release/v0.1` or `release/v0.3`; neither branch receives commits.
    - **What a user of edition `0.1` or `0.2` does:** moves each package to an edition `main` serves and upgrades to the latest release. The path is the one rule 13's diagnostic names and §7 applies to `main`'s own packages: write `edition = "0.3"` in `una.toml`, run `una fix` (it rewrites `example` declarations to `test`, ADR 0105), and make the changes the checker then asks for; edition `0.3` is cumulative over `0.2` (ADR 0056, amendment of 2026-10-13), so those diagnostics are the migration steps. To go on to edition `0.4` or `0.5`, run `una migrate` after that (rule 16). The guide's edition and migration pages describe the path (card 5).
    - A user may keep building with a retired release; that release is not changed, and it does not receive the fixes, security fixes included, that later releases from `main` carry (`SECURITY.md`, `docs/security/advisories.md`, #2483).

### 3. The stability promise

4. The promise of a stable edition is: a later release does not change what the edition accepts or rejects, nor the result of a program it accepts, except to fix a soundness or security error (`spec/13 §7`, ADR 0121 rule 16, ADR 0056's amendment of 2026-10-13). For editions `0.1` and `0.2`, from the release of rule 1, it binds **the releases that served them**, which stay published and unchanged, and no later release serves them (ADR 0121, amendment of 2026-11-30, item 2). The exception for a soundness or security error is not used for them after rule 1: no release fixes them, since every fix ships only in the next release from `main` (ADR 0139, amendment of 2026-11-30, item 1). A release of `main` that does not serve an edition does not change it: it refuses a package of that edition with the diagnostic of §6, and never checks it in silence under other rules.
5. This changes the promise only by the dated amendments of Appendix A to ADRs 0056, 0121 and 0139, read with the amendments of 2026-11-30 to ADRs 0121 and 0139. No accepted sentence of those records is edited. This record is accepted after those amendments of 2026-11-30, or together with them; its text assumes them.
6. The promise of an edition that becomes stable later (ADR 0121 rule 16) is unchanged by this record. Retiring such an edition needs its own plan under ADR 0139 rule 4, as this one is for `0.1` and `0.2`. This record decides nothing about retiring an edition after 1.0.
7. After rule 1, `main` serves no stable edition until a release declares edition `0.3` (or a later one) stable under ADR 0121 rules 14 to 16, or a plan of ADR 0139 rule 4 retires `0.3` as well. This is stated, not changed: every edition `main` would serve is a preview, under ADR 0121's terms. Since no other release is supported (rule 3), in that interval **no supported release serves a stable edition**; a user who needs the promise of a stable edition has none to take until a stabilizing record declares one, and the retired releases that served `0.1` and `0.2` offer it only in the sense of rule 4, with no fixes. Whether to retire edition `0.3` the same way is outside this record (it would be its own plan).

### 4. Gate 1

8. **The Gate 1 pin stays on `release/v0.1`, frozen.** una-bench builds its toolchain from tag `v0.1.9` (`una.lock.json`), not from `main`, and the branch and its tags are kept and receive no commits (ADR 0139, amendment of 2026-11-30, item 3), so nothing in this record changes a run, a baseline or a pre-registered result. The pin is a reproducible measurement of a fixed toolchain, not a supported release: retiring the v0.1.x line does not touch it. "The benchmark baseline, pinned to edition `0.1`, does not move" (ADR 0056 rule 16, ADR 0121 rule 18, ADR 0139 rule 8) stays true. A later move of the pin, to another published `v0.1.x` tag or to a release from `main` and a later edition, is a decision of the una-bench pre-registration and its amendments, not of this record.
9. una-bench's primer and tasks keep edition `0.1`; they describe the language of the pin, not of `main`. una-bench's documents may say, in one line, that `main` no longer serves edition `0.1`, with this record's number; that is una-bench's own card, after rule 1.

### 5. The default edition

10. **A loose file** (a file named to a command with no `una.toml` or `ita.una` in its directory or above it) has edition `0.5` on `main` from the release of rule 1, in place of `0.1`. A loose file below a manifest keeps the edition of the nearest manifest (`spec/30`, #1175), unchanged. The default is a named edition, not "the newest": it changes only by a dated amendment of this record, so a loose file does not change edition silently when edition `0.6` opens. At 1.0 it is expected to become the stable edition of 1.0 (ADR 0139 rule 5), by that amendment.
    - **Why `0.5`:** it is the edition the guide and the Learn section teach a newcomer (`const` and `var`, collections, the numeric foundation), so `una run hello.una` of a first program written from the guide works. Edition `0.3`, the oldest that `main` would serve, would make a newcomer's `const x = 1` a syntax error.
    - **Alternative, not recommended:** edition `0.3`, the closest to today's behavior for the 636 loose test files, which would then need fewer changes. Its cost is the newcomer's case above; the tests can get a manifest instead (card 3).
11. **A `una.toml` that is not a TOML document** falls back to edition `0.3` in place of `0.1` (`spec/13 §7`, #930): the oldest edition `main` serves, and the newest a `una.toml` can name (editions `0.4` and later are named in `ita.una`). The other defaults of that fallback are unchanged. If ADR 0138 is accepted, its rule 4 reads with `0.3` in place of `0.1`.
12. `Edition`'s `#[default]` follows rule 11 (a manifest's fallback), and the loose-file default of rule 10 is a separate constant, so that neither is read where the other is meant.

### 6. The diagnostic for a package that names `0.1` or `0.2`

13. In `una.toml`, `edition = "0.1"` or `edition = "0.2"` is **U7002** at the value, an error, with no new code:

    ```text
    error[U7002]: edition "0.2" is not served by this release (ADR 0140)
      --> una.toml:4:11
      = help: write `edition = "0.3"` and run `una fix`, then make the changes that follow
      = note: edition 0.2 is retired; its last release, v0.3.17, gets no fixes
    ```

    The help names one way out, the migration of rule 3. The note names the last release that served the edition (`v0.3.17` for `0.1` and `0.2`) only as a fact: it is retired and gets no fixes (rule 3), so the help does not offer it as a way out.

    The package is still checked, in edition `0.3`, as a `una.toml` naming `0.4` is still checked in edition `0.4` (`spec/13 §7`). Edition `0.3` is cumulative over `0.2` (ADR 0056, amendment of 2026-10-13), so the diagnostics that follow are the migration steps, and the command fails (exit code 1) on the U7002 whatever they are.
14. The repair is a description, not an edit that `una fix` applies alone: `una fix` does not edit `una.toml`. Once the edition line says `0.3`, `una fix` rewrites each `example` declaration to `test` (ADR 0105), as today.
15. `ita.una` cannot name `0.1` or `0.2` today (`spec/30`): no change.
16. `una migrate` keeps accepting a `una.toml` that names `0.1` or `0.2`, and moves it to `ita.una` of edition `0.4` as today (`spec/30 §8`), since it reads only the manifest. Its output gains one line: the `example` declarations of such a package are not rewritten in edition `0.4`, where `example` is an ordinary name (#1584), so the recommended path is `0.3` and `una fix` first, then `una migrate`. The guide's migration page says so.
17. The explanation of U7002 (`una explain U7002`) gains a paragraph on retired editions: the migration path of rule 3, and that the retired releases that served them stay available unchanged with no fixes.

### 7. Migration

18. **Rule: every package and loose file on `main` that is checked, run or formatted by a test, a gate or a document build moves to edition `0.3` or later before card 5 merges, or is deleted with its reason in the card's PR.** The move is the edition line, then `una fix`, then any manual change the checker asks for. A case that tests only a behavior of edition `0.1` or `0.2` that no later edition has (a v0.1 U0103 message, `old` as a name, an `example` keyword test of edition `0.1`) is deleted, and its coverage is listed: kept in a later edition, or gone with the edition.
19. **Examples** (`examples/`, 8 packages): each moves to the newest edition it can use without a rewrite of its design, `0.5` where `una migrate` and `una fix` suffice, else `0.3`. The `verification` gate's list of example packages follows.
20. **Conformance and the edition test:** the 810 manifests and the 636 loose files of `tests/conformance` move by rule 18. The loose files either move into a directory with a manifest of their target edition (`spec/30`, #1175) or keep no manifest and the default of rule 10; card 1 chooses per area by the size of the change to expected outputs. The edition test of ADR 0121 rule 11 keeps its role for the editions `main` serves: it compares each edition with the one before it, starting at `0.3` against `0.4`; its `0.2`-to-`0.3` corpus is retired with edition `0.2`, and its list of differences is kept in the history of the file.
21. **The standard library and the prelude** are parsed in edition `0.3`'s keyword set or later. Any word of their source that differs is rewritten in the same card; their meaning does not change, and the conformance suite shows it.
22. **Documents on `main`:** `docs/guide/` (the `edition` page, its examples and migration section, `una-for-agents.md`, the syntax reference), `docs/spec/` (each "edition `0.1`"/"edition `0.2`" rule is kept as the rule of edition `0.3` and later where later editions inherit it, and its edition marker is rewritten, with no change of meaning), `docs/std/` (89 example packages), `formal/gen/`, `docs/adr/evidence/` (6 packages, rewritten only if a check runs them), the README and `docs/release-gates.md` (the summary's edition line). Accepted ADRs are not edited: their text about editions `0.1` and `0.2` stays as history, read through Appendix A.
23. **`docs/reviews/`** is the evidence of past reviews: it stays as written, as history, and no check runs it. Card 1 confirms that no test or gate reads it; if one does, that card moves the reader, not the evidence.
24. **Outside this repository**, after the release of rule 1 and in the order of ADR 0139 and the release handoff: una-by-example (70 manifests) and its vendored copy, the website's Learn pages on editions and the guide's vendored copy, and vscode-una (its grammar comment, tests and changelog; a grammar group whose words are keywords only in `0.1` or `0.2` is kept if a later edition still lexes them as keywords). una-bench is not migrated (rule 9).

### 8. Code removal

25. After rule 1's release, in its own card: `Edition::V0_1` and `V0_2`; `KeywordSet::V0_1` and `V0_2`; `PRELUDE_0_2` folded into the prelude; `test_word` and `tests_word` reduced to `test`/`tests` with the edition `0.3` value; every edition switch whose branch is taken only by `0.1` or `0.2`, in una-check, una-cli, una-fmt, una-itaty, una-project, una-syntax and una-explain; the tests of those branches.
26. **The reserved-word tables:** `RESERVED_FOR_LATER` and `RESERVED_IN_0_2` are folded into one table that gives, for every word, the U0103 message that edition `0.3` gives today, byte for byte. The messages that only edition `0.1` shows ("reserved for v0.2 (memory model)" and the other v0.1 rows that edition `0.2` overrides) go. A test pins the folded table against today's `reserved_in(word, KeywordSet::V0_3)` for every word of both tables.
27. **No word is freed by this record.** `weak`, `shared`, `iso`, `region`, `parallel`, `actor`, `trait`, `impl`, `while`, `loop`, `async` and `await` keep, in editions `0.3` to `0.5`, the status and message they have today; `old` stays a keyword (it is a name only in edition `0.1`); `example` keeps its status per edition (keyword in `0.3`, ordinary name from `0.4`). Freeing a word changes a preview edition, so it is that edition's own decision under ADR 0121 rule 9 (its ledger and clash checks). The candidates are listed here for that decision: the rows of `RESERVED_IN_0_2` whose message says "reserved for a later edition" or "a later version" (`shared`, `iso`, `weak`, `parallel`, `actor`, `trait`, `impl`).
28. The removal deletes branches only: it changes no rule that edition `0.3` or later applies, which the conformance suite, unchanged by this card, shows.

### 9. The cards, in order

The coordinator creates these cards from this list, in this order, after the Owner accepts this record. Each is one pull request unless its card says otherwise. None is lane S by its nature: they remove editions and move tests, not checks; a card that changes a check that edition `0.3` or later applies is out of its scope and stops. Cards 3, 4 and 6 get the review by area at release validation (process v5).

1. **Editions 0.1/0.2 retirement: inventory and dry run.** Lists every package, loose file, test, gate and document build on `main` that names or defaults to edition `0.1` or `0.2` (the counts of the Context, file by file), runs the migration of rule 18 on a scratch copy by day, and records for each item its target edition, whether `una fix` suffices, and each change it needs, in `docs/plan/`. It confirms that nothing reads `docs/reviews/` (rule 23), chooses per area how the loose conformance files move (rule 20), and measures the check time of one loose file in edition `0.1` and in edition `0.5` (§ Costs). No file of the language changes.
2. **Accept ADR 0140: append the amendments of Appendix A.** After the amendments of 2026-11-30 to ADRs 0121 and 0139 (PR #2486) are accepted, or with them (rule 5). Appends the dated amendments of Appendix A to ADRs 0056, 0121 and 0139, marks this record Accepted, and adds its changelog fragment. Documents only; it lands before any card that moves or removes a file.
3. **Migrate the conformance suite and the edition test off editions 0.1 and 0.2.** Moves the 810 manifests and the loose files of `tests/conformance`, `tests/demo` and `tests/fixtures` by rules 18 and 20, deletes the cases that test only a retired behavior with the list of rule 18, moves the edition test to start at `0.3` against `0.4`, and keeps every expected output of every edition `0.3` to `0.5` case unchanged. Large; it may be split by area of the suite, each part its own PR.
4. **Migrate the examples, the standard library's examples and the formal generator off editions 0.1 and 0.2.** `examples/` (8 packages, rule 19, with the `verification` gate's list), `docs/std/` (89 packages), `formal/gen/` and the evidence packages a check runs (rule 22).
5. **The switch: main stops serving editions 0.1 and 0.2.** `Edition::parse` refuses `0.1` and `0.2` with the U7002 of rule 13, checked in edition `0.3`; the loose-file default of rule 10 and the fallback of rule 11; `una --version` (rule 1); `una migrate`'s line (rule 16); `una explain U7002` (rule 17); the standard library and the prelude in edition `0.3`'s words (rule 21); `spec/13 §5` and `§7`, `spec/30`, `spec/01 §5` and the guide's edition and migration pages; positive and negative tests (each retired name gives U7002 and the help; a package of `0.3` is unchanged; a loose file is checked in `0.5`; an invalid `una.toml` falls back to `0.3`). Its changelog fragment is listed under the heading of ADR 0121 rule 6. After cards 3 and 4, so that no test depends on the old default.
6. **Remove the code of editions 0.1 and 0.2.** Rules 25 to 28: the enum variants, keyword sets, folded reserved-word table with its pinning test, edition switches and their tests. Deletes branches only; the conformance suite is unchanged by it.
7. **Update the guide and the specification text for the editions main serves.** The rest of rule 22: each rule written for edition `0.1` or `0.2` that later editions inherit is restated for `0.3` and later with no change of meaning, the README and `docs/release-gates.md`. It may land with card 5 if small.
8. **Website, una-by-example and vscode-una: retire editions 0.1 and 0.2.** Rule 24, after the release that ships card 5, by the release handoff to the website session: the Learn pages on editions, una-by-example's 70 manifests and the vendored copies, and vscode-una. Separate PRs in those repositories under this card.
9. **una-bench: note that main no longer serves edition 0.1.** Rule 9: one line in una-bench's documents with this record's number, saying that the pin is a frozen tag of a retired line; the pin, the primer and the tasks do not change. Optional; the Owner may close it as not needed.

## Verification

No obligation, encoding or solver use changes. Packages of editions `0.3` to `0.5` are checked by the same rules; the conformance suite, with its edition `0.3` to `0.5` outputs unchanged, is the evidence (cards 3, 5 and 6). The standard library parsed in edition `0.3`'s words keeps its meaning, shown by the same suite.

## Information flow

No rule of labels, declassification or noninterference changes for any edition `main` serves. A package of a retired edition is refused (U7002), never checked under rules it did not name in silence.

## Security

- No guarantee, check or trusted base is weakened for a program of edition `0.3` or later; the removal deletes branches that those editions never take (rule 28). ADR 0121 rule 17 binds every card.
- The trusted base shrinks: the lexer, checker and formatter lose the code of two editions.
- A user of edition `0.1` or `0.2` on a release of `main` gets an error and the migration path (rule 13), never a program checked under other rules without notice.
- After rule 1 no release fixes editions `0.1` and `0.2`, security fixes included: every fix ships only in the next release from `main` (ADR 0139, amendment of 2026-11-30), so a user of those editions reaches a fix only by migrating and upgrading (rule 3). The advisories say that users of older releases upgrade (#2483). This is a consequence of the forward-only decision, which this record states and does not change.

## Costs

Time and space complexity: no algorithm is added. Card 6 removes per-edition branches, which are constant-time lookups. One cost changes: a loose file is checked in edition `0.5`, with its prelude and standard modules, where it was checked in edition `0.1`. Card 1 measures one representative loose file in both, by day, and states the difference in its PR.

## Diagnostics

No new code. U7002 gains the message, help and explanation of rules 13 and 17 for an edition that this release does not serve. Registered and explained in `una-diag` and `una-explain` by card 5.

## Consequences

- `main` serves editions `0.3`, `0.4` and `0.5`, all previews, until one is declared stable (rule 7); ADR 0139 rule 4's limit of two editions is still not reached, and is reached by a later plan or a stabilization.
- A newcomer's loose file is checked in the edition the guide teaches.
- No supported release serves editions `0.1` and `0.2` after rule 1; their users migrate to an edition `main` serves (rule 3). The retired releases stay available unchanged, with no fixes.
- Gate 1 and its published results do not change.
- Every edition switch for `0.1` and `0.2` leaves the code, the tests and the guide.

## Alternatives considered

- **Keep editions `0.1` and `0.2` on `main` until 1.0.** Not chosen: the Owner decided on 2026-11-05 that they may be retired; keeping them costs every change two editions that no user writes, and keeps the default of a loose file at `0.1`.
- **Retire them without a diagnostic** (an unknown edition, as `"0.9"` is today). Not chosen: a user of an older release who upgrades would see "not one of the editions" with no way out named; rule 13 names the migration.
- **Keep editions `0.1` and `0.2` served by the release lines after they leave `main`** (this record's first draft of 2026-11-29). Not possible under the Owner's decision of 2026-11-30 (#2483): the lines are retired and get no more releases.
- **Name the retired releases in the diagnostic's help as a way out.** Not chosen: they get no fixes, security fixes included, and are not supported; the note of rule 13 names the last one as a fact only.
- **Move the Gate 1 pin to `main` or to a later edition now.** Not chosen: it would change a pre-registered measurement for a reason unrelated to it; the pin is una-bench's decision (rule 8).
- **Default a loose file to "the newest edition".** Not chosen: a loose file would change edition each time one opens. A named default changes only by amendment (rule 10).
- **Free the reserved words of edition `0.2` in the same change.** Not chosen: it changes preview editions `0.3` to `0.5`, which is each edition's own decision under ADR 0121 rule 9 (rule 27).

## Questions for the Owner

Decided by the Owner on 2026-12-01. Question 1 was answered yes; questions 2 to 4 took their recommended defaults, stated to the Owner for correction. Each decision follows its question.

1. Accept the plan, after or together with the amendments of 2026-11-30 to ADRs 0121 and 0139 (rule 5, PR #2486)? **Recommended: yes.** (The Gate 1 pin is no longer a question: the forward-only decision keeps `release/v0.1` frozen as the pin, rule 8.)
    - **Decision (2026-12-01): yes.** The plan is accepted with the amendments of 2026-11-30 to ADRs 0121 and 0139 (PR #2486), accepted the same day.
2. The default edition of a loose file: `0.5` (rule 10, recommended) or `0.3` (the alternative)?
    - **Decision (2026-12-01): `0.5`**, the recommended default (rule 10).
3. A package that names `0.1` or `0.2`: U7002 and still checked in edition `0.3` (rule 13, recommended: the diagnostics that follow are the migration steps of rule 3, which is now the only way out), or U7002 and no module checked?
    - **Decision (2026-12-01): U7002, and the package is still checked in edition `0.3`**, the recommended default (rule 13).
4. Free no reserved word in this plan (rule 27)? **Recommended: yes**; the candidates go to the record of the next preview edition.
    - **Decision (2026-12-01): no reserved word is freed**, the recommended default (rule 27).

## Appendix A. Amendments to accepted records, appended on acceptance

Each amendment below is appended, with the same text, to the record it amends, dated the day of acceptance. The decided text of each record does not change. They were appended on 2026-12-01, as `## Amendment (2026-12-01, Accepted)` at the end of ADRs 0056, 0121 and 0139.

**ADR 0056, Amendment: editions `0.1` and `0.2` leave `main` (ADR 0140).** From the release that ADR 0140 rule 1 names, no supported release serves editions `0.1` and `0.2`: the releases from `main` do not, and the v0.1.x and v0.3.x lines that served them are retired, with no more releases and no fixes (ADR 0139, amendment of 2026-11-30). Their users move their packages to an edition `main` serves (ADR 0140 rule 3). In rule 16, "A single file has edition `0.1`" holds for the releases before that one, which stay published and unchanged; from it, a single file has the edition of ADR 0140 rule 10. In the amendment of 2026-10-13, "Editions `0.1` and `0.2` keep their promise" reads: the published releases that served them stay unchanged, and no later release serves them or fixes them (ADR 0140 rule 4). The Gate 1 benchmark stays on edition `0.1`, on tag `v0.1.9` of `release/v0.1`, which is frozen (ADR 0140 rule 8). Edition `0.3` stays cumulative over `0.2`: a rule this record states for edition `0.2` holds in every later edition, unless it says otherwise.

**ADR 0121, Amendment: editions `0.1` and `0.2` leave `main` (ADR 0140).** In the Target, Question 3, rule 16, rule 18 and the Glossary, "the promise of editions `0.1` and `0.2`" is the promise of a stable edition as rule 16 states it, which a later stable edition gains; for editions `0.1` and `0.2` themselves, from the release that ADR 0140 rule 1 names, it binds the releases that served them, which stay published and unchanged, and no later release serves them (this record's amendment of 2026-11-30, item 2; ADR 0140 rule 4). The Glossary's "Today `0.1` and `0.2`" reads: until the release that ADR 0140 rule 1 names; from it, no supported release serves a stable edition until a release declares one stable (ADR 0140 rule 7). In rule 2, "A single file keeps edition `0.1`" reads: a single file has the edition that ADR 0140 rule 10 names. Rule 11's edition test compares each edition `main` serves with the edition before it, from `0.3` against `0.4` (ADR 0140 rule 20). The benchmark baseline, pinned to edition `0.1`, does not move.

**ADR 0139, Amendment: the plan of issue #1585 is accepted (ADR 0140).** Rule 4's plan for editions `0.1` and `0.2` is ADR 0140. In the Target, "Editions `0.1` to `0.3` keep their names, their terms and their promise" holds on `main` until the release that ADR 0140 rule 1 names; after it, editions `0.1` and `0.2` are served by no supported release (the amendment of 2026-11-30, item 2), the releases that served them stay published and unchanged, and their users move to an edition `main` serves (ADR 0140 rule 3). Edition `0.3` keeps its name, terms and promise. Rules 5 and 8 are unchanged; the benchmark baseline stays on the frozen `release/v0.1` (the amendment of 2026-11-30, item 3).

## Amendment (2026-12-10, Accepted): the defaults after editions `0.3` and `0.4` leave `main` (ADR 0145)

- Status: Accepted by the Owner on 2026-12-10, with ADR 0145 (decision 80), and in its revised text after review (decision 83, item 2: option 3 for question A, yes for question B, and the seven stricter fixes). The accepted text of this record above this amendment, and its earlier amendments and notes, are unchanged; where they differ, this amendment governs. The text is ADR 0145's Appendix A, unchanged.
- Issue: #2935.

- From the release that ADR 0145 rule 1 names, a `una.toml` that is not a TOML document falls back to edition `0.5` in place of `0.3` (rule 11), and `Edition`'s `#[default]` follows it (rule 12).
- The loose-file default of rule 10 stays `0.5`.
- Rule 7's "or a plan of ADR 0139 rule 4 retires `0.3` as well" is that plan.
- Rule 21's keyword set for the standard library and the prelude becomes edition `0.5`'s with ADR 0145's card R10.
- `KeywordSet::V0_3`, the oldest set `main` keeps after rule 25, stays as data for `una migrate` until `una migrate` retires.
- The other rules are unchanged.
