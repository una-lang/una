# 0145. Retiring editions 0.3 and 0.4 from `main` after they become stable

- Status: **Accepted by the Owner on 2026-12-10 (decision 80), on every recommended answer** (section "Decisions of the Owner", each folded into the rules). Revised twice the same day:
  - for decision 82: rule 18 requires the lane S evidence of ADR 0144 rule 19 for a fix and accepts a conformance fix;
  - **after an adversarial review** of the accepted text (5 High, 7 Medium, 7 Low). Every fix is stricter than the accepted text. The section "Revision after review (2026-12-10)" maps each finding to its fix. **The Owner confirmed the revisions on 2026-12-10 (decision 83, item 2):** option 3 for question A (rule 2 (d), rule 7 and Appendix A's ADR 0139 item), yes for question B (rule 7a), and the seven stricter fixes.
  - The record lands through a docs pull request (card R2, #2935).
- Date: proposed and accepted 2026-12-10 (decision 80). The record and its amendments of Appendix A land **by 2027-01-08**, with the governance group of ADR 0144 (card R2). The notes of v0.7.2 state the retirement release, and the guide and the site state it from R2's merge (card R5).
- Deciders: the Owner. Decision 79, item 3 (2026-12-10) accepts the ADR 0139 amendment with option (ii):
  - `main` keeps counting at most two edition lines;
  - editions `0.3` and `0.4` are retired by a plan "the size of ADR 0140", drafted "for the Owner's acceptance with a proposed date";
  - public text "must not promise 0.3 and 0.4 a long stable life: they are stable, then retired on the plan's date, and users move to 0.5".

  This is that plan.
- Resolves: card R2, #2935 (the record; its amendments of Appendix A complete the card).
- Related:
  - ADR 0139 rule 4 and its amendment of 2026-12-10, item 4 (accepted by decision 79, item 3, with option (ii); it lands in its own pull request, #2887). An older edition leaves `main` only by an accepted plan, and keeps its terms and promise until that plan lands;
  - ADR 0140 (editions `0.1` and `0.2` leave `main`), the model for this record: its rules 3, 4, 6, 7, 10 to 13, 16, 18 to 28 and its cards. Its switch (#2523, R0.5.7) lands before any card of this record;
  - ADR 0144, the stabilizing record of editions `0.3`, `0.4` and `0.5` (accepted by decision 79, item 1, and revised by decision 82). Its rules 13, 16 and 19, its gates G6 and G8, its change C15, its definition of "a release", and its Appendix A;
  - ADR 0121 rules 11, 12 and 16, and its amendment of 2026-12-01 (the ADR 0140 reading of the promise of a retired stable edition);
  - ADR 0122 and `spec/30` §3, §4, §8, §9, §12, §13, §15 and §16 (needs, `replace`, `trust`, the lock, `una migrate`, vendoring, path dependencies, publishing, the registry service);
  - ADR 0105 (`test` and `example`), ADR 0137 (`const` and `var`), ADR 0126 (module constants), ADR 0130 (protocols, edition `0.8`);
  - the edition ledger, `crates/una-project/src/ledger.rs`, and `spec/13 §7` (the editions and `una.toml`).
- Target: the editions that `main` serves. No rule of edition `0.5` or of any later edition changes, and no guarantee, check or trusted base changes for any program of those editions. No branch other than `main` is touched.
- Amends, on acceptance, by the dated amendments of Appendix A: ADRs 0121, 0139 and 0140. The specification, the guide, the code and the tests change with the cards of §11, not with this record.

> **In plain words.**
> - **What happens.** Editions `0.3` and `0.4` become stable at v0.7.2 with `0.5` (ADR 0144). They leave `main` at **v0.9.0 (Friday 2027-04-16)** at the earliest, and later if a floor of rule 2 does not hold. From then on, the only stable edition is `0.5`.
> - **Until then.** Nothing about them changes. Every release up to the last one before the retirement serves them with the full promise of a stable edition, including every fix merged before the switch (rule 2 (e)).
> - **The warning.** From v0.7.3 (2027-03-05), every release prints a warning, U7017, on a package of edition `0.3` or `0.4`. It names the retirement release and the command that migrates the package: `una migrate --to 0.5`. That gives at least six weekly releases of warning. The guide and the site state the date from January 2027.
> - **After it.** A release from the retirement release refuses a package of `0.3` or `0.4` with an error that names the same command. It never checks such a package under other rules without saying so. The releases that served them stay published and unchanged, but they get no fixes, security fixes included.
> - **A dependency you do not own.** If its owner does not move it to `0.5`, you can migrate a local copy and use it with `replace` (rule 16a).
> - **If the stabilization slips far** (past the start of the 1.0 maturity gate), the retirement waits until after 1.0. A note signed by the Owner names that release before v1.0.0 is tagged, and 1.0 names it too. No card of this plan merges during the weeks of the maturity gate (decision 83).

## Context

From ADR 0140's switch (#2523), `main` serves editions `0.3`, `0.4` and `0.5`. From ADR 0144's release (v0.7.2, at the earliest), all three are stable. Edition `0.6` is the current preview once its first construct lands (R0.6.1 or R0.6.5). That is four editions.

The count can reach five. The rule 6 table of ADR 0139 puts general protocols (ADR 0130, amendment of 2026-11-06) in edition `0.8`. Decisions 29 and 37 schedule the protocol and GADT cards in R0.8.0 to R0.8.2, from 2027-03-12, while `0.6` is still a preview. If edition `0.8` opened then, `main` would serve `0.3`, `0.4` and `0.5` stable, and `0.6` and `0.8` as two open previews, until the retirement release. Rule 4 of ADR 0139 allows two editions, the stable one and the current preview. Its last sentence covers older editions that wait for their plan, not a second preview. Rule 7a below states how this record treats that case.

The amendment of ADR 0139 of 2026-12-10 (option (ii), decision 79) keeps the count at two, makes `0.5` the stable edition, and requires this plan to remove `0.3` and `0.4`.

The editions are cumulative except for the clashes the ledger lists. Edition `0.4` has every construct of `0.3`, and `0.5` every construct of `0.4`, except the forms that `0.5` changed (`let`, ADR 0137) and the names that later editions took. So a package of `0.3` or `0.4` moves to `0.5` by a short, mostly mechanical path (§7), and nothing that can be written in `0.3` or `0.4` is lost. Rule 13a lists what that path leaves to the author.

The reason for a plan rather than keeping them: each edition that `main` serves costs something:
- every change of the lexer, checker and formatter needs a branch;
- every soundness fix needs a check in that edition;
- the hunt needs a run per edition;
- the conformance suite needs its cases.

Decision 79 keeps that cost at two editions.

### Impact on `main` today

Counts on `origin/main` at `fdd79e1f6`, by `git grep` only, re-checked where marked at `e46b56581`; no program was run. "Manifest" is a `una.toml` whose `edition` line names the edition (`0.3`), or an `ita.una` whose `edition` line names it (`0.4`).

| Where | Edition `0.3` | Edition `0.4` | For comparison, edition `0.5` |
| --- | --- | --- | --- |
| `examples/` | none | 4 (health, metronome, orders, proxy) | 8 |
| `tests/conformance/` | 778 | 581 (583 `ita.una` naming `0.4` at `e46b56581`, nested packages included) | 893 (919) |
| of which: nested `0.4` packages in a case whose root is `0.5` (`e46b56581`) | | 17 | |
| of which: vendored registry packages of `0.4`, signed, with provenance (`e46b56581`) | | 10 (`acme+ledger-0.3.1`, in the 10 `project/ita_registry_*` cases, all with `0.4` roots) | |
| `tests/serve_runs/` | none | 41 | 6 |
| `tests/demo/`, `tests/fixtures/` | 4 and 1 | none | none |
| `docs/std/` | 4 | 6 | 136 |
| `formal/gen/` | 7 | 1 | 1 |
| `docs/guide/` | 52 files, 247 mentions of edition `0.3` or `0.4` (text and code blocks) | | |
| `docs/spec/` | 25 files, 201 mentions | | |
| `crates/` | `Edition::V0_3` and `V0_4` and the keyword sets `KeywordSet::V0_3` and `V0_4`: 60 files (una-check 29, una-cli 11, una-syntax 9, una-project 7, una-fmt 3, una-itaty 1). `KeywordSet::V0_1` and `V0_2` are still on `main` at `e46b56581`; ADR 0140 card 6 (its rule 25) removes them | | |
| Hunt (`scripts/security-hunt/hunt/families/`) | the edition-`0.3` operators and the `0.3` sample of #818 | families D and Y (dependencies, registry); W and N enter the gate by HC-8 | Z and M (card N9) and the new families of the hunt plan |

Outside this repository, read only:

- **una-by-example** (local checkout at `3c90af00`, 2026-12-03, not fetched): 5 manifests of `0.3`, 2 of `0.4`, 297 of `0.5`, and 14 of `0.1` or `0.2` that ADR 0140's card 8 already moves. The website vendors it.
- **website:** the Learn pages on editions and the vendored guide.
- **vscode-una:** grammar comments that name edition `0.4` (`syntaxes/una.tmLanguage.json`, lines 219, 229 and 234). The keywords they mark are still keywords in `0.5`.
- **una-bench:** pinned to tag `v0.1.9` and edition `0.1` (ADR 0140 rule 8). Not affected.
- **Registries.** The official registry Itaty is the project's own (its service is the crate `una-itaty`, `spec/30 §16`). Its root metadata is not built into any release, so a need of `itaty` is refused today (`spec/30 §3` rule 4), and an `https://` source has no transport yet (`spec/30 §15` rule 1). No public registry was read. The only `0.4` registry packages found are the test fixtures above.

## Decision

### 1. What leaves `main`, and when

1. **The retirement release.** From release **v0.9.0** (increment R0.9.0, release PR on Friday 2027-04-16) at the earliest, the releases built from `main` do not serve editions `0.3` and `0.4`. "v0.9.0" is the planned label on the calendar of decisions 29, 37 and 39; rule 2 governs, not the label. `Edition::ALL` on `main` is `0.5` and the editions that open later. `una --version` lists them.
2. **The floors.** The retirement release is the first increment, at v0.9.0 or later, at which all of these hold. Every count of releases here counts **weekly stable increments only**, tagged by the Owner from a PASS release record, as ADR 0144 defines "a release". A nightly-channel tag (`v0.N.k-nightly.<date>`) never counts as a release here, and is never "the last release that serves" an edition.
   - (a) at least 7 weeks have passed since the release that makes edition `0.5` stable (ADR 0144), so that users have a stable edition to move to;
   - (b) at least 6 weeks have passed, and at least 6 weekly stable releases have shipped both the warning of §5 and `una migrate --to 0.5` (§6);
   - (c) cards R1 to R8 of §11 have merged;
   - (d) the retirement release comes before the first increment of the 1.0 maturity gate (#2680; planned R0.9.5, decision 39). When (a) to (c), (e) and (f) first hold at or after that increment, the retirement release is the first weekly stable increment after v1.0.0 at which they hold (decisions 80 and 83). In that case a dated note on this record, signed by the Owner, names that release before v1.0.0 is tagged, and 1.0 serves editions `0.3` and `0.4` as older editions under ADR 0139 rule 4 with that release named. No card of §11 merges during the increments of the maturity gate.
   - (e) **every fix reaches a serving release.** The last release that serves `0.3` and `0.4` carries every merged soundness, security or conformance fix (ADR 0144 rule 19) that affects them and that merged before the switch (card R9). If such a fix, of any severity, merges after that release's gated commit and before R9 merges, the retirement moves by one increment, and the next increment serves them with the fix. Each move gets a dated note on this record. There is no limit on the number of moves. After a third move the Owner decides the next step; the decision never ships R9 without the fix in a serving release.
   - (f) **the way out for a dependency works.** The test of card R3 for the path of rule 16a passes on the gated commit of the last serving release. If R1 finds a published package of `0.4` that has needs of its own, trusted modules, boundaries or contracts, in a source the project runs, the Owner decides, before R9 merges, how its consumers move (rule 16a, limits).

   With the planned dates, (a) and (b) both give v0.9.0. If ADR 0144's release moves under its rule 13, this release moves by the same number of weeks, and a dated note on this record, signed by the Owner, names it. A floor that does not hold is never waived to keep the date.
3. **Nothing changes before it.** Until the retirement release, editions `0.3` and `0.4` stay on `main` with their terms and their promise unchanged (ADR 0139 rule 4, last sentence). The only additions before it are a warning (§5), a tool (§6), and a refusal to publish new packages of these editions (rule 16b). None of them changes what the editions accept or reject, or the result of a program they accept.

### 2. The date: options and the decision

The rows count weekly increments from the planned calendar:
- v0.7.2 on 2027-02-26 and v0.7.3 on 2027-03-05;
- R0.8.0 to R0.8.4 from 2027-03-12 to 2027-04-09 (decision 37 added R0.8.4);
- R0.9.0 on 2027-04-16;
- the v1.0 maturity gate in R0.9.5 and R0.9.6 (#2680, decision 39).

`ROADMAP-INCREMENTS-2026-11-20.md` still lists R0.7 with 8 increments and R0.8 with 14. On that older calendar v0.9.0 falls on 2027-04-09, where floors (a) and (b) both fail. The floors are written in weeks, so rule 2 still governs.

| Option | Retirement release | Stable life of `0.3`/`0.4` | Releases with the warning | Weeks with three stable editions | Room before the 1.0 maturity gate |
|---|---|---|---|---|---|
| (a) | v0.8.0, 2027-03-12 | 2 weeks | 1 | 2 | 10 weeks |
| (b) | v0.8.2, 2027-03-26 | 4 weeks | 3 | 4 | 8 weeks |
| **(c)** | **v0.9.0, 2027-04-16** | **7 weeks** | **6** | **7** | **5 weeks** |
| (d) | v0.9.4, 2027-05-14 | 11 weeks | 10 | 11 | 1 week |
| (e) | v1.0.0 | about 16 weeks or more | all of R0.8 and R0.9 | all | none: the removal ships in 1.0 |

**Decision 80: (c), v0.9.0, with the floors of rule 2.** The reasons:

- **The promise just given.** A promise that lasts two or four weeks, (a) and (b), is the weakening in practice that the first draft of the ADR 0139 amendment warned against. A user who read "stable" at v0.7.2 would have to move before most users have read the release notes at all. Decision 79 makes the promise honest by stating the date with the stabilization, which the notes of v0.7.2 do. Option (c) gives seven weeks of stable life and six releases of warning. That exceeds the four-week quiet period, the only other duration the project uses to give users time.
- **The test cost.** Each week with three stable editions costs every soundness fix a check in three editions, the hunt a run in three, and the conformance suite about 2,250 edition manifests. Options (d) and (e) carry that cost through the whole of R0.8 and R0.9, the weeks of GADTs (R0.8) and of 1.0 hardening.
- **1.0.** R0.9 is a toolchain release: a retirement creates no edition and changes no form of a served edition, so it fits R0.9.0 (ADR 0139 rule 3 and its amendment of 2026-12-10). It leaves R0.9.1 to R0.9.4 for the code removal (R10) and the text (R11) before the maturity gate. So 1.0 does not ship a large deletion in its own release, as (e) would.
- **The suggestion to wait until after edition `0.6` opens** does not bind. Edition `0.6` opens in R0.6.1 or R0.6.5, before the stabilization, so every option above already satisfies it. The conditions that bind are those of rule 2: a stable destination, the migration tool, the warning window, the carried fixes, and a working way out for dependencies.

**Risk.** The fallback of rule 2 (d) is likely, not marginal:
- if ADR 0144 slips to late March, as the hunt plan judges realistic, rule 2 moves the retirement to about v0.9.4 (2027-05-14), one week before the maturity gate;
- a stabilization at v0.8.3 (2027-04-02) puts floor (a) at 2027-05-21, which is R0.9.5, the first increment of the gate;
- so a slip of five weeks or more sends the retirement past 1.0 under rule 2 (d).

The hunt plan puts a February stabilization below one chance in three. Decision 83 settles that case: option 3 of question A, written in rule 2 (d).

**The gate's weeks.** Under rule 2 (d), no card of this record merges during the increments of the 1.0 maturity gate. If the retirement release is R0.9.3 or R0.9.4 and R10 or R11 would fall in the gate's weeks, they follow v1.0.0 instead.

### 3. The stability promise

4. **While served, nothing is weakened.** Editions `0.3` and `0.4` have the promise of a stable edition (ADR 0121 rule 16, ADR 0144 rule 16) in every release that serves them, up to the last release before the retirement release. No release changes what they accept or reject, or the result of a program they accept, except under ADR 0144 rule 19: a soundness, security or conformance fix, or a solver change under its conditions, each with lane S evidence. Each such change lands in them as in `0.5`.
5. **After the retirement release,** the promise binds the releases that served them, which stay published and unchanged, and no later release serves them. That is the reading ADR 0140 rule 4 gives for editions `0.1` and `0.2`, and ADR 0121's amendment of 2026-12-01 records it; Appendix A extends it to `0.3` and `0.4`. A release that does not serve an edition does not change it: it refuses a package of that edition with the diagnostic of §6, and never checks it under other rules in silence.
6. **No fix after it.** From the retirement release, no release fixes editions `0.3` and `0.4`, security fixes included. Every fix ships only in the next release from `main` (ADR 0139, amendment of 2026-11-30). Their users reach a fix only by moving to `0.5` and upgrading. The advisories say so, as they do for retired lines (#2483). Rule 2 (e) makes sure that no fix merged before the switch is left out of the last serving release. A nightly-channel tag is never a supported release of these editions, with or without a fix.
7. **Edition `0.5` is unaffected.** Its promise, its rules and its place as the stable edition of rule 4 do not change. Whether `0.5` is retired when a later edition becomes stable is decided by that edition's stabilizing record (ADR 0139, amendment of 2026-12-10, item 4), not here. **This record decides the retirement of editions `0.3` and `0.4` only, including the case of rule 2 (d) in which that retirement falls after 1.0. It decides nothing about retiring any other edition, before or after 1.0.** In that case, 1.0 ships editions `0.3` and `0.4` with their retirement release named in its release notes, in U7017 and in `una --version`. The 1.0 promise does not cover them beyond that release, and retiring them there is not a break of it (Appendix A, ADR 0139 item; decision 83).

7a. **No second open preview.** This record does not allow `main` to serve two open previews. Its interval of more than two editions covers only editions `0.3` and `0.4` waiting for this plan (ADR 0139 rule 4, last sentence). **Edition `0.8` does not open while `0.6` is a preview** (decision 83, item 2, question B). The protocol and GADT cards of R0.8.0 to R0.8.2 (decisions 29 and 37) either land in edition `0.6`, by a dated amendment of ADR 0130's Target, or wait until `0.6` is stable. ADR 0139 rule 4 stays as written.

### 4. Gate 1

8. The Gate 1 pin stays on the frozen `release/v0.1` (tag `v0.1.9`, edition `0.1`), as ADR 0140 rule 8 states. Nothing here changes a run, a baseline or a pre-registered result of una-bench.

### 5. The deprecation warning (from v0.7.3)

9. **The code.** One new code, **U7017** (next free in `spec/13 §4`; confirm against open pull requests), project area: "A package of an edition that an accepted plan retires". Its severity is `warning`. It is the first code with that severity. `spec/13 §1` already allows warnings, and the diagnostic model already renders them (`Severity::Warning` in `una-diag` and `una-lsp`).
10. **Where it shows.**
    - Once per package of edition `0.3` or `0.4`, at the `edition` value of its `una.toml` (`0.3`) or the `edition` line of its `ita.una` (`0.4`). The text names the retirement release that rule 2 gives at the time of the build, never a fixed "v0.9.0":

      ```text
      warning[U7017]: edition 0.4 is retired at v0.9.0 (ADR 0145)
        --> ita.una:3:3
        = help: run `una migrate --to 0.5`, then make the changes it lists
        = note: until v0.9.0 every release serves edition 0.4 unchanged; from v0.9.0 no release serves it or fixes it
      ```

    - **A dependency.** A dependency of edition `0.4` gets its own U7017 at the `edition` line of its own `ita.una`, named with the package. Its help names the way out of rule 16a, not only the refusal:

      ```text
      warning[U7017]: dependency `ledger` is of edition 0.4, which is retired at v0.9.0 (ADR 0145)
        --> deps/ledger/ita.una:3:3
        = help: ask its owner for a version of edition 0.5, or migrate a local copy and `replace` it (`una explain U7017`)
        = note: from v0.9.0 a dependency of edition 0.4 is refused, as a root is
      ```

    - **Commands.** The commands that check a package print it: `una check`, `una run`, `una build`, `una test` and `una report`. `una lsp` shows it at the `edition` line, with severity 2. `una fmt` and `una fix` do not print it.
    - **Streams and documents** (where G6 sees it):
      - in human form, on stderr only, never on the standard output of a run or a test of the program;
      - with `--json`, only in the `diagnostics` array of the command's own document;
      - never in the report (`una.report/2`), its `warnings` key included;
      - never in the Core export;
      - never in a trace.
    - **`una --version`** gains a line after `preview:`, `retiring: 0.3, 0.4 (v0.9.0)`, while a plan has a release named; with `--json`, `una.version/1` gains `"retiring": [{"edition": "0.3", "release": "v0.9.0"}, ...]`, additive, `[]` when none. The form follows ADR 0121 rule 7. The release is always a version that this record or a dated note on it names. Under rule 2 (d) it is the release that the Owner's note names, never a phrase.
    - `una explain U7017` gives the migration path of §7, the limits of rule 13a, the way out of rule 16a, and the dates.
11. **What it never does.**
    - **No result changes.** U7017 never changes an exit code, a run's status, output or trace, or the status of an obligation. A package that passed before passes with the warning.
    - **No flags.** No flag turns it into an error, and no flag hides it.
    - **No count.** It counts in no gate, threshold, budget or quality score: not in Una Quality's gates and presets, not in the guarantee diff, and not in any "no diagnostics" condition of a tool of `main`.
    - **The report.** The report's `edition` section does not change: its keys are frozen for these editions (ADR 0144 rule 16). No other section of the report changes either.
    - **The differential.** ADR 0144's G6 accepts U7017 in both of its stages, only at the `edition` line of a package of edition `0.3` or `0.4` in the case, root or dependency, and only when nothing else in the case changes (ADR 0144 change C15, as this revision widens it).
    - **The conformance runner.** For a package of edition `0.3` or `0.4`, from the release of rule 12, the runner of `crates/una-cli/tests/conformance` requires exactly one U7017 at that package's `edition` line, and removes it before it matches the case's expectations. At `e46b56581` the runner compares the set of every reported diagnostic, of any severity, by code, file and start position (`outcome.rs`, `reported`), and `-- expect: ok` fails on any diagnostic. A U7017 that is missing, repeated, or anywhere else, and any other warning, still fail. No case file changes.
12. **From which release.** From **v0.7.3**, the first increment after the stabilizing release. Not earlier: the quiet period (ADR 0144, G6 and G9) must show zero changed cases, and the stabilizing release's one extra justification covers only the `preview` values. If ADR 0144's release moves, U7017 starts at the increment after it. Before v0.7.3, the guide's edition page and the site state the date from R2's merge, and the release notes of v0.7.2 state it again (card R5).

### 6. Migration tooling and the diagnostic after the retirement

13. **`una migrate --to 0.5`** (card R3). Today `una migrate` only moves `una.toml` to `ita.una`. It writes edition `0.4`, or `0.5` when `una.toml` names it, and it refuses a directory that already has `ita.una` (`spec/30 §8` rule 2). The new option:
    - **Inputs:** a package with `una.toml` of edition `0.1` to `0.3` (and the U7002 forms naming `0.4` or `0.5`), or with `ita.una` of edition `0.4`.
    - **Steps, as one write** (temporary files and renames, as today):
      1. In a `una.toml` package, the `example` declarations become `test`. This is the exact rewrite that `una fix` applies in edition `0.3` (ADR 0105), since `example` is an ordinary name from `0.4` (ADR 0140 rule 16). This step reads each module with **edition `0.3`'s keyword set** (`KeywordSet::V0_3`), the oldest set `main` keeps once ADR 0140's card 6 lands, for inputs of `0.1` and `0.2` as well. A module that does not parse with that set is left byte for byte, and its syntax error is listed. That happens, for example, with `old`, `edit`, `take`, `together` or `test` as a name, which only `0.1` or `0.2` allow. For those inputs, ADR 0140 rule 16's path (edition `0.3` and `una fix` first) stays the recommended one.
      2. `una.toml` and `verification.lock` map to `ita.una` and `ita.lock` as `spec/30 §8` rule 3 states, with `edition 0.5`. For an `ita.una` of `0.4`, only its `edition` line changes, and `ita.lock` is not written (rule 13a).
      3. Each module is rewritten in the canonical form of `0.5`. It is read with the keywords of **edition `0.5`, the edition it writes**, as `spec/30 §8` rule 6 states today (#1744). The first text of this record said "of its own edition", which contradicted that rule. Each `let` and `let edit` binding, and each top-level `let`, takes the exact rewrite to `const` or `var` that U7007 carries (clashes `0137-let` and `0126-top-level-let`). A module with a syntax error in `0.5` has no canonical form and is left as it is, as today.
      4. The package is checked at tier 0 in edition `0.5`. Every remaining diagnostic is printed with its repair, and, where it comes from a ledger clash, with the clash id.
    - **What it never does.** It applies no rename: a renamed function changes the package's interface, which is the author's decision. It never drops, widens or defaults a setting (#2627). It never edits a dependency, a vendored package or `itaty.una`. Its exit code is 0 when it wrote the files, as today; the diagnostics are the next steps.
    - **Output.** `una.migrate/1` gains `clash` (the ledger id, or `null`) on each diagnostic; the key is additive.
    - **Cost.** O(n) in the size of the package, plus one tier-0 check, as today.
    - **When.** It is a tool, outside the frozen surface (ADR 0144 rule 16), so it may land in the quiet period. It ships no later than v0.7.3, with U7017, and earlier if ready. Its landing never moves another card (rule 20).
    - **How long.** `una migrate --to 0.5`, with the keyword sets and the `una.toml` reader it needs, stays in every release until `una migrate` itself retires by an accepted record of its own (rule 24).

13a. **What the migration does not do.** Each item below is left to the author. Each is listed with the command to run after it, and card R3 tests it.

| Item | What happens | What the author runs after it |
|---|---|---|
| **The lock** | `ita.lock` records no edition and no digest of the root's own `ita.una` (`spec/30 §4` rule 2), so the root's lock stays valid when its `edition` line changes. Its solver section (`encoding`, `name`, `version`, `logic`, `steps`, `seed`) carries over byte for byte, which keeps obligation statuses comparable. A `una.toml` package gets the solver section from `verification.lock`, or the release's default when it has none, as `default_lock` reports (`spec/30 §8`). | `una ita lock --check` |
| **A migrated path dependency** | Its content digest covers its `ita.una` (`spec/30 §9` rule 2), so the digest that every consumer's lock records changes, and so does the digest a trust consent names. | `una ita lock` in each consumer, with `--accept-trust <package>@<digest>` again for a package with trusted modules (`spec/30 §10` rule 8) |
| **Verification beyond tier 0** | Step 4 checks at tier 0 only. At tier 1 and above, an obligation may change status in `0.5`, for example through new prelude names or the contracts of the collections. A proven obligation that becomes `unknown` is an error, never a pass. | `una check --tier 1` (or the tier the package uses), then `una test` |
| **A setting that cannot be mapped** | Refused by name, with every problem printed, exit code 2, and nothing written (`spec/30 §8` rule 5, #2627). Unchanged by this record. | the author edits `una.toml`, then runs `una migrate --to 0.5` again |
| **Workspaces** | `una migrate` takes one package. It never edits `itaty.una`, which has no edition line. Members of mixed editions are migrated one at a time; the workspace's loading of members is not in a release yet (`spec/30 §5` rule 2). | `una migrate --to 0.5` per member, then `una ita lock` at the workspace once members load |
| **Interface changes** | A rename that a clash forces (`0137-const-name`, `0119-method-names`, `0120-*`) in a library changes its public interface: a new major version. Its consumers' `needs` lines and their `trust` lines, keyed by major line (`spec/30 §3` rule 3), must change. `una ita update` does not cross major lines. | the library's owner publishes a new major version; each consumer edits its `needs` and `trust` lines, then runs `una ita lock` |
| **Comments and layout** | Module comments are kept, as `una fmt` keeps them. The layout becomes the canonical form of `0.5`, which wraps long lines. Comments of `una.toml` are carried as `spec/30 §8` rule 4 states; the rest are listed in `comments_not_carried`. | review the diff |
| **Modules that do not parse** | Left byte for byte, with the syntax error listed (steps 1 and 3). | the author repairs them, then runs `una fix` and `una check` |
| **Renames and new arms** | The rows of §7 whose repairer is "the author". | the repairs the diagnostics name |
| **`Looser` entries** of the edition test | Need no action. | nothing |
| **After R10** | The tool can no longer check a package in its own edition. Step 4 then prints every diagnostic the package has in `0.5`, each with its clash id where a ledger clash matches, but it cannot separate the problems the package already had from those that the change of edition causes (`spec/30 §8` rule 7). | as above |

14. **The diagnostic from the retirement release.** A `una.toml` that names `0.3` is **U7002** at the value; an `ita.una` that names `0.4` is **U7008** at its `edition` line. No new code. The note names the actual last release that served the edition, read from the release records, never a fixed "v0.8.4":

    ```text
    error[U7008]: edition 0.4 is not served by this release (ADR 0145)
      --> ita.una:3:3
      = help: run `una migrate --to 0.5`, then make the changes it lists
      = note: edition 0.4 is retired; its last release, v0.8.4, gets no fixes
    ```

    **The help is the first step, not the diagnostics.** The package is still checked in edition `0.5`, with its manifest mapped as `una migrate --to 0.5` maps it (rule 13, step 2), so that an error is not hidden behind the refusal. The diagnostics that follow are not a clean list of migration steps:
    - `example` blocks of `0.3` no longer parse;
    - `una.toml` tables have no `0.5` meaning except through that mapping;
    - the edition jumps over two pairs of the ledger.

    The help names `una migrate --to 0.5`, which applies the exact rewrites first. ADR 0140 rule 13 checked a `0.1` or `0.2` package in `0.3`, which is cumulative over `0.2`; that precedent does not carry over whole, and this rule says so. The command fails (exit code 1) on the U7002 or U7008, whatever follows.
15. **`una.toml` as a whole.** From the retirement release, no edition that `main` serves is written in `una.toml`. Every `una.toml` package is refused as rule 14 states (U7002 at the edition value). `una migrate` keeps reading `una.toml` of every edition **from `0.1` to `0.5`** (the U7002 forms of `spec/30 §8` included), so that the way out stays open. A `una.toml` that is not TOML falls back to edition `0.5` in place of `0.3` (ADR 0140 rule 11). `Edition`'s `#[default]` becomes `0.5`. The loose-file default is already `0.5` (ADR 0140 rule 10) and does not change.
16. **Dependencies.** A dependency of edition `0.4` is refused as a root is, by U7008 at its `ita.una`, named with the package. `main` does not keep a read-only mode for retired editions: reading a dependency under rules of an edition no release serves would be the silent check that rule 5 forbids. Its owner moves it to `0.5` and publishes a new version, or its consumer takes the way out of rule 16a.

16a. **A dependency you do not own.** When the owner of a dependency of `0.4` does not publish a version of `0.5`, its consumer can still move. Card R3 tests the whole path on a registry package and on a path package. The steps:
   1. `una ita vendor` copies the registry package into `vendor/ita/<source>/<release>/` (`spec/30 §9` rule 8). That copy must not be edited, since its digest and provenance would no longer load. Copy it to a directory of the consumer's own, for example `deps/<name>/`.
   2. Run `una migrate --to 0.5` in that directory, and make the changes it lists (rule 13a).
   3. In the root's `ita.una`, write `replace <name> <version> with path "deps/<name>"` (`spec/30 §3` rule 3).
   4. Rewrite the lines that the change of origin touches:
      - a `trust` line names a registry package by name, major line and source, and a path package has no source (`spec/30 §13` rule 1). The line for the copy is rewritten without `from`;
      - its consent is given again with `--accept-trust <name>@<digest>` for the copy's new content digest;
      - `accept name` is written only under a path need (`spec/30 §3` rule 1). Card R3 confirms how a `replace` with a path origin accepts the copy's name. If it cannot be written, R3 amends `spec/30` by a dated amendment of ADR 0122 before floor (f) holds;
      - the `may` lines of the need, the ceiling the root grants, carry over unchanged.
   5. Run `una ita lock`, review the change it prints (the lock marks the package `replaced`), and give the consents it asks for.

   **What the consumer takes on.** The copy is no longer signed by its owner, logged, or checked against the registry's transparency log. The consumer reviews the migrated code as their own, and applies later fixes of the original themselves. The registry's advisories for the original versions still reach them through `una ita audit`.

   **Limits in the current release.** A path package must have no needs of its own, no labels, no trusted modules, no boundaries and no contracts, and the `may` lines of its need name host capabilities only (`spec/30 §12` rule 2). A dependency outside those limits cannot take this path while they stand. Its consumer then has these options:
   - ask its owner for a version of `0.5`;
   - publish a migrated fork under an owner name of their own, in a source they control;
   - or stay on the last serving release, with the security cost below.

   R1 reports whether such a dependency exists in a source the project runs (floor (f)).

   **Security.** A user who stays on the last serving release because of a dependency loses every later fix to edition `0.5` too, not only to `0.4`. The way out above exists so that a dependency's owner who does not act cannot hold its consumers there. The release notes, U7017's help and `una explain U7017` say so.

16b. **No new publications of a retiring edition.** From the release of rule 12 (v0.7.3):
   - `una ita publish` refuses a package of edition `0.4` (U7013 at its `edition` line), naming `una migrate --to 0.5`. It is a tool, outside the frozen surface (ADR 0144 rule 16), and `una check` is unchanged.
   - The registry service of `spec/30 §16` (the crate `una-itaty`, which serves Itaty, the project's registry) refuses, with one sentence, a release statement whose `edition` is `0.3` or `0.4`, whatever client sent it.
   - Yanks and advisories for releases of these editions stay accepted, so their users keep being warned.

   A security fix of a package of `0.4` is published as a version of edition `0.5`. Its consumers move to `0.5` to take it, with the tool of rule 13, or they take the way out of rule 16a. This closes the window in which new `0.4` packages, and so new stranded consumers, could appear after the warning starts.

### 7. The migration path for a package, by the ledger

The ledger (`ledger.rs`) lists every clash between an edition and the one before. A package of `0.3` passes through both pairs; a package of `0.4` through the second. `spec/13 §7` states the edition rules each clash comes from.

| Pair | Clash id | What a package had | What it gets | Who repairs it |
|---|---|---|---|---|
| `0.3`→`0.4` | (ADR 0105) | an `example` declaration | `example` is a name: a syntax error | `una migrate --to 0.5`, step 1 |
| `0.3`→`0.4` | `0116-stop-skip-statement` | a line that is `stop` or `skip` alone | the loop statement: U2034 or U2040 | the author: rename the value |
| `0.3`→`0.4` | `0116-diverges-name`, `0116-within-name` | a name `diverges` or `within` | U0103 | the author: rename |
| `0.3`→`0.4` | `0116-interrupted-when`, `0117-rate-limited-when` | an exhaustive `when` over `HttpError` with no other arm | U2007: new variants | the author: add the arms |
| `0.4`→`0.5` | `0137-let`, `0126-top-level-let` | `let`, `let edit`, a top-level `let` | U7007 with an exact rewrite | `una migrate --to 0.5`, step 3 (or `una fix`) |
| `0.4`→`0.5` | `0137-const-name` | `const` (or `var`) as a name | U0101 | the author: rename |
| `0.4`→`0.5` | `0119-method-names`, `0119-map-update` | a package function named like a built-in collection method, or `update` on a `Map` | U1002 | the author: rename |
| `0.4`→`0.5` | `0120-to-decimal-*`, `0120-to-f32-*` (six ids) | a package function `to_decimal` or `to_f32` with the receiver types listed | U1002 | the author: rename |
| `0.4`→`0.5` | `0120-type-names` | a kind, variant, capability or unit named `F32`, `Decimal`, `Complex`, ... | U1002 | the author: rename |
| `0.4`→`0.5` | `0120-prelude-names`, `0120-simd-word` | a declaration named like a new prelude name; `simd` as a name | none: the declaration wins; `simd` is accepted | nothing to do |
| any | the edition test's `Looser` entries | a form that a later edition accepts more widely | nothing | nothing to do |

The `0.3`→`0.4` step also moves the package from `una.toml` to `ita.una` (ADR 0122). The guide's migration page gives this table with one example per row, and the list of rule 13a (card R11). The ledger stays in the source as history after the code removal (R10), with its edition recorded as text.

### 8. What happens to `main`'s own packages

17. **Rule (as ADR 0140 rule 18).** Every package checked, run or formatted by a test, a gate or a document build moves to edition `0.5` by `una migrate --to 0.5` and the changes it lists, or is deleted with its reason in the card's pull request. Rules 18 to 20 set when.
18. **Order, because of the `preview` gate.**
    - **What fails.** In stable mode the gate fails any changed or deleted item of its corpus that is of `0.3` or `0.4`. It also fails a renamed one whose files and compared outputs are not byte-identical (ADR 0121 rule 12, ADR 0144 G6).
    - **The only justification.** A change passes only with a changelog entry that justifies it under ADR 0144 rule 19: a soundness fix, a security fix or a conformance fix (or a solver change under that rule's conditions). Each entry names a lane S card and an adversarial review under `docs/reviews/` with `verdict: pass` on the fix's merged head, which the gate checks. A label alone fails. None of cards R1 to R12 is such a fix.
    - **So, before the retirement release:**
      - cards add the `0.5` counterpart of an item and never move, change or delete the original;
      - a case of `0.5` that holds a package of `0.4` (a path dependency, a vendored package, a mirror) also stays as it is. Its counterpart holds only packages of `0.5`.
    - **At the retirement release.** The originals leave only then, with the one justification of Appendix A item 2.
19. **Conformance and the edition test** (card R6).
    - **Inventory.** Card R1 lists, for each of the 778 + 581 cases and for the 17 `0.5` cases that hold a `0.4` package, whether a `0.5` case already covers the same rule.
    - **New cases.** Card R6 adds the missing `0.5` cases. That includes the 10 registry cases, whose vendored `0.4` packages are signed and logged with the test keys: their counterparts need packages of `0.5` signed, logged and vendored again with the same test keys.
    - **Deleted cases.** A case that tests only a behavior `0.5` does not have is deleted at the retirement release, and its coverage is listed. Examples: a `let` form, a U0103 for `within`, an `example` keyword, or a path dependency of an earlier edition than its root when no earlier edition is served.
    - **The edition test.** Its pairs `0.3`→`0.4` and `0.4`→`0.5` retire with the editions; the pair `0.5`→`0.6` (card N21) stays.
20. **Examples, standard-library examples, formal generator and server runs** (card R7). Chosen rule: **items of G6's corpus move only at the retirement release.** They are not excluded from G6 by a rule of their own. The reason: G6's corpus includes `examples/` and the `docs/std` packages (ADR 0144 G6). Excluding them would leave the stable editions with fewer compared programs exactly while they are promised to be stable, so the stricter choice is to keep them compared and move them late.
    - **In G6's corpus:** `examples/` (4 packages of `0.4`) and `docs/std/` (10 packages of `0.3` or `0.4`). Before the retirement release, R7 only adds a `0.5` copy of each beside the original, for example `examples/<name>-0.5/`. The `verification` gate's list gains the copies, and keeps the originals. The originals are deleted in R9 under Appendix A item 2.
    - **Outside G6's corpus:** `formal/gen/` (8), `tests/serve_runs/` (41), `tests/demo/` and `tests/fixtures/` (5). These may move to `0.5`, but only once card R1 confirms, with the files named, that no stage of G6, no hunt slice and no regression corpus reads them.
    - **When.** No part of R7 merges before the tag of the stabilizing release (v0.7.2, or the release that ADR 0144 rule 13 names), so the quiet period never sees it.
21. **Documents** (card R11): `docs/guide/` and `docs/spec/`. Each rule written for edition `0.3` or `0.4` that `0.5` inherits is restated for `0.5` and later with no change of meaning; the edition markers become history. `docs/reviews/` stays as written, as ADR 0140 rule 23 says. Accepted ADRs are not edited.

### 9. The hunt and the formal model

22. **The hunt** (card R8). Editions `0.3` and `0.4` stay in the hunt's fixed slice and in the nightly exploratory run as long as a release serves them: they are stable editions, and ADR 0144's G8 and rule 19 rely on it.
    - Before the retirement release, each operator that runs `0.3` or `0.4` also generates `0.5` from the same seeds, so that the constructs keep their coverage in the edition that stays.
    - At the retirement release, the `0.3` and `0.4` runs leave the gate. The round size over `0.5` is at least the size the three editions had for the same operators, so no family loses programs.
    - **The regression corpus (HC-10).** Each reproducer of `0.3` or `0.4` gets a `0.5` counterpart made by `una migrate --to 0.5`. The hunt's triage confirms that the counterpart still reaches the check that its fix added (the same code or verdict as recorded). The original stays in the corpus until the retirement release (rule 18). A reproducer that cannot be written in `0.5` stays in the corpus history, and its coverage gap is listed in card R8.
    - The saturation counters (`ops/hunt/saturation.tsv`) are not reset by the retirement.
23. **The formal model.** Its importer and re-check carry no edition of their own; `formal/gen/` moves by rule 20. The coverage statement of ADR 0144 (Appendix C) is restated for `0.5` only. The constructs are the same, so the coverage does not shrink; the coverage script is re-run on the retirement release's gated commit.

### 10. Code removal

24. After the retirement release, in its own card (R10), as ADR 0140 rules 25 to 28 did, these go:
    - `Edition::V0_3` and `V0_4`;
    - every edition switch whose branch only `0.3` or `0.4` takes, in una-check, una-cli, una-fmt, una-itaty, una-project, una-syntax and una-explain;
    - the `una.toml` reader, except for `una migrate` and the refusal of rule 14;
    - the tests of those branches.

    About 60 files today. Three things stay:
    - **Kept for `una migrate`.** The keyword sets `KeywordSet::V0_3` and `KeywordSet::V0_4` stay as data, used only by `una migrate` (rule 13, step 1, and its listing of syntax errors), together with the `una.toml` reader and the ledger. No checker, formatter or loader path may select them. A test fails if any crate other than `una-cli`'s migrate module and `una-syntax` names them. They stay until `una migrate` itself retires by an accepted record of its own, and not by R10. A test, kept after R10, migrates one package per row of §7's table and one package per input kind of rule 13, and checks the result in `0.5`.
    - **The standard library and the prelude.** They are parsed in edition `0.5`'s keyword set, as ADR 0140 rule 21 did with `0.3`'s. Any word of their source that differs is rewritten in the same card. Their meaning does not change, and the conformance suite of `0.5` shows it.
    - **The reserved-word tables.** They keep, for every word, the U0103 message that edition `0.5` gives today, byte for byte, pinned by a test, as ADR 0140 rule 26 did.
25. **No word is freed**, and no rule of `0.5` changes: the removal deletes branches only, which the conformance suite of `0.5`, unchanged by that card, shows. Freeing a word is a decision of a preview edition under ADR 0121 rule 9.

### 11. The cards, in order

The cards are filed on the board (decision 80): R1 to R11 are #2934 to #2944, and R12 is #2946. Each is one pull request unless its card says otherwise. None is lane S by its nature: they move tests and remove editions, not checks. A card that would change a check `0.5` applies is out of its scope and stops. Cards R6 to R8 and R10 get the review by area at release validation (process v5). No card merges during the increments of the 1.0 maturity gate (rule 2 (d)).

1. **R1 (#2934). Editions 0.3/0.4 retirement: inventory and dry run.** Lists, file by file:
   - every package, test, gate and document that names `0.3` or `0.4`;
   - for each conformance case, the `0.5` case that covers its rule, or none;
   - the `0.5` cases that hold a package of `0.4`;
   - which directories each stage of G6, each hunt slice and the regression corpus read (rule 20);
   - any package of `0.3` or `0.4` in an Itaoca mirror, a vendor directory a test uses, or a source the project runs, with its needs, trusted modules, boundaries and contracts (floor (f));
   - the reproducers of the corpus by edition.

   It also measures the check time of the conformance suite per edition. Writes `docs/plan/`; changes no file of the language. R0.6.x.
2. **R2 (#2935). Land ADR 0145 through a docs PR and append the amendments of Appendix A.** Documents only. **By 2027-01-08**, with the governance group of ADR 0144 (its Implementation plan, step 1).
3. **R3 (#2936). `una migrate --to 0.5`.** Rules 13, 13a and 16a: `spec/30 §8`, the command and the `clash` key. Tests:
   - one package per row of §7's table;
   - a `0.3` package with `example` declarations;
   - packages of `0.1` and `0.2`, including one that does not parse with `0.3`'s keywords;
   - an `ita.una` of `0.4`;
   - each item of rule 13a;
   - the refusals, and a dry run that writes nothing;
   - the whole path of rule 16a on a registry package and on a path package, with `trust`, `accept name` and `may` lines.

   By v0.7.3 at the latest.
4. **R4 (#2937). U7017, the `retiring:` line, and `una ita publish`.** Rules 9 to 12 and 16b:
   - the code in `una-diag` and `spec/13 §4`, the version line and key, `una explain U7017`, and the LSP severity;
   - the conformance runner's handling of U7017 (rule 11);
   - the refusal of `una ita publish` and of the registry service.

   Tests:
   - U7017 never changes an exit code or a run's result;
   - it goes to stderr and to the `--json` `diagnostics` array, and never to the standard output of a run or a test, the report or the Core export;
   - it is accepted by both stages of G6 at the `edition` line of a root and of a dependency, and fails anywhere else;
   - it counts in no gate or quality score;
   - the two refusals and their exceptions (yanks, advisories).

   In v0.7.3.
5. **R5 (#2938). Public notice of the retirement date.**
   - **From R2's merge (January 2027):** the guide's edition page and the site text (with card N20). They say that `0.3` and `0.4` are stable from the stabilizing release and retired at v0.9.0 at the earliest, that new packages use `0.5`, and that users move to `0.5`. Documents are not changes to the editions.
   - **In v0.7.2:** the sentence in the changelog and release notes.

   No public text promises them a longer life.
6. **R6 (#2939). Conformance: the `0.5` counterparts.** Rules 18 and 19, the registry cases included. Adds cases only; deletes and changes nothing before the retirement release. Large; it may be split by area.
7. **R7 (#2940). Examples, standard-library examples, formal generator, server runs, demo and fixtures.** Rule 20: `0.5` copies of G6 items, moves of the others once R1 confirms them. Not before the tag of the stabilizing release.
8. **R8 (#2941). Hunt: `0.5` generation for the `0.3`/`0.4` operators, and the regression corpus counterparts.** Rule 22.
9. **R9 (#2942). The switch: `main` stops serving editions 0.3 and 0.4.** In the retirement release of rule 2. It covers rules 1 and 14 to 16:
   - `Edition::parse`, the U7002 and U7008 texts (with the last serving release read from the release records), checking in `0.5`, the defaults, and `una --version`;
   - `una explain U7002` and `U7008`, and `una migrate`'s default target;
   - deleting, under Appendix A item 2, the items of G6's corpus that hold a package of `0.3` or `0.4`;
   - retiring the two edition-test pairs and the `0.3` and `0.4` hunt runs;
   - `spec/13 §5` and `§7`, `spec/30`, and the guide's edition and migration pages.

   Positive and negative tests. Its changelog entry is under the heading of ADR 0121 rule 6. It merges only when floor (e) holds.
10. **R10 (#2943). Remove the code of editions 0.3 and 0.4.** Rules 24 and 25. After R9, and not in the weeks of the maturity gate.
11. **R11 (#2944). Guide and specification text for the editions `main` serves.** Rule 21, the migration table of §7 and the list of rule 13a. It may land with R9 if small.
12. **R12 (#2946). Website, una-by-example and vscode-una.** The Learn pages on editions, una-by-example's 7 packages of `0.3` and `0.4` and the vendored copies, and the grammar comments of vscode-una.
    - **Prepared before the retirement release** as pull requests in those repositories, under this card.
    - **Handed off with the release** that ships R9, by the release handoff to the website session, so that the live site and una-by-example never show samples that the current release refuses.

## Verification

No obligation, encoding or solver use changes. Packages of edition `0.5` are checked by the same rules; the conformance suite, with its `0.5` outputs unchanged, is the evidence (cards R6, R9 and R10). A migrated package keeps its lock's solver section (rule 13a), and its obligations at tier 1 and above are checked by the author's `una check`, not by `una migrate`.

## Information flow

No rule of labels, declassification or noninterference changes for any edition `main` serves. A package of a retired edition is refused (U7002 or U7008), never checked in silence under rules it did not name.

## Security

- No guarantee, check or trusted base is weakened for a program of edition `0.5` or later; the removal deletes branches that `0.5` never takes (rule 25). ADR 0121 rule 17 binds every card.
- The trusted base shrinks: the lexer, checker and formatter lose the code of two editions, and the hunt and the fixes have one stable edition to cover. The keyword sets that `una migrate` keeps are data that no checker path selects, with a test (rule 24).
- **Until the retirement release,** every fix under ADR 0144 rule 19 (soundness, security or conformance, with lane S evidence) lands in `0.3` and `0.4` as in `0.5`. Rule 2 (e) makes sure that every such fix merged before the switch ships in a release that serves them.
- **After it,** no release fixes them (rule 6): a user who stays on the last serving release keeps every error found later.
- **A user held back by a dependency** that its owner does not migrate loses every later fix to `0.5` too. Rule 16a gives that user a way out, and rule 16b stops new `0.4` packages from being published once the warning starts.
- The warning window, the error's help, U7017 on dependencies and the advisories exist to move users before the retirement.
- U7017 is a warning that never changes a result or counts anywhere (rule 11), so it cannot make an unsafe program pass or a safe one fail.

## Costs

- **Time and space.** No algorithm is added to the compiler. U7017 is one O(1) check per package. `una migrate --to 0.5` is O(n) in the package plus one tier-0 check, as today.
- **Until the retirement release,** test cost rises a little:
  - cards R6 and R8 add `0.5` cases and runs before the `0.3` and `0.4` ones leave;
  - rule 20 keeps the originals of `examples/` and `docs/std/` beside their copies until then;
  - rule 2 (e) may move the retirement by one or more weeks.
- **After it,** the edition branches, two edition-test pairs, and the per-edition hunt runs of two editions go. The conformance suite may not shrink by much, since most cases of `0.3` and `0.4` move to `0.5` rather than disappear; card R1 measures the saving instead of guessing it.

## Diagnostics

One new code, U7017 (warning), registered and explained in `una-diag` and `una-explain` by card R4. U7002 and U7008 gain the message, help and explanation of rule 14 for an edition this release does not serve (card R9). U7013 gains the refusal of rule 16b in `una ita publish` (card R4).

## Consequences

- From the retirement release, `main` serves edition `0.5`, stable, and the current preview: two editions, as ADR 0139 rule 4 requires.
- The only stable edition after the retirement is `0.5`. A user of `0.3` or `0.4` moves to it with one command and the changes the ledger and rule 13a list; a user with a dependency of `0.4` has the way out of rule 16a.
- `una.toml` stops being a manifest of any served edition; `una migrate` keeps reading it.
- The Gate 1 pin and its results do not change.

## Alternatives considered

- **Keep the three stable editions as one line (option (i) of the ADR 0139 amendment).** Not chosen by the Owner (decision 79).
- **Retire `0.3` first and `0.4` later.** Not chosen: `0.3` and `0.4` share the warning, the tool and the switch, and two switches cost two of each. It would also keep `una.toml` alive for no edition of its own.
- **No warning, only the changelog.** Not chosen: most users do not read the changelog of every weekly release, and the compiler is where they meet the edition.
- **Keep reading `0.4` dependencies after the retirement.** Not chosen: it serves `0.4` in practice and checks code under rules no release maintains (rule 16).
- **Rename automatically in `una migrate`.** Not chosen: a rename changes a package's interface and its callers; the author decides (rule 13).
- **Exclude `examples/` and `docs/std/` from G6 instead of moving them late (review H1).** Not chosen: it would compare fewer programs of the stable editions while they are promised stable (rule 20).
- **Allow `0.4` publications until the retirement release.** Not chosen: it lets the set of stranded consumers grow after the warning starts (rule 16b).
- **Remove the keyword sets with R10.** Not chosen: it would close the way out that `una migrate` keeps open (rule 24).
- **Date options (a), (b), (d) and (e).** See §2.

## Decisions of the Owner

Decision 80 (2026-12-10) accepted every recommended answer. Each is folded into the rules above.

1. **Accept the plan?** Yes, on 2026-12-10, so that the notes of v0.7.2 state the retirement release (ADR 0139 amendment of 2026-12-10, item 4).
2. **The retirement release.** v0.9.0 (2027-04-16), with the floors of rule 2. If the floors move it past R0.9.4, it waits until the first increment after 1.0 (rule 2 (d)). Decision 83 confirms the way rule 2 (d) is written (question A, option 3).
3. **The warning window.** At least 6 weeks and 6 releases (rule 2 (b)), counted in weekly stable releases only.
4. **Together.** Editions `0.3` and `0.4` retire together (Alternatives).
5. **The warning.** U7017, severity `warning`, from v0.7.3; it never changes an exit code and has no flag to raise or hide it (rules 9 to 12).
6. **After the retirement.** A package of `0.3` or `0.4` is still checked in `0.5` after the refusal (rule 14).
7. **Dependencies.** A dependency of edition `0.4` is refused as a root is, with no read-only mode (rule 16).
8. **Migration.** `una migrate --to 0.5` applies the exact rewrites (`example` to `test`, `let` to `const` or `var`) and never renames (rule 13).
9. **The `preview` gate at the retirement release.** It accepts the deletion of the `0.3` and `0.4` items of its corpus with the justification "retired (ADR 0145)" at that release only (Appendix A item 2).

Decision 83, item 2 (2026-12-10) confirmed the revision after review:

10. **Question A: option 3.** The cutoff is the first increment of the 1.0 maturity gate (#2680). The Owner signs a note naming the retirement release before v1.0.0 is tagged. An ADR 0139 item (Appendix A) states that this retirement is not a break of the 1.0 promise. No card of this record merges during the gate's weeks (rule 2 (d), rule 7).
11. **Question B: yes.** Edition `0.8` does not open while `0.6` is a preview (rule 7a).
12. **The seven stricter fixes are confirmed:** the `0.5` copies of `examples/` and `docs/std`, with the originals deleted only at the retirement release (rule 20); the refusal of new `0.3` and `0.4` publications from v0.7.3 (rule 16b); the written way out for a dependency, which floor (f) requires to work (rule 16a); the keyword sets kept for `una migrate` until it retires (rule 24); floor (e); the limits of `una migrate` (rule 13a); exactly one U7017 per `0.3` or `0.4` package in the conformance runner, counted in no gate, threshold or score (rule 11).
13. **The order of merge.** ADRs 0144 and 0145 and the ADR 0139 amendment of 2026-12-10 merge together, in that order. Cards R1 to R12 and the changes to the filed cards follow.

### Questions after review, answered by the Owner on 2026-12-10 (decision 83)

**A. A retirement that slips past the start of the maturity gate (review H2). Answered: option 3.**

- **The conflict.** Decision 80 answered: "If a slip pushes retirement past R0.9.4, it waits until after 1.0." The review shows four problems with that text as first written:
  - it contradicts rule 7 ("This record decides nothing about retiring an edition after 1.0"), and ADR 0140 rule 6 says the same;
  - 1.0 would then serve `0.3`, `0.4` and `0.5` stable, with `0.6` (and perhaps `0.8`) as previews. ADR 0139 rule 5 makes the last edition closed before 1.0 its stable edition, so `0.5` becomes an older edition too;
  - retiring a stable edition in an increment after v1.0.0 can be read as a break of a 1.0 promise;
  - "the first increment after 1.0" names no release, so U7017 and `retiring:` have nothing to print.

  The case is likely: a slip of five weeks or more triggers it (§2, Risk).
- **Options.**
  1. **Retire no later than R0.9.4.** When the stabilization slips, shrink floor (a) toward floor (b), never below 6 weekly releases of warning. *Against:* it shortens the stable life promised to users, the opposite of the stricter option, and it overrules decision 80.
  2. **Retire in v1.0.0 itself,** with R10 after it. *Against:* 1.0 ships the switch and its deletions, the case §2 rejected, and it also overrules decision 80.
  3. **Keep decision 80's "after 1.0", and make it consistent.**
     - Rule 2 (d) ties the cutoff to the first increment of the maturity gate (#2680), not to "R0.9.4".
     - A dated note signed by the Owner names the retirement release (the first weekly stable increment after v1.0.0 at which every floor holds) before v1.0.0 is tagged, so U7017 and `retiring:` always print a version.
     - Rule 7 states that this record decides the retirement of `0.3` and `0.4` in that case too, and nothing about any other edition.
     - An amendment of ADR 0139 (Appendix A) states that 1.0 then serves `0.3` and `0.4` as older editions with the retirement release named, and that retiring them there is not a break of the 1.0 promise.
     - No card of this record merges in the gate's weeks.
- **Recommended: option 3.** It keeps the Owner's answer. It is the safer option for users: no floor is shrunk, the warning window only grows, and 1.0 ships no deletion. The cost is the test cost of three stable editions through 1.0 hardening, and that cost is stated. The text of rule 2 (d), rule 7, §2 and Appendix A is written for option 3, which the Owner confirmed (decision 83).
- **Left open for the record that sets the scope of 1.0 (ADR 0139 rule 5).** Under option 3, edition `0.5` would also be an older edition at 1.0 if 1.0 makes a later edition stable. ADR 0139's amendment of 2026-12-10, item 4, already requires that record to state `0.5`'s plan or a dated deferral. This record does not decide it.

**B. Two open previews (review M2). Answered: yes, the recommended default.**

- **The case.** From R0.8.0 (2027-03-12), the protocol and GADT cards (decisions 29 and 37; ADR 0130's Target is edition `0.8`) could open edition `0.8` while `0.6` is a preview. `main` would then serve five editions, two of them open previews, which ADR 0139 rule 4 does not allow. The ADR 0139 amendment flagged this (its question 4) and did not decide it.
- **Recommended default** (rule 7a): edition `0.8` does not open while `0.6` is a preview. The protocol and GADT work either lands in `0.6`, by a dated amendment of ADR 0130's Target and #2595's record, or waits until `0.6` is stable.
- **The answer.** The Owner confirmed the default (decision 83): edition `0.8` does not open while `0.6` is a preview.

## Appendix A. Amendments to accepted records, appended on acceptance

Each amendment below is appended, with the same text, to the record it amends, dated the day of acceptance. The decided text of each record does not change.

**ADR 0121, Amendment: editions `0.3` and `0.4` leave `main` (ADR 0145).**
1. **Rule 16.** From the release that ADR 0145 rule 1 names, the promise of editions `0.3` and `0.4` binds the releases that served them, which stay published and unchanged, and no later release serves them. This is the reading that this record's amendment of 2026-12-01 gives for editions `0.1` and `0.2`. Until that release, rule 16 binds every release that serves them, unchanged.
2. **Rule 12, at the retirement release.** At the release that an accepted retirement plan names, and only there, the `preview` gate treats the editions that plan retires as follows:
   - **Excluded items.** An item of its corpus is excluded from the comparison, at the previous tag and at the candidate, when the item holds a package of a retired edition: a root or a dependency, vendored or mirrored, by its manifest or by the fallback of a manifest that does not read. The items are the conformance cases, `examples/`, the `docs/std` packages, and the hunt's fixed slice and regression corpus.
   - **The justification.** The deletion of an excluded item passes with the justification "retired (ADR 0145)". The new cases that test the refusal and the fallback are excluded at the candidate by the same rule, and checked by the conformance suite's expectations.
   - **Everything else is compared.** Any other difference of an item of an edition that the release still serves fails, as before.
   - **After that release,** the gate does not cover the retired editions.
3. **Rule 11.** From the release that ADR 0145 rule 1 names, the edition test compares each edition `main` serves with the edition before it, from `0.5` against `0.6`. Until that release, its pairs `0.3`→`0.4` and `0.4`→`0.5` stay, as ADR 0144 G2 and G5 require.

**ADR 0139, Amendment: the plan for editions `0.3` and `0.4` is accepted (ADR 0145).**
- Rule 4's plan for editions `0.3` and `0.4`, which the amendment of 2026-12-10 (item 4) requires, is ADR 0145.
- **The editions served.** From the release that ADR 0145 rule 1 names, `main` serves edition `0.5`, stable, and the current preview. Until that release, the Target's "Editions `0.1` to `0.3` keep their names, their terms and their promise", and the amendment of 2026-12-01's "Edition `0.3` keeps its name, terms and promise", hold for editions `0.3` and `0.4`. From it, they read as rule 16 of ADR 0121 reads after its amendment by ADR 0145.
- **If the retirement falls after 1.0.** When ADR 0145 rule 2 (d) places the retirement release after v1.0.0, release 1.0 serves editions `0.3` and `0.4` as older editions of rule 4, with that release named in 1.0's release notes, in U7017 and in `una --version`. The promise of 1.0 does not cover them beyond that release, and their retirement there is not a break of it (ADR 0145 question A, option 3, decision 83).
- **Two open previews.** Rule 4 counts one current preview; this amendment allows no second open preview, and edition `0.8` does not open while `0.6` is a preview (ADR 0145 rule 7a, decision 83).
- Rules 5 and 8 are unchanged.

**ADR 0140, Amendment: the defaults after editions `0.3` and `0.4` leave `main` (ADR 0145).**
- From the release that ADR 0145 rule 1 names, a `una.toml` that is not a TOML document falls back to edition `0.5` in place of `0.3` (rule 11), and `Edition`'s `#[default]` follows it (rule 12).
- The loose-file default of rule 10 stays `0.5`.
- Rule 7's "or a plan of ADR 0139 rule 4 retires `0.3` as well" is that plan.
- Rule 21's keyword set for the standard library and the prelude becomes edition `0.5`'s with ADR 0145's card R10.
- `KeywordSet::V0_3`, the oldest set `main` keeps after rule 25, stays as data for `una migrate` until `una migrate` retires.
- The other rules are unchanged.

## Revision after review (2026-12-10)

The adversarial review of 2026-12-10 read the accepted text (SHA-256 prefix `0febe9f99d60eece`) against `una` `origin/main` at `e46b56581`. Its four scout requests were run by the architect role through `git -C una show origin/main:<path>` at `e46b56581`:

1. **0.3/0.4 packages in a registry or mirror the tests use.** The 10 `tests/conformance/project/ita_registry_*` cases vendor `acme+ledger-0.3.1` of edition `0.4`, signed and logged with test keys, under roots of `0.4`. Itaty is not built into any release, and no public registry was read.
2. **Diagnostics in diffed fields.** The conformance runner compares the set of every reported diagnostic, of any severity, by code, file and start position (`crates/una-cli/tests/conformance/outcome.rs`, `reported` and `mismatches`), and `-- expect: ok` fails on any diagnostic. So U7017 would fail every `0.3` and `0.4` case without rule 11's runner change.
3. **What `ita.lock` records.** No edition, and no digest of the root's own `ita.una` (`spec/30 §4` rule 2). A dependency's content digest covers its `ita.una` (`§9` rule 2).
4. **Edition `0.8`.** ADR 0130's amendment of 2026-11-06 targets edition `0.8`; `docs/plan/roadmap.md` and decisions 29 and 37 put protocols and GADTs in R0.8.0 to R0.8.2. Board states were not read.

Two facts found while reading also changed the text:
- `spec/30 §8` rule 6 (#1744) reads modules with the keywords of the edition `una migrate` writes, not of their own, so rule 13 step 3 was corrected;
- `KeywordSet::V0_1` and `V0_2` are still on `main`, and ADR 0140 rule 25 removes them.

| Finding | Fix | Where |
|---|---|---|
| **H1** R7 moved G6 corpus packages before the retirement release | Chosen: move G6 items only at the retirement release, not exclude them. `examples/` and `docs/std/` get `0.5` copies beside the originals, and the originals are deleted in R9. Items outside G6 move only after R1 confirms, file by file, that no stage of G6 reads them. No part of R7 merges before the stabilizing tag. Appendix A item 2 is widened from "cases" to the items of the corpus. | rules 17, 18, 20; card R7; Appendix A (ADR 0121 item 2); Alternatives |
| **H2** The post-1.0 fallback contradicted rule 7 and ADR 0139 | Not overruled. Written as question A with three options. Option 3 is applied, confirmed by the Owner (decision 83): the cutoff is tied to #2680's first increment; an Owner's note names the release before v1.0.0; rule 7 is restated; ADR 0139 gets an amendment item on 1.0; no card merges in the gate's weeks. | rule 2 (d), rule 7, §2 Risk, Decisions item 2, question A, Appendix A (ADR 0139) |
| **H3** Users with `0.4` dependencies they do not own were stranded | Rule 16a states the vendor, migrate, `replace` and `una ita lock` path. It says which `trust`, `accept name` and `may` lines change and what the consumer takes on, and lists the limits of `spec/30 §12` with the alternatives. Rule 16b: `una ita publish` and the registry service (`una-itaty`, the project's own) refuse new `0.3`/`0.4` publications from v0.7.3; yanks and advisories stay. U7017 on a dependency names the path. Floor (f) requires the path to work. The Security section covers the loss of `0.5` fixes. | rules 2 (f), 10, 16, 16a, 16b; cards R1, R3, R4; Security |
| **H4** R10 removed the keyword sets that `una migrate` needs | `KeywordSet::V0_3` and `V0_4` stay as data used only by `una migrate` until `una migrate` itself retires, with a test that no other path selects them and a migration test per §7 row after R10. Rule 13 now states what happens to `0.1` and `0.2` modules (read with `0.3`'s set; unparsed ones are left and listed). | rules 13, 13a (After R10), 24; Appendix A (ADR 0140); Security |
| **H5** A fix merged in the retirement week reached no serving release | Floor (e): the last serving release carries every merged soundness, security or conformance fix, of any severity. A later one moves the retirement by one increment, with no limit, and the Owner decides after a third move, never shipping R9 without the fix. Nightly tags are never "the last release". The U7008 note names the actual last serving release. | rules 2 (e), 6, 14; card R9; Security |
| **M1** U7017 against G6 in four cases | U7017 goes to stderr and the `--json` `diagnostics` array only. It never goes to a run's standard output, the report (its `warnings` included), the Core export or a trace. It is accepted at the `edition` line of any package in the case, root or dependency, by both stages of G6. The conformance runner requires and removes exactly that U7017 (scout 2). R4 tests all four cases. ADR 0144's C15 text is widened to match. | rules 10, 11; card R4; ADR 0144 rule 16 and Conformance |
| **M2** Edition `0.8` may open during the window | The count is stated (up to five editions, two open previews). Rule 7a: this record allows no second preview, and `0.8` does not open while `0.6` is a preview (question B, confirmed by decision 83). | Context, rule 7a, question B, Appendix A (ADR 0139); ADR 0139 amendment draft, question 4 note |
| **M3** Appendix A item 3 had no start | Prefixed "From the release that ADR 0145 rule 1 names", and the pairs `0.3`→`0.4` and `0.4`→`0.5` are kept until then. | Appendix A (ADR 0121 item 3) |
| **M4** The limits of `una migrate` were not stated | Rule 13a lists, each with its follow-up command, the lock, path dependencies, verification beyond tier 0, unmappable settings, workspaces, interface changes, comments and layout, unparsed modules, renames, `Looser` entries, and the loss of the edition diff after R10. R3 tests each. | rule 13a; §7 table; card R3 |
| **M5** R9 also changed surviving cases | At the retirement release, items that hold a package of a retired edition (root or dependency, or by fallback) are excluded at both tags, and only their deletion passes. Before R9, the 17 `0.5` cases with `0.4` packages and the 10 signed registry cases get counterparts holding only `0.5` packages. | rules 18, 19; card R6; Appendix A (ADR 0121 item 2); ADR 0144 rule 19 and Appendix A item 4 |
| **M6** Floor (b) did not say which releases count | Only weekly stable tags count, as ADR 0144 defines "a release"; nightly tags never count. | rule 2 |
| **M7** Public notice came later than needed | R2 lands by 2027-01-08 with the governance group, and R5's guide and site text ships as soon as R2 merges; the v0.7.2 notes repeat it. ADR 0144's date is aligned. | header Date, rule 12, cards R2, R5; ADR 0144 Implementation plan step 1 |
| **L1** Cutoff and gate weeks | Cutoff tied to #2680's first increment. No card merges in the gate's weeks, and R10 and R11 may follow 1.0. | rule 2 (d), §2, §11 |
| **L2** "renamed" wording in rule 18 | "any changed or deleted item, or a renamed one whose files and compared outputs are not byte-identical". | rule 18 |
| **L3** `una.toml` editions in rule 15 | "`0.1` to `0.5`". | rule 15 |
| **L4** ADR 0139 Target and 2026-12-01 amendment | Read "until the release that ADR 0145 rule 1 names", then as ADR 0121 rule 16 amended. | Appendix A (ADR 0139) |
| **L5** Checking in `0.5` after refusal | The modules are checked in `0.5` with the manifest mapped as `una migrate` maps it. The help (`una migrate --to 0.5`) is the first step, not the diagnostics, and the ADR 0140 precedent is qualified. | rule 14 |
| **L6** No rule barred a warning count | U7017 counts in no gate, threshold, budget or quality score, and in no "no diagnostics" condition. | rule 11; card R4 |
| **L7** R12 after the release left stale samples live | R12 is prepared before the retirement release and handed off with it. | card R12 |
| Calendar note | The v0.9.0 label is the planned one; rule 2 governs. The stale `ROADMAP-INCREMENTS` calendar is named. | rule 1, §2 |

Changes made in the companion records for these fixes:
- **ADR 0144**, the stabilizing record:
  - header note;
  - C15 row note;
  - rule 16, "Not frozen" (U7017 at any package's `edition` line, both stages, stderr and `diagnostics` only) and "How long they are served" (rule 2 (d) and (e));
  - rule 19 and Appendix A item 4, "Retirement" (items holding a retired package, excluded at both tags);
  - Implementation plan step 1 (R2 by 2027-01-08);
  - two tests in Conformance.
- **The ADR 0139 amendment of 2026-12-10** (#2887):
  - header note;
  - question 4 note pointing to ADR 0145 rule 7a and question B;
  - a note that ADR 0145's Appendix A adds the 1.0 item (question A).


  The accepted text of §3 is unchanged.

## What was not verified when this record was accepted

- **Every date** is the planned weekly calendar (R0.7.0 to R0.7.3, R0.8.0 to R0.8.4, R0.9.0 to R0.9.6, from the decisions file), not a board read. The date of v1.0 and of the maturity gate (#2680) are as planned, not verified.
- **U7017 is free.** The table of `spec/13 §4` on `fdd79e1f6`, and still on `e408ed85c` when the record landed, ends at U7016; open pull requests were not read.
- **Whether a `replace` with a path origin needs, or can carry, `accept name`** (rule 16a). `spec/30 §3` allows `accept name` only under a path need. Card R3 confirms it.
- **Whether ADR 0122 or `spec/30 §8` constrains `una migrate`'s inputs** beyond rule 2's usage error. If it does, card R3 needs a dated amendment of ADR 0122.
- **Packages of `0.3` or `0.4` outside this workspace,** in a mirror or with users. No public registry was read; the count of affected users is unknown. Itaty's root metadata is not in any release, so no `itaty` need resolves today.
- **The counts** of the impact table are `git grep` counts of `edition` lines and mentions, not a run. The 17 nested `0.4` packages under `0.5` roots were counted by path depth; whether each is a dependency is for card R1. una-by-example's counts come from a local checkout that was not fetched.
- **The hunt's operator-to-edition map** was read only from the comments of `families/__init__.py`; the per-family names (B, Q, D, Y, W, N) follow the stabilizing record and the hunt plan.
- **Board states** for the R0.8 protocol and GADT cards (question B) were not read.
- No cargo, no `gh`, no gate and no hunt was run for this record or its revision.

## Amendment (2026-12-17): releases when ready, not weekly; the floors are times (rules 1, 2, 7, 12 and 16b, §5, Owner decision 117, #3270)

- Status: Accepted (2026-12-18) by the Owner, decision 123, with the recommended answer to each question put with it. Records Owner decision 117 of 2026-12-17, item 8 (release when ready, with no weekly cadence; "ADR 0145's floor becomes a time in weeks"), with decision 116 item 6 and decision 119 (A6). Item 3 reads floor (a) more strictly than the accepted text, from the publication of the stabilizing release rather than an unstated point; the Owner confirmed that reading with the signature. Written on 2026-12-17 for #3270. The accepted text of this record above this amendment is unchanged; where they differ, this amendment governs.
- Issue: #3270.

**Why.** Rule 2 counts the warning window in "weekly stable releases" and dates the retirement release on a Friday of the weekly calendar. With releases cut when ready, six releases can come in six days or in six months. A count of releases then no longer gives users the six weeks of warning that decision 80 chose. The Owner asked that the floor become a time in weeks with the same total duration.

On the weekly calendar the two windows were:
- **Warning:** six releases with the warning (v0.7.3 on 2027-03-05 to v0.8.4 on 2027-04-09) and the retirement at v0.9.0 (2027-04-16), so 6 weeks from the first warning release to the retirement release.
- **Stable life under floor (a):** 7 weeks (v0.7.2 on 2027-02-26 to 2027-04-16).

**The change.**

1. **What counts as a release (rule 2).**
   - **Old (:84):** "Every count of releases here counts **weekly stable increments only**, tagged by the Owner from a PASS release record, as ADR 0144 defines 'a release'."
   - **Reads:** "Every count of releases here counts **releases only**, as ADR 0144 defines 'a release' in its amendment of 2026-12-17: stable increments cut when their compiler cards are done, tagged by the Owner from a PASS release record, and only when the product changed."
   - **Old (rule 2 (d), :88, and question A option 3, :470):** "the first weekly stable increment after v1.0.0". **Reads:** "the first release after v1.0.0".
2. **How a time in weeks is measured (new).**
   - **The rule.** A time of N weeks from release A to release B holds when the committer time of B's gated commit on `main` is at least N × 7 × 24 h after A's publication.
   - **The source of A's publication time.** The publication time of A's GitHub release, as the Owner publishes it. The dated note on this record that names the retirement release records that time and A's tag, so the floor can be checked.
   - **Why it is not weaker.** For a given pair of releases, the time from A's publication to B's gated commit is shorter than the time between their gated commits. A floor on it is therefore stricter than the gated-commit measure the weekly calendar implied. B is published after its gated commit. So the time a user has between the two publications is never less than N weeks, however long a validation or a tag waits.
3. **Floor (a).**
   - **Old (:85):** "(a) at least 7 weeks have passed since the release that makes edition `0.5` stable (ADR 0144), so that users have a stable edition to move to;"
   - **Reads:** "(a) at least 7 weeks, measured as this amendment's item 2, from the release that makes edition `0.5` stable (ADR 0144) to the retirement release, so that users have a stable edition to move to;"
4. **Floor (b).**
   - **Old (:86):** "(b) at least 6 weeks have passed, and at least 6 weekly stable releases have shipped both the warning of §5 and `una migrate --to 0.5` (§6);"
   - **Reads:** "(b) at least 6 weeks, measured as this amendment's item 2, from the first release that ships both the warning of §5 and `una migrate --to 0.5` (§6) to the retirement release, and every release from that one to the last release before the retirement release ships both;"
5. **The earliest date (rule 1, the plain words, Decisions item 2).**
   - **Old (rule 1, :83):** "(increment R0.9.0, release PR on Friday 2027-04-16)". **Reads:** "(increment R0.9.0, with its gated commit no earlier than 2027-04-16)".
   - **Old (plain words, :27):** "**v0.9.0 (Friday 2027-04-16)** at the earliest". **Reads:** "**v0.9.0 at the earliest, and not before 2027-04-16**".
   - **Old (Decisions item 2, :438):** "v0.9.0 (2027-04-16), with the floors of rule 2." **Reads:** "v0.9.0 at the earliest, and not before 2027-04-16, with the floors of rule 2."
   - The retirement release is the first release, at v0.9.0 or later and with its gated commit no earlier than 2027-04-16, at which every floor of rule 2 holds. No ready release is held for it: a release before that point serves editions `0.3` and `0.4` as before.
6. **When ADR 0144's release moves (rule 2, last paragraph, :92).**
   - **Old:** "If ADR 0144's release moves under its rule 13, this release moves by the same number of weeks".
   - **Reads:** "If ADR 0144's release moves under its rule 13, this release moves with it, because floors (a) and (b) are measured from it and from the release after it".
   - A dated note on this record, signed by the Owner, still names it.
7. **The window as stated to users.**
   - **Old (plain words, :29):** "That gives at least six weekly releases of warning." **Reads:** "That gives at least six weeks of warning."
   - **Old (Decisions item 3, :439):** "At least 6 weeks and 6 releases (rule 2 (b)), counted in weekly stable releases only."
   - **Reads:** "At least 6 weeks of warning (rule 2 (b)), measured as this amendment's item 2, counting releases only, never nightly-channel tags."
8. **The calendar in this record.**
   - **What the dates mean.** Each pair of a version and a date in this record comes from the weekly calendar of decisions 29, 37 and 39. Each date is a deadline or an earliest date. Each version is the planned label of an increment. When a label and a date part, the date governs.
   - **The v0.7.3 labels.** "v0.7.3" in rule 12 (:180), rule 16b (:253), the §5 heading (:142), :194, the card steps (:347, :360) and Decisions item 5 (:441) reads "the first release after the stabilizing release (planned v0.7.3)". Rule 12 already defines it that way (:180).
     - **Old (:29):** "From v0.7.3 (2027-03-05)". **Reads:** "From the first release after the stabilizing release (planned v0.7.3)".
   - **The maturity gate in increments.** "the weeks of the maturity gate" (:32, :377) and "the gate's weeks" (:127, :449, :473) read "the increments of the maturity gate", as rule 2 (d) already states it (:88).
   - **Old (Costs, :407):** "rule 2 (e) may move the retirement by one or more weeks". **Reads:** "rule 2 (e) may move the retirement by one or more increments".
9. **The warning and the `retiring:` line name an earliest release (§5, rules 9 to 12).**
   - **The problem.** Labels no longer map to dates. When the U7017 text and `retiring:` are built (0145:146, :171), the version of the retirement release can be unknown. If v0.9.0 is cut before 2027-04-16, or before the floors hold, the text "from v0.9.0 no release serves it" (:152, :161) would be false.
   - **Old (:149):** "edition 0.4 is retired at v0.9.0 (ADR 0145)".
   - **Reads:** "edition 0.4 is retired at v0.9.0 at the earliest, not before 2027-04-16 (ADR 0145)".
   - **Old (:152):** "= note: until v0.9.0 every release serves edition 0.4 unchanged; from v0.9.0 no release serves it or fixes it".
   - **Reads:** "= note: every release before the retirement release serves edition 0.4 unchanged; from it, no release serves it or fixes it".
   - :158 and :161 read the same way.
   - **Old (:171):** "`retiring: 0.3, 0.4 (v0.9.0)`".
   - **Reads:** "`retiring: 0.3, 0.4 (v0.9.0 at the earliest, not before 2027-04-16)`".
   - **`una.version/1`.** `"release"` stays a version, as :171 requires ("never a phrase"). Each entry gains two additive keys under ADR 0121 rule 7:
     - `"not_before"`, the earliest date;
     - `"earliest"`, `true` until a dated note on this record, signed by the Owner, names the retirement release.
   - **Once that note names the release,** the text names it, and drops "at the earliest" and the date.
10. **§2 and the history.**
    - **§2.** The options table and the "Risk" list (:97-123) count weekly increments of the planned calendar. They stay as the record of decision 80.
      - The table's "Stable life" column is read in weeks.
      - Its "Releases with the warning" column is read as weeks of warning. Option (c) gives 7 and 6, which floors (a) and (b) now keep as times.
      - The risk dates (:121-123) and the R0.8 dates (:38) are planned dates, not floors.
    - **Other history.** These stay as written:
      - the alternative "No warning, only the changelog" (:425);
      - question A option 1, which was not chosen (:466);
      - review rows M6 and L1 (:536, :538);
      - "What was not verified" (:565).

**What does not change.**
- Floors (c) to (f).
- Rule 2 (d): the cutoff at the first increment of the 1.0 maturity gate (#2680), and the Owner's note before v1.0.0 is tagged.
- Rule 2 (e): a late fix moves the retirement by one increment, with no limit, and never ships R9 without the fix.
- U7017 starts at the first release after the stabilizing release (§5 rule 12). It never changes an exit code.
- After the retirement, no release fixes `0.3` or `0.4`.
- A nightly-channel tag never counts.
- No floor is waived to keep a date.
- Edition `0.5` is unaffected.
- Tags, releases and publication stay the Owner's alone.

**Cost.**
- No algorithm, run-time work or binary changes. Item 9 changes text and adds two keys to the `una.version/1` output (card R4, #2937).
- **Users.** Stable life is at least 7 weeks, and warning at least 6 weeks, from publication to the retirement's gated commit. That is at least what the weekly calendar gave. Fewer releases may carry the warning, but every release in the window carries it, and every user has the same six weeks.
- **The date.** Floor (a) starts at the stabilizing release's publication, which comes after its gated commit, so the retirement's gated commit cannot be on 2027-04-16. It falls at least 7 weeks after that publication. For example, a stabilizing release gated on Friday 2027-02-26 and published on Saturday 2027-02-27 puts the earliest retirement on 2027-04-17.
- **Rule 2 (d).** If increments ship faster than one a week, the first increment of the maturity gate (#2680) may come sooner in calendar time while floors (a) and (b) keep their weeks. Rule 2 (d) can then send the retirement past v1.0.0 with a smaller slip than the five weeks of §2 (:123). That lengthens the stable life of `0.3` and `0.4`, and it keeps four editions on `main` until then. Rule 2 (d) is not changed: the cutoff stays at the first increment of #2680, which errs toward a longer stable life.

## Amendment (2026-12-22, Accepted): a path package may have trusted modules, granted by the root (rule 16a, #2948)

- Status: Accepted by the Owner on 2026-12-22 (decision 191). Written on 2026-12-22 for #2948 (una PR #3466, review round 1 item M2). The accepted text of this record above this amendment is unchanged; where they differ, this amendment governs.
- Issue: #2948.

**Why.** Rule 16a, "Limits in the current release", quotes `spec/30 §12` rule 2 as refusing a path package with trusted modules. Since #2948, `§12` rule 2 no longer lists trusted modules: a path dependency's trusted modules are trusted only by the root's explicit grant, which `spec/30 §13` states (ADR 0122 rules 10 and 53). The quotation is now stale. It is stricter than the spec and the binary, not looser, and rule 16a's own steps 4 (rewrite the `trust` line without `from`, give `--accept-trust` again for the copy's digest) already assume that a path package may have trusted modules.

**The change.**

1. **Rule 16a, "Limits in the current release".**
   - **Old (:244):** "A path package must have no needs of its own, no labels, no trusted modules, no boundaries and no contracts, and the `may` lines of its need name host capabilities only (`spec/30 §12` rule 2)."
   - **Reads:** "A path package must have no needs of its own, no labels, no boundaries and no contracts, and the `may` lines of its need name host capabilities only (`spec/30 §12` rule 2). Its trusted modules are trusted only by the root's grant: a trust line of the root that names the package and each module, and the consent its lock records for the package's content digest (`spec/30 §13` rules 1 and 2, #2948)."

Nothing else of this record changes. A registry release with trusted modules is still not mounted in this release (`spec/30 §14` rule 10), which does not affect rule 16a: the consumer's copy is a path package.
