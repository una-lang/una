# 0139. Edition numbering follows the release that closes it

- Status: Accepted
- Date: 2026-11-06
- Deciders: Una project (the numbering decided on 2026-11-05; this record accepted, first in the order of acceptance, by the project's decision of 2026-11-06)
- Resolves: issue #1620
- Related:
  - ADR 0121 (the terms of a preview edition), whose rules are written for edition `0.4` and whose rule 15 already names `v0.4.0` as the release that makes edition `0.4` stable;
  - ADR 0056 and its amendments of 2026-10-13 (cumulative editions) and of 2026-10-19 (the terms of edition `0.4`);
  - ADRs 0119 (collections) and 0120 (the numeric foundation), which target edition `0.4`, and ADR 0130 (general protocols and typestate), which targets "the first edition after `0.4` (expected `0.5`)";
  - ADRs 0126 (module constants) and 0137 (`const` and `var`), which already target edition `0.5` as issue #1620 numbers it;
  - issue #1621 (the edition split: the code, specification, tests and packages of collections and numerics move to edition `0.5`), issue #1622 (the documents that state the numbering) and issue #1585 (retiring editions `0.1` and `0.2`: the plan for what leaves `main`).
- Target: the numbering of releases, compiler versions and editions, and the plan of which edition each accepted record lands in. No rule of the language changes. Editions `0.1` to `0.3` keep their names, their terms and their promise; the benchmark baseline, pinned to the release line of edition `0.1`, does not move.
- Amends, on acceptance, by dated amendments appended to each record (Appendix A): ADR 0121; the Target lines of ADRs 0119, 0120 and 0130. The specification (`spec/13 §7`, `spec/01 §5`, `spec/28`, `spec/29`), the guide and the code change with issue #1621, and the state, plan, README and release-gate documents with issue #1622.

## Context

Three numbers name the state of Una today, and they do not agree.

- **Releases** are planned on the board as R0.4, R0.5 and so on, each split into increments (R0.4.1 to R0.4.5, R0.5.1 to R0.5.6).
- **Compiler versions** are `v0.1.x` and `v0.3.x` on the release lines `release/v0.1` and `release/v0.3`; `main` is at `0.3.16`.
- **Editions** are what a package names (`spec/13 §7`): `0.1` and `0.2` stable, `0.3` a preview, `0.4` a preview named in `ita.una`.

Edition `0.4` was opened by ADR 0116 rule 0 and holds, by the records that target it, long-running programs (ADR 0116), tasks and time (ADR 0117), collections (ADR 0119), the numeric foundation (ADR 0120), packages and Itá (ADR 0122) and HTTP servers (ADR 0123). Those records do not fit in one release: the release that the board calls R0.4 ships the first group, and collections and numerics are planned for R0.5. Meanwhile ADR 0137 replaces `let` and `let edit` with `const` and `var`, and ADR 0126 adds module constants written `const`; both must land in one edition, since `let` and `const` must never name a binding in the same edition, and that edition cannot be `0.4`, which closes without them.

Without one rule, "0.4" means a release on the board, a version line of the compiler that does not exist yet, and an edition whose contents span two releases. A reader of `STATE.md`, of a changelog or of `una --version` cannot tell which is meant.

ADR 0121 already points at the answer: its rule 15 makes edition `0.4` stable at "a minor release, `v0.4.0`". This record makes that the general rule and moves the records that do not land by `v0.4.0` to the edition of the release that does land them.

## Decision

1. **One number.** Release R0.N ships compiler version `v0.N.0`. Patch releases `v0.N.x` follow it on its release line, as today.

2. **An edition is named by the release that closes it.** Edition `0.N` is closed by release R0.N: `v0.N.0` is the minor release at which edition `0.N` stops being a preview and gains the promise of a stable edition, by the stabilizing record and the gates of ADR 0121 rules 14 to 16. Before that release, edition `0.N` is the current preview, under the terms of ADR 0121 as Appendix A extends them to every preview edition.

3. **Only releases that change syntax create an edition.** A release that changes no form of the language is a toolchain release: it closes no edition, and no edition carries its number. A construct that needs an edition waits for the next release that creates one.

4. **At most two editions on `main`.** `main` serves at most two editions: the stable one (the newest closed edition) and the current preview. An older edition leaves `main` only by a plan that the project accepts for it, with the dated amendments it needs; the plan of issue #1585 does so for editions `0.1` and `0.2`. An edition that leaves `main` stays served by the release lines that already serve it (`release/v0.1`, `release/v0.3`), which this rule does not touch. Until its plan lands, an edition stays on `main` with its terms and its promise unchanged.

5. **The last edition is the stable edition of 1.0.** The last edition closed before release 1.0 becomes the stable edition that 1.0 ships.

6. **The plan.** The accepted records land in these editions. A record moves to another edition only by a dated amendment of its Target line, as Appendix A does for ADRs 0119, 0120 and 0130.

   | Release | Compiler | Edition it closes | Contents |
   | --- | --- | --- | --- |
   | R0.4 | `v0.4.0` | `0.4` | Long-running programs (ADR 0116), tasks, `within` and `first of` (ADR 0117), HTTP servers (ADR 0123), the core of Itá (ADR 0122), and the other records that target edition `0.4` and are not moved here |
   | R0.5 | `v0.5.0` | `0.5` | Collections (ADR 0119) and the numeric foundation (ADR 0120), moved from `0.4`; module constants (ADR 0126) and `const` and `var` (ADR 0137) |
   | R0.6 | `v0.6.0` | `0.6` | Data-driven and multi-step tests (the testing-family records, issues #1590 to #1594, as each is accepted) |
   | R0.7 | `v0.7.0` | none | A toolchain release |
   | R0.8 | `v0.8.0` | `0.8` | General protocols and typestate (ADR 0130), moved from "the first edition after `0.4`"; the laws record of issue #1623 is planned for R0.8, and states its own edition |
   | R0.9 | `v0.9.0` | none | A toolchain release |
   | 1.0 | `v1.0.0` | | The last closed edition becomes the stable edition (rule 5) |

   Editions `0.1`, `0.2` and `0.3` already carry the number of the release that introduced them; edition `0.3` becomes stable no later than edition `0.4` (ADR 0121 rule 14). `F64` (ADR 0114) stays in edition `0.3`, and its rules stay in `spec/29` (ADR 0121 rule 20); only the constructs of ADR 0120 move.

7. **Migration of a preview that loses a construct.** A construct that a release accepted in edition `0.4` and that this plan moves to edition `0.5` is, in edition `0.4`, a removed form under ADR 0121 rule 5: it is U7007, "This form of edition `0.4` changed in release `<version>`: it moved to edition `0.5`", with a repair that raises the package's edition in `ita.una` to `0.5`. That repair is a description, not an edit that `una fix` applies alone, since edition `0.5` also has the changes of ADR 0137, whose own repairs `una fix` then applies. The release that makes the move lists each moved construct under the changelog heading of ADR 0121 rule 6. A construct that no release has accepted in edition `0.4` moves with no diagnostic. Issue #1621 implements this rule.

8. **What does not change.** No rule of the language, no guarantee and no check changes: the move of a construct between two preview editions changes only which `edition` line admits it. ADR 0121 rule 17 binds the move as it binds every release: noninterference, authority checking and memory safety are not weakened for any program, and no trusted base or `out_of_model` entry is added. The benchmark baseline does not move.

## Costs

Time and space complexity: not applicable. This record numbers releases and editions and plans which edition each record lands in; it adds no algorithm and no run-time or check-time work. The edition gating that issue #1621 moves is a lookup in the compiler's existing keyword and ledger tables, whose costs do not change.

## Security

None of the properties of ADR 0121 rule 17 changes. Moving collections and numerics from edition `0.4` to edition `0.5` removes constructs from a preview edition, which ADR 0121 rule 3 allows; a package of edition `0.4` that used one gets U7007, never a silent change of meaning (ADR 0121 rule 4). The trust that ADR 0120 adds for every package (its numeric kernels, ADR 0121 rule 2 (b)) is unchanged by its new target and keeps its review.

## Consequences

- R0.N, `v0.N.0` and edition `0.N` mean one thing in the board, the changelog, `una --version` and the documents (issue #1622).
- Edition `0.4` can close at R0.4 with the records that are ready, and `const` and `var` land with module constants in one edition, `0.5`, so `let` and `const` never coexist.
- Editions `0.7` and `0.9` never exist; a reader sees a gap in the edition numbers where a toolchain release stands.
- Packages of edition `0.4` that use collections or numerics, in the repository's conformance cases, examples and packages, move to edition `0.5` with issue #1621.
- The website reads the preview editions from `spec/13 §7` (ADR 0121, Context); its markers follow when issue #1621 changes that section.
- The rule of two editions on `main` is reached edition by edition, each by its own accepted plan; until then `main` serves more.

## Alternatives considered

- **Keep edition `0.4` as the home of every record that targets it, and number it apart from the releases.** Edition `0.4` would then close at R0.5, `v0.4.0` would not close edition `0.4`, against ADR 0121 rule 15, and module constants would land in `0.4` beside `let`, against the rule that `let` and `const` never coexist.
- **Name an edition by the release that opens it.** The edition a package names would then say where its first construct appeared, not where its contents are frozen; a reader could not tell from the number which release promises it stable.
- **Create an edition for every release.** Editions `0.7` and `0.9` would be identical to the edition before them, and every package would face an edition change with nothing to migrate.

## Appendix A. Amendments to accepted records, appended on acceptance

Each amendment below is appended, with the same text, to the record it amends. The decided text of each record does not change.

**ADR 0121, Amendment of 2026-11-06: the terms apply to every preview edition (ADR 0139).**
- Rules 1 to 19 are written for edition `0.4`, with edition `0.3` as the edition before it. They apply to every preview edition `0.N`, with the edition before it in place of `0.3` (edition `0.6` for edition `0.8`, since there is no edition `0.7`), and with `v0.N.0` in place of `v0.4.0` in rule 15: edition `0.N` becomes stable at release R0.N, compiler version `v0.N.0` (ADR 0139 rules 1 and 2). The heading of rule 6 names the edition it concerns. Rule 13 (edition `0.3`) and rule 14 (edition `0.3` becomes stable no later than edition `0.4`) are unchanged.
- **Glossary.** A release R0.N is the release whose compiler version is `v0.N.0`; its patch releases are `v0.N.x`. An edition is named by the release that closes it, and only a release that changes syntax creates one (ADR 0139 rules 2 and 3).
- **Rule 20.** In the table of chapters, the Edition column of `spec/28` (ADR 0119) reads `0.5`, and that of `spec/29` (ADR 0120) reads "`0.3` (`F64`); `0.5` (the rest)".
- **Records that move.** A construct that a release accepted in edition `0.4` and that ADR 0139 moves to edition `0.5` is a removed form under rule 5, U7007 with the repair of ADR 0139 rule 7.

**ADR 0119, Amendment of 2026-11-06: the target is edition `0.5` (ADR 0139).** The Target line reads: edition `0.5`, under the terms of ADR 0121 as its amendment of 2026-11-06 extends them to every preview edition. Every "edition `0.4`" of this record that names the edition its constructs exist in, including the `Map.update` of its amendment to ADR 0069, reads "edition `0.5`", and each comparison with edition `0.3` (the clashes, the edition test, rule 0's "what this record can break") is made with edition `0.4`, the edition before `0.5`. In editions `0.1` to `0.4`, `import std.collections` is U1001 at the module path, except where ADR 0139 rule 7 gives U7007 in edition `0.4`. No other rule changes.

**ADR 0120, Amendment of 2026-11-06: the target is edition `0.5` (ADR 0139).** The Target line reads: edition `0.5`. Editions `0.1` to `0.4` do not change, except for the U7007 of ADR 0139 rule 7 in edition `0.4`. Every "edition `0.4`" of this record that names the edition its constructs exist in, including rule 1 and the section "Edition `0.4`", reads "edition `0.5`", and each comparison with edition `0.3` is made with edition `0.4`. `F64` and the rules of ADR 0114 stay in edition `0.3`. No other rule changes.

**ADR 0130, Amendment of 2026-11-06: the target is edition `0.8` (ADR 0139).** The Target line reads: edition `0.8`, closed by release R0.8, as a preview under the terms of ADR 0121 as its amendment of 2026-11-06 extends them. Editions `0.1` to `0.6` do not change. No other rule changes.

## Amendment (2026-11-10): release R0.4 ships edition `0.4` as a preview

- Status: Accepted (2026-11-13), by the project's decision of 2026-11-13 on issue #1897. The accepted text of this record above this amendment is unchanged; where the two differ, this amendment governs. It records the project's decision of 2026-11-10 on the version of release R0.4. No code changes with it: the compiler already serves edition `0.4` as a preview (`Edition::is_preview` in `crates/una-project`, the `preview:` line of `una --version`), and the documents that said `v0.4.0` makes edition `0.4` stable say "preview" with it (#1897).
- Issue: #1897.

**Why.** Rule 2 makes `v0.N.0` the release at which edition `0.N` stops being a preview, "by the stabilizing record and the gates of ADR 0121 rules 14 to 16". For edition `0.4` the two cannot both hold at `v0.4.0`. ADR 0121 rule 15 asks, among its checks, for a quiet period of at least four weeks and at least one release from the release that landed the last construct of `0.4`, and release R0.4 is the release that lands the last of them (HTTP servers, the core of Itá); no stabilizing record exists. A release numbered `v0.4.0` that promised a frozen edition `0.4` would contradict ADR 0121, and one numbered otherwise would contradict rule 1. The project decided on 2026-11-10 that release R0.4 is `v0.4.0` and that it ships edition `0.4` as a preview.

**The change.**

1. Rule 1 is unchanged for R0.4: it ships compiler version `v0.4.0`.
2. Rule 2 does not make edition `0.4` stable at `v0.4.0`. Release `v0.4.0` ships edition `0.4` as a preview, under the terms of ADR 0121 (rules 1 to 19, as its amendment of 2026-11-06 extends them): `una --version` lists it after `preview:`, and the report's `edition` section has `"preview": true` for it. The changelog heading of ADR 0121 rule 6 applies to every later release that changes it.
3. When edition `0.4` becomes stable is not decided here. A later dated amendment of this record names that release; the stabilizing record of ADR 0121 rule 15, with every check and gate it lists, quiet period included, still governs it. Until then, the sentence "That release is a minor release, `v0.4.0`" of ADR 0121 rule 15, and its reading "with `v0.N.0` in place of `v0.4.0`" in the amendment of 2026-11-06 (Appendix A), do not bind edition `0.4` to `v0.4.0`. On acceptance, a dated note with this paragraph is appended to ADR 0121.
4. ADR 0121 rule 14 is unchanged: edition `0.3` becomes stable no later than edition `0.4`. Since edition `0.4` stays a preview at `v0.4.0`, edition `0.3` may stay one too, as the compiler serves it.
5. In the table of rule 6, the R0.4 row reads: release R0.4, compiler `v0.4.0`, edition `0.4` as a preview (this amendment), with the same contents. The release that makes it stable is named by the later amendment of item 3.
6. Rules 3, 4, 5, 7 and 8, and the rows of editions `0.5` and later, are unchanged. The same tension between rule 2 and the quiet period of ADR 0121 rule 15 can arise for a later edition; the amendment of item 3 may settle it for every edition.

**What does not change.** No rule of the language, no guarantee and no check. A package of edition `0.4` is checked and run as before. The preview terms bind it: a later release may change it only as ADR 0121 rules 3 to 6 allow, and never in silence (rule 4). The benchmark baseline does not move.

**Security.** A preview promises less stability, not less safety: ADR 0121 rule 17 binds every release, preview or not, so noninterference, authority checking and memory safety are not weakened for any program, and no trusted base or `out_of_model` entry is added.

**Cost.** Not applicable: no algorithm and no run-time or check-time work.

**The documents.** `spec/13 §7`, the README, the guide page on `[package] edition` and `docs/plan/roadmap.md` say that `v0.4.0` ships edition `0.4` as a preview and cite this amendment as Proposed (#1897). Once it is accepted, they cite it as accepted; if it is refused, the project decides the version of release R0.4 again before any tag.

## Amendment (2026-11-20): each increment publishes the version it is named for

- Status: Accepted (2026-11-20), by the project's decision of 2026-11-20 on issue #2173. The accepted text of this record above this amendment, and the amendment of 2026-11-10, are unchanged; where they differ from this amendment, this amendment governs.
- Issue: #2173.

**Why.** Since 2026-11-18 the board splits each release R0.N into daily increments, and each increment is one published release (`ops/coordination/ROADMAP-INCREMENTS-2026-11-18.md`). Rule 1 numbered those releases as patches of the release before: the increments of R0.5 were planned as `v0.4.1`, `v0.4.2` and so on, and only the last one as `v0.5.0`. The board names them R0.5.1, R0.5.2 and so on. So a reader of the board, the changelog and the website saw a release planned as R0.5 published as `v0.4`, and release `v0.4.0`, published before the increments existed, holds 318 changelog entries where earlier releases hold 3 to 46. The project decided on 2026-11-20 that the number of a release is the number of its increment.

**The change.**

1. **Rule 1.** Release R0.N is published in increments R0.N.0, R0.N.1, R0.N.2 and so on, and increment R0.N.k publishes compiler version `v0.N.k`. The first increment of R0.N publishes `v0.N.0`. An increment that changes nothing in the shipped archive ships with the next one, and the next one keeps its own number; a number that no release carries is a gap, not an error.
2. **Rule 2.** `v0.N.0` no longer closes edition `0.N`. Edition `0.N` is the current preview through the increments of R0.N, under the terms of ADR 0121 as its amendment of 2026-11-06 extends them. The release that makes edition `0.N` stable is named by a later amendment, with the stabilizing record and every check and gate of ADR 0121 rule 15, quiet period included, as item 3 of the amendment of 2026-11-10 already does for edition `0.4`. Until then the readings "`v0.N.0` is the minor release at which edition `0.N` stops being a preview" (rule 2) and "with `v0.N.0` in place of `v0.4.0` in rule 15" (Appendix A) do not bind any edition to a version.
3. **Rule 6.** In the table, the Compiler column reads "`v0.N.0` to `v0.N.k`, one version per increment" for each release from R0.5 on. The contents of each release, and the edition each record lands in, are unchanged.
4. **R0.4 and R0.5.** Release R0.4 was published as `v0.4.0` before the increments existed. It stays as published: it is not split after the fact, since every version is a tag on a commit that passed the release gates (`docs/release-gates.md`) and no earlier commit of R0.4 passed them. The first published increment of R0.5, the work the board planned as R0.5.1 and R0.5.2, is `v0.5.0`, and it ships editions `0.4` and `0.5` as previews. The board renames those two increments R0.5.0, and each later increment R0.5.k becomes R0.5.(k-2), so that each label is the version it publishes. No version `v0.4.1` is published.
5. Rules 3, 4, 5, 7 and 8 are unchanged.

**What does not change.** No rule of the language, no guarantee and no check. Which edition a package names, and what each edition admits, are unchanged; so are the preview terms of ADR 0121 and the benchmark baseline.

**Security.** None of the properties of ADR 0121 rule 17 changes. Numbering a release is not a release gate: every published version still needs every gate PASS on its gated commit.

**Cost.** Not applicable: no algorithm and no run-time or check-time work.

**The documents.** The changelog section and the release notes of the work planned as `v0.4.1` are renamed `v0.5.0`. The plan of increments, the board and the website follow this amendment.

## Amendment (2026-11-30, Accepted): only `main` is long-lived; no release lines and no backports

- Status: Accepted by the Owner on 2026-12-01 (proposed 2026-11-30), as written. The accepted text of this record above this amendment, and its amendments of 2026-11-10 and 2026-11-20, are unchanged; where they differ, this amendment governs. It records the Owner's decision of 2026-11-30 on issue #2483. No code, rule of the language, guarantee or check changes with it.
- Issue: #2485 (this amendment); #2483 (the decision, applied to `SECURITY.md` and `docs/security/advisories.md`).

**Why.** The Owner decided on 2026-11-30: "Only `main` is long-lived. No fix is ever backported to an older line. The v0.3.x and v0.1.x lines are retired and get no more releases. `release/v0.1` stays frozen only as the pin of the Gate 1 evaluation, and `release/v0.3` is kept as history. Every fix ships in the next release from `main`, and the advisories tell users of older releases to upgrade." Three sentences of this record state the opposite policy: rule 1 ("Patch releases `v0.N.x` follow it on its release line, as today"), rule 4 ("An edition that leaves `main` stays served by the release lines that already serve it (`release/v0.1`, `release/v0.3`)"), and the glossary of Appendix A, appended to ADR 0121 ("its patch releases are `v0.N.x`"). Accepted text is not edited, so this amendment replaces their reading.

**The change.**

1. **Rule 1.** Every release is a tag on a commit of `main` that passed the release gates (`docs/release-gates.md`). Release R0.N is published in the increments of the amendment of 2026-11-20, `v0.N.0`, `v0.N.1` and so on, each from `main`. There are no release lines and no patch releases of an earlier version: a fix, a security fix included, ships only in the next release from `main`, and it is never backported to an earlier version or branch.
2. **Rule 4.** The sentence "An edition that leaves `main` stays served by the release lines that already serve it (`release/v0.1`, `release/v0.3`), which this rule does not touch" no longer holds. From this amendment, no branch other than `main` serves an edition. The lines v0.1.x (last release v0.1.13) and v0.3.x (last release v0.3.17) are retired: their published releases stay published and unchanged, but they get no more releases and no fixes. An edition that leaves `main` by an accepted plan is therefore served by no supported release from the release that removes it; the plan that removes it states what its users do, which is to move their packages to an edition that `main` serves and upgrade. The rest of rule 4 is unchanged: at most two editions on `main`, an older edition leaves only by an accepted plan, and until its plan lands an edition stays on `main` with its terms and its promise.
3. **The branches.** `release/v0.1` stays frozen as the pin of the Gate 1 evaluation: una-bench builds its toolchain from a tag of that line (`v0.1.9`), so the branch and its tags are kept and receive no commits. `release/v0.3` is kept as history only and receives no commits. The fixes that `release/v0.3` holds and that no release published stay unreleased (`CHANGELOG.md` and `docs/security/advisories.md` name them, #2483).
4. **Appendix A, the glossary appended to ADR 0121.** "Its patch releases are `v0.N.x`" reads: "its increments publish `v0.N.0`, `v0.N.1` and so on, each a tag on `main`; there are no patch releases of an earlier version". ADR 0121 gets the dated amendment of the same date that says so.
5. Rules 2, 3, 5, 6, 7 and 8 are unchanged, as the amendments of 2026-11-10 and 2026-11-20 read them.

**Consequences.**

- **No patch releases.** No `v0.3.18` or `v0.1.14` is published, and no later version gets a patch release beside `main`. A user on any release older than the latest is not supported.
- **Upgrade notices.** `SECURITY.md` states that only the latest release is supported and that every fix ships only in the next release from `main`. Each advisory in `docs/security/advisories.md` whose fix no release of a retired line carries says that the line is retired and that its users should upgrade to the latest release (#2483).
- **Gate 1.** The Gate 1 pin does not move: `release/v0.1` and its tags stay as they are, frozen, so every run, baseline and pre-registered result of una-bench is reproducible as before. "The benchmark baseline does not move" (rule 8) stays true. A later move of the pin is a decision of the una-bench pre-registration, not of this record.
- **Stable editions.** The promise of a stable edition (ADR 0121 rule 16, `spec/13 §7`) is kept by the releases from `main` for each edition `main` serves, with its exception for soundness and security fixes, which ship in the next release from `main`. The retired lines keep the promise in the sense that nothing changes what their published releases accept or reject; they get no more fixes.
- **ADR 0140 (Proposed, #1585, PR #2469).** Its rules 3, 4 and 7, its rule 13 and its Appendix A say that `release/v0.1` and `release/v0.3` keep serving editions `0.1` and `0.2` after they leave `main`, and that a user who needs a stable edition uses a release line. Under this amendment those lines are retired, so ADR 0140 needs a revision before its acceptance: after editions `0.1` and `0.2` leave `main`, no supported release serves them, and their users move to an edition `main` serves. Its Gate 1 recommendation (rule 8, the pin stays on `release/v0.1`) agrees with item 3. This amendment does not decide ADR 0140.

**What does not change.** No rule of the language, no guarantee and no check. Which editions `main` serves, and their terms and promise, are unchanged. The release gates bind every release as before.

**Security.** None of the properties of ADR 0121 rule 17 changes. A security fix reaches users only through the next release from `main`, so a user of an older release, of any line, gets it only by upgrading; the advisories say so. A fix is never held back for a line, and no release is published from a branch whose gates no nightly run checks.

**Cost.** Not applicable: no algorithm and no run-time or check-time work.

**The documents.** `SECURITY.md`, `docs/security/advisories.md` and the security-hunt plans (#2483, PR #2484) state the policy. `README.md`, `docs/release-gates.md` and other documents that still describe patch releases of the release lines follow it when they are next edited.

## Amendment (2026-12-01, Accepted): the plan of issue #1585 is accepted (ADR 0140)

- Status: Accepted by the Owner on 2026-12-01, with ADR 0140 (proposed 2026-11-29). The accepted text of this record above this amendment, and its earlier amendments, are unchanged; where they differ, this amendment governs. The text is ADR 0140's Appendix A, unchanged.
- Issue: #1585.

Rule 4's plan for editions `0.1` and `0.2` is ADR 0140. In the Target, "Editions `0.1` to `0.3` keep their names, their terms and their promise" holds on `main` until the release that ADR 0140 rule 1 names; after it, editions `0.1` and `0.2` are served by no supported release (the amendment of 2026-11-30, item 2), the releases that served them stay published and unchanged, and their users move to an edition `main` serves (ADR 0140 rule 3). Edition `0.3` keeps its name, terms and promise. Rules 5 and 8 are unchanged; the benchmark baseline stays on the frozen `release/v0.1` (the amendment of 2026-11-30, item 3).

## Amendment (2026-12-10, Accepted): the release that makes editions `0.3`, `0.4` and `0.5` stable; editions served by `main`

- Status: Accepted by the Owner on 2026-12-10 (decision 79), with option (ii) for rule 4, and qualified by decision 82 of the same day. Decision 83, item 2 (2026-12-10) confirms the revision of ADR 0145 that it cites, and merges it with ADRs 0144 and 0145, in that order. The accepted text of this record above this amendment, and its amendments of 2026-11-10, 2026-11-20, 2026-11-30 and 2026-12-01, are unchanged; where they differ, this amendment governs. It records Owner decisions 76, 77, 79, 82 and 83. No rule of the language, no guarantee and no check changes with it.
- Issue: #2887.

**Why.** Owner decision 76 makes editions `0.3`, `0.4` and `0.5` stable together by one stabilizing record (ADR 0121 rule 15). Decision 77 sets the release slot: the last release that changes them is v0.6.5 (2027-01-29), and the stabilizing release is v0.7.2 (2027-02-26), an increment of release R0.7, at the earliest. Item 3 of the amendment of 2026-11-10 and item 2 of the amendment of 2026-11-20 leave the naming of a stabilizing release to a later amendment, and this is that amendment. Two texts still read as a ban on this release: ADR 0121 rule 15 ("That release is a minor release, `v0.4.0`") and rule 3 of this record ("it closes no edition"). And three editions that become stable together exceed rule 4's limit of two. Decision 79 keeps that limit and retires editions `0.3` and `0.4` by a plan of their own.

**The change.**

1. **Two meanings of "closes".** In rule 2, rule 3 and the table of rule 6, an edition is *closed* in the sense of its name: edition `0.N` takes its last new construct in release R0.N, and no later release adds a construct to it. That is separate from the edition becoming *stable*, which happens only at the release that its stabilizing record names (ADR 0121 rules 14 to 16). A toolchain release (rule 3) creates no edition and adds no construct to one. It may be the release that makes an existing edition stable.
2. **Any increment may make an edition stable.** The release that makes an edition stable is the increment of `main`, `v0.N.k` for any `k`, that the edition's accepted stabilizing record names. It is not necessarily a minor release. In ADR 0121 rule 15, "That release is a minor release, `v0.4.0`" reads "That release is the increment of `main` that the record names (ADR 0139, amendment of 2026-12-10)". The note of 2026-11-13 and item 2 of the amendment of 2026-11-20 already stop binding the version.
3. **Editions `0.3`, `0.4` and `0.5`.** The release that makes them stable is v0.7.2, if every check of their stabilizing record (ADR 0144) holds on its gated commit. If a check does not hold, it is the first later increment at which every check holds, named by a dated note on ADR 0144 under its rule 13. In the table of rule 6, the R0.7 row reads: "R0.7 | `v0.7.0` to `v0.7.k` | none created; increment v0.7.2 is planned to make editions `0.3`, `0.4` and `0.5` stable (ADR 0144) | A toolchain release".
4. **Rule 4: the count stays at two; editions `0.3` and `0.4` leave by their plan.**
   - **The count.** Rule 4 is unchanged: `main` serves at most two editions, the stable one and the current preview. The stable one is the newest stable edition. From ADR 0144's release, that is edition `0.5`.
   - **Editions `0.3` and `0.4`.** They become stable with `0.5`, as ADR 0121 rule 14 requires, read with its amendment of 2026-11-06 for `0.5`: an edition is stable no later than the editions cumulative over it. They are older editions in the sense of rule 4: they stay on `main` only until their accepted retirement plan (ADR 0145) lands, and they leave only by it. Until then, `main` serves more than two editions; that is the interval that rule 4's last sentence allows, and the plan bounds it with a named release.
   - **The plan comes with the stabilization.** ADR 0145 was accepted on 2026-12-10 (decision 80), its revision after review was confirmed the same day (decision 83), and it lands before ADR 0144's release,
 so that the release notes of the stabilizing release state the retirement release (v0.9.0 at the earliest) with the stabilization. No public text promises editions `0.3` and `0.4` a stable life beyond that release.
   - **The promise is not weakened.** This item changes nothing in ADR 0121 rule 16. While a release serves editions `0.3` and `0.4`, it MUST NOT change what they accept or reject, nor the result of a program they accept, except as rule 16 allows with ADR 0144's amendment of ADR 0121 (item 4): a soundness, security or conformance fix, or a solver change under its conditions, each with lane S evidence. A retirement does not change an edition either: from the plan's switch, no release from `main` serves it, the promise binds the releases that served it, which stay published and unchanged, and a later release refuses a package of the edition with a diagnostic and never checks it under other rules in silence. That is the reading that ADR 0140 rule 4 states for editions `0.1` and `0.2`, and ADR 0140 rule 6 requires a plan of its own for any later edition, as ADR 0145 is for `0.3` and `0.4`. No edition leaves `main` by this amendment.
   - **The next stable edition.** When a later edition becomes stable, rule 4 applies the same way: the stable edition it replaces is an older edition that leaves only by an accepted plan. The record that makes the later edition stable states that plan and its release, or the Owner's dated decision to defer it. The decision on the scope of 1.0 (rule 5) does the same for the edition that 1.0 makes stable.
5. **Work for the current preview during a toolchain release.** A construct always lands in the current preview edition: the newest edition that is open and not stable. When R0.N is a toolchain release (rule 3), constructs that land during its increments land in the current preview edition. Release R0.N then creates no edition, and its changelog lists those constructs under that edition. In particular, work for edition `0.6` that merges during R0.7 lands in edition `0.6`.
6. Rules 1, 5, 7 and 8, the amendments of 2026-11-30 (no release lines, no backports) and of 2026-12-01 (ADR 0140), and ADR 0140 itself are unchanged.
7. **`docs/release-gates.md`, rule 5, is replaced whole** by: "**Version numbers** (ADR 0139 and its amendments). Release R0.N is published in increments `v0.N.0`, `v0.N.1` and so on, each a tag on `main`; there are no release lines and no patch releases of an earlier version. A release creates an edition only if it changes a form of the language; a toolchain release (R0.7, R0.9) creates none. Any increment may make an existing edition stable when an accepted stabilizing record (ADR 0121 rule 15) names it: that increment's release pull request carries the record, and every gate the record names passes on its gated commit before the tag. Increment v0.7.2 is planned to make editions `0.3`, `0.4` and `0.5` stable (ADR 0144). An edition leaves `main` only at the release that its accepted retirement plan names (ADR 0139 rule 4)."

**What does not change.** No rule of an edition, no guarantee and no check changes. Which editions `main` serves does not change with this amendment: ADR 0144 changes their status, and ADR 0145 (accepted by decision 80) removes editions `0.3` and `0.4` at its switch. The terms of ADR 0121 bind every preview, its rule 16 binds every stable edition while a release serves it, and its rule 17 binds every release. The Gate 1 pin does not move.

**Security.** None of the properties of ADR 0121 rule 17 changes. A stable edition keeps the exception for soundness and security fixes (with the conformance fixes and solver changes that ADR 0144 rule 19 adds), which ship in the next release from `main` (amendment of 2026-11-30). Until ADR 0145's switch, every such fix is checked, and hunted, in each of the three stable editions. Once ADR 0144's G6 comparison gate exists (a byte-for-byte comparison of outputs, the previous release's binary against the candidate, on one corpus), the `preview` gate in stable mode makes any other change to them fail; until then, the existing `preview` gate of ADR 0121 rule 12 applies, a diff of expected outputs that does not see every change. After the switch, no release fixes editions `0.3` and `0.4`: their users reach a fix only by moving to `0.5` and upgrading, as ADR 0140 states for `0.1` and `0.2`. ADR 0145 states that consequence and the warning window that precedes it.

**Cost.** No algorithm and no run-time or check-time work. An edition switch in the checker is an O(1) table lookup. The cost of serving editions is in tests: the conformance suite, the edition-test pairs and the hunt families grow linearly in the number of editions `main` serves. Under rule 4 that number returns to two after each retirement plan lands.

**The documents.** `docs/release-gates.md` rule 5 takes the text of item 7. `spec/13 §7`, the guide's edition page and `docs/plan/roadmap.md` cite this amendment when ADR 0144's release lands, and ADR 0145 when its switch lands. ADR 0121 gets a dated note with item 2, carried with ADR 0144.

## Amendment (2026-12-10, Accepted): the plan for editions `0.3` and `0.4` is accepted (ADR 0145)

- Status: Accepted by the Owner on 2026-12-10, with ADR 0145 (decision 80), and in its revised text after review (decision 83, item 2: option 3 for question A, yes for question B, and the seven stricter fixes). The accepted text of this record above this amendment, and its earlier amendments and notes, are unchanged; where they differ, this amendment governs. The text is ADR 0145's Appendix A, unchanged.
- Issue: #2935.

- Rule 4's plan for editions `0.3` and `0.4`, which the amendment of 2026-12-10 (item 4) requires, is ADR 0145.
- **The editions served.** From the release that ADR 0145 rule 1 names, `main` serves edition `0.5`, stable, and the current preview. Until that release, the Target's "Editions `0.1` to `0.3` keep their names, their terms and their promise", and the amendment of 2026-12-01's "Edition `0.3` keeps its name, terms and promise", hold for editions `0.3` and `0.4`. From it, they read as rule 16 of ADR 0121 reads after its amendment by ADR 0145.
- **If the retirement falls after 1.0.** When ADR 0145 rule 2 (d) places the retirement release after v1.0.0, release 1.0 serves editions `0.3` and `0.4` as older editions of rule 4, with that release named in 1.0's release notes, in U7017 and in `una --version`. The promise of 1.0 does not cover them beyond that release, and their retirement there is not a break of it (ADR 0145 question A, option 3, decision 83).
- **Two open previews.** Rule 4 counts one current preview; this amendment allows no second open preview, and edition `0.8` does not open while `0.6` is a preview (ADR 0145 rule 7a, decision 83).
- Rules 5 and 8 are unchanged.

## Amendment (2026-12-13): the version form of the nightly channel (rule 1, Owner decision 40, #2693, #2695)

- Status: records Owner decision 40 of 2026-12-05 (process v6, epic #2684), item 3, as Owner decision 49 of 2026-12-06 limits it: decision 40 chose a daily nightly channel `v0.N.k-nightly.<date>` beside a weekly stable release and kept this record's numbering; decision 49 keeps every tag and publication with the Owner. Written on 2026-12-13 for #2693, with #2695; Accepted (2026-12-14) by the Owner, decision 108. The accepted text of this record above this amendment, and its earlier amendments, are unchanged; where they differ, this amendment governs. No rule of the language, guarantee or check changes with it.
- Issue: #2693 (this amendment); #2694 (the daily train); #2695 (the nightly channel, which needs a new Owner decision).

**Why.** Rule 1, as the amendments of 2026-11-20 and 2026-11-30 read it, numbers only the stable releases: increment R0.N.k publishes `v0.N.k`, a tag on `main`. Decision 40 chose a daily nightly channel beside the weekly stable release; whether such a channel opens is now a new Owner decision (item 4), but its versions would need a form that no stable version can take and that orders correctly against the stable ones.

**The change.**

1. **The form.** A nightly build carries the version `0.N.k-nightly.YYYYMMDD`, and its tag, when one is made, is `v0.N.k-nightly.YYYYMMDD`:
   - `0.N.k` is the version of the increment in progress on `main`: the next stable version, which no tag carries yet. A nightly built after `v0.5.6` and before `v0.5.7` is `0.5.7-nightly.YYYYMMDD`.
   - `YYYYMMDD` is the date of the cut that made the candidate, in UTC, with four, two and two digits.
   - Under Semantic Versioning 2.0.0 the suffix is a pre-release, so `0.5.6` < `0.5.7-nightly.20261214` < `0.5.7-nightly.20261215` < `0.5.7`: a nightly sorts after the stable release before it and before the stable release it leads to, and the nightlies of one increment sort by date. At most one nightly carries a given version.
2. **Where the version comes from.** The version is stamped at build time with the channel, the date and the SHA (#2694); `main` gets no daily commit, and `Cargo.toml` keeps the version of the last stable release until the release pull request sets the next one. The stamp is one of the evidence's inputs (`docs/release-gates.md` §4).
3. **What a nightly is not.** A nightly is a pre-release, not a release of rule 1: it closes no increment, creates no edition, makes no edition stable, and has no `CHANGELOG.md` section of its own or release notes under `docs/release-notes/`. It could come only from a candidate whose gates passed (`docs/release-gates.md` §4), and only under item 4; a stable release keeps the full gate set on its gated commit, with no carry.
4. **Tags and publication.** No nightly is tagged or published by a delegated key. Every tag and publication is the Owner's (decision 49). A nightly channel needs a new Owner decision under #2695. Owner decision 49 (2026-12-06) came after decision 40 and wins where they differ: decision 40's delegated nightly key does not hold. This amendment fixes the form only; it publishes nothing and authorizes no tag.
5. Rules 2 to 8 are unchanged, as the earlier amendments read them. The board's increments, R0.N.k, still publish `v0.N.k`.

**What holds on 2026-12-13.** No nightly version has been built or published, no tag of the form exists, and `install.sh` offers no nightly channel. The form is reserved: no stable version takes a `-nightly` suffix, and no build carries it until the Owner's new decision under #2695 (item 4).

**Security.** None of the properties of ADR 0121 rule 17 changes. No nightly is published, so none can be installed in place of a stable release. If the Owner opens a nightly channel, that decision states how a nightly is kept apart from a stable release.

**Cost.** Not applicable: no algorithm and no run-time or check-time work. Comparing two versions under Semantic Versioning is O(n) in their length.

## Amendment (2026-12-18): releases when ready, not weekly or daily; the stabilizing release and the retirement release are named as ADR 0144 and ADR 0145 name them (the amendments of 2026-11-20, 2026-11-30, 2026-12-10 and 2026-12-13, Owner decisions 117, 119 and 123, #3271)

- Status: Accepted (2026-12-18) by the Owner, decision 124. Records Owner decision 123 of 2026-12-18, item 1 (release when ready, confirmed; all communications say so), with decision 117 of 2026-12-17, items 6, 7 and 8 (an increment is done when its una compiler cards are done; the candidate run starts by day or by night; release when ready, with no weekly cadence), and decision 119 (A4 and A6). It aligns this record with ADR 0144's and ADR 0145's amendments of 2026-12-17, signed by decision 123. Written on 2026-12-18 for #3271. The accepted text of this record above this amendment, and its earlier amendments, are unchanged; where they differ, this amendment governs. No rule of the language, guarantee or check changes with it.
- Issue: #3271.

**Why.** The Owner decided on 2026-12-17, and confirmed on 2026-12-18, that a release ships as soon as its work is done, "hours or a week", and never waits for a weekday. ADR 0144's amendment of 2026-12-17 defines "a release" without a cadence. It names the stabilizing release as the first release, R0.7.2 or later, whose gated commit is no earlier than 2027-02-26 and at which gates G1 to G9 hold. ADR 0145's amendment of the same date names the retirement release as v0.9.0 at the earliest, and not before 2027-04-16.

This record does three things that no longer fit:
- it names v0.7.2 as the stabilizing release, with no date, in two governing texts (the amendment of 2026-12-10, items 3 and 7);
- it names v0.9.0 as the retirement release in the release notes, with no date (the amendment of 2026-12-10, item 4);
- its recitals describe daily increments, a weekly stable release and a nightly run as the current process.

If v0.7.2 ships before 2027-02-26, items 3 and 7 would name a release that ADR 0144 does not allow to stabilize. This amendment restates each text in ADR 0144's and ADR 0145's terms.

**The change.**

1. **Daily increments (the amendment of 2026-11-20, Why, :128). A recital.**
   - **Old:** "Since 2026-11-18 the board splits each release R0.N into daily increments, and each increment is one published release (`ops/coordination/ROADMAP-INCREMENTS-2026-11-18.md`)."
   - **Reads:** "From 2026-11-18 the board split each release R0.N into increments, planned then as daily and later as weekly. Each increment that changes the product is one published release (`ops/coordination/ROADMAP-INCREMENTS-2026-11-18.md`). Since Owner decisions 117 and 123 (2026-12-17 and 2026-12-18), an increment is released as soon as its una compiler cards are done, on any day, with no cadence."
   - Rule 1's numbering is unchanged: increment R0.N.k publishes `v0.N.k` (:132).

2. **The nightly run in the Security of the amendment of 2026-11-30 (:171). A recital that reads like a rule.**
   - **Old:** "A fix is never held back for a line, and no release is published from a branch whose gates no nightly run checks."
   - **Reads:** "A fix is never held back for a line, and no release is published from a branch other than `main`. Every release's gates are the candidate run of `scripts/release-gates.sh` on its gated commit of `main`, by day or by night, as ADR 0144's amendment of 2026-12-17 (item 7) reads it."
   - **The basis.** Decision 117 item 7: the candidate run starts as soon as the increment's work is done, by day or by night. Decision 119 A6 defers the nightly channel and the daily train to 1.0. The binding rule of that amendment, item 1 (:155), is unchanged: every release is a tag on a commit of `main` that passed the release gates.

3. **Decision 77's slot (the amendment of 2026-12-10, Why, :189). A recital.**
   - **Old:** "Decision 77 sets the release slot: the last release that changes them is v0.6.5 (2027-01-29), and the stabilizing release is v0.7.2 (2027-02-26), an increment of release R0.7, at the earliest."
   - **Reads:** "Decision 77 set the release slot on the weekly calendar: the last release that changes them planned as v0.6.5 (2027-01-29), and the stabilizing release planned as v0.7.2 (2027-02-26), an increment of release R0.7, at the earliest. Since ADR 0144's amendment of 2026-12-17, these labels and dates are planning: each date is a deadline or an earliest date, and each version is a planned label. The stabilizing release is the release that ADR 0144 rule 1 names, as that amendment's item 2 reads it."
   - It stays as the record of decision 77, read as this item says, as ADR 0144's amendment (item 3) reads the same calendar in ADR 0144.

4. **The stabilizing release of editions `0.3`, `0.4` and `0.5` (the amendment of 2026-12-10, item 3, :195). Binds.**
   - **Old:** "The release that makes them stable is v0.7.2, if every check of their stabilizing record (ADR 0144) holds on its gated commit. If a check does not hold, it is the first later increment at which every check holds, named by a dated note on ADR 0144 under its rule 13."
   - **Reads:** "The release that makes them stable is the first release, R0.7.2 or later, whose gated commit is no earlier than 2027-02-26 and at which every check of their stabilizing record (ADR 0144) holds on its gated commit: ADR 0144 rule 1, as its amendment of 2026-12-17 (item 2) reads it. If a check does not hold, it is the release that ADR 0144 rule 13 names, as that amendment (item 5) reads it, named by a dated note on ADR 0144."
   - **Old (the R0.7 row of the table of rule 6, same item):** "R0.7 | `v0.7.0` to `v0.7.k` | none created; increment v0.7.2 is planned to make editions `0.3`, `0.4` and `0.5` stable (ADR 0144) | A toolchain release".
   - **Reads:** "R0.7 | `v0.7.0` to `v0.7.k` | none created; the first release, R0.7.2 or later and no earlier than 2027-02-26, at which every gate of ADR 0144 holds makes editions `0.3`, `0.4` and `0.5` stable (planned: v0.7.2; ADR 0144) | A toolchain release".
   - No ready release is held back for 2027-02-26. The date bounds only which release may be the stabilizing one, as ADR 0144's amendment (item 2) says.
   - The row follows the stabilizing release, whatever its increment (Owner decision 124): if that release is an increment of a later release than R0.7, the statement on editions `0.3`, `0.4` and `0.5` moves to that release's row of the table of rule 6, and the R0.7 row keeps "none created".

5. **`docs/release-gates.md` rule 5 (the amendment of 2026-12-10, item 7, :205). Binds.**
   - **Old (one sentence of the replacement text):** "Increment v0.7.2 is planned to make editions `0.3`, `0.4` and `0.5` stable (ADR 0144)."
   - **Reads:** "Editions `0.3`, `0.4` and `0.5` become stable at the first release, R0.7.2 or later, whose gated commit is no earlier than 2027-02-26 and at which every gate of ADR 0144 holds (ADR 0144 rule 1, as its amendment of 2026-12-17 reads it; planned: v0.7.2)."
   - The rest of item 7's text is unchanged. `docs/release-gates.md` rule 5 (release-gates.md:34 on `main`) takes item 7's text with this sentence in place of the old one.

6. **Decision 40's weekly stable release (the amendment of 2026-12-13, Status, :228). A recital.**
   - **Old:** "decision 40 chose a daily nightly channel `v0.N.k-nightly.<date>` beside a weekly stable release and kept this record's numbering".
   - **Reads:** "decision 40 chose a daily nightly channel `v0.N.k-nightly.<date>` beside a weekly stable release and kept this record's numbering. Owner decisions 117 and 123 (2026-12-17 and 2026-12-18) replace the weekly stable release: a release ships when it is ready. Decision 119 A6 defers the nightly channel and the daily train (#2694) to 1.0."
   - The record of decision 40 stays as written, read as this item says. The Issue line (:229) keeps "#2694 (the daily train)" as a card label.

7. **Decision 40, again (the amendment of 2026-12-13, Why, :231). A recital.**
   - **Old:** "Decision 40 chose a daily nightly channel beside the weekly stable release; whether such a channel opens is now a new Owner decision (item 4), but its versions would need a form that no stable version can take and that orders correctly against the stable ones."
   - **Reads:** "Decision 40 chose a daily nightly channel beside a weekly stable release. Releases are no longer weekly: they ship when ready (Owner decisions 117 and 123). Whether such a channel opens is a new Owner decision (item 4), deferred to 1.0 by decision 119 A6, but its versions would need a form that no stable version can take and that orders correctly against the stable ones."
   - The form of item 1 holds whatever the cadence of the stable releases.

8. **The retirement release in the release notes (the amendment of 2026-12-10, item 4, :200). Binds. Outside the inventory's 7 hits.**
   - **Old:** "so that the release notes of the stabilizing release state the retirement release (v0.9.0 at the earliest) with the stabilization."
   - **Reads:** "so that the release notes of the stabilizing release state the retirement release (v0.9.0 at the earliest, and not before 2027-04-16, as ADR 0145's amendment of 2026-12-17, item 5, names it) with the stabilization."
   - This uses the wording that ADR 0145's amendment (items 5 and 9, default Q2, signed by decision 123) gives users.

**What does not change.**
- Rules 1 to 8 and their numbering: increment R0.N.k publishes `v0.N.k`, a tag on `main`. A number that no release carries is a gap, not an error (:132).
- No release lines and no backports (the amendment of 2026-11-30). Only `main` is long-lived.
- The two meanings of "closes", and any increment may make an edition stable (the amendment of 2026-12-10, items 1 and 2).
- Rule 4: at most two editions on `main`. Editions `0.3` and `0.4` leave only by ADR 0145.
- The promise of ADR 0121 rule 16 for a stable edition, and rule 17 for every release.
- The nightly form `v0.N.k-nightly.YYYYMMDD` stays reserved. No nightly is built, tagged or published, and a nightly never counts as a release.
- Every gate of ADR 0144, and every floor of ADR 0145. No gate is waived to keep a date.
- Tags, releases and publication stay the Owner's alone.

**Security.** None of the properties of ADR 0121 rule 17 changes. Every release still needs every release gate PASS on its gated commit of `main`, from its candidate run. No release is published from a branch other than `main`. A security fix ships in the next release from `main`, and with releases when ready that release can come sooner.

**Cost.** Not applicable: no algorithm and no run-time or check-time work.

**The documents.** `docs/release-gates.md` rule 5 takes item 5's sentence in the same pull request. The vendored copy of this record on the website follows with the next release's docs bundle.
